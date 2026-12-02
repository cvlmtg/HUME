//! The procedures only bags have that read or reshape a bag without
//! locating a caller's element: `bag-unique-size`, `bag->alist`, `bag->set`,
//! `set->bag`, and `bag-product` with its linear twin.
//!
//! A set and a bag of one comparator hold their elements in tries of the
//! same shape, so `bag->set`, `set->bag` and `bag-product` keep every
//! element's hash and ask the comparator nothing. A bag is never spent, so
//! the linear twin is the procedure itself.

use super::{Kind, counts, narrow, to_alist};
use crate::builtin::{self, Builtin};
use crate::error::Error;
use crate::heap::{Entry, Heap};
use crate::value::Value;

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("bag-unique-size", |heap, bag| {
        Ok(Value::count(narrow(heap, bag, Kind::Bag)?.len(heap)))
    }),
    Builtin::unary("bag->alist", |heap, bag| to_alist(heap, bag, Kind::Bag)),
    Builtin::unary("bag->set", |heap, bag| {
        narrow(heap, bag, Kind::Bag)?.reshaped(heap, Kind::Set, |_, entry| {
            Ok(Some(Entry {
                value: Kind::Set.single(),
                ..entry
            }))
        })
    }),
    Builtin::unary("set->bag", |heap, set| {
        narrow(heap, set, Kind::Set)?.reshaped(heap, Kind::Bag, |_, entry| {
            Ok(Some(Entry {
                value: Kind::Bag.single(),
                ..entry
            }))
        })
    }),
    Builtin::binary("bag-product", product),
    Builtin::binary("bag-product!", product),
];

/// SRFI 113's `bag-product` and `bag-product!`: the bag `bag` with each
/// count multiplied by `factor`, an exact non-negative integer. An element
/// whose count is zero is dropped.
fn product(heap: &mut Heap, factor: Value, bag: Value) -> Result<Value, Error> {
    let by = i64::try_from(builtin::index(factor)?).expect("a count is a fixnum");
    narrow(heap, bag, Kind::Bag)?.reshaped(heap, Kind::Bag, |_, entry| {
        let count = counts::of(entry.value);
        match count.checked_mul(by) {
            Some(0) => Ok(None),
            Some(product) => Ok(Some(Entry {
                value: Value::Fixnum(product),
                ..entry
            })),
            None => Err(Error::exact_overflow(&[entry.value, factor])),
        }
    })
}
