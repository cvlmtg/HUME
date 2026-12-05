//! The prefix and suffix procedures of SRFI 152, which compare the ends of
//! two substrings.

use super::substrings;
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::{Heap, StringText};
use crate::value::Value;

/// How many characters the two substrings share from their starts.
fn prefix_length(first: StringText<'_>, second: StringText<'_>) -> usize {
    first
        .chars()
        .zip(second.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

/// How many characters the two substrings share from their ends.
fn suffix_length(first: StringText<'_>, second: StringText<'_>) -> usize {
    first
        .chars()
        .rev()
        .zip(second.chars().rev())
        .take_while(|(a, b)| a == b)
        .count()
}

/// The result of a call of `common` over the substrings of `arguments`:
/// the length it measures, and the length of the first substring.
fn compare(
    heap: &Heap,
    arguments: &[Value],
    common: fn(StringText<'_>, StringText<'_>) -> usize,
) -> Result<(usize, usize), Error> {
    let ((first, _), second) = substrings(heap, arguments)?;
    Ok((common(first, second), first.char_count()))
}

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::between("string-prefix-length", 2, 6, |heap, arguments| {
        let (common, _) = compare(heap, arguments, prefix_length)?;
        Ok(Value::count(common))
    }),
    Builtin::between("string-suffix-length", 2, 6, |heap, arguments| {
        let (common, _) = compare(heap, arguments, suffix_length)?;
        Ok(Value::count(common))
    }),
    Builtin::between("string-prefix?", 2, 6, |heap, arguments| {
        let (common, length) = compare(heap, arguments, prefix_length)?;
        Ok(Value::Bool(common == length))
    }),
    Builtin::between("string-suffix?", 2, 6, |heap, arguments| {
        let (common, length) = compare(heap, arguments, suffix_length)?;
        Ok(Value::Bool(common == length))
    }),
];
