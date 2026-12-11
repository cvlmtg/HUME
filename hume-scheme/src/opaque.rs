//! Opaque values: Rust values an embedder hands to Scheme, which Scheme
//! keeps, compares, hashes and prints but cannot look inside.

use std::any::Any;
use std::hash::{Hash, Hasher};

use rustc_hash::FxHasher;

/// A Rust type whose values an embedder hands to Scheme as opaque values,
/// with [`Heap::alloc_opaque`](crate::Heap::alloc_opaque), and reads back
/// with [`Heap::opaque`](crate::Heap::opaque).
///
/// `eqv?` and `eq?` take an opaque value for itself alone. `equal?` takes two
/// for equal when they are of one type and `Eq` says so, and `default-hash`
/// hashes one by `Hash`, through a hasher that gives the same hash in every
/// run, so a hashed collection finds a key by an equal value. The default
/// comparator orders two opaque values only through a registered comparator
/// that accepts them, and raises for two that none does: an order by
/// identity would contradict their equality. An opaque value holds no
/// Scheme value: a [`Value`](crate::Value) in it would be freed by the next
/// collection, as the collector does not look inside it. One made between
/// runs, for an argument of a later call, is built with
/// [`Interpreter::make_rooted`](crate::Interpreter::make_rooted).
pub trait Opaque: Any + Eq + Hash {
    /// Appends the text `write` and `display` print for the value, such as
    /// `#<pane 1>`.
    fn write(&self, out: &mut String);
}

/// An [`Opaque`] value of a type the heap does not know.
pub(crate) trait ErasedOpaque: Any {
    fn write(&self, out: &mut String);

    /// Whether `other` is of the value's own type and equal to it.
    fn equal(&self, other: &dyn ErasedOpaque) -> bool;

    /// The value's hash, a function of its content alone, the same in every
    /// run.
    fn hash(&self) -> u64;
}

impl<T: Opaque> ErasedOpaque for T {
    fn write(&self, out: &mut String) {
        Opaque::write(self, out);
    }

    fn equal(&self, other: &dyn ErasedOpaque) -> bool {
        (other as &dyn Any).downcast_ref::<T>() == Some(self)
    }

    fn hash(&self) -> u64 {
        let mut hasher = FxHasher::default();
        Hash::hash(self, &mut hasher);
        hasher.finish()
    }
}

/// The slot of an opaque value.
pub(crate) struct OpaqueSlot(pub(crate) Box<dyn ErasedOpaque>);
