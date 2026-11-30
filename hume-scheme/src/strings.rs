//! Strings (§6.7).
//!
//! The heap stores a string one unit per character ([`Text`]), so a
//! character index is a unit index: `string-length`, `string-ref` and
//! `string-set!` take constant time, and a range of characters is a range of
//! units.

use std::cmp::Ordering;
use std::iter;
use std::ops::Range;

use crate::builtin::{Builtin, index};
use crate::case::{fold_chars, fold_text};
use crate::chars::character;
use crate::code::{Arity, Relation};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, StringHandle, StringText, Text, Writable};
use crate::lists;
use crate::sequence::{
    Fillable, Indexed, append, copy_into, fill, get, length, range_of, set, to_list,
};
use crate::symbol::SymbolTable;
use crate::value::Value;

/// `value` as a string, for an argument whose template is string.
pub(crate) fn string(value: Value) -> Result<StringHandle, Error> {
    match value {
        Value::String(string) => Ok(string),
        _ => Err(Error::not_a_string(value)),
    }
}

impl Indexed for StringHandle {
    type Element = char;

    fn narrow(value: Value) -> Result<Self, Error> {
        string(value)
    }

    fn narrow_element(value: Value) -> Result<char, Error> {
        character(value)
    }

    fn length(self, heap: &Heap) -> usize {
        heap.string(self).char_count()
    }

    fn get(self, heap: &Heap, k: usize) -> Option<Value> {
        let text = heap.string(self);
        (k < text.char_count()).then(|| Value::Char(text.char_at(k)))
    }

    fn set(heap: &mut Heap, string: Writable<Self>, k: usize, c: char) {
        heap.string_set(string, k, c);
    }

    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>) {
        heap.string_copy(to, at, from, range);
    }

    fn concat(
        heap: &mut Heap,
        parts: impl Iterator<Item = Result<Self, Error>> + Clone,
    ) -> Result<Value, Error> {
        let text = Text::concat(parts.map(|part| part.map(|string| heap.string(string))))?;
        Ok(Value::String(heap.alloc_text(text)))
    }
}

impl Fillable for StringHandle {
    fn fill(heap: &mut Heap, string: Writable<Self>, range: Range<usize>, c: char) {
        heap.string_fill(string, range, c);
    }
}

/// The text of the characters `values` holds, in order. Raises
/// `not a character` about the first value that is none.
pub(crate) fn text_of(values: &[Value]) -> Result<Text, Error> {
    for &value in values {
        character(value)?;
    }
    Ok(Text::from_chars(values.iter().map(|&value| {
        let Value::Char(c) = value else {
            unreachable!("every value was narrowed to a character");
        };
        c
    })))
}

fn make_string(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let k = index(arguments[0])?;
    let fill = arguments.get(1).map_or(Ok(' '), |&fill| character(fill))?;
    let text =
        Text::repeat(fill, k).map_err(|OutOfMemory| Error::out_of_memory(Some(arguments[0])))?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn from_characters(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = text_of(arguments)?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// Whether the strings of `arguments` stand in `relation` to the one after
/// them, as `order` orders their texts.
fn compare<'h>(
    heap: &'h Heap,
    arguments: &[Value],
    relation: Relation,
    order: fn(&StringText<'h>, &StringText<'h>) -> Ordering,
) -> Result<Value, Error> {
    relation.chain(
        arguments,
        string,
        |handle| heap.string(handle),
        |a, b| Some(order(a, b)),
    )
}

/// How the case foldings of `a` and `b` order, read one character at a time
/// up to the first that differs.
fn folded_order(a: &StringText<'_>, b: &StringText<'_>) -> Ordering {
    fold_chars(a.chars()).cmp(fold_chars(b.chars()))
}

/// A new string of `map` applied to the text of the string `argument`.
fn map_text(heap: &mut Heap, argument: Value, map: fn(&str) -> String) -> Result<Value, Error> {
    let handle = string(argument)?;
    let text = map(&heap.string(handle).to_str());
    Ok(Value::String(heap.alloc_string(text)))
}

/// `string-copy` and `substring`, which are one procedure.
fn copy(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, arguments[0], &arguments[1..])?;
    let text = Text::concat(iter::once(Ok::<_, OutOfMemory>(
        heap.string(handle).slice(range),
    )))?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// `list->string`, in one walk of the list: each character goes straight
/// into the text, which widens when a wider one arrives.
fn from_list(heap: &mut Heap, _: &mut SymbolTable, a: Value) -> Result<Value, Error> {
    let mut text = Text::default();
    let mut pairs = lists::pairs(a);
    while let Some(pair) = pairs.next(heap) {
        let c = character(heap.car(pair?))?;
        text.push(
            c,
            #[cfg(test)]
            &heap.stats,
        );
    }
    text.shrink();
    Ok(Value::String(heap.alloc_text(text)))
}

/// The string procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("string?", |_, _, a| {
        Ok(Value::Bool(matches!(a, Value::String(_))))
    }),
    Builtin::variadic(
        "make-string",
        Arity::Between { min: 1, max: 2 },
        make_string,
    ),
    Builtin::variadic("string", Arity::AtLeast(0), from_characters),
    Builtin::unary("string-length", length::<StringHandle>),
    Builtin::binary("string-ref", get::<StringHandle>),
    Builtin::variadic("string=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Equal, StringText::cmp)
    }),
    Builtin::variadic("string<?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Less, StringText::cmp)
    }),
    Builtin::variadic("string>?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Greater, StringText::cmp)
    }),
    Builtin::variadic("string<=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::LessOrEqual, StringText::cmp)
    }),
    Builtin::variadic("string>=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::GreaterOrEqual, StringText::cmp)
    }),
    Builtin::variadic("string-ci=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Equal, folded_order)
    }),
    Builtin::variadic("string-ci<?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Less, folded_order)
    }),
    Builtin::variadic("string-ci>?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Greater, folded_order)
    }),
    Builtin::variadic("string-ci<=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::LessOrEqual, folded_order)
    }),
    Builtin::variadic("string-ci>=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::GreaterOrEqual, folded_order)
    }),
    Builtin::unary("string-upcase", |heap, _, a| {
        map_text(heap, a, str::to_uppercase)
    }),
    Builtin::unary("string-downcase", |heap, _, a| {
        map_text(heap, a, str::to_lowercase)
    }),
    Builtin::unary("string-foldcase", |heap, _, a| {
        map_text(heap, a, |text| fold_text(text).into_owned())
    }),
    Builtin::variadic("string-copy", Arity::Between { min: 1, max: 3 }, copy),
    Builtin::ternary("substring", |heap, symbols, a, b, c| {
        copy(heap, symbols, &[a, b, c])
    }),
    Builtin::variadic("string-append", Arity::AtLeast(0), append::<StringHandle>),
    Builtin::variadic(
        "string->list",
        Arity::Between { min: 1, max: 3 },
        to_list::<StringHandle>,
    ),
    Builtin::unary("list->string", from_list),
    Builtin::ternary("string-set!", set::<StringHandle>),
    Builtin::variadic(
        "string-fill!",
        Arity::Between { min: 2, max: 4 },
        fill::<StringHandle>,
    ),
    Builtin::variadic(
        "string-copy!",
        Arity::Between { min: 3, max: 5 },
        copy_into::<StringHandle>,
    ),
];

#[cfg(test)]
mod tests;
