//! Characters (§6.6).

pub(crate) mod unicode;

use crate::builtin::Builtin;
use crate::case::{downcase, simple_fold, upcase};
use crate::code::{BinaryOp, CharClass, InlineOp, Relation, UnaryOp};
use crate::error::Error;
use crate::value::Value;

/// `value` as a character, for an argument whose template is char.
pub(crate) fn character(value: Value) -> Result<char, Error> {
    match value {
        Value::Char(c) => Ok(c),
        _ => Err(Error::not_a_character(value)),
    }
}

/// Whether the characters `a` and `b` stand in `relation`: what a call of
/// that relation's comparison with them returns, or raises.
pub(crate) fn holds(relation: Relation, a: Value, b: Value) -> Result<bool, Error> {
    Ok(relation.admits(character(a)?.cmp(&character(b)?)))
}

/// `char=?`, `char<?`, `char>?`, `char<=?` and `char>=?`, by `relation`.
pub(crate) fn chain(relation: Relation, arguments: &[Value]) -> Result<Value, Error> {
    compare(arguments, relation, |c| c)
}

/// `char-alphabetic?`, `char-numeric?` and `char-whitespace?`, by `class`.
pub(crate) fn is(class: CharClass, argument: Value) -> Result<Value, Error> {
    classify(argument, |c| class.admits(c))
}

impl CharClass {
    fn admits(self, c: char) -> bool {
        match self {
            Self::Alphabetic => c.is_alphabetic(),
            Self::Numeric => unicode::decimal_digit(c).is_some(),
            Self::Whitespace => c.is_whitespace(),
        }
    }
}

/// Whether the characters of `arguments`, each mapped by `key`, stand in
/// `relation` to the one after them.
fn compare(arguments: &[Value], relation: Relation, key: fn(char) -> char) -> Result<Value, Error> {
    relation.chain(arguments, character, key, |a, b| Some(a.cmp(b)))
}

/// `test` of the character `argument`.
fn classify(argument: Value, test: impl Fn(char) -> bool) -> Result<Value, Error> {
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

const fn compare_chars(relation: Relation) -> InlineOp {
    InlineOp::Binary(BinaryOp::CompareChars(relation))
}

const fn char_is(class: CharClass) -> InlineOp {
    InlineOp::Unary(UnaryOp::CharIs(class))
}

/// The character procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("char?", |_, a| Ok(Value::Bool(matches!(a, Value::Char(_))))),
    Builtin::op("char=?", compare_chars(Relation::Equal)),
    Builtin::op("char<?", compare_chars(Relation::Less)),
    Builtin::op("char>?", compare_chars(Relation::Greater)),
    Builtin::op("char<=?", compare_chars(Relation::LessOrEqual)),
    Builtin::op("char>=?", compare_chars(Relation::GreaterOrEqual)),
    Builtin::chained("char-ci=?", |_, arguments| {
        compare(arguments, Relation::Equal, simple_fold)
    }),
    Builtin::chained("char-ci<?", |_, arguments| {
        compare(arguments, Relation::Less, simple_fold)
    }),
    Builtin::chained("char-ci>?", |_, arguments| {
        compare(arguments, Relation::Greater, simple_fold)
    }),
    Builtin::chained("char-ci<=?", |_, arguments| {
        compare(arguments, Relation::LessOrEqual, simple_fold)
    }),
    Builtin::chained("char-ci>=?", |_, arguments| {
        compare(arguments, Relation::GreaterOrEqual, simple_fold)
    }),
    Builtin::op("char-alphabetic?", char_is(CharClass::Alphabetic)),
    Builtin::op("char-numeric?", char_is(CharClass::Numeric)),
    Builtin::op("char-whitespace?", char_is(CharClass::Whitespace)),
    Builtin::unary("char-upper-case?", |_, a| classify(a, char::is_uppercase)),
    Builtin::unary("char-lower-case?", |_, a| classify(a, char::is_lowercase)),
    Builtin::unary("digit-value", |_, a| digit_value(a)),
    Builtin::unary("char->integer", |_, a| {
        Ok(Value::Fixnum(i64::from(u32::from(character(a)?))))
    }),
    Builtin::unary("integer->char", |_, a| integer_to_char(a)),
    Builtin::unary("char-upcase", |_, a| map(a, upcase)),
    Builtin::unary("char-downcase", |_, a| map(a, downcase)),
    Builtin::unary("char-foldcase", |_, a| map(a, simple_fold)),
];

#[cfg(test)]
mod tests;
