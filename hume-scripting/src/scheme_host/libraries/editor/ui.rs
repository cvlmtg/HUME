//! The widgets group of `(hume editor)` that is native: prompts, popups,
//! menus, drawers and pickers. `live-picker!` and `picker-command-source` are
//! in `editor.scm`; `live-picker!` opens its picker through the private
//! `%live-picker!`.

use hume_core::{HostToken, PopupLayout, TruncateEnd};
use hume_scheme::{Arity, Error, Heap, Native, Parameters, Value};

use crate::ScriptValue;
use crate::host::{
    LivePickerOpts, PickerCommonOpts, PickerFeedMode, PickerOpts, PickerStep, PopupKind,
};
use crate::procedures::ui;
use crate::scheme_host::libraries::{keyword, raise, supplied};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "prompt!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[keyword("prefill")],
            rest: false,
        },
        cmd!(prompt),
    ),
    Native::<ScriptEmbedding>::new("on-next-char!", Arity::Exactly(1), cmd!(on_next_char)),
    Native::<ScriptEmbedding>::with_parameters(
        "show-popup!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[keyword("anchor"), keyword("kind"), keyword("lang")],
            rest: false,
        },
        cmd!(show_popup),
    ),
    Native::<ScriptEmbedding>::new("close-popup!", Arity::Exactly(1), cmd!(close_popup)),
    Native::<ScriptEmbedding>::new("show-menu!", Arity::Exactly(3), cmd!(show_menu)),
    Native::<ScriptEmbedding>::new("close-menu!", Arity::Exactly(1), cmd!(close_menu)),
    Native::<ScriptEmbedding>::with_parameters(
        "show-drawer-list!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[keyword("selected"), keyword("truncate"), keyword("render")],
            rest: false,
        },
        cmd!(show_drawer_list),
    ),
    Native::<ScriptEmbedding>::new("close-drawer!", Arity::Exactly(1), cmd!(close_drawer)),
    Native::<ScriptEmbedding>::with_parameters(
        "update-drawer-list!",
        Parameters {
            required: 4,
            optional: 0,
            named: &[keyword("render")],
            rest: false,
        },
        cmd!(update_drawer_list),
    ),
    Native::<ScriptEmbedding>::new(
        "drawer-selection",
        Arity::Exactly(1),
        cmd!(drawer_selection),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "picker!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[
                keyword("prompt"),
                keyword("pending"),
                keyword("query"),
                keyword("truncate"),
                keyword("render"),
                keyword("on-close"),
            ],
            rest: false,
        },
        cmd!(picker),
    ),
    Native::<ScriptEmbedding>::new("picker-push!", Arity::Exactly(2), cmd!(picker_push)),
    Native::<ScriptEmbedding>::new("picker-replace!", Arity::Exactly(2), cmd!(picker_replace)),
    Native::<ScriptEmbedding>::with_parameters(
        "picker-source-spawn!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[keyword("cwd"), keyword("nul"), keyword("ok-exit-codes")],
            rest: false,
        },
        cmd!(picker_source_spawn),
    ),
    Native::<ScriptEmbedding>::new(
        "picker-source-stop!",
        Arity::Exactly(1),
        cmd!(picker_source_stop),
    ),
    Native::<ScriptEmbedding>::new("picker-close!", Arity::Exactly(1), cmd!(picker_close)),
    Native::<ScriptEmbedding>::with_parameters(
        "picker-move!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[keyword("by")],
            rest: false,
        },
        cmd!(picker_move),
    ),
];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("%live-picker!", Arity::Exactly(8), cmd!(live_picker)),
    Native::<ScriptEmbedding>::new("%callable?", Arity::Exactly(2), is_callable),
];

/// The value of the named parameter whose value is `arguments[at]`, when the
/// call supplied it.
fn named(arguments: &[Value], at: usize) -> Option<Value> {
    supplied(arguments, at + 1).then_some(arguments[at])
}

/// [`named`] read by `decode`, or `default` for a parameter the call left
/// out.
fn named_or<T>(
    arguments: &[Value],
    at: usize,
    default: T,
    decode: impl FnOnce(Value) -> Result<T, Error>,
) -> Result<T, Error> {
    named(arguments, at).map_or(Ok(default), decode)
}

/// What an opener returns: the token of the widget, or `#f` when the open
/// was dropped.
fn token_or_absent(heap: &mut Heap, token: Option<HostToken>) -> Value {
    convert::script_value(heap, token.map_or(ScriptValue::ABSENT, ScriptValue::Token))
}

/// `(prompt! pane label on-confirm #:prefill "")`: see [`ui::prompt`].
fn prompt(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let label = decode::string(heap, arguments[1], "label")?.into_owned();
    let on_confirm = decode::callback(heap, arguments[2], "on-confirm", 1, ctx)?;
    let prefill = named_or(arguments, 3, String::new(), |value| {
        decode::string(heap, value, "#:prefill").map(std::borrow::Cow::into_owned)
    })?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    ui::prompt(ctx, pane, label, prefill, on_confirm).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(on-next-char! callback)`: see [`ui::on_next_char`].
fn on_next_char(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let callback = decode::callback(heap, arguments[0], "callback", 1, ctx)?;
    ui::on_next_char(ctx, callback).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(show-popup! pane text #:anchor 'cursor #:kind 'sticky #:lang #f)`: the
/// token of the popup, or `#f` when it was dropped. See [`ui::show_popup`].
fn show_popup(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let text = decode::string(heap, arguments[1], "text")?.into_owned();
    let layout = named_or(arguments, 2, PopupLayout::Cursor, |value| {
        decode::symbol_of(heap, value, "#:anchor", &PopupLayout::NAMED)
    })?;
    let kind = named_or(arguments, 4, PopupKind::Sticky, |value| {
        decode::symbol_of(heap, value, "#:kind", &PopupKind::NAMED)
    })?;
    let lang = decode::optional(arguments[6], |lang| {
        decode::string(heap, lang, "#:lang").map(std::borrow::Cow::into_owned)
    })?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let token = ui::show_popup(ctx, pane, text, kind, layout, lang).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(close-popup! token)`: see [`ui::close_popup`].
fn close_popup(ctx: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::close_popup(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(show-menu! pane items on-select)`: `items` is a list of `(display .
/// payload)` pairs. The token of the menu, or `#f` when the call was dropped
/// as stale. See [`ui::show_menu`].
fn show_menu(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let items = decode::display_items(heap, arguments[1], ui::ITEMS, decode::row_display)?;
    let on_select = decode::callback(heap, arguments[2], "on-select", 1, ctx)?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let token = ui::show_menu(ctx, pane, items, on_select).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(close-menu! token)`: see [`ui::close_menu`].
fn close_menu(ctx: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::close_menu(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(show-drawer-list! pane items on-select #:selected 0 #:truncate 'tail
/// #:render #f)`: the token of the drawer, or `#f` when the request was
/// dropped as stale. See [`ui::show_drawer_list`].
fn show_drawer_list(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let on_select = decode::callback(heap, arguments[2], "on-select", 2, ctx)?;
    let selected = named_or(arguments, 3, 0, |value| {
        decode::non_negative(value, "#:selected")
    })?;
    let truncate = named_or(arguments, 5, TruncateEnd::Tail, |value| {
        decode::symbol_of(heap, value, "#:truncate", &TruncateEnd::NAMED)
    })?;
    let render = decode::optional(arguments[7], |render| {
        decode::callback(heap, render, "#:render", 2, ctx)
    })?;
    let items = decode::drawer_rows(heap, arguments[1], render)?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let token =
        ui::show_drawer_list(ctx, pane, items, on_select, selected, truncate).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(close-drawer! token)`: see [`ui::close_drawer`].
fn close_drawer(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::close_drawer(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(update-drawer-list! token items on-select selected #:render #f)`:
/// whether the update applied. See [`ui::update_drawer_list`].
fn update_drawer_list(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    let on_select = decode::callback(heap, arguments[2], "on-select", 2, ctx)?;
    let selected = decode::non_negative(arguments[3], "selected")?;
    let render = decode::optional(arguments[4], |render| {
        decode::callback(heap, render, "#:render", 2, ctx)
    })?;
    let items = decode::drawer_rows(heap, arguments[1], render)?;
    let applied = ui::update_drawer_list(ctx, token, items, on_select, selected).map_err(raise)?;
    Ok(Value::Bool(applied))
}

/// `(drawer-selection token)`: the open drawer's selected row as `(payload
/// . index)`, or `#f`. See [`ui::drawer_selection`].
fn drawer_selection(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    Ok(match ui::drawer_selection(ctx, token).map_err(raise)? {
        Some((payload, index)) => {
            let payload = heap.rooted(payload.scheme());
            Value::Pair(heap.alloc_pair(payload, convert::integer(index)))
        }
        None => Value::Bool(false),
    })
}

/// `prompt`, `query` and `truncate` as the call supplied them, `None` for the
/// keyword's own default, with `render` and `on_close` as given: the options
/// `picker!` and `%live-picker!` share.
fn common_opts(
    ctx: &ScriptCtx<'_>,
    heap: &Heap,
    [prompt, query, truncate]: [Option<Value>; 3],
    render: Value,
    on_close: Value,
) -> Result<PickerCommonOpts, Error> {
    let mut common = PickerCommonOpts::default();
    if let Some(prompt) = prompt {
        common.prompt = decode::string(heap, prompt, "#:prompt")?.into_owned();
    }
    if let Some(query) = query {
        common.query = decode::string(heap, query, "#:query")?.into_owned();
    }
    if let Some(truncate) = truncate {
        common.truncate = decode::symbol_of(heap, truncate, "#:truncate", &TruncateEnd::NAMED)?;
    }
    common.render = decode::optional(render, |render| {
        decode::callback(heap, render, "#:render", 3, ctx)
    })?;
    common.on_close = decode::optional(on_close, |on_close| {
        decode::callback(heap, on_close, "#:on-close", 0, ctx)
    })?;
    Ok(common)
}

/// `(picker! pane items keymap #:prompt "" #:pending #f #:query ""
/// #:truncate 'head #:render #f #:on-close #f)`: the token of the picker, or
/// `#f` under `.` replay. See [`ui::picker`].
fn picker(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let items = decode::picker_items(heap, arguments[1])?;
    let keymap = decode::picker_keymap(heap, arguments[2], "keymap", ctx)?;
    let pending = decode::boolean(arguments[5], "#:pending")?;
    let common = common_opts(
        ctx,
        heap,
        [
            named(arguments, 3),
            named(arguments, 7),
            named(arguments, 9),
        ],
        arguments[11],
        arguments[13],
    )?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let opts = PickerOpts { common, pending };
    let token = ui::picker(ctx, pane, items, keymap, opts).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(%live-picker! pane keymap prompt query on-query-change truncate render
/// on-close)`: what `live-picker!` opens its picker through, with every
/// keyword's value given. See [`ui::live_picker`].
fn live_picker(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let keymap = decode::picker_keymap(heap, arguments[1], "keymap", ctx)?;
    let on_query_change = decode::callback(heap, arguments[4], "on-query-change", 2, ctx)?;
    let common = common_opts(
        ctx,
        heap,
        [Some(arguments[2]), Some(arguments[3]), Some(arguments[5])],
        arguments[6],
        arguments[7],
    )?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let opts = LivePickerOpts {
        common,
        on_query_change,
    };
    let token = ui::live_picker(ctx, pane, keymap, opts).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(picker-push! token items)`: whether the push applied. See
/// [`ui::picker_feed`].
fn picker_push(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    feed(ctx, heap, arguments, PickerFeedMode::Append)
}

/// `(picker-replace! token items)`: whether the replace applied. See
/// [`ui::picker_feed`].
fn picker_replace(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    feed(ctx, heap, arguments, PickerFeedMode::Replace)
}

/// The body of `picker-push!` and `picker-replace!`, which differ in `mode`
/// alone.
fn feed(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
    mode: PickerFeedMode,
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    let items = decode::picker_items(heap, arguments[1])?;
    let applied = ui::picker_feed(ctx, token, items, mode).map_err(raise)?;
    Ok(Value::Bool(applied))
}

/// `(picker-source-spawn! token cmd args #:cwd #f #:nul #f #:ok-exit-codes
/// '(0))`: whether `token` matched the open picker. See
/// [`ui::picker_source_spawn`].
fn picker_source_spawn(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    let cmd = decode::string(heap, arguments[1], "cmd")?.into_owned();
    let args = decode::strings(heap, arguments[2], "args")?;
    let cwd = decode::optional(arguments[3], |cwd| decode::path(heap, cwd, "#:cwd"))?;
    let nul = decode::boolean(arguments[5], "#:nul")?;
    let ok_exit_codes = named_or(arguments, 7, vec![0], |codes| {
        decode::i32s(heap, codes, "#:ok-exit-codes")
    })?;
    let applied =
        ui::picker_source_spawn(ctx, token, cmd, args, cwd.as_deref(), nul, ok_exit_codes)
            .map_err(raise)?;
    Ok(Value::Bool(applied))
}

/// `(picker-source-stop! token)`: whether `token` matched the open picker.
/// See [`ui::picker_source_stop`].
fn picker_source_stop(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    Ok(Value::Bool(
        ui::picker_source_stop(ctx, token).map_err(raise)?,
    ))
}

/// `(picker-close! token)`: see [`ui::picker_close`].
fn picker_close(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::picker_close(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(picker-move! token count #:by 'row)`: see [`ui::picker_move`].
fn picker_move(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    let count = decode::signed(arguments[1], "count")?;
    let step = named_or(arguments, 2, PickerStep::Row, |value| {
        decode::symbol_of(heap, value, "#:by", &PickerStep::NAMED)
    })?;
    ui::picker_move(ctx, token, count, step).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%callable? value count)`: whether `value` is a procedure that takes
/// `count` arguments, which `live-picker!` and `picker-command-source` check
/// of their procedures before they wrap them.
fn is_callable(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let count = decode::non_negative(arguments[1], "count")?;
    Ok(Value::Bool(heap.accepts(arguments[0], count) == Some(true)))
}
