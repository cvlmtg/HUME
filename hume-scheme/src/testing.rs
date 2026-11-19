//! Helpers the crate's test modules share.

use crate::heap::{PairHandle, VectorHandle};
use crate::value::Value;

/// The pair `value` names. Panics when `value` is not a pair.
pub(crate) fn as_pair(value: Value) -> PairHandle {
    let Value::Pair(pair) = value else {
        panic!("expected a pair, got {value:?}");
    };
    pair
}

/// The vector `value` names. Panics when `value` is not a vector.
pub(crate) fn as_vector(value: Value) -> VectorHandle {
    let Value::Vector(vector) = value else {
        panic!("expected a vector, got {value:?}");
    };
    vector
}

/// The integer `value` holds. Panics when `value` is not a fixnum.
pub(crate) fn as_fixnum(value: Value) -> i64 {
    let Value::Fixnum(n) = value else {
        panic!("expected a fixnum, got {value:?}");
    };
    n
}
