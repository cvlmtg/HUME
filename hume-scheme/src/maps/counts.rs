//! The arithmetic of a bag's counts: what an updater does to the number of
//! occurrences of one element.
//!
//! A bag stores each element once, with its count, a positive fixnum. An
//! updater of a bag locates an element, then [`change`] says from the count
//! the bag holds for it, if any, and the count the updater brings, what the
//! bag stores in its place. Every sum is checked, and a count that falls to
//! zero removes the element.

use super::update::Rule;
use crate::error::Error;
use crate::value::Value;

/// What an updater does to a bag at one element.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    Keep,
    Remove,
    /// The bag stores `count` for the element, which is the one the updater
    /// brought when `brought` is true and the one the bag holds otherwise.
    Store {
        brought: bool,
        count: i64,
    },
}

/// What `rule` does at an element whose count the bag holds as `held`, or
/// holds none of, when the updater brings the count `brought`. A count is a
/// non-negative integer, or for `Raise` and `Lower` any exact integer. It is
/// `None` when a count passes the fixnums.
pub(super) fn change(rule: Rule, held: Option<i64>, brought: i64) -> Option<Change> {
    let store = |brought_element: bool, count: i64| {
        if count == 0 {
            held.map_or(Change::Keep, |_| Change::Remove)
        } else {
            Change::Store {
                brought: brought_element,
                count,
            }
        }
    };
    Some(match (rule, held) {
        (Rule::Adjoin | Rule::Set | Rule::Toggle | Rule::Max, None) => store(true, brought),
        (Rule::Adjoin, Some(held)) => store(false, held.checked_add(brought)?),
        (Rule::Set, Some(held)) => store(true, held.checked_add(brought)?),
        (Rule::Replace, None) | (Rule::Delete, None) => Change::Keep,
        (Rule::Replace, Some(held)) => store(true, held),
        (Rule::Delete, Some(_)) => Change::Remove,
        (Rule::Toggle, Some(held)) => store(false, held.abs_diff(brought).try_into().ok()?),
        (Rule::Max, Some(held)) if brought > held => store(false, brought),
        (Rule::Max, Some(_)) => Change::Keep,
        (Rule::Raise, held) => shifted(held, brought, &store)?,
        (Rule::Lower, held) => shifted(held, brought.checked_neg()?, &store)?,
    })
}

/// The change of a count `held` by `delta`, which stops at zero.
fn shifted(held: Option<i64>, delta: i64, store: &impl Fn(bool, i64) -> Change) -> Option<Change> {
    let count = held.unwrap_or(0).checked_add(delta)?;
    Some(store(held.is_none(), count.max(0)))
}

/// The count a bag stores for an element, as a fixnum.
pub(super) fn of(value: Value) -> i64 {
    let Value::Fixnum(count) = value else {
        unreachable!("a bag stores a fixnum count");
    };
    count
}

/// `value` as a count an updater brings, which `alist->bag` and
/// `bag-product` take: an exact non-negative integer.
pub(super) fn counted(value: Value) -> Result<i64, Error> {
    match value {
        Value::Fixnum(count) if count >= 0 => Ok(count),
        _ => Err(Error::not_an_exact_nonnegative_integer(value)),
    }
}

/// `value` as a count `bag-increment!` and `bag-decrement!` take: an exact
/// integer.
pub(super) fn signed(value: Value) -> Result<i64, Error> {
    match value {
        Value::Fixnum(count) => Ok(count),
        _ => Err(Error::not_an_exact_integer(value)),
    }
}

#[cfg(test)]
mod tests;
