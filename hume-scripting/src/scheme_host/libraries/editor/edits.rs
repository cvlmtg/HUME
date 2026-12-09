//! The edits group of `(hume editor)`: `apply-text-edits!`,
//! `apply-workspace-edit!`, `edit-text!`, `goto-location!`, `goto-revision!`
//! and `insert-key!`, and the private natives that `paste-text!` and the
//! paste finishing of `editor.scm` are written over.

use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::ScriptValue;
use crate::host::CharTextEdit;
use crate::ids::{BufferGeneration, ScriptPane};
use crate::json::JsonHandle;
use crate::keys::single_key;
use crate::procedures::edits::{
    self, EDIT_TEXT_KEYS, EDITS, GotoTarget, LOCATION_KEYS, LOCATION_SHAPES,
};
use crate::procedures::shapes::{CHAR_OFFSET, END_CHAR, START_CHAR};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode, report};

const EXPECT_GENERATION: NamedParameter = keyword("expect-generation");

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "apply-text-edits!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[EXPECT_GENERATION],
            rest: false,
        },
        cmd!(apply_text_edits),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "apply-workspace-edit!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[EXPECT_GENERATION],
            rest: false,
        },
        cmd!(apply_workspace_edit),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "edit-text!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[EXPECT_GENERATION],
            rest: false,
        },
        cmd!(edit_text),
    ),
    Native::<ScriptEmbedding>::new("goto-location!", Arity::Exactly(2), cmd!(goto_location)),
    Native::<ScriptEmbedding>::new("goto-revision!", Arity::Exactly(2), cmd!(goto_revision)),
    Native::<ScriptEmbedding>::new("insert-key!", Arity::Exactly(2), cmd!(insert_key)),
];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("%paste-text!", Arity::Exactly(2), cmd!(paste_text)),
    Native::<ScriptEmbedding>::new(
        "%start-paste-finish!",
        Arity::Exactly(0),
        start_paste_finish,
    ),
    Native::<ScriptEmbedding>::new(
        "%paste-event-plugins",
        Arity::Exactly(0),
        paste_event_plugins,
    ),
    Native::<ScriptEmbedding>::new("%paste-plan", Arity::Exactly(0), paste_plan),
    Native::<ScriptEmbedding>::new(
        "%enter-paste-handler!",
        Arity::Exactly(1),
        enter_paste_handler,
    ),
    Native::<ScriptEmbedding>::new("%paste-result", Arity::Exactly(1), paste_result),
    Native::<ScriptEmbedding>::new(
        "%paste-handler-failed!",
        Arity::Exactly(1),
        paste_handler_failed,
    ),
    Native::<ScriptEmbedding>::new("%apply-paste!", Arity::Exactly(1), apply_paste),
];

/// The generation `#:expect-generation` names, `None` for `#f`.
fn expect_generation(heap: &Heap, value: Value) -> Result<Option<BufferGeneration>, Error> {
    decode::optional(value, |generation| {
        decode::opaque::<BufferGeneration>(heap, generation, "#:expect-generation")
    })
}

/// `(apply-text-edits! pane edits #:expect-generation #f)`: `edits` is a list
/// of JSON handles onto wire `TextEdit`s. See [`edits::apply_text_edits`].
fn apply_text_edits(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let pane = decode::requester_pane(ctx, pane, "pane")?;
    let parsed = decode::list(heap, arguments[1], EDITS)?
        .into_iter()
        .map(|edit| {
            let (handle, encoding) = decode::tagged_json(heap, edit, EDITS)?;
            edits::wire_text_edit(handle.value(), encoding).map_err(raise)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let expect = expect_generation(heap, arguments[2])?;
    edits::apply_text_edits(ctx, pane, parsed, expect).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(apply-workspace-edit! pane wsedit #:expect-generation #f)`: the number
/// of buffers modified. See [`edits::apply_workspace_edit`].
fn apply_workspace_edit(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let pane = decode::requester_pane(ctx, pane, "pane")?;
    let (handle, encoding) = decode::tagged_json(heap, arguments[1], "wsedit")?;
    let expect = expect_generation(heap, arguments[2])?;
    let count =
        edits::apply_workspace_edit(ctx, pane, handle.value(), encoding, expect).map_err(raise)?;
    Ok(Value::Fixnum(count as i64))
}

/// `(edit-text! pane edits #:expect-generation #f)`: `edits` is a list of
/// hashmaps with the keys `start-char`, `end-char` and `text`. See
/// [`edits::edit_text`].
fn edit_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let pane = decode::requester_pane(ctx, pane, "pane")?;
    let parsed = decode::entries(heap, arguments[1], EDITS, EDIT_TEXT_KEYS, |entry| {
        Ok(CharTextEdit {
            start: entry.non_negative(START_CHAR)?,
            end: entry.non_negative(END_CHAR)?,
            text: entry.string(heap, "text")?,
        })
    })?;
    let expect = expect_generation(heap, arguments[2])?;
    edits::edit_text(ctx, pane, parsed, expect).map_err(raise)?;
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

/// `(goto-location! pane loc)`: the pane that now shows the place, `#f` when
/// the place no longer exists. `loc` is a JSON handle onto a server's
/// `Location`, a hashmap with `target` a path and the keys `line` and
/// `char-col`, or one with `target` a pane and the key `char-offset`. See
/// [`edits::goto_location`].
fn goto_location(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let loc = arguments[1];
    let handle;
    let target = match loc {
        Value::Hashmap(_) if holds_target(heap, loc) => {
            let fields = decode::entry(heap, loc, "loc", LOCATION_KEYS)?;
            let target = fields.required("target")?;
            let buffer_target = heap.opaque::<ScriptPane>(target).map(|pane| pane.0);
            edits::check_place_keys(buffer_target.is_some(), |key| {
                fields.optional(key).is_some()
            })
            .map_err(raise)?;
            match buffer_target {
                Some(pane) => GotoTarget::Buffer {
                    buffer: pane.buffer(),
                    char_offset: fields.non_negative(CHAR_OFFSET)?,
                },
                None => GotoTarget::Path {
                    path: decode::string(heap, target, "target")?.into_owned(),
                    line: fields.non_negative("line")?,
                    char_col: fields.non_negative("char-col")?,
                },
            }
        }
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
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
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
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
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
    let proc = convert::held(heap, &proc);
    Ok(Value::Pair(
        heap.alloc_pair(proc, Value::Fixnum(depth as i64)),
    ))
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
