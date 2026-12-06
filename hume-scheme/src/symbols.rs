//! The symbol procedures of §6.5: `symbol?`, `symbol=?`, `symbol->string`
//! and `string->symbol`.

use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{Heap, Text};
use crate::sequence::pairwise;
use crate::strings;
use crate::symbol::Symbol;
use crate::value::Value;

/// `value` as a symbol, for an argument whose template is symbol.
pub(crate) fn symbol(value: Value) -> Result<Symbol, Error> {
    match value {
        Value::Symbol(symbol) => Ok(symbol),
        _ => Err(Error::not_a_symbol(value)),
    }
}

fn is_symbol(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::Symbol(_))))
}

fn symbols_equal(_: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    pairwise(arguments, symbol, |s| s, |a, b| a == b)
}

/// A new immutable string of `name`, without the escapes `write` adds. The
/// report makes changing it an error (§6.5).
pub(crate) fn name_string(heap: &mut Heap, name: Symbol) -> Value {
    let text = Text::of_str(heap.spare(), heap.symbol_name(name));
    let string = Value::String(heap.alloc_text(text));
    heap.freeze(string);
    string
}

fn symbol_to_string(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(name_string(heap, symbol(a)?))
}

/// The interned symbol whose name is the string's text.
fn string_to_symbol(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let string = strings::string(a)?;
    Ok(Value::Symbol(heap.intern_string(string)))
}

/// The symbol procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("symbol?", is_symbol),
    Builtin::chained("symbol=?", symbols_equal),
    Builtin::unary("symbol->string", symbol_to_string),
    Builtin::unary("string->symbol", string_to_symbol),
];

#[cfg(test)]
mod tests;
