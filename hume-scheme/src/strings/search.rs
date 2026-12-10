//! `string-contains` and `string-contains-right`, over the substring
//! search of [`crate::heap::StringText`].

use super::scan::Direction;
use super::substrings;
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::Heap;
use crate::value::Value;

/// `string-contains` for a forward search and `string-contains-right` for a
/// backward one: the index in the first string of the leftmost or the
/// rightmost occurrence of the second substring in the first, or `#f`.
fn contains(heap: &Heap, arguments: &[Value], direction: Direction) -> Result<Value, Error> {
    let ((haystack, start), needle) = substrings(heap, arguments)?;
    let cursor = match direction {
        Direction::Left => 0,
        Direction::Right => haystack.char_count(),
    };
    let found = haystack.searcher(needle, direction).find(cursor);
    Ok(found.map_or(Value::Bool(false), |range| {
        Value::count(start + range.start)
    }))
}

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::between("string-contains", 2, 6, |heap, arguments| {
        contains(heap, arguments, Direction::Left)
    }),
    Builtin::between("string-contains-right", 2, 6, |heap, arguments| {
        contains(heap, arguments, Direction::Right)
    }),
];
