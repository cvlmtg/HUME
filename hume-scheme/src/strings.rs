//! Strings (§6.7).
//!
//! The heap stores a string one unit per character ([`Text`]), so a
//! character index is a unit index: `string-length`, `string-ref` and
//! `string-set!` take constant time, and a range of characters is a range of
//! units.
//!
//! Every non-empty string a procedure of SRFI 152 returns is newly
//! allocated, never one of its arguments. A `pred` with side effects, or
//! one that is not functional, is not signaled, as no check can find it;
//! every other case the text calls an error raises.

use std::cmp::Ordering;
use std::ops::Range;

use crate::builtin::{Builtin, index};
use crate::case::{fold_chars, fold_text};
use crate::chars::character;
use crate::code::{BinaryOp, InlineOp, Relation, UnaryOp};
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, Refused, StringHandle, StringText, Text, Writable};
use crate::lists;
use crate::sequence::{Bounds, Fillable, Indexed, append, copy_into, fill, range_of, set};
use crate::value::Value;

pub(crate) mod affix;
pub(crate) mod build;
pub(crate) mod concat;
pub(crate) mod operation;
pub(crate) mod scan;
pub(crate) mod search;
pub(crate) mod slice;
pub(crate) mod split;

/// `value` as a string, for an argument whose template is string.
pub(crate) fn string(value: Value) -> Result<StringHandle, Error> {
    match value {
        Value::String(string) => Ok(string),
        _ => Err(Error::not_a_string(value)),
    }
}

/// A new immutable string of `text`.
pub(crate) fn frozen(heap: &mut Heap, text: String) -> Value {
    let string = Value::String(heap.alloc_string(text));
    heap.freeze(string);
    string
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

    fn put(heap: &mut Heap, string: Self, k: usize, c: char) -> Result<(), Refused> {
        heap.string_put(string, k, c)
    }

    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>) {
        heap.string_copy(to, at, from, range);
    }

    fn concat(
        heap: &mut Heap,
        parts: impl Iterator<Item = Result<Self, Error>> + Clone,
    ) -> Result<Value, Error> {
        let text = Text::concat(
            heap.spare(),
            parts.map(|part| part.map(|string| heap.string(string))),
        )?;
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
pub(crate) fn text_of(heap: &Heap, values: &[Value]) -> Result<Text, Error> {
    Text::try_from_chars(heap.spare(), values.iter().map(|&value| character(value)))
}

fn make_string(heap: &mut Heap, count: Value, fill: Option<Value>) -> Result<Value, Error> {
    let k = index(count)?;
    let fill = fill.map_or(Ok(' '), character)?;
    let text = Text::repeat(heap.spare(), fill, k)
        .map_err(|OutOfMemory| Error::out_of_memory(Some(count)))?;
    Ok(Value::String(heap.alloc_text(text)))
}

fn from_characters(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let text = text_of(heap, arguments)?;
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

/// The text of `parts`, one after another.
pub(crate) fn joined(heap: &Heap, parts: &[StringText<'_>]) -> Result<Text, Error> {
    Text::concat(heap.spare(), parts.iter().copied().map(Ok::<_, Error>))
}

/// A new string of the characters `range` names in `string`.
pub(crate) fn fresh(
    heap: &mut Heap,
    string: StringHandle,
    range: Range<usize>,
) -> Result<Value, Error> {
    let text = Text::copied(heap.spare(), heap.string(string).slice(range))?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// The list of new strings of the characters each of `ranges` names in
/// `string`. The source is looked up once and every piece copied before any
/// is allocated.
pub(crate) fn fresh_list(
    heap: &mut Heap,
    string: StringHandle,
    ranges: impl IntoIterator<Item = Range<usize>>,
) -> Result<Value, Error> {
    let source = heap.string(string);
    let texts = ranges
        .into_iter()
        .map(|range| Text::copied(heap.spare(), source.slice(range)))
        .collect::<Result<Vec<_>, _>>()?;
    let strings: Vec<Value> = texts
        .into_iter()
        .map(|text| Value::String(heap.alloc_text(text)))
        .collect();
    Ok(lists::from_slice(heap, &strings))
}

/// The two substrings that the arguments `[string1 string2 start1 end1
/// start2 end2]` of a call name: the first with the index in its string
/// where it starts, and the second.
pub(crate) fn substrings<'h>(
    heap: &'h Heap,
    arguments: &[Value],
) -> Result<((StringText<'h>, usize), StringText<'h>), Error> {
    let (first, second) = Bounds::pair(arguments.get(2..).unwrap_or_default());
    let (one, span) = range_of::<StringHandle>(heap, arguments[0], first)?;
    let (other, range) = range_of::<StringHandle>(heap, arguments[1], second)?;
    Ok((
        (heap.string(one).slice(span.clone()), span.start),
        heap.string(other).slice(range),
    ))
}

/// How `string-join` and `string-split` read their delimiter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grammar {
    Infix,
    StrictInfix,
    Prefix,
    Suffix,
}

impl Grammar {
    /// The grammar `argument` names, or `infix` when the call has none.
    pub(crate) fn of(heap: &Heap, argument: Option<&Value>) -> Result<Self, Error> {
        let Some(&value) = argument else {
            return Ok(Self::Infix);
        };
        let Value::Symbol(symbol) = value else {
            return Err(Error::invalid_grammar(value));
        };
        match heap.symbol_name(symbol) {
            "infix" => Ok(Self::Infix),
            "strict-infix" => Ok(Self::StrictInfix),
            "prefix" => Ok(Self::Prefix),
            "suffix" => Ok(Self::Suffix),
            _ => Err(Error::invalid_grammar(value)),
        }
    }
}

/// `string-copy` and `substring`, which are one procedure.
fn copy(heap: &mut Heap, string: Value, bounds: Bounds) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, string, bounds)?;
    fresh(heap, handle, range)
}

/// `string->list`.
fn to_list(heap: &mut Heap, a: Value, bounds: Bounds) -> Result<Value, Error> {
    let (string, range) = range_of::<StringHandle>(heap, a, bounds)?;
    Ok(heap.string_to_list(string, range))
}

/// `list->string`, in one walk of the list: each character goes straight
/// into the text, which widens when a wider one arrives.
fn from_list(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let mut text = Text::default();
    let mut pairs = lists::pairs(a);
    while let Some(pair) = pairs.next(heap) {
        let c = character(heap.car(pair?))?;
        text.push(c);
    }
    text.shrink();
    Ok(Value::String(heap.alloc_text(text)))
}

/// `string=?`.
pub(crate) const STRING_EQUAL: Builtin = Builtin::chained("string=?", |heap, arguments| {
    compare(heap, arguments, Relation::Equal, StringText::cmp)
});

/// `string-ci=?`.
pub(crate) const STRING_CI_EQUAL: Builtin = Builtin::chained("string-ci=?", |heap, arguments| {
    compare(heap, arguments, Relation::Equal, folded_order)
});

/// The string procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("string?", |_, a| {
        Ok(Value::Bool(matches!(a, Value::String(_))))
    }),
    Builtin::unary_optional("make-string", make_string),
    Builtin::rest("string", from_characters),
    Builtin::op("string-length", InlineOp::Unary(UnaryOp::StringLength)),
    Builtin::op("string-ref", InlineOp::Binary(BinaryOp::StringRef)),
    STRING_EQUAL,
    Builtin::chained("string<?", |heap, arguments| {
        compare(heap, arguments, Relation::Less, StringText::cmp)
    }),
    Builtin::chained("string>?", |heap, arguments| {
        compare(heap, arguments, Relation::Greater, StringText::cmp)
    }),
    Builtin::chained("string<=?", |heap, arguments| {
        compare(heap, arguments, Relation::LessOrEqual, StringText::cmp)
    }),
    Builtin::chained("string>=?", |heap, arguments| {
        compare(heap, arguments, Relation::GreaterOrEqual, StringText::cmp)
    }),
    STRING_CI_EQUAL,
    Builtin::chained("string-ci<?", |heap, arguments| {
        compare(heap, arguments, Relation::Less, folded_order)
    }),
    Builtin::chained("string-ci>?", |heap, arguments| {
        compare(heap, arguments, Relation::Greater, folded_order)
    }),
    Builtin::chained("string-ci<=?", |heap, arguments| {
        compare(heap, arguments, Relation::LessOrEqual, folded_order)
    }),
    Builtin::chained("string-ci>=?", |heap, arguments| {
        compare(heap, arguments, Relation::GreaterOrEqual, folded_order)
    }),
    Builtin::unary("string-upcase", |heap, a| {
        map_text(heap, a, str::to_uppercase)
    }),
    Builtin::unary("string-downcase", |heap, a| {
        map_text(heap, a, str::to_lowercase)
    }),
    Builtin::unary("string-foldcase", |heap, a| {
        map_text(heap, a, |text| fold_text(text).into_owned())
    }),
    Builtin::ranged1("string-copy", copy),
    Builtin::ternary("substring", |heap, a, b, c| {
        copy(heap, a, Bounds::Within(b, c))
    }),
    Builtin::rest("string-append", append::<StringHandle>),
    Builtin::ranged1("string->list", to_list),
    Builtin::unary("list->string", from_list),
    Builtin::ternary("string-set!", set::<StringHandle>),
    Builtin::ranged2("string-fill!", fill::<StringHandle>),
    Builtin::ranged3("string-copy!", copy_into::<StringHandle>),
];

#[cfg(test)]
mod tests;
