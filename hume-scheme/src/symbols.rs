//! The symbol procedures of §6.5: `symbol?`, `symbol=?`, `symbol->string`
//! and `string->symbol`.

use crate::builtin::{Builtin, pairwise};
use crate::code::Arity;
use crate::error::Error;
use crate::heap::Heap;
use crate::strings;
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;

/// `value` as a symbol, for an argument whose template is symbol.
fn symbol(value: Value) -> Result<Symbol, Error> {
    match value {
        Value::Symbol(symbol) => Ok(symbol),
        _ => Err(Error::not_a_symbol(value)),
    }
}

fn is_symbol(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(arguments[0], Value::Symbol(_))))
}

fn symbols_equal(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    pairwise(arguments, symbol, |s| s, |a, b| a == b)
}

/// A new immutable string of the symbol's name, without the escapes `write`
/// adds. The report makes changing it an error (§6.5).
fn symbol_to_string(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = symbols.name(symbol(arguments[0])?).to_owned();
    let string = Value::String(heap.alloc_string(name));
    heap.freeze(string);
    Ok(string)
}

/// The interned symbol whose name is the string's text.
fn string_to_symbol(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let string = strings::string(arguments[0])?;
    Ok(Value::Symbol(symbols.intern(&heap.string(string).to_str())))
}

/// The symbol procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::native("symbol?", Arity::Exactly(1), is_symbol),
    Builtin::native("symbol=?", Arity::AtLeast(2), symbols_equal),
    Builtin::native("symbol->string", Arity::Exactly(1), symbol_to_string),
    Builtin::native("string->symbol", Arity::Exactly(1), string_to_symbol),
];

#[cfg(test)]
mod tests;
