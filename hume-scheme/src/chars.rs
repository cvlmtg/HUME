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
    Builtin::native("char?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(matches!(arguments[0], Value::Char(_))))
    }),
    Builtin::native("char=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Equal, |c| c)
    }),
    Builtin::native("char<?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Less, |c| c)
    }),
    Builtin::native("char>?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Greater, |c| c)
    }),
    Builtin::native("char<=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::LessOrEqual, |c| c)
    }),
    Builtin::native("char>=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::GreaterOrEqual, |c| c)
    }),
    Builtin::native("char-ci=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Equal, simple_fold)
    }),
    Builtin::native("char-ci<?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Less, simple_fold)
    }),
    Builtin::native("char-ci>?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::Greater, simple_fold)
    }),
    Builtin::native("char-ci<=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::LessOrEqual, simple_fold)
    }),
    Builtin::native("char-ci>=?", Arity::AtLeast(2), |_, _, arguments| {
        compare(arguments, Relation::GreaterOrEqual, simple_fold)
    }),
    Builtin::native("char-alphabetic?", Arity::Exactly(1), |_, _, arguments| {
        classify(arguments[0], char::is_alphabetic)
    }),
    Builtin::native("char-numeric?", Arity::Exactly(1), |_, _, arguments| {
        classify(arguments[0], |c| unicode::decimal_digit(c).is_some())
    }),
    Builtin::native("char-whitespace?", Arity::Exactly(1), |_, _, arguments| {
        classify(arguments[0], char::is_whitespace)
    }),
    Builtin::native("char-upper-case?", Arity::Exactly(1), |_, _, arguments| {
        classify(arguments[0], char::is_uppercase)
    }),
    Builtin::native("char-lower-case?", Arity::Exactly(1), |_, _, arguments| {
        classify(arguments[0], char::is_lowercase)
    }),
    Builtin::native("digit-value", Arity::Exactly(1), |_, _, arguments| {
        digit_value(arguments[0])
    }),
    Builtin::native("char->integer", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Fixnum(i64::from(u32::from(character(
            arguments[0],
        )?))))
    }),
    Builtin::native("integer->char", Arity::Exactly(1), |_, _, arguments| {
        integer_to_char(arguments[0])
    }),
    Builtin::native("char-upcase", Arity::Exactly(1), |_, _, arguments| {
        map(arguments[0], upcase)
    }),
    Builtin::native("char-downcase", Arity::Exactly(1), |_, _, arguments| {
        map(arguments[0], downcase)
    }),
    Builtin::native("char-foldcase", Arity::Exactly(1), |_, _, arguments| {
        map(arguments[0], simple_fold)
    }),
];

#[cfg(test)]
mod tests;
