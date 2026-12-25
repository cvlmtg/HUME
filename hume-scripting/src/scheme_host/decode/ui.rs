//! Decoding the rows and items the UI editor functions take.

use super::*;

/// What a menu, drawer or picker row hands its callback: anything but `#f`,
/// which the callback gets for no row.
fn row_payload(heap: &Heap, value: Value, label: &dyn fmt::Display) -> Result<Rooted, Error> {
    optional(value, |value| Ok(keep(heap, value)))?
        .ok_or_else(|| libraries::raise(false_payload(label)))
}

/// One list row's display (a drawer row, a menu row): a string, or a
/// hashmap with the key `text`, and `spans`, `scope` and `selected-scope`
/// when given, each span a hashmap with the keys `start-char`, `end-char`
/// and `scope`, and `selected-scope` when given.
pub(in crate::scheme_host) fn row_display(
    heap: &Heap,
    value: Value,
    label: &dyn fmt::Display,
) -> Result<RowDisplay, Error> {
    match value {
        Value::String(_) | Value::Symbol(_) => Ok(RowDisplay {
            content: SpannedText::plain(string(heap, value, label)?.into_owned()),
            scope: None,
            selected_scope: None,
        }),
        Value::Hashmap(_) => {
            let [text, spans, scope, selected_scope] = entry(heap, value, label, ROW_DISPLAY_KEYS)?;
            let text = text.string(heap)?;
            let span_list = match spans.optional() {
                Some(list) => entries(
                    heap,
                    list,
                    &spans.label(),
                    ROW_SPAN_KEYS,
                    |[start, end, scope, selected]| {
                        let scopes = RowSpanScopes {
                            scope: scope.string(heap)?,
                            selected: selected.optional_string(heap)?,
                        };
                        Ok((start.non_negative()?, end.non_negative()?, scopes))
                    },
                )?,
                None => Vec::new(),
            };
            styled_row(
                text,
                span_list,
                &spans.label(),
                scope.optional_string(heap)?,
                selected_scope.optional_string(heap)?,
            )
            .map_err(libraries::raise)
        }
        _ => Err(refuse(
            label,
            &format!(
                "a string or a hashmap with keys from {}",
                quoted_keys(ROW_DISPLAY_KEYS)
            ),
            value,
        )),
    }
}

/// The `(display . payload)` pairs of the proper list `value`, each display
/// read by `display`. An error names the entry `<list> <index>`.
pub(in crate::scheme_host) fn display_items<D>(
    heap: &Heap,
    value: Value,
    list_label: &dyn fmt::Display,
    display: impl Fn(&Heap, Value, &dyn fmt::Display) -> Result<D, Error>,
) -> Result<Vec<(D, Rooted)>, Error> {
    let items = list(heap, value, list_label)?;
    let mut rows = Vec::with_capacity(items.len());
    for (index, item) in items.into_iter().enumerate() {
        let label = ItemLabel {
            list: list_label,
            index,
        };
        let Value::Pair(pair) = item else {
            return Err(refuse(&label, "(display . payload)", item));
        };
        rows.push((
            display(heap, heap.car(pair), &label)?,
            row_payload(heap, heap.cdr(pair), &label)?,
        ));
    }
    Ok(rows)
}

/// The items of a picker: `(text . payload)` pairs.
pub(in crate::scheme_host) fn picker_items(
    heap: &Heap,
    value: Value,
) -> Result<Vec<(String, Rooted)>, Error> {
    display_items(heap, value, &ITEMS, |heap, text, label| {
        string(heap, text, label).map(Cow::into_owned)
    })
}

/// A drawer's `items`: `(display . payload)` pairs when `render` is `None`,
/// otherwise opaque keys the `render` procedure turns into displays, each
/// its row's payload.
pub(in crate::scheme_host) fn drawer_rows(
    heap: &Heap,
    items: Value,
    render: Option<Callback>,
) -> Result<DrawerRows, Error> {
    Ok(match render {
        None => DrawerRows::Rows(display_items(heap, items, &ITEMS, row_display)?),
        Some(render) => DrawerRows::Keys {
            keys: list(heap, items, ITEMS)?
                .into_iter()
                .map(|key| row_payload(heap, key, &ITEMS))
                .collect::<Result<_, _>>()?,
            render,
        },
    })
}

/// A picker's keymap: a hashmap from a key spec naming one key to a
/// procedure of the picker's token, or of the selected item and the token.
/// One that accepts two arguments takes the item.
pub(in crate::scheme_host) fn picker_keymap(
    heap: &Heap,
    value: Value,
    parameter: &str,
    ctx: &ScriptCtx<'_>,
) -> Result<Vec<PickerBinding>, Error> {
    hashmap(heap, value, parameter)?
        .into_iter()
        .map(|(spec, binding)| {
            let key = single_key(&spec.text, parameter).map_err(libraries::raise)?;
            let captured = || Callback::capture(ctx, keep(heap, binding));
            let proc = match (heap.accepts(binding, 2), heap.accepts(binding, 1)) {
                (Some(true), _) => PickerProc::OnItem(captured()),
                (_, Some(true)) => PickerProc::OnPicker(captured()),
                (accepts, _) => {
                    let expected = match accepts {
                        Some(_) => "a procedure that accepts 1 or 2 arguments",
                        None => "a procedure",
                    };
                    let named = format!("{parameter} '{}'", spec.text);
                    return Err(refuse(&named, expected, binding));
                }
            };
            Ok(PickerBinding {
                key,
                spec: spec.text.into_owned(),
                binding: proc,
            })
        })
        .collect()
}
