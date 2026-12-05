//! The procedures of SRFI 152 that cut a string into a list of strings:
//! `string-split` and `string-segment`.

use std::ops::Range;

use super::search::{Direction, Matcher};
use super::{Grammar, fresh, optional, string};
use crate::builtin::{Builtin, index};
use crate::error::Error;
use crate::heap::{Heap, StringHandle, StringText};
use crate::lists;
use crate::sequence::{Bounds, range_of};
use crate::value::Value;

/// `string-segment`: pieces of `k` characters, the last one shorter when
/// `k` does not divide the length.
fn segment(heap: &mut Heap, argument: Value, k: Value) -> Result<Value, Error> {
    let handle = string(argument)?;
    let size = index(k)?;
    if size == 0 {
        return Err(Error::zero_segment_length(k));
    }
    let length = heap.string(handle).char_count();
    let mut pieces = Vec::with_capacity(length.div_ceil(size));
    for start in (0..length).step_by(size) {
        pieces.push(fresh(
            heap,
            handle,
            start..start.saturating_add(size).min(length),
        )?);
    }
    Ok(lists::from_slice(heap, &pieces))
}

/// The limit of `string-split`: how many splits it may make, or `None` for
/// as many as there are delimiters.
fn limit(argument: Option<&Value>) -> Result<Option<usize>, Error> {
    match argument {
        None | Some(Value::Bool(false)) => Ok(None),
        Some(&value) => match value {
            Value::Fixnum(n) => usize::try_from(n)
                .map(Some)
                .map_err(|_| Error::invalid_limit(value)),
            _ => Err(Error::invalid_limit(value)),
        },
    }
}

/// The ranges of `text`, which starts at `offset` in its string, between
/// its first `limit` occurrences of `delimiter` that do not overlap, and
/// the last range after them.
fn pieces(
    text: StringText<'_>,
    delimiter: StringText<'_>,
    offset: usize,
    limit: Option<usize>,
    #[cfg(test)] stats: &crate::heap::HeapStats,
) -> Vec<Range<usize>> {
    let length = text.char_count();
    let width = delimiter.char_count();
    let mut ranges = Vec::new();
    let mut start = 0;
    if width == 0 {
        for _ in 0..limit.unwrap_or(usize::MAX).min(length.saturating_sub(1)) {
            ranges.push(offset + start..offset + start + 1);
            start += 1;
        }
    } else {
        let matcher = Matcher::new(
            delimiter,
            Direction::Forward,
            #[cfg(test)]
            stats,
        );
        while limit.is_none_or(|limit| ranges.len() < limit) {
            let Some(found) = matcher.find(
                text,
                start,
                #[cfg(test)]
                stats,
            ) else {
                break;
            };
            ranges.push(offset + start..offset + found.start);
            start = found.end;
        }
    }
    ranges.push(offset + start..offset + length);
    ranges
}

/// `string-split`.
fn split(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, range) =
        range_of::<StringHandle>(heap, arguments[0], Bounds::trailing(optional(arguments, 4)))?;
    let delimiter = string(arguments[1])?;
    let grammar = Grammar::of(heap, arguments.get(2))?;
    let limit = limit(arguments.get(3))?;
    if range.is_empty() {
        return if grammar == Grammar::StrictInfix {
            Err(Error::empty_strict_infix(arguments[0]))
        } else {
            Ok(Value::EmptyList)
        };
    }
    let mut ranges = pieces(
        heap.string(handle).slice(range.clone()),
        heap.string(delimiter),
        range.start,
        limit,
        #[cfg(test)]
        &heap.stats,
    );
    match grammar {
        Grammar::Prefix if ranges[0].is_empty() => {
            ranges.remove(0);
        }
        Grammar::Suffix if ranges.last().is_some_and(Range::is_empty) => {
            ranges.pop();
        }
        _ => {}
    }
    let strings = ranges
        .into_iter()
        .map(|piece| fresh(heap, handle, piece))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(lists::from_slice(heap, &strings))
}

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::binary("string-segment", segment),
    Builtin::between("string-split", 2, 6, split),
];
