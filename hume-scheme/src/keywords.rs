//! The keyword procedures of SRFI 88: `keyword?`, `keyword->string` and
//! `string->keyword`.
//!
//! The keyword object type and these procedures follow SRFI 88, and the
//! extended formals of `lambda` and `define` follow SRFI 89: its sections,
//! its binding order, its evaluation of defaults and its error cases. The
//! notation differs: a keyword object is written `#:name`, not `name:`, and
//! extended formals are those of `lambda` and `define`, not of `lambda*`
//! and `define*`, so the crate provides no `srfi-88` or `srfi-89` feature
//! identifier. Every case SRFI 89 calls an error is raised, before any
//! default runs. `case-lambda`, `define-values`, `let-values` and
//! `let*-values` take identifier formals only, and no standard procedure or
//! syntactic form takes a keyword option.
//!
//! In this crate's docs "keyword" alone is the report's syntactic keyword,
//! and the SRFI 88 value is a keyword object.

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
/// interaction environments alone, so neither the standard environment nor
/// a library has them.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("keyword?", is_keyword),
    Builtin::unary("keyword->string", keyword_to_string),
    Builtin::unary("string->keyword", string_to_keyword),
];

#[cfg(test)]
mod tests;
