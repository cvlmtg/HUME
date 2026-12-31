//! The settings group of `(hume editor)`: `set-option!`, `get-option`,
//! `set-buffer-option!`, `get-buffer-option` and `set-scope-styles!`.

use std::fmt;

use hume_core::{OptionInput, OptionType, OptionValue, ScopeStyleInput, StatuslineSections};
use hume_scheme::{Arity, Error, Heap, Value};

use crate::ScriptValue;
use crate::procedures::settings::{
    self, SCOPE_STYLE_KEYS, SCOPE_STYLES, SECTION_KEYS, UNDERLINE_KEYS,
};
use crate::scheme_host::HostNative;
use crate::scheme_host::decode::{Slot, entry, list};
use crate::scheme_host::libraries::raise;
use crate::scheme_host::{ScriptCtx, convert, decode, report};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("set-option!", Arity::Exactly(2), set_option),
    HostNative::new("get-option", Arity::Exactly(1), get_option),
    HostNative::new("set-buffer-option!", Arity::Exactly(3), set_buffer_option),
    HostNative::new("get-buffer-option", Arity::Exactly(2), get_buffer_option),
    HostNative::new("set-scope-styles!", Arity::Exactly(1), set_scope_styles),
];

/// `(set-option! key value)`: see [`settings::set_option`].
fn set_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let key = decode::string(heap, arguments[0], "key")?;
    let value = option_input(heap, arguments[1]);
    let permit = ctx.permit_outside("set-option!").map_err(raise)?;
    settings::set_option(ctx, &permit, &key, value).map_err(raise)?;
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

/// `(set-buffer-option! buffer key value)`: see [`settings::set_buffer_option`].
fn set_buffer_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let key = decode::string(heap, arguments[1], "key")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
    let value = option_input(heap, arguments[2]);
    settings::set_buffer_option(ctx, buffer, &key, value).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(get-buffer-option buffer key)`: see [`settings::get_buffer_option`].
fn get_buffer_option(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let key = decode::string(heap, arguments[1], "key")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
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
        &SCOPE_STYLES,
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
            let label = underline.label();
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

/// `value` as the editor's option layer takes it. Nothing is refused here: a
/// list or hashmap whose contents do not decode, and a value of no option
/// type, reach the editor as such, which refuses them once it knows the
/// option.
fn option_input(heap: &Heap, value: Value) -> OptionInput {
    let decoded = |ty, read: Result<OptionValue, Error>| match read {
        Ok(value) => OptionInput::Value(value),
        Err(error) => OptionInput::Unreadable {
            ty,
            error: report::error_line(heap, &error),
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
    let [left, center, right] = entry(heap, value, &"sections", SECTION_KEYS)?;
    let section = |slot: Slot<'_>| option_strings(heap, slot.required()?, &slot.label());
    Ok(StatuslineSections {
        left: section(left)?,
        center: section(center)?,
        right: section(right)?,
    })
}

/// The strings of the proper list `value`. An option value has one spelling,
/// so a symbol item is refused as a symbol value is, unlike the other string
/// lists.
fn option_strings(
    heap: &Heap,
    value: Value,
    label: &(impl fmt::Display + ?Sized),
) -> Result<Vec<String>, Error> {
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
