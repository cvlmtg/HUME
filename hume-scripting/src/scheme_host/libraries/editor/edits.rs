//! The edits group of `(hume editor)`: `apply-text-edits!`,
//! `apply-workspace-edit!`, `edit-text!`, `goto-location!`, `goto-revision!`
//! and `insert-key!`, and the private natives that `paste-text!` and the
//! paste finishing of `editor.scm` are written over.

use hume_core::BufferTarget;
use hume_rope::column::{CharCol, GraphemeCol};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::ScriptValue;
use crate::host::{CharTextEdit, TargetCol};
use crate::ids::{BufferGeneration, ScriptPane};
use crate::json::JsonHandle;
use crate::keys::single_key;
use crate::procedures::edits::{
    self, EDIT_TEXT_KEYS, EDITS, GotoTarget, LOCATION_KEYS, LOCATION_SHAPES,
};
use crate::procedures::shapes::CHAR_OFFSET;
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, convert, decode, report};

const EXPECT_GENERATION: NamedParameter = keyword("expect-generation");

const APPLY_TEXT_EDITS: Keyed<2, 1> = Keyed {
    named: &[EXPECT_GENERATION],
    function: apply_text_edits,
};

const APPLY_WORKSPACE_EDIT: Keyed<2, 1> = Keyed {
    named: &[EXPECT_GENERATION],
    function: apply_workspace_edit,
};

const EDIT_TEXT: Keyed<2, 1> = Keyed {
    named: &[EXPECT_GENERATION],
    function: edit_text,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("apply-text-edits!", &APPLY_TEXT_EDITS),
    HostNative::with_parameters("apply-workspace-edit!", &APPLY_WORKSPACE_EDIT),
    HostNative::with_parameters("edit-text!", &EDIT_TEXT),
    HostNative::new("goto-location!", Arity::Exactly(2), goto_location),
    HostNative::new("goto-revision!", Arity::Exactly(2), goto_revision),
    HostNative::new("insert-key!", Arity::Exactly(2), insert_key),
];

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[
    HostNative::new("%paste-text!", Arity::Exactly(2), paste_text),
    HostNative::new(
        "%start-paste-finish!",
        Arity::Exactly(0),
        start_paste_finish,
    ),
    HostNative::new(
        "%paste-event-plugins",
        Arity::Exactly(0),
        paste_event_plugins,
    ),
    HostNative::new("%paste-plan", Arity::Exactly(0), paste_plan),
    HostNative::new(
        "%enter-paste-handler!",
        Arity::Exactly(1),
        enter_paste_handler,
    ),
    HostNative::new("%paste-result", Arity::Exactly(1), paste_result),
    HostNative::new(
        "%paste-handler-failed!",
        Arity::Exactly(1),
        paste_handler_failed,
    ),
    HostNative::new("%apply-paste!", Arity::Exactly(1), apply_paste),
];

/// The generation `#:expect-generation` names, `None` for `#f`.
fn expect_generation(heap: &Heap, value: Value) -> Result<Option<BufferGeneration>, Error> {
    decode::optional(value, |generation| {
        decode::opaque::<BufferGeneration>(heap, generation, "#:expect-generation")
    })
}

/// `(apply-text-edits! buffer edits #:expect-generation #f)`: `edits` is a list
/// of JSON handles onto wire `TextEdit`s. See [`edits::apply_text_edits`].
fn apply_text_edits(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, edits],
        named: [expected],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let target = decode::live_target(heap, ctx, buffer, "buffer")?;
    let parsed = decode::list(heap, edits, EDITS)?
        .into_iter()
        .map(|edit| {
            let (handle, encoding) = decode::tagged_json(heap, edit, EDITS)?;
            edits::wire_text_edit(handle.value(), encoding).map_err(raise)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let expect = expect_generation(heap, or_false(expected))?;
    edits::apply_text_edits(ctx, target, parsed, expect).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(apply-workspace-edit! buffer wsedit #:expect-generation #f)`: the number
/// of buffers modified. See [`edits::apply_workspace_edit`].
fn apply_workspace_edit(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, wsedit],
        named: [expected],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let target = decode::live_target(heap, ctx, buffer, "buffer")?;
    let (handle, encoding) = decode::tagged_json(heap, wsedit, "wsedit")?;
    let expect = expect_generation(heap, or_false(expected))?;
    let count = edits::apply_workspace_edit(ctx, target, handle.value(), encoding, expect)
        .map_err(raise)?;
    Ok(convert::integer(count))
}

/// `(edit-text! buffer edits #:expect-generation #f)`: `edits` is a list of
/// hashmaps with the keys `start-char`, `end-char` and `text`. See
/// [`edits::edit_text`].
fn edit_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, edits],
        named: [expected],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let target = decode::live_target(heap, ctx, buffer, "buffer")?;
    let parsed = decode::entries(heap, edits, &EDITS, EDIT_TEXT_KEYS, |[start, end, text]| {
        Ok(CharTextEdit {
            start: start.non_negative()?,
            end: end.non_negative()?,
            text: text.string(heap)?,
        })
    })?;
    let expect = expect_generation(heap, or_false(expected))?;
    edits::edit_text(ctx, target, parsed, expect).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// Whether the hashmap `loc` has a `target` key: the one that makes it a
/// char-indexed location rather than a value for the shape refusal.
fn holds_target(heap: &Heap, loc: Value) -> bool {
    heap.hashmap_entries(loc).is_ok_and(|mut entries| {
        entries.any(
            |(key, _)| matches!(key, Value::Symbol(name) if heap.symbol_name(name) == "target"),
        )
    })
}

/// The place a hashmap location with a `target` key names. A buffer or a pane
/// is paired with a `char-offset`, a path with a `line` and one of the two
/// columns; a key of the other shape is refused.
fn indexed_target(heap: &Heap, loc: Value) -> Result<GotoTarget<'static>, Error> {
    let [target, line, char_col, grapheme_col, char_offset] =
        decode::entry(heap, loc, &"loc", LOCATION_KEYS)?;
    let target = target.required()?;
    if let Some(named) = decode::named_target(heap, target) {
        let other = [
            ("line", line),
            ("char-col", char_col),
            ("grapheme-col", grapheme_col),
        ]
        .into_iter()
        .find(|(_, slot)| slot.optional().is_some());
        if let Some((key, _)) = other {
            return Err(raise(format!(
                "a buffer target takes '{CHAR_OFFSET}, not '{key}"
            )));
        }
        return Ok(GotoTarget::Buffer {
            buffer: BufferTarget::buffer(named),
            char_offset: char_offset.non_negative()?,
        });
    }
    if char_offset.optional().is_some() {
        return Err(raise(format!(
            "a path target takes 'line and 'grapheme-col or 'char-col, not '{CHAR_OFFSET}"
        )));
    }
    let col = match (char_col.optional(), grapheme_col.optional()) {
        (Some(_), None) => TargetCol::Char(CharCol::new(char_col.non_negative()?)),
        (None, Some(_)) => TargetCol::Grapheme(GraphemeCol::new(grapheme_col.non_negative()?)),
        (None, None) | (Some(_), Some(_)) => {
            return Err(raise(
                "a path target takes one of 'grapheme-col and 'char-col".to_owned(),
            ));
        }
    };
    Ok(GotoTarget::Path {
        path: decode::string(heap, target, "target")?.into_owned(),
        line: line.non_negative()?,
        col,
    })
}

/// `(goto-location! pane loc)`: the pane that now shows the place, `#f` when
/// the place no longer exists. `loc` is a JSON handle onto a server's
/// `Location`, a hashmap with `target` a path and the keys `line` and
/// `grapheme-col` or `char-col`, or one with `target` a buffer or a pane and
/// the key `char-offset`. See [`edits::goto_location`].
fn goto_location(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let loc = arguments[1];
    let handle;
    let target = match loc {
        Value::Hashmap(_) if holds_target(heap, loc) => indexed_target(heap, loc)?,
        _ if heap.opaque::<JsonHandle>(loc).is_some() => {
            let (tagged, encoding) = decode::tagged_json(heap, loc, "loc")?;
            handle = tagged;
            GotoTarget::Wire {
                value: handle.value(),
                encoding,
            }
        }
        _ => {
            return Err(Error::new(
                format!("loc: expected {LOCATION_SHAPES}"),
                [loc],
            ));
        }
    };
    Ok(
        match edits::goto_location(ctx, pane, target).map_err(raise)? {
            Some(landed) => heap.alloc_opaque(ScriptPane(landed)),
            None => convert::ABSENT,
        },
    )
}

/// `(goto-revision! pane revision)`: see [`edits::goto_revision`].
fn goto_revision(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let revision = decode::non_negative(arguments[1], "revision")?;
    let pane = decode::shown_handle(ctx, pane, "pane")?;
    edits::goto_revision(ctx, pane, revision).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(insert-key! pane key)`: `key` is a `bind-key!` spec that names one
/// chord. See [`edits::insert_key`].
fn insert_key(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, arguments[0], "pane")?;
    let spec = decode::string(heap, arguments[1], "key")?;
    let key = single_key(&spec, "key").map_err(raise)?;
    edits::insert_key(ctx, pane, key).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%paste-text! pane text)`: `text` is a string or a list of strings. See
/// [`edits::paste_text`].
fn paste_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, arguments[0], "pane")?;
    let values = decode::string_or_strings(heap, arguments[1], "text")?;
    edits::paste_text(ctx, pane, values).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%start-paste-finish!)`: see [`edits::start_paste_finish`].
fn start_paste_finish(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(edits::start_paste_finish(ctx)))
}

/// `(%paste-event-plugins)`: `(plugin file)` for every plugin entry waiting
/// to activate on the hook the waiting paste's handlers register on. See
/// [`edits::paste_event_plugins`].
fn paste_event_plugins(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    let entries = edits::paste_event_plugins(ctx).map_err(raise)?;
    let entries = entries
        .into_iter()
        .map(|(plugin, file)| {
            ScriptValue::List(vec![ScriptValue::String(plugin), ScriptValue::String(file)])
        })
        .collect();
    Ok(convert::script_value(heap, ScriptValue::List(entries)))
}

/// `(%paste-plan)`: `(pane requests handlers)`: the pane the paste lands in,
/// `(text replaced)` per selection (`replaced` is `#f` at a cursor), and how
/// many handlers it reaches. See [`edits::paste_plan`].
fn paste_plan(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let plan = edits::paste_plan(ctx).map_err(raise)?;
    let requests = plan
        .requests
        .into_iter()
        .map(|(text, replaced)| {
            ScriptValue::List(vec![
                ScriptValue::String(text),
                replaced.map_or(ScriptValue::ABSENT, ScriptValue::String),
            ])
        })
        .collect();
    Ok(convert::script_value(
        heap,
        ScriptValue::List(vec![
            ScriptValue::Pane(plan.pane),
            ScriptValue::List(requests),
            ScriptValue::Int(plan.handlers as i64),
        ]),
    ))
}

/// `(%enter-paste-handler! i)`: the pair of the `i`th handler's procedure and
/// the depth the matching `%leave-command!` restores, as `%enter-command!`
/// answers. See [`edits::enter_paste_handler`].
fn enter_paste_handler(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let i = decode::non_negative(arguments[0], "i")?;
    let (proc, depth) = edits::enter_paste_handler(ctx, i).map_err(raise)?;
    Ok(convert::entered_command(heap, &proc, depth))
}

/// `(%paste-result value)`: `value`, what the handler returned, when it is
/// text or `#f` and the handler made no write its frame refused; otherwise
/// `#f`, after reporting why. See [`edits::paste_result`].
fn paste_result(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let answer = match decode::optional(arguments[0], Ok)? {
        None | Some(Value::String(_)) => Ok(()),
        Some(other) => Err(report::written(heap, other)),
    };
    Ok(if edits::paste_result(ctx, answer) {
        arguments[0]
    } else {
        convert::ABSENT
    })
}

/// `(%paste-handler-failed! message)`: see [`edits::paste_handler_failed`].
/// `message` is the report of what the handler raised.
fn paste_handler_failed(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let message = decode::string(heap, arguments[0], "message")?;
    edits::paste_handler_failed(ctx, &message);
    Ok(Value::Unspecified)
}

/// `(%apply-paste! answers)`: `answers` is the handlers' text per selection,
/// `#f` for the text as it was. See [`edits::apply_paste`].
fn apply_paste(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let answers = decode::list(heap, arguments[0], "answers")?
        .into_iter()
        .map(|answer| decode::optional_string(heap, answer, "answer"))
        .collect::<Result<Vec<_>, Error>>()?;
    edits::apply_paste(ctx, answers).map_err(raise)?;
    Ok(Value::Unspecified)
}
