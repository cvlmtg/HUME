//! Characters (§6.6).

pub(crate) mod unicode;

use crate::builtin::Builtin;
use crate::case::{downcase, simple_fold, upcase};
use crate::code::{Arity, Relation};
use crate::error::Error;
use crate::value::Value;

/// `value` as a character, for an argument whose template is char.
pub(crate) fn character(value: Value) -> Result<char, Error> {
    match value {
        Value::Char(c) => Ok(c),
        _ => Err(Error::not_a_character(value)),
    }
}

/// Whether the characters of `arguments`, each mapped by `key`, stand in
/// `relation` to the one after them.
fn compare(arguments: &[Value], relation: Relation, key: fn(char) -> char) -> Result<Value, Error> {
    relation.chain(arguments, character, key, |a, b| Some(a.cmp(b)))
}

/// `test` of the character `argument`.
fn classify(argument: Value, test: fn(char) -> bool) -> Result<Value, Error> {
    Ok(Value::Bool(test(character(argument)?)))
}

/// The character `argument` mapped by `map`.
fn map(argument: Value, map: fn(char) -> char) -> Result<Value, Error> {
    Ok(Value::Char(map(character(argument)?)))
}

fn digit_value(argument: Value) -> Result<Value, Error> {
    let digit = unicode::decimal_digit(character(argument)?);
    Ok(digit.map_or(Value::Bool(false), |digit| Value::Fixnum(i64::from(digit))))
}

fn integer_to_char(argument: Value) -> Result<Value, Error> {
    let scalar = match argument {
        Value::Fixnum(n) => u32::try_from(n).ok().and_then(char::from_u32),
        _ => None,
    };
    scalar
        .map(Value::Char)
        .ok_or_else(|| Error::not_a_scalar_value(argument))
}

/// The character procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("char?", |_, _, a| {
        Ok(Value::Bool(matches!(a, Value::Char(_))))
    }),
    Builtin::variadic("char=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Equal, |c| c)
    }),
    Builtin::variadic("char<?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Less, |c| c)
    }),
    Builtin::variadic("char>?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Greater, |c| c)
    }),
    Builtin::variadic("char<=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::LessOrEqual, |c| c)
    }),
    Builtin::variadic("char>=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::GreaterOrEqual, |c| c)
    }),
    Builtin::variadic("char-ci=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Equal, simple_fold)
    }),
    Builtin::variadic("char-ci<?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Less, simple_fold)
    }),
    Builtin::variadic("char-ci>?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Greater, simple_fold)
    }),
    Builtin::variadic("char-ci<=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::LessOrEqual, simple_fold)
    }),
    Builtin::variadic("char-ci>=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::GreaterOrEqual, simple_fold)
    }),
    Builtin::unary("char-alphabetic?", |_, _, a| {
        classify(a, char::is_alphabetic)
    }),
    Builtin::unary("char-numeric?", |_, _, a| {
        classify(a, |c| unicode::decimal_digit(c).is_some())
    }),
    Builtin::unary("char-whitespace?", |_, _, a| {
        classify(a, char::is_whitespace)
    }),
    Builtin::unary("char-upper-case?", |_, _, a| {
        classify(a, char::is_uppercase)
    }),
    Builtin::unary("char-lower-case?", |_, _, a| {
        classify(a, char::is_lowercase)
    }),
    Builtin::unary("digit-value", |_, _, a| digit_value(a)),
    Builtin::unary("char->integer", |_, _, a| {
        Ok(Value::Fixnum(i64::from(u32::from(character(a)?))))
    }),
    Builtin::unary("integer->char", |_, _, a| integer_to_char(a)),
    Builtin::unary("char-upcase", |_, _, a| map(a, upcase)),
    Builtin::unary("char-downcase", |_, _, a| map(a, downcase)),
    Builtin::unary("char-foldcase", |_, _, a| map(a, simple_fold)),
];

#[cfg(test)]
mod tests;
