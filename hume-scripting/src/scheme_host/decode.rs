//! What a native does with the arguments it is given.
//!
//! Each decoder takes the heap, the argument and the parameter's name, and
//! refuses with an error that names the parameter and the kind it expected,
//! with the refused value as its irritant.

use std::borrow::Cow;
use std::path::PathBuf;

use hume_core::{
    BufferId, FirstTab, OptionInput, OptionType, OptionValue, PaneHandle, StatuslineSections,
};
use hume_rope::position_encoding::PositionEncoding;
use hume_scheme::{Error, Heap, Opaque, Value};

use super::{ScriptCtx, keep, libraries, report};
use crate::builtins::args::pane::{
    focused_pane as resolve_focused, live as resolve_requester, live_buffer,
    shown_pane as resolve_shown,
};
use crate::builtins::args::{END_CHAR, END_LINE, START_CHAR, START_LINE, format_symbol_choices};
use crate::builtins::ids::ScriptPane;
use crate::host::{EventShape, FocusedHandle, SelectionInfo, ShownHandle};
use crate::json::{DOC_SPAN_NOT_JSON, JsonHandle, Seg};
use crate::procedures::completion::named_prefix;
use crate::procedures::label::{KeyLabel, item_label};
use crate::types::{DocSpan, Params};
use crate::{Callback, DocPos, DocRange, DocUri, Rooted};

/// The deepest nesting of arrays and objects `serde_json` parses, so no
/// deeper JSON reaches a server.
const MAX_JSON_DEPTH: usize = 127;

/// What a decoder expects when it is given a value that is no `Self`. Each
/// handle type sets it in its row of `script_value!`.
pub(crate) trait OpaqueKind {
    const KIND: &'static str;
}

/// The refusal of `value` for `parameter`, which expected `kind`.
fn refuse(parameter: &str, kind: &str, value: Value) -> Error {
    Error::new(format!("{parameter}: expected {kind}"), [value])
}

/// `count` arguments, as a refusal names them.
fn arguments_phrase(count: usize) -> String {
    format!(
        "{count} {}",
        if count == 1 { "argument" } else { "arguments" }
    )
}

/// A procedure for a native to call later with `arguments` arguments,
/// rooted and credited to the code `ctx` is running.
pub(super) fn callback(
    heap: &Heap,
    value: Value,
    parameter: &str,
    arguments: usize,
    ctx: &ScriptCtx<'_>,
) -> Result<Callback, Error> {
    match heap.accepts(value, arguments) {
        None => Err(refuse(parameter, "a procedure", value)),
        Some(false) => Err(refuse(
            parameter,
            &format!("a procedure that accepts {}", arguments_phrase(arguments)),
            value,
        )),
        Some(true) => Ok(Callback::capture(ctx, keep(heap, value))),
    }
}

/// A handler of an event whose `shape` says what it is called with, rooted,
/// and whether it takes `done`. A handler of a queued event accepts the
/// event's arguments. A handler of a held event accepts them or one more,
/// which is `done`, and not both.
pub(super) fn handler(
    heap: &Heap,
    value: Value,
    parameter: &str,
    shape: EventShape,
) -> Result<(Rooted, bool), Error> {
    let Some(accepts_args) = heap.accepts(value, shape.args) else {
        return Err(refuse(parameter, "a procedure", value));
    };
    let takes_done = if shape.held {
        let accepts_done = heap.accepts(value, shape.args + 1) == Some(true);
        if accepts_args == accepts_done {
            return Err(refuse(
                parameter,
                &format!(
                    "a procedure that accepts {}, or {} to take done, not both",
                    arguments_phrase(shape.args),
                    shape.args + 1
                ),
                value,
            ));
        }
        accepts_done
    } else if accepts_args {
        false
    } else {
        return Err(refuse(
            parameter,
            &format!("a procedure that accepts {}", arguments_phrase(shape.args)),
            value,
        ));
    };
    Ok((keep(heap, value), takes_done))
}

/// The shape the editor dispatches the command procedure `value` by: how
/// many leading arguments (pane, then count or argument, then extend or
/// force) it takes, and whether it takes all three.
///
/// Let `n` be the fewest arguments it accepts. A procedure that also accepts
/// every count from `n + 1` through three (just `n + 1` when `n` is three or
/// more) takes a rest parameter: its shape is `(n + 1, true)`. Any other has
/// the shape `(n, false)`.
pub(super) fn command_shape(
    heap: &Heap,
    value: Value,
    parameter: &str,
) -> Result<(u16, bool), Error> {
    /// The largest count searched for the fewest a procedure accepts.
    const MOST: u16 = 255;
    let accepts = |count: u16| heap.accepts(value, usize::from(count)) == Some(true);
    let least = (0..=MOST)
        .find(|&count| accepts(count))
        .ok_or_else(|| refuse(parameter, "a procedure", value))?;
    let variadic = (least + 1..=(least + 1).max(3)).all(accepts);
    Ok(if variadic {
        (least + 1, true)
    } else {
        (least, false)
    })
}

/// The text of the string `value`, borrowed from the heap when its storage
/// is UTF-8.
pub(super) fn string<'h>(
    heap: &'h Heap,
    value: Value,
    parameter: &str,
) -> Result<Cow<'h, str>, Error> {
    match value {
        Value::String(string) => Ok(heap.string(string).to_str()),
        _ => Err(refuse(parameter, "a string", value)),
    }
}

/// The name of a completion source or hook listener: a string with
/// something in it besides whitespace.
pub(super) fn source_name(heap: &Heap, value: Value, parameter: &str) -> Result<String, Error> {
    let name = string(heap, value, parameter)?;
    if name.trim().is_empty() {
        return Err(refuse(parameter, "a string that is not blank", value));
    }
    Ok(name.into_owned())
}

/// The name of the symbol `value`.
pub(super) fn symbol<'h>(heap: &'h Heap, value: Value, parameter: &str) -> Result<&'h str, Error> {
    match value {
        Value::Symbol(symbol) => Ok(heap.symbol_name(symbol)),
        _ => Err(refuse(parameter, "a symbol", value)),
    }
}

/// What `choices` pairs with the name of the symbol `value`.
pub(super) fn symbol_of<T: Copy>(
    heap: &Heap,
    value: Value,
    parameter: &str,
    choices: &[(&str, T)],
) -> Result<T, Error> {
    let found = match value {
        Value::Symbol(symbol) => {
            let name = heap.symbol_name(symbol);
            choices.iter().find(|(choice, _)| *choice == name)
        }
        _ => None,
    };
    match found {
        Some(&(_, chosen)) => Ok(chosen),
        None => {
            let names: Vec<&str> = choices.iter().map(|(name, _)| *name).collect();
            Err(refuse(parameter, &format_symbol_choices(&names), value))
        }
    }
}

/// The exact integer `value`.
pub(super) fn integer(value: Value, parameter: &str) -> Result<i64, Error> {
    match value {
        Value::Fixnum(n) => Ok(n),
        _ => Err(refuse(parameter, "an exact integer", value)),
    }
}

/// The exact integer `value`, which is not negative.
pub(super) fn non_negative(value: Value, parameter: &str) -> Result<usize, Error> {
    match value {
        Value::Fixnum(n) => {
            usize::try_from(n).map_err(|_| refuse(parameter, "a non-negative exact integer", value))
        }
        _ => Err(refuse(parameter, "a non-negative exact integer", value)),
    }
}

/// The boolean `value`.
pub(super) fn boolean(value: Value, parameter: &str) -> Result<bool, Error> {
    match value {
        Value::Bool(b) => Ok(b),
        _ => Err(refuse(parameter, "a boolean", value)),
    }
}

/// `None` for `#f`, and what `decode` makes of any other `value`.
pub(super) fn optional<T>(
    value: Value,
    decode: impl FnOnce(Value) -> Result<T, Error>,
) -> Result<Option<T>, Error> {
    match value {
        Value::Bool(false) => Ok(None),
        value => decode(value).map(Some),
    }
}

/// The elements of the proper list `value`.
pub(super) fn list(heap: &Heap, value: Value, parameter: &str) -> Result<Vec<Value>, Error> {
    heap.list(value)
        .map_err(|_| refuse(parameter, "a proper list", value))
}

/// The text of the string `value`, or the strings of the proper list `value`.
pub(super) fn string_or_strings(
    heap: &Heap,
    value: Value,
    parameter: &str,
) -> Result<Vec<String>, Error> {
    match value {
        Value::String(_) => Ok(vec![string(heap, value, parameter)?.into_owned()]),
        _ if heap.list(value).is_ok() => strings(heap, value, parameter),
        _ => Err(refuse(parameter, "a string or a list of strings", value)),
    }
}

/// What a non-empty `#:prefix` says of the first Tab, or `#t` for the
/// editor's own proposal and `#f` for none.
pub(super) fn first_tab(heap: &Heap, value: Value, parameter: &str) -> Result<FirstTab, Error> {
    match value {
        Value::Bool(true) => Ok(FirstTab::Common),
        Value::Bool(false) => Ok(FirstTab::Nothing),
        Value::String(_) => {
            named_prefix(string(heap, value, parameter)?.into_owned()).map_err(libraries::raise)
        }
        _ => Err(refuse(parameter, "a string, #t or #f", value)),
    }
}

/// The characters of the proper list `value`.
pub(super) fn chars(heap: &Heap, value: Value, parameter: &str) -> Result<Vec<char>, Error> {
    list(heap, value, parameter)?
        .into_iter()
        .map(|item| match item {
            Value::Char(c) => Ok(c),
            _ => Err(refuse(parameter, "a list of characters", value)),
        })
        .collect()
}

/// The strings of the proper list `value`.
pub(super) fn strings(heap: &Heap, value: Value, parameter: &str) -> Result<Vec<String>, Error> {
    list(heap, value, parameter)?
        .into_iter()
        .map(|item| string(heap, item, parameter).map(Cow::into_owned))
        .collect()
}

/// The `("KEY" . "VALUE")`-shaped entries of the proper list `value`, each a
/// pair of strings. `shape` names the entry in the refusal of one that is no
/// pair.
pub(super) fn string_pairs(
    heap: &Heap,
    value: Value,
    parameter: &str,
    shape: &str,
) -> Result<Vec<(String, String)>, Error> {
    list(heap, value, parameter)?
        .into_iter()
        .map(|entry| {
            let Value::Pair(pair) = entry else {
                return Err(refuse(
                    parameter,
                    &format!("each entry to be {shape}"),
                    entry,
                ));
            };
            Ok((
                string(heap, heap.car(pair), parameter)?.into_owned(),
                string(heap, heap.cdr(pair), parameter)?.into_owned(),
            ))
        })
        .collect()
}

/// A key of a hashmap read by [`hashmap`]: the value and the text of a symbol
/// or string.
pub(super) struct MapKey<'h> {
    pub(super) value: Value,
    pub(super) text: Cow<'h, str>,
}

/// The entries of the hashmap `value`, whatever its comparator: each key and
/// its value.
pub(super) fn hashmap<'h>(
    heap: &'h Heap,
    value: Value,
    parameter: &str,
) -> Result<Vec<(MapKey<'h>, Value)>, Error> {
    let refused = || refuse(parameter, "a hashmap with symbol or string keys", value);
    heap.hashmap_entries(value)
        .map_err(|_| refused())?
        .map(|(key, entry)| {
            let text = match key {
                Value::Symbol(symbol) => Cow::Borrowed(heap.symbol_name(symbol)),
                Value::String(string) => heap.string(string).to_str(),
                _ => return Err(refused()),
            };
            Ok((MapKey { value: key, text }, entry))
        })
        .collect()
}

/// The refusal of `key`, a key of the hashmap read for `parameter`, unless
/// it is a symbol.
fn symbol_key(key: &MapKey<'_>, parameter: &str) -> Result<(), Error> {
    if matches!(key.value, Value::Symbol(_)) {
        Ok(())
    } else {
        Err(Error::new(
            format!("{parameter}: hashmap key must be a symbol"),
            [key.value],
        ))
    }
}

/// Checks that `value` is a hashmap, whatever its comparator, whose keys
/// are all symbols: the shape of a structured value a script hands over to
/// be kept as it is.
pub(super) fn symbol_keyed(heap: &Heap, value: Value, parameter: &str) -> Result<(), Error> {
    if !matches!(value, Value::Hashmap(_)) {
        return Err(refuse(parameter, "a hashmap with symbol keys", value));
    }
    hashmap(heap, value, parameter)?
        .iter()
        .try_for_each(|(key, _)| symbol_key(key, parameter))
}

/// The path the string `value` spells, as it is.
pub(super) fn path(heap: &Heap, value: Value, parameter: &str) -> Result<PathBuf, Error> {
    match value {
        Value::String(string) => Ok(PathBuf::from(&*heap.string(string).to_str())),
        _ => Err(refuse(parameter, "a string path", value)),
    }
}

/// The JSON handle `value` is, or a handle onto the JSON of the Scheme data
/// `value` is, as [`params`] encodes it.
pub(super) fn json_handle(heap: &Heap, value: Value, parameter: &str) -> Result<JsonHandle, Error> {
    if let Some(handle) = heap.opaque::<JsonHandle>(value) {
        return Ok(handle.clone());
    }
    match params(heap, value, parameter)? {
        Params::Json(json) => Ok(JsonHandle::new(json)),
        _ => Err(Error::new(
            format!("{parameter}: {DOC_SPAN_NOT_JSON}"),
            [value],
        )),
    }
}

/// A step of a path into a JSON handle: a string or symbol is an object
/// key, a non-negative exact integer an array index.
pub(super) fn json_segment(heap: &Heap, value: Value, parameter: &str) -> Result<Seg, Error> {
    let index = match value {
        Value::String(_) => {
            return string(heap, value, parameter).map(|key| Seg::Key(key.as_ref().into()));
        }
        Value::Symbol(_) => return symbol(heap, value, parameter).map(|key| Seg::Key(key.into())),
        Value::Fixnum(n) => usize::try_from(n).ok(),
        _ => None,
    };
    index.map(Seg::Index).ok_or_else(|| {
        refuse(
            parameter,
            "a string or symbol key or a non-negative exact integer index",
            value,
        )
    })
}

/// The `T` the opaque value `value` holds, cloned out.
pub(super) fn opaque<T: Opaque + OpaqueKind + Clone>(
    heap: &Heap,
    value: Value,
    parameter: &str,
) -> Result<T, Error> {
    heap.opaque::<T>(value)
        .cloned()
        .ok_or_else(|| refuse(parameter, T::KIND, value))
}

/// The pane value `value` as it is, whether or not its buffer is open.
pub(super) fn pane(heap: &Heap, value: Value, parameter: &str) -> Result<PaneHandle, Error> {
    opaque::<ScriptPane>(heap, value, parameter).map(|pane| pane.0)
}

/// `pane`, a pane value already decoded, as the handle a host method acting
/// through a pane takes: its buffer must be open. The host checks the pane
/// itself.
pub(super) fn shown_handle(
    ctx: &mut ScriptCtx<'_>,
    pane: PaneHandle,
    parameter: &str,
) -> Result<ShownHandle, Error> {
    resolve_shown(pane, ctx.editor(), parameter).map_err(libraries::raise)
}

/// `pane`, a pane value already decoded, for a host method that acts through
/// the pane while it shows the buffer and through no pane otherwise: the
/// buffer must be open.
pub(super) fn requester_pane(
    ctx: &mut ScriptCtx<'_>,
    pane: PaneHandle,
    parameter: &str,
) -> Result<PaneHandle, Error> {
    resolve_requester(pane, ctx.editor(), parameter).map_err(libraries::raise)
}

/// [`shown_handle`] for a host method that also needs the pane to be the focused one.
pub(super) fn focused_handle(
    ctx: &mut ScriptCtx<'_>,
    pane: PaneHandle,
    parameter: &str,
) -> Result<FocusedHandle, Error> {
    resolve_focused(pane, ctx.editor(), parameter).map_err(libraries::raise)
}

/// The buffer of `pane`, a pane value already decoded, which must be open.
pub(super) fn live_buffer_of(
    ctx: &mut ScriptCtx<'_>,
    pane: PaneHandle,
    parameter: &str,
) -> Result<BufferId, Error> {
    live_buffer(pane, ctx.editor(), parameter).map_err(libraries::raise)
}

/// The pane value `value`, which must name an open buffer, as the handle a
/// host method acting through a pane takes. A native with more arguments to
/// decode reads the pane with [`pane`] and calls [`shown_handle`] after them.
pub(super) fn shown_pane(
    heap: &Heap,
    ctx: &mut ScriptCtx<'_>,
    value: Value,
    parameter: &str,
) -> Result<ShownHandle, Error> {
    shown_handle(ctx, pane(heap, value, parameter)?, parameter)
}

/// The buffer of the pane value `value`, which must name an open buffer.
/// A native with more arguments to decode reads the pane with [`pane`] and
/// calls [`live_buffer_of`] after them.
pub(super) fn live_pane_buffer(
    heap: &Heap,
    ctx: &mut ScriptCtx<'_>,
    value: Value,
    parameter: &str,
) -> Result<BufferId, Error> {
    live_buffer_of(ctx, pane(heap, value, parameter)?, parameter)
}

/// The JSON handle `value` and the encoding of the server whose response it
/// came from. A handle a script built itself has no encoding to decode a wire
/// position with, and is refused.
pub(super) fn tagged_json(
    heap: &Heap,
    value: Value,
    parameter: &str,
) -> Result<(JsonHandle, PositionEncoding), Error> {
    let handle = opaque::<JsonHandle>(heap, value, parameter)?;
    let encoding = handle
        .position_encoding(parameter)
        .map_err(libraries::raise)?;
    Ok((handle, encoding))
}

/// One entry of a `buffer-selections` list: `(anchor head start end
/// primary?)`, the four offsets non-negative exact integers.
pub(super) fn selection(
    heap: &Heap,
    value: Value,
    parameter: &str,
) -> Result<SelectionInfo, Error> {
    let fields = list(heap, value, parameter)?;
    let offset = |field: Value| match field {
        Value::Fixnum(n) => usize::try_from(n).ok(),
        _ => None,
    };
    if let [anchor, head, start, end, Value::Bool(primary)] = fields[..]
        && let (Some(anchor), Some(head), Some(start), Some(end)) =
            (offset(anchor), offset(head), offset(start), offset(end))
    {
        return Ok(SelectionInfo {
            anchor,
            head,
            start,
            end,
            primary,
        });
    }
    Err(refuse(
        parameter,
        "a buffer-selections entry (anchor head start end primary?)",
        value,
    ))
}

/// A hashmap with symbol keys, read against the keys a caller names: a key
/// outside them is refused, and which of them are required is the caller's
/// to say. Values sit in slots parallel to `keys`.
pub(super) struct Entry<'a> {
    label: &'a str,
    keys: &'a [&'a str],
    slots: Vec<Option<Value>>,
}

/// The hashmap `value`, whatever its comparator, as an [`Entry`] over `keys`
/// that an error names `label`.
pub(super) fn entry<'a>(
    heap: &Heap,
    value: Value,
    label: &'a str,
    keys: &'a [&'a str],
) -> Result<Entry<'a>, Error> {
    let expected = || {
        keys.iter()
            .map(|key| format!("'{key}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    if !matches!(value, Value::Hashmap(_)) {
        return Err(refuse(
            label,
            &format!("a hashmap with keys from {}", expected()),
            value,
        ));
    }
    let mut slots = vec![None; keys.len()];
    for (key, entry) in hashmap(heap, value, label)? {
        symbol_key(&key, label)?;
        let Some(at) = keys.iter().position(|known| *known == key.text) else {
            return Err(Error::new(
                format!(
                    "{label}: unknown key '{}, expected one of {}",
                    key.text,
                    expected()
                ),
                [],
            ));
        };
        slots[at] = Some(entry);
    }
    Ok(Entry { label, keys, slots })
}

impl Entry<'_> {
    /// What an error names the value of `key` by.
    pub(super) fn label(&self, key: &str) -> String {
        KeyLabel {
            ctx_name: self.label,
            key,
        }
        .to_string()
    }

    /// The value of `key`, which the caller took from the keys it named.
    pub(super) fn optional(&self, key: &str) -> Option<Value> {
        let at = self
            .keys
            .iter()
            .position(|known| *known == key)
            .expect("key is one of the keys passed to entry");
        self.slots[at]
    }

    pub(super) fn required(&self, key: &str) -> Result<Value, Error> {
        self.optional(key)
            .ok_or_else(|| Error::new(format!("{}: missing '{key}", self.label), []))
    }

    pub(super) fn non_negative(&self, key: &str) -> Result<usize, Error> {
        non_negative(self.required(key)?, &self.label(key))
    }

    pub(super) fn string(&self, heap: &Heap, key: &str) -> Result<String, Error> {
        string(heap, self.required(key)?, &self.label(key)).map(Cow::into_owned)
    }

    pub(super) fn optional_string(&self, heap: &Heap, key: &str) -> Result<Option<String>, Error> {
        self.optional(key)
            .map(|value| string(heap, value, &self.label(key)).map(Cow::into_owned))
            .transpose()
    }
}

/// The items of the proper list `value`, each read as an [`Entry`] over
/// `keys` that `row` turns into a `T`. An error names the item `<list>
/// <index>`.
pub(super) fn entries<T>(
    heap: &Heap,
    value: Value,
    list_label: &str,
    keys: &[&str],
    mut row: impl FnMut(&Entry<'_>) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    list(heap, value, list_label)?
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let label = item_label(list_label, index);
            row(&entry(heap, item, &label, keys)?)
        })
        .collect()
}

/// The `(start, end)` of the range hashmap `value` that an error names
/// `label`, each under the key given and a non-negative exact integer.
fn range(
    heap: &Heap,
    value: Value,
    label: &str,
    start: &str,
    end: &str,
) -> Result<(usize, usize), Error> {
    let keys = [start, end];
    let entry = entry(heap, value, label, &keys)?;
    Ok((entry.non_negative(start)?, entry.non_negative(end)?))
}

/// The `(start, end)` char offsets of a `start-char`/`end-char` hashmap.
pub(super) fn char_range(heap: &Heap, value: Value, label: &str) -> Result<(usize, usize), Error> {
    range(heap, value, label, START_CHAR, END_CHAR)
}

/// The `(start, end)` lines of a `start-line`/`end-line` hashmap.
pub(super) fn line_range(heap: &Heap, value: Value, label: &str) -> Result<(usize, usize), Error> {
    range(heap, value, label, START_LINE, END_LINE)
}

/// The keys of the statusline's sections.
const SECTION_KEYS: &[&str] = &["left", "center", "right"];

/// `value` as the editor's option layer takes it. Nothing is refused here: a
/// list or hashmap whose contents do not decode, and a value of no option
/// type, reach the editor as such, which refuses them once it knows the
/// option.
pub(super) fn option_input(heap: &Heap, value: Value) -> OptionInput {
    let decoded = |ty, read: Result<OptionValue, Error>| match read {
        Ok(value) => OptionInput::Value(value),
        Err(error) => OptionInput::Unreadable {
            ty,
            error: report::message_line(heap, error.message(), error.irritants()),
        },
    };
    match value {
        Value::Bool(b) => OptionInput::Value(OptionValue::Bool(b)),
        Value::Fixnum(n) => OptionInput::Value(OptionValue::Int(n)),
        Value::String(text) => {
            OptionInput::Value(OptionValue::Str(heap.string(text).to_str().into_owned()))
        }
        Value::EmptyList | Value::Pair(_) => decoded(
            OptionType::List,
            option_strings(heap, value, "list item").map(OptionValue::List),
        ),
        Value::Hashmap(_) => decoded(
            OptionType::Sections,
            option_sections(heap, value).map(OptionValue::Sections),
        ),
        value => OptionInput::Foreign(shown(heap, value)),
    }
}

/// The statusline's sections: each of `left`, `center` and `right` a list of
/// element names.
fn option_sections(heap: &Heap, value: Value) -> Result<StatuslineSections, Error> {
    let entry = entry(heap, value, "sections", SECTION_KEYS)?;
    let section = |key: &str| option_strings(heap, entry.required(key)?, &entry.label(key));
    Ok(StatuslineSections {
        left: section("left")?,
        center: section("center")?,
        right: section("right")?,
    })
}

/// The strings of the proper list `value`. An option value has one spelling,
/// so a symbol item is refused as a symbol value is, unlike the other string
/// lists.
fn option_strings(heap: &Heap, value: Value, label: &str) -> Result<Vec<String>, Error> {
    list(heap, value, label)?
        .into_iter()
        .map(|item| match item {
            Value::String(text) => Ok(heap.string(text).to_str().into_owned()),
            item => Err(Error::new(
                format!("{label}: expected a string, got {}", shown(heap, item)),
                [],
            )),
        })
        .collect()
}

/// A script value of no option type, as an error names it.
fn shown(heap: &Heap, value: Value) -> String {
    match value {
        Value::Symbol(symbol) => format!("the symbol '{}", heap.symbol_name(symbol)),
        value => report::written(heap, value),
    }
}

/// The request params the Scheme data `value` encodes: a symbol is its name,
/// except `null`, which is JSON `null`; a list is an array; a hashmap is an
/// object; a handle is its JSON or its position. A boolean is refused as the
/// whole argument, so a caller's `#f` for "absent" never reaches a server as
/// `false`.
pub(super) fn params(heap: &Heap, value: Value, parameter: &str) -> Result<Params, Error> {
    match value {
        Value::Bool(_) => Err(refuse(parameter, "a hashmap or JSON handle", value)),
        value => encode(heap, value, parameter, 0),
    }
}

/// `value` as params, `depth` containers below the argument.
fn encode(heap: &Heap, value: Value, parameter: &str, depth: usize) -> Result<Params, Error> {
    let unconvertible = |kind: &str| {
        Error::new(
            format!("{parameter}: cannot convert {kind} to JSON"),
            [value],
        )
    };
    let json = |json: serde_json::Value| Ok(Params::Json(json));
    let nested = |inner: Value| encode(heap, inner, parameter, depth + 1);
    match value {
        Value::Bool(b) => json(b.into()),
        Value::Fixnum(n) => json(n.into()),
        Value::Flonum(x) => serde_json::Number::from_f64(x)
            .map(|n| Params::Json(n.into()))
            .ok_or_else(|| unconvertible("a non-finite number")),
        Value::String(string) => json(heap.string(string).to_str().into_owned().into()),
        Value::Symbol(symbol) => match heap.symbol_name(symbol) {
            "null" => json(serde_json::Value::Null),
            name => json(name.into()),
        },
        Value::EmptyList | Value::Pair(_) | Value::Hashmap(_) if depth >= MAX_JSON_DEPTH => {
            Err(unconvertible(&format!(
                "a value nested deeper than {MAX_JSON_DEPTH} levels"
            )))
        }
        Value::EmptyList | Value::Pair(_) => {
            let items = heap
                .list(value)
                .map_err(|_| unconvertible("an improper or circular list"))?;
            let items: Result<Vec<Params>, Error> = items.into_iter().map(nested).collect();
            Ok(Params::array(items?))
        }
        Value::Hashmap(_) => {
            let entries: Result<Vec<(String, Params)>, Error> = hashmap(heap, value, parameter)?
                .into_iter()
                .map(|(key, entry)| Ok((key.text.into_owned(), nested(entry)?)))
                .collect();
            Ok(Params::object(entries?))
        }
        Value::Opaque(_) => {
            if let Some(handle) = heap.opaque::<JsonHandle>(value) {
                json(handle.value().clone())
            } else if let Some(&uri) = heap.opaque::<DocUri>(value) {
                Ok(Params::Doc(DocSpan::Uri(uri)))
            } else if let Some(&pos) = heap.opaque::<DocPos>(value) {
                Ok(Params::Doc(DocSpan::Pos(pos)))
            } else if let Some(&range) = heap.opaque::<DocRange>(value) {
                Ok(Params::Doc(DocSpan::Range(range)))
            } else {
                Err(unconvertible("an opaque value"))
            }
        }
        Value::Char(_) => Err(unconvertible("a character")),
        Value::Unspecified => Err(unconvertible("an unspecified value")),
        Value::Eof => Err(unconvertible("the end-of-file object")),
        Value::Keyword(_) => Err(unconvertible("a keyword")),
        Value::Vector(_) => Err(unconvertible("a vector")),
        Value::Bytevector(_) => Err(unconvertible("a bytevector")),
        Value::Native(_) | Value::Closure(_) => Err(unconvertible("a procedure")),
        Value::Record(_) => Err(unconvertible("a record")),
        Value::RecordType(_) => Err(unconvertible("a record type")),
        Value::ErrorObject(_) => Err(unconvertible("an error object")),
        Value::Promise(_) => Err(unconvertible("a promise")),
        Value::Comparator(_) => Err(unconvertible("a comparator")),
        Value::Mapping(_) => Err(unconvertible("a mapping")),
        Value::Set(_) => Err(unconvertible("a set")),
        Value::Bag(_) => Err(unconvertible("a bag")),
        Value::Environment(_) => Err(unconvertible("an environment")),
        Value::Port(_) => Err(unconvertible("a port")),
        Value::Box(_) => Err(unconvertible("a box")),
    }
}
