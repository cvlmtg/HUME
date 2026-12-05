//! The procedures of SRFI 152 that cut a string, or pad, splice or repeat
//! it: the takes and drops, `string-pad`, `string-replace` and
//! `string-replicate`.

use std::ops::Range;

use super::{fresh, joined, optional, string};
use crate::builtin::{Builtin, index};
use crate::chars::character;
use crate::error::Error;
use crate::heap::{Heap, StringHandle, Text};
use crate::sequence::{Bounds, range_of};
use crate::value::Value;

/// A new string of the characters `range` names in `string`, where `range`
/// is made from the count `n` and the string's length.
fn cut(
    heap: &mut Heap,
    string_argument: Value,
    n: Value,
    range: fn(usize, usize) -> Range<usize>,
) -> Result<Value, Error> {
    let handle = string(string_argument)?;
    let n_chars = index(n)?;
    let length = heap.string(handle).char_count();
    if n_chars > length {
        return Err(Error::index_out_of_range(n, string_argument));
    }
    fresh(heap, handle, range(n_chars, length))
}

/// The side of a string that `string-pad` and `string-pad-right` fill.
#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
}

/// `string-pad` and `string-pad-right`: the substring made `length`
/// characters long, by filling the side `side` or truncating the other.
fn pad(heap: &mut Heap, arguments: &[Value], side: Side) -> Result<Value, Error> {
    let (handle, range) =
        range_of::<StringHandle>(heap, arguments[0], Bounds::trailing(optional(arguments, 3)))?;
    let length = index(arguments[1])?;
    let filler = match arguments.get(2) {
        Some(&c) => character(c)?,
        None => ' ',
    };
    let kept = length.min(range.len());
    let padding = Text::repeat(filler, length - kept)
        .map_err(|_| Error::out_of_memory(Some(arguments[1])))?;
    let source = heap.string(handle);
    let text = match side {
        Side::Left => joined(&[padding.view(), source.slice(range.end - kept..range.end)]),
        Side::Right => joined(&[
            source.slice(range.start..range.start + kept),
            padding.view(),
        ]),
    }?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// `string-replace`: `string1` with its range `start1`..`end1` replaced by
/// the range `start2`..`end2` of `string2`.
fn replace(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let (first, replaced) = range_of::<StringHandle>(
        heap,
        arguments[0],
        Bounds::Within(arguments[2], arguments[3]),
    )?;
    let (second, inserted) =
        range_of::<StringHandle>(heap, arguments[1], Bounds::trailing(optional(arguments, 4)))?;
    let first = heap.string(first);
    let text = joined(&[
        first.slice(0..replaced.start),
        heap.string(second).slice(inserted),
        first.slice(replaced.end..first.char_count()),
    ])?;
    Ok(Value::String(heap.alloc_text(text)))
}

/// `string-replicate`: the characters `from` up to `to` of the substring
/// read as repeating without end in both directions.
fn replicate(
    heap: &mut Heap,
    string_argument: Value,
    from_argument: Value,
    to_argument: Value,
    bounds: Bounds,
) -> Result<Value, Error> {
    let (handle, range) = range_of::<StringHandle>(heap, string_argument, bounds)?;
    let exact = |value| match value {
        Value::Fixnum(n) => Ok(n),
        _ => Err(Error::not_an_exact_integer(value)),
    };
    let (from, to) = (exact(from_argument)?, exact(to_argument)?);
    if from > to {
        return Err(Error::replication_reversed(from_argument, to_argument));
    }
    let size = to.checked_sub(from).map(Value::Fixnum);
    let count = usize::try_from(to.abs_diff(from)).map_err(|_| Error::out_of_memory(size))?;
    if range.is_empty() {
        return if count == 0 {
            fresh(heap, handle, range)
        } else {
            Err(Error::replication_of_empty(
                string_argument,
                from_argument,
                to_argument,
            ))
        };
    }
    let length = i64::try_from(range.len()).expect("a string's length fits an i64");
    let offset = usize::try_from(from.rem_euclid(length)).expect("a remainder is not negative");
    let unit = heap.string(handle).slice(range);
    let text = Text::cycled(unit, offset, count).map_err(|_| Error::out_of_memory(size))?;
    Ok(Value::String(heap.alloc_text(text)))
}

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("string-null?", |heap, argument| {
        Ok(Value::Bool(
            heap.string(string(argument)?).char_count() == 0,
        ))
    }),
    Builtin::binary("string-take", |heap, string, n| {
        cut(heap, string, n, |n, _| 0..n)
    }),
    Builtin::binary("string-drop", |heap, string, n| {
        cut(heap, string, n, |n, length| n..length)
    }),
    Builtin::binary("string-take-right", |heap, string, n| {
        cut(heap, string, n, |n, length| length - n..length)
    }),
    Builtin::binary("string-drop-right", |heap, string, n| {
        cut(heap, string, n, |n, length| 0..length - n)
    }),
    Builtin::between("string-pad", 2, 5, |heap, arguments| {
        pad(heap, arguments, Side::Left)
    }),
    Builtin::between("string-pad-right", 2, 5, |heap, arguments| {
        pad(heap, arguments, Side::Right)
    }),
    Builtin::between("string-replace", 4, 6, replace),
    Builtin::ranged3("string-replicate", replicate),
];
