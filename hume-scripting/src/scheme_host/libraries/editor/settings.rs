//! The settings group of `(hume editor)`: `set-option!`, `get-option`,
//! `set-buffer-option!`, `get-buffer-option` and `set-scope-styles!`.

use hume_core::ScopeStyleInput;
use hume_scheme::{Arity, Error, Heap, Value};

use crate::ScriptValue;
use crate::procedures::settings::{self, SCOPE_STYLE_KEYS, SCOPE_STYLES, UNDERLINE_KEYS};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::raise;
use crate::scheme_host::{ScriptCtx, convert, decode};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("set-option!", Arity::Exactly(2), set_option),
    HostNative::new("get-option", Arity::Exactly(1), get_option),
    HostNative::new(
        "set-buffer-option!",
        Arity::Exactly(3),
        cmd!(set_buffer_option),
    ),
    HostNative::new(
        "get-buffer-option",
        Arity::Exactly(2),
        cmd!(get_buffer_option),
    ),
    HostNative::new("set-scope-styles!", Arity::Exactly(1), set_scope_styles),
];

/// `(set-option! key value)`: see [`settings::set_option`].
fn set_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let key = decode::string(heap, arguments[0], "key")?;
    let value = decode::option_input(heap, arguments[1]);
    settings::set_option(ctx, &key, value).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(get-option key)`: see [`settings::get_option`].
fn get_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let key = decode::string(heap, arguments[0], "key")?;
    let value = settings::get_option(ctx, &key).map_err(raise)?;
    Ok(convert::script_value(heap, ScriptValue::Setting(value)))
}

/// `(set-buffer-option! pane key value)`: see [`settings::set_buffer_option`].
fn set_buffer_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let key = decode::string(heap, arguments[1], "key")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let value = decode::option_input(heap, arguments[2]);
    settings::set_buffer_option(ctx, buffer, &key, value).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(get-buffer-option pane key)`: see [`settings::get_buffer_option`].
fn get_buffer_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let key = decode::string(heap, arguments[1], "key")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let value = settings::get_buffer_option(ctx, buffer, &key).map_err(raise)?;
    Ok(convert::script_value(heap, ScriptValue::Setting(value)))
}

/// `(set-scope-styles! styles)`: `styles` is a list of hashmaps with the keys
/// `scope`, `fg`, `bg`, `underline` (a hashmap of `style` and `color`) and
/// `modifiers` (a list of symbols). See [`settings::set_scope_styles`].
fn set_scope_styles(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let styles = decode::entries(
        heap,
        arguments[0],
        SCOPE_STYLES,
        SCOPE_STYLE_KEYS,
        |slots| scope_style(heap, slots),
    )?;
    settings::set_scope_styles(ctx, styles).map_err(raise)?;
    Ok(Value::Unspecified)
}

fn scope_style(
    heap: &Heap,
    [scope, fg, bg, underline, modifiers]: [decode::Slot<'_>; 5],
) -> Result<ScopeStyleInput, Error> {
    let scope_name = scope.string(heap)?;
    let (underline_style, underline_color) = match underline.optional() {
        None => (None, None),
        Some(value) => {
            let label = underline.label().to_string();
            let [style, color] = decode::entry(heap, value, &label, UNDERLINE_KEYS)?;
            let style_name = style
                .optional()
                .map(|value| decode::symbol(heap, value, &style.label()).map(str::to_owned))
                .transpose()?;
            (style_name, color.optional_string(heap)?)
        }
    };
    let modifiers = match modifiers.optional() {
        None => Vec::new(),
        Some(value) => {
            let label = modifiers.label();
            decode::list(heap, value, &label)?
                .into_iter()
                .map(|modifier| decode::symbol(heap, modifier, &label).map(str::to_owned))
                .collect::<Result<_, _>>()?
        }
    };
    Ok(ScopeStyleInput {
        scope: scope_name,
        fg: fg.optional_string(heap)?,
        bg: bg.optional_string(heap)?,
        underline_color,
        underline_style,
        modifiers,
    })
}
