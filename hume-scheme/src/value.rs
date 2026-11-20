use crate::heap::{
    BytevectorHandle, ClosureHandle, NativeHandle, PairHandle, StringHandle, VectorHandle,
};
use crate::symbol::Symbol;

/// A Scheme value: an immediate, or a handle to an object in a
/// [`Heap`](crate::Heap).
///
/// A value is 16 bytes: a tag and a payload of at most 12 bytes. The variant
/// names the object kind, so a type test reads the tag and never the heap.
/// `Value` has no equality: `f64`'s `==` is neither `eq?` nor `eqv?`, and a
/// derived one would be taken for either.
#[derive(Debug, Clone, Copy)]
pub enum Value {
    /// An exact integer.
    Fixnum(i64),
    /// An inexact real.
    Flonum(f64),
    /// A Unicode scalar value.
    Char(char),
    Bool(bool),
    EmptyList,
    /// The value of an expression whose value R7RS leaves unspecified.
    Unspecified,
    /// The end-of-file object.
    Eof,
    Symbol(Symbol),
    Pair(PairHandle),
    Vector(VectorHandle),
    /// Text stored as UTF-8.
    String(StringHandle),
    /// A sequence of bytes.
    Bytevector(BytevectorHandle),
    /// A procedure the embedder registered.
    Native(NativeHandle),
    /// A procedure a `lambda` or `case-lambda` evaluation made.
    Closure(ClosureHandle),
}

#[cfg(test)]
mod tests;
