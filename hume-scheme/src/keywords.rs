//! The keyword procedures of SRFI 88: `keyword?`, `keyword->string` and
//! `string->keyword`.

use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::Heap;
use crate::strings;
use crate::symbols;
use crate::value::Value;

fn is_keyword(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::Keyword(_))))
}

/// A new immutable string of the keyword object's name.
fn keyword_to_string(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Keyword(name) => Ok(symbols::name_string(heap, name)),
        _ => Err(Error::not_a_keyword(a)),
    }
}

/// The keyword object whose name is the string's text.
fn string_to_keyword(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let string = strings::string(a)?;
    Ok(Value::Keyword(heap.intern_string(string)))
}

/// The keyword procedures, each under its SRFI 88 name. They are bound in
/// the interaction environment alone, so neither the standard environment
/// nor a library has them.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("keyword?", is_keyword),
    Builtin::unary("keyword->string", keyword_to_string),
    Builtin::unary("string->keyword", string_to_keyword),
];

#[cfg(test)]
mod tests;
