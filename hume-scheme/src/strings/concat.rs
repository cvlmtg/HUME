//! The procedures of SRFI 152 that build a string out of the characters or
//! the strings of a list: `reverse-list->string`, the concatenations and
//! `string-join`.

use super::{Grammar, joined, string};
use crate::builtin::Builtin;
use crate::chars::character;
use crate::error::Error;
use crate::heap::{Heap, StringHandle, Text};
use crate::lists;
use crate::sequence::{Bounds, append, range_of};
use crate::value::Value;

/// `reverse-list->string`.
fn from_reversed_list(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    let characters = lists::elements(heap, list)?;
    let text = Text::try_from_chars(heap.spare(), characters.iter().rev().map(|&c| character(c)))?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// `string-concatenate-reverse`: the strings of the list in reverse order,
/// then the first `end` characters of `final`.
fn concatenate_reverse(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let strings = lists::elements(heap, arguments[0])?;
    let mut parts = Vec::with_capacity(strings.len() + 1);
    for &element in strings.iter().rev() {
        parts.push(heap.string(string(element)?));
    }
    if let Some(&last) = arguments.get(1) {
        let bounds = arguments
            .get(2)
            .map_or(Bounds::Whole, |&end| Bounds::Within(Value::Fixnum(0), end));
        let (last, range) = range_of::<StringHandle>(heap, last, bounds)?;
        parts.push(heap.string(last).slice(range));
    }
    let text = joined(heap, &parts)?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// `string-join`: the strings of the list with `delimiter` between them, or
/// before or after each, as the grammar says.
fn join(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let space = Text::of_str(heap.spare(), " ");
    let delimiter = match arguments.get(1) {
        Some(&delimiter) => heap.string(string(delimiter)?),
        None => space.view(),
    };
    let grammar = Grammar::of(heap, arguments.get(2))?;
    let strings = lists::elements(heap, arguments[0])?;
    if grammar == Grammar::StrictInfix && strings.is_empty() {
        return Err(Error::empty_strict_infix(arguments[0]));
    }
    let mut parts = Vec::with_capacity(2 * strings.len());
    for (k, &element) in strings.iter().enumerate() {
        if grammar == Grammar::Prefix || (grammar != Grammar::Suffix && k > 0) {
            parts.push(delimiter);
        }
        parts.push(heap.string(string(element)?));
        if grammar == Grammar::Suffix {
            parts.push(delimiter);
        }
    }
    let text = joined(heap, &parts)?;
    Ok(Value::String(heap.alloc_text(text)))
}

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("reverse-list->string", from_reversed_list),
    Builtin::unary("string-concatenate", |heap, list| {
        let strings = lists::elements(heap, list)?;
        append::<StringHandle>(heap, &strings)
    }),
    Builtin::between("string-concatenate-reverse", 1, 3, concatenate_reverse),
    Builtin::between("string-join", 1, 3, join),
];
