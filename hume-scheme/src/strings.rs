//! Strings (§6.7).
//!
//! The heap stores a string one unit per character ([`Text`]), so a
//! character index is a unit index: `string-length`, `string-ref` and
//! `string-set!` take constant time, and a range of characters is a range of
//! units.

use std::cmp::Ordering;
use std::iter;
use std::ops::Range;

use crate::builtin::{
    Builtin, Indexed, copy_into, element, element_index, index, index_range, range_of,
};
use crate::case::{fold_case, fold_chars};
use crate::chars::character;
use crate::code::{Arity, Relation};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, StringHandle, StringText, Text};
use crate::lists;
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
    fn narrow(value: Value) -> Result<Self, Error> {
        string(value)
    }

    fn value(self) -> Value {
        Value::String(self)
    }

    fn length(self, heap: &Heap) -> usize {
        heap.string(self).char_count()
    }

    fn get(self, heap: &Heap, k: usize) -> Option<Value> {
        let text = heap.string(self);
        (k < text.char_count()).then(|| Value::Char(text.char_at(k)))
    }

    fn copy(heap: &mut Heap, to: Self, at: usize, from: Self, range: Range<usize>) {
        heap.string_copy(to, at, from, range);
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

fn length(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::count(
        heap.string(string(arguments[0])?).char_count(),
    ))
}

fn string_ref(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    element(heap, string(arguments[0])?, arguments[1])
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
    let text = Text::concat(iter::once(heap.string(handle).slice(range)))
        .map_err(|OutOfMemory| Error::out_of_memory(None))?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn append(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    for &argument in arguments {
        string(argument)?;
    }
    let texts = arguments.iter().map(|&argument| {
        let Value::String(handle) = argument else {
            unreachable!("every value was narrowed to a string");
        };
        heap.string(handle)
    });
    let text = Text::concat(texts).map_err(|OutOfMemory| Error::out_of_memory(None))?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn to_list(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, arguments[0], &arguments[1..])?;
    Ok(lists::from_fn(heap, range, |heap, k| {
        Value::Char(heap.string(handle).char_at(k))
    }))
}

fn string_set(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handle = string(arguments[0])?;
    let k = element_index(heap, handle, arguments[1])?;
    let c = character(arguments[2])?;
    heap.check_writable(arguments[0])?;
    heap.string_write(handle, k, iter::once(c));
    Ok(Value::Unspecified)
}

fn fill(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let handle = string(arguments[0])?;
    let fill = character(arguments[1])?;
    let range = index_range(heap, handle, &arguments[2..])?;
    heap.check_writable(arguments[0])?;
    heap.string_write(handle, range.start, iter::repeat_n(fill, range.len()));
    Ok(Value::Unspecified)
}

/// `list->string`, in one walk of the list: each character goes straight
/// into the text, which widens when a wider one arrives.
fn from_list(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    let mut text = Text::Ascii(String::new());
    let mut pairs = lists::pairs(arguments[0]);
    while let Some(pair) = pairs.next(heap) {
        let c = character(heap.car(pair?))?;
        #[cfg(test)]
        let before = text.shape();
        text.push(c);
        #[cfg(test)]
        text.count_widening(before, &heap.widen_steps);
    }
    text.shrink();
    Ok(Value::String(heap.alloc_text(text)))
}

/// The string procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::native("string?", Arity::Exactly(1), |_, _, arguments| {
        Ok(Value::Bool(matches!(arguments[0], Value::String(_))))
    }),
    Builtin::native(
        "make-string",
        Arity::Between { min: 1, max: 2 },
        make_string,
    ),
    Builtin::native("string", Arity::AtLeast(0), from_characters),
    Builtin::native("string-length", Arity::Exactly(1), length),
    Builtin::native("string-ref", Arity::Exactly(2), string_ref),
    Builtin::native("string=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Equal, StringText::cmp)
    }),
    Builtin::native("string<?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Less, StringText::cmp)
    }),
    Builtin::native("string>?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Greater, StringText::cmp)
    }),
    Builtin::native("string<=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::LessOrEqual, StringText::cmp)
    }),
    Builtin::native("string>=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::GreaterOrEqual, StringText::cmp)
    }),
    Builtin::native("string-ci=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Equal, folded_order)
    }),
    Builtin::native("string-ci<?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Less, folded_order)
    }),
    Builtin::native("string-ci>?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::Greater, folded_order)
    }),
    Builtin::native("string-ci<=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::LessOrEqual, folded_order)
    }),
    Builtin::native("string-ci>=?", Arity::AtLeast(2), |heap, _, arguments| {
        compare(heap, arguments, Relation::GreaterOrEqual, folded_order)
    }),
    Builtin::native("string-upcase", Arity::Exactly(1), |heap, _, arguments| {
        map_text(heap, arguments[0], str::to_uppercase)
    }),
    Builtin::native(
        "string-downcase",
        Arity::Exactly(1),
        |heap, _, arguments| map_text(heap, arguments[0], str::to_lowercase),
    ),
    Builtin::native(
        "string-foldcase",
        Arity::Exactly(1),
        |heap, _, arguments| map_text(heap, arguments[0], |text| fold_case(text).into_owned()),
    ),
    Builtin::native("string-copy", Arity::Between { min: 1, max: 3 }, copy),
    Builtin::native("substring", Arity::Exactly(3), copy),
    Builtin::native("string-append", Arity::AtLeast(0), append),
    Builtin::native("string->list", Arity::Between { min: 1, max: 3 }, to_list),
    Builtin::native("list->string", Arity::Exactly(1), from_list),
    Builtin::native("string-set!", Arity::Exactly(3), string_set),
    Builtin::native("string-fill!", Arity::Between { min: 2, max: 4 }, fill),
    Builtin::native(
        "string-copy!",
        Arity::Between { min: 3, max: 5 },
        copy_into::<StringHandle>,
    ),
];

#[cfg(test)]
mod tests;
