//! The widgets group of `(hume editor)` that is native: prompts, popups,
//! menus, drawers and pickers. `live-picker!` and `picker-command-source` are
//! in `editor.scm`; `live-picker!` opens its picker through the private
//! `%live-picker!`.

use hume_core::{HostToken, PopupLayout, TruncateEnd};
use hume_scheme::{Arity, Error, Heap, Value};

use crate::ScriptValue;
use crate::host::{
    LivePickerOpts, PickerCommonOpts, PickerFeedMode, PickerOpts, PickerStep, PopupKind,
};
use crate::procedures::ui;
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, convert, decode};

const PROMPT: Keyed<3, 1> = Keyed {
    named: &[keyword("prefill")],
    function: cmd!(prompt),
};

const SHOW_POPUP: Keyed<2, 3> = Keyed {
    named: &[keyword("anchor"), keyword("kind"), keyword("lang")],
    function: cmd!(show_popup),
};

const SHOW_DRAWER_LIST: Keyed<3, 3> = Keyed {
    named: &[keyword("selected"), keyword("truncate"), keyword("render")],
    function: cmd!(show_drawer_list),
};

const UPDATE_DRAWER_LIST: Keyed<4, 1> = Keyed {
    named: &[keyword("render")],
    function: cmd!(update_drawer_list),
};

const PICKER: Keyed<3, 6> = Keyed {
    named: &[
        keyword("prompt"),
        keyword("pending"),
        keyword("query"),
        keyword("truncate"),
        keyword("render"),
        keyword("on-close"),
    ],
    function: cmd!(picker),
};

const PICKER_SOURCE_SPAWN: Keyed<3, 3> = Keyed {
    named: &[keyword("cwd"), keyword("nul"), keyword("ok-exit-codes")],
    function: cmd!(picker_source_spawn),
};

const PICKER_MOVE: Keyed<2, 1> = Keyed {
    named: &[keyword("by")],
    function: cmd!(picker_move),
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("prompt!", &PROMPT),
    HostNative::new("on-next-char!", Arity::Exactly(1), cmd!(on_next_char)),
    HostNative::with_parameters("show-popup!", &SHOW_POPUP),
    HostNative::new("close-popup!", Arity::Exactly(1), cmd!(close_popup)),
    HostNative::new("show-menu!", Arity::Exactly(3), cmd!(show_menu)),
    HostNative::new("close-menu!", Arity::Exactly(1), cmd!(close_menu)),
    HostNative::with_parameters("show-drawer-list!", &SHOW_DRAWER_LIST),
    HostNative::new("close-drawer!", Arity::Exactly(1), cmd!(close_drawer)),
    HostNative::with_parameters("update-drawer-list!", &UPDATE_DRAWER_LIST),
    HostNative::new(
        "drawer-selection",
        Arity::Exactly(1),
        cmd!(drawer_selection),
    ),
    HostNative::with_parameters("picker!", &PICKER),
    HostNative::new("picker-push!", Arity::Exactly(2), cmd!(picker_push)),
    HostNative::new("picker-replace!", Arity::Exactly(2), cmd!(picker_replace)),
    HostNative::with_parameters("picker-source-spawn!", &PICKER_SOURCE_SPAWN),
    HostNative::new(
        "picker-source-stop!",
        Arity::Exactly(1),
        cmd!(picker_source_stop),
    ),
    HostNative::new("picker-close!", Arity::Exactly(1), cmd!(picker_close)),
    HostNative::with_parameters("picker-move!", &PICKER_MOVE),
];

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[
    HostNative::new("%live-picker!", Arity::Exactly(8), cmd!(live_picker)),
    HostNative::new("%callable?", Arity::Exactly(2), is_callable),
];

/// What an opener returns: the token of the widget, or `#f` when the open
/// was dropped.
fn token_or_absent(heap: &mut Heap, token: Option<HostToken>) -> Value {
    convert::script_value(heap, token.map_or(ScriptValue::ABSENT, ScriptValue::Token))
}

/// `(prompt! pane label on-confirm #:prefill "")`: see [`ui::prompt`].
fn prompt(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane, label, on_confirm],
        named: [prefill],
        ..
    }: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let on_confirm = decode::callback(heap, on_confirm, "on-confirm", 1, ctx)?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let label = decode::string(heap, label, "label")?.into_owned();
    let prefill = prefill.map_or(Ok(String::new()), |value| {
        decode::string(heap, value, "#:prefill").map(std::borrow::Cow::into_owned)
    })?;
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
    Arguments {
        required: [pane, text],
        named: [anchor, kind, lang],
        ..
    }: Arguments<2, 0, 3>,
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, pane, "pane")?;
    let text = decode::string(heap, text, "text")?.into_owned();
    let layout = anchor.map_or(Ok(PopupLayout::Cursor), |value| {
        decode::symbol_of(heap, value, "#:anchor", &PopupLayout::NAMED)
    })?;
    let kind = kind.map_or(Ok(PopupKind::Sticky), |value| {
        decode::symbol_of(heap, value, "#:kind", &PopupKind::NAMED)
    })?;
    let lang = decode::optional_string(heap, or_false(lang), "#:lang")?;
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
    let on_select = decode::callback(heap, arguments[2], "on-select", 1, ctx)?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let items = decode::display_items(heap, arguments[1], ui::ITEMS, decode::row_display)?;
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
    Arguments {
        required: [pane, items, on_select],
        named: [selected, truncate, render],
        ..
    }: Arguments<3, 0, 3>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let on_select = decode::callback(heap, on_select, "on-select", 2, ctx)?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let render = decode::optional(or_false(render), |render| {
        decode::callback(heap, render, "#:render", 2, ctx)
    })?;
    let items = decode::drawer_rows(heap, items, render)?;
    let selected = selected.map_or(Ok(0), |value| decode::non_negative(value, "#:selected"))?;
    let truncate = truncate.map_or(Ok(TruncateEnd::Tail), |value| {
        decode::symbol_of(heap, value, "#:truncate", &TruncateEnd::NAMED)
    })?;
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
    Arguments {
        required: [token, items, on_select, selected],
        named: [render],
        ..
    }: Arguments<4, 0, 1>,
) -> Result<Value, Error> {
    let token = decode::token_or_none(token, "token")?;
    let on_select = decode::callback(heap, on_select, "on-select", 2, ctx)?;
    let selected = decode::non_negative(selected, "selected")?;
    let render = decode::optional(or_false(render), |render| {
        decode::callback(heap, render, "#:render", 2, ctx)
    })?;
    let items = decode::drawer_rows(heap, items, render)?;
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
            let payload = convert::held(heap, &payload);
            Value::Pair(heap.alloc_pair(payload, convert::integer(index)))
        }
        None => convert::ABSENT,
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
fn picker(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane, items, keymap],
        named: [prompt, pending, query, truncate, render, on_close],
        ..
    }: Arguments<3, 0, 6>,
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, pane, "pane")?;
    let items = decode::picker_items(heap, items)?;
    let keymap = decode::picker_keymap(heap, keymap, "keymap", ctx)?;
    let pending = decode::boolean(or_false(pending), "#:pending")?;
    let common = common_opts(
        ctx,
        heap,
        [prompt, query, truncate],
        or_false(render),
        or_false(on_close),
    )?;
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
    let pane = decode::focused_pane(heap, ctx, arguments[0], "pane")?;
    let keymap = decode::picker_keymap(heap, arguments[1], "keymap", ctx)?;
    let on_query_change = decode::callback(heap, arguments[4], "on-query-change", 2, ctx)?;
    let common = common_opts(
        ctx,
        heap,
        [Some(arguments[2]), Some(arguments[3]), Some(arguments[5])],
        arguments[6],
        arguments[7],
    )?;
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
    Arguments {
        required: [token, cmd, args],
        named: [cwd, nul, ok_exit_codes],
        ..
    }: Arguments<3, 0, 3>,
) -> Result<Value, Error> {
    let token = decode::token_or_none(token, "token")?;
    let cmd = decode::string(heap, cmd, "cmd")?.into_owned();
    let args = decode::strings(heap, args, "args")?;
    let cwd = ctx.optional_path_arg(heap, or_false(cwd), "#:cwd")?;
    let nul = decode::boolean(or_false(nul), "#:nul")?;
    let ok_exit_codes = ok_exit_codes.map_or(Ok(vec![0]), |codes| {
        decode::i32s(heap, codes, "#:ok-exit-codes")
    })?;
    let applied =
        ui::picker_source_spawn(ctx, token, cmd, args, cwd, nul, ok_exit_codes).map_err(raise)?;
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
    Arguments {
        required: [token, count],
        named: [by],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let token = decode::token_or_none(token, "token")?;
    let count = decode::signed(count, "count")?;
    let step = by.map_or(Ok(PickerStep::Row), |value| {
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
