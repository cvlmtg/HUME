//! The widgets group of `(hume editor)` that is native: prompts, popups,
//! menus, drawers and pickers. `picker-show-live!` and `picker-command-source` are
//! in `editor.scm`; `picker-show-live!` opens its picker through the private
//! `%picker-show-live!`.

use hume_core::{HostToken, PopupLayout, TruncateEnd};
use hume_scheme::{Arity, Error, Heap, Value};

use crate::ScriptValue;
use crate::host::{LivePickerOpts, PickerCommonOpts, PickerOpts, PickerStep, PopupKind};
use crate::procedures::ui;
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, convert, decode};

const PROMPT_SHOW: Keyed<3, 1> = Keyed {
    named: &[keyword("prefill")],
    function: prompt_show,
};

const POPUP_SHOW: Keyed<2, 3> = Keyed {
    named: &[keyword("anchor"), keyword("kind"), keyword("lang")],
    function: popup_show,
};

const DRAWER_SHOW_LIST: Keyed<3, 3> = Keyed {
    named: &[keyword("selected"), keyword("truncate"), keyword("render")],
    function: drawer_show_list,
};

const DRAWER_UPDATE_LIST: Keyed<3, 2> = Keyed {
    named: &[keyword("selected"), keyword("render")],
    function: drawer_update_list,
};

const PICKER_SHOW: Keyed<3, 6> = Keyed {
    named: &[
        keyword("prompt"),
        keyword("pending"),
        keyword("query"),
        keyword("truncate"),
        keyword("render"),
        keyword("on-close"),
    ],
    function: picker_show,
};

const PICKER_SOURCE_SPAWN: Keyed<3, 3> = Keyed {
    named: &[keyword("cwd"), keyword("nul"), keyword("ok-exit-codes")],
    function: picker_source_spawn,
};

const PICKER_MOVE: Keyed<2, 1> = Keyed {
    named: &[keyword("by")],
    function: picker_move,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("prompt-show!", &PROMPT_SHOW),
    HostNative::new("on-next-char!", Arity::Exactly(1), on_next_char),
    HostNative::with_parameters("popup-show!", &POPUP_SHOW),
    HostNative::new("popup-close!", Arity::Exactly(1), popup_close),
    HostNative::new("menu-show!", Arity::Exactly(3), menu_show),
    HostNative::new("menu-close!", Arity::Exactly(1), menu_close),
    HostNative::with_parameters("drawer-show-list!", &DRAWER_SHOW_LIST),
    HostNative::new("drawer-close!", Arity::Exactly(1), drawer_close),
    HostNative::with_parameters("drawer-update-list!", &DRAWER_UPDATE_LIST),
    HostNative::new("drawer-selection", Arity::Exactly(1), drawer_selection),
    HostNative::with_parameters("picker-show!", &PICKER_SHOW),
    HostNative::new("picker-replace!", Arity::Exactly(2), picker_replace),
    HostNative::with_parameters("picker-source-spawn!", &PICKER_SOURCE_SPAWN),
    HostNative::new("picker-source-stop!", Arity::Exactly(1), picker_source_stop),
    HostNative::new("picker-close!", Arity::Exactly(1), picker_close),
    HostNative::with_parameters("picker-move!", &PICKER_MOVE),
];

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[
    HostNative::new("%picker-show-live!", Arity::Exactly(8), picker_show_live),
    HostNative::new("%callable?", Arity::Exactly(2), is_callable),
];

/// What an opener returns: the token of the widget, or `#f` when the open
/// was dropped.
fn token_or_absent(heap: &mut Heap, token: Option<HostToken>) -> Value {
    convert::script_value(heap, token.map_or(ScriptValue::ABSENT, ScriptValue::Token))
}

/// `(prompt-show! pane label on-confirm #:prefill "")`: see [`ui::prompt_show`].
fn prompt_show(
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
    ui::prompt_show(ctx, pane, label, prefill, on_confirm).map_err(raise)?;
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

/// `(popup-show! pane text #:anchor 'cursor #:kind 'sticky #:lang #f)`: the
/// token of the popup, or `#f` when it was dropped. See [`ui::popup_show`].
fn popup_show(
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
    let token = ui::popup_show(ctx, pane, text, kind, layout, lang).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(popup-close! token)`: see [`ui::popup_close`].
fn popup_close(ctx: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::popup_close(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(menu-show! pane items on-select)`: `items` is a list of `(display .
/// payload)` pairs. The token of the menu, or `#f` when the call was dropped
/// as stale. See [`ui::menu_show`].
fn menu_show(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let on_select = decode::callback(heap, arguments[2], "on-select", 2, ctx)?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let items = decode::ui::display_items(heap, arguments[1], &ui::ITEMS, decode::ui::row_display)?;
    let token = ui::menu_show(ctx, pane, items, on_select).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(menu-close! token)`: see [`ui::menu_close`].
fn menu_close(ctx: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::menu_close(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(drawer-show-list! pane items on-select #:selected 0 #:truncate 'tail
/// #:render #f)`: the token of the drawer, or `#f` when the request was
/// dropped as stale. See [`ui::drawer_show_list`].
fn drawer_show_list(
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
    let items = decode::ui::drawer_rows(heap, items, render)?;
    let selected = selected.map_or(Ok(0), |value| decode::non_negative(value, "#:selected"))?;
    let truncate = truncate.map_or(Ok(TruncateEnd::Tail), |value| {
        decode::symbol_of(heap, value, "#:truncate", &TruncateEnd::NAMED)
    })?;
    let token =
        ui::drawer_show_list(ctx, pane, items, on_select, selected, truncate).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(drawer-close! token)`: see [`ui::drawer_close`].
fn drawer_close(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    ui::drawer_close(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(drawer-update-list! token items on-select #:selected row #:render #f)`:
/// whether the update applied. With no `#:selected`, the row selected now
/// stays selected. See [`ui::drawer_update_list`].
fn drawer_update_list(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [token, items, on_select],
        named: [selected, render],
        ..
    }: Arguments<3, 0, 2>,
) -> Result<Value, Error> {
    let token = decode::token_or_none(token, "token")?;
    let on_select = decode::callback(heap, on_select, "on-select", 2, ctx)?;
    let selected = selected
        .map(|value| decode::non_negative(value, "#:selected"))
        .transpose()?;
    let render = decode::optional(or_false(render), |render| {
        decode::callback(heap, render, "#:render", 2, ctx)
    })?;
    let items = decode::ui::drawer_rows(heap, items, render)?;
    let applied = ui::drawer_update_list(ctx, token, items, on_select, selected).map_err(raise)?;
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
/// `picker-show!` and `%picker-show-live!` share.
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

/// `(picker-show! pane items keymap #:prompt "" #:pending #f #:query ""
/// #:truncate 'head #:render #f #:on-close #f)`: the token of the picker, or
/// `#f` under `.` replay. See [`ui::picker_show`].
fn picker_show(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane, items, keymap],
        named: [prompt, pending, query, truncate, render, on_close],
        ..
    }: Arguments<3, 0, 6>,
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, pane, "pane")?;
    let items = decode::ui::picker_items(heap, items)?;
    let keymap = decode::ui::picker_keymap(heap, keymap, "keymap", ctx)?;
    let pending = decode::boolean(or_false(pending), "#:pending")?;
    let common = common_opts(
        ctx,
        heap,
        [prompt, query, truncate],
        or_false(render),
        or_false(on_close),
    )?;
    let opts = PickerOpts { common, pending };
    let token = ui::picker_show(ctx, pane, items, keymap, opts).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(%picker-show-live! pane keymap prompt query on-query-change truncate render
/// on-close)`: what `picker-show-live!` opens its picker through, with every
/// keyword's value given. See [`ui::picker_show_live`].
fn picker_show_live(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, arguments[0], "pane")?;
    let keymap = decode::ui::picker_keymap(heap, arguments[1], "keymap", ctx)?;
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
    let token = ui::picker_show_live(ctx, pane, keymap, opts).map_err(raise)?;
    Ok(token_or_absent(heap, token))
}

/// `(picker-replace! token items)`: whether the replace applied. See
/// [`ui::picker_replace`].
fn picker_replace(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    let items = decode::ui::picker_items(heap, arguments[1])?;
    let applied = ui::picker_replace(ctx, token, items).map_err(raise)?;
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
/// `count` arguments, which `picker-show-live!` and `picker-command-source` check
/// of their procedures before they wrap them.
fn is_callable(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let count = decode::non_negative(arguments[1], "count")?;
    Ok(Value::Bool(heap.accepts(arguments[0], count) == Some(true)))
}
