use crate::error::Error;
use crate::heap::{
    BagHandle, BoxHandle, BytevectorHandle, ClosureHandle, ComparatorHandle, EnvironmentHandle,
    ErrorObjectHandle, HashmapHandle, HeapRef, MappingHandle, NativeHandle, OpaqueHandle,
    PairHandle, PortHandle, PromiseHandle, RecordHandle, RecordTypeHandle, SetHandle, StringHandle,
    VectorHandle,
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
    /// A keyword object, whose name is the symbol's name. It is not a
    /// symbol, and two are `eqv?` when their names are equal.
    Keyword(Symbol),
    Pair(PairHandle),
    Vector(VectorHandle),
    /// A sequence of characters, which the heap stores one unit each.
    String(StringHandle),
    /// A sequence of bytes.
    Bytevector(BytevectorHandle),
    /// A procedure written in Rust: a builtin, one the embedder registered,
    /// a record procedure, a parameter object, or an escape procedure
    /// `call/cc` made.
    Native(NativeHandle),
    /// A procedure a `lambda` or `case-lambda` evaluation made.
    Closure(ClosureHandle),
    /// A record a record-type constructor made.
    Record(RecordHandle),
    /// A record type a `define-record-type` evaluation made.
    RecordType(RecordTypeHandle),
    /// An error object `error` or the raise of an error made.
    ErrorObject(ErrorObjectHandle),
    /// A promise `delay`, `delay-force` or `make-promise` made.
    Promise(PromiseHandle),
    /// A comparator: a type test, an equality, an ordering and a hash.
    Comparator(ComparatorHandle),
    /// A mapping: keys in the order their comparator gives, each with a
    /// value.
    Mapping(MappingHandle),
    /// A hashmap: keys that a comparator's hash function and equality find,
    /// each with a value.
    Hashmap(HashmapHandle),
    /// A set: elements that a comparator's hash function and equality find.
    Set(SetHandle),
    /// A bag: elements that a comparator's hash function and equality find,
    /// each with the number of times it occurs.
    Bag(BagHandle),
    /// An environment: what each top-level name means where code is
    /// compiled in it.
    Environment(EnvironmentHandle),
    /// A port an `open-*` procedure made, or one of the current ports.
    Port(PortHandle),
    /// A Rust value an embedder handed to Scheme.
    Opaque(OpaqueHandle),
    /// A SRFI 111 box: one location that holds one value.
    Box(BoxHandle),
}

const _: () = assert!(std::mem::size_of::<Value>() == 16);

/// A value that is a procedure, by the kind of object it is.
#[derive(Clone, Copy)]
pub(crate) enum Procedure {
    Native(NativeHandle),
    Closure(ClosureHandle),
}

impl Value {
    /// `count` as a Scheme integer.
    pub(crate) fn count(count: usize) -> Self {
        Value::Fixnum(i64::try_from(count).expect("a count fits an i64"))
    }

    /// The count [`Value::count`] made this value for. Panics on any other
    /// value: only a saved count reaches here.
    pub(crate) fn as_count(self) -> usize {
        let Value::Fixnum(count) = self else {
            unreachable!("a saved count is a fixnum");
        };
        usize::try_from(count).expect("a saved count is not negative")
    }

    /// The count or index `self` is: an exact integer that is not negative
    /// and fits a `usize`.
    pub(crate) fn index(self) -> Option<usize> {
        match self {
            Value::Fixnum(k) => usize::try_from(k).ok(),
            _ => None,
        }
    }

    /// The byte `self` is: an exact integer in 0..=255.
    pub(crate) fn byte(self) -> Option<u8> {
        match self {
            Value::Fixnum(k) => u8::try_from(k).ok(),
            _ => None,
        }
    }

    /// The procedure `self` is, or `None` when it is no procedure.
    pub(crate) fn procedure(self) -> Option<Procedure> {
        match self {
            Value::Native(native) => Some(Procedure::Native(native)),
            Value::Closure(closure) => Some(Procedure::Closure(closure)),
            _ => None,
        }
    }

    /// Whether `self` counts as true in a test. §6.3: "Of all the Scheme
    /// values, only #f counts as false in conditional expressions."
    pub(crate) fn is_true(self) -> bool {
        !matches!(self, Value::Bool(false))
    }
}

/// `value`, which must be a procedure: an argument that is called later
/// raises `not a procedure` when it is none.
pub(crate) fn procedure(value: Value) -> Result<Value, Error> {
    match value.procedure() {
        Some(_) => Ok(value),
        None => Err(Error::not_a_procedure(value)),
    }
}

/// A value's identity under `eqv?`: two values are `eqv?` when their keys
/// are equal. R7RS §6.1: `eqv?` is true when both are "#t or both #f", "the
/// same symbol", "exact numbers and are numerically equal", inexact numbers
/// that "yield the same results ... when passed as arguments to any other
/// procedure" of arithmetic, "the same character", "both the empty list",
/// or objects "that denote the same location in the store", and false for
/// values "of different types". So a flonum is keyed by its bits, which
/// tells `0.0` from `-0.0`, and an object by its handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EqvKey {
    Fixnum(i64),
    Flonum(u64),
    Char(char),
    Bool(bool),
    EmptyList,
    Unspecified,
    Eof,
    Symbol(Symbol),
    Keyword(Symbol),
    Object(HeapRef),
}

impl EqvKey {
    #[inline]
    pub(crate) fn of(value: Value) -> Self {
        match value {
            Value::Fixnum(n) => Self::Fixnum(n),
            Value::Flonum(x) => Self::Flonum(x.to_bits()),
            Value::Char(c) => Self::Char(c),
            Value::Bool(b) => Self::Bool(b),
            Value::EmptyList => Self::EmptyList,
            Value::Unspecified => Self::Unspecified,
            Value::Eof => Self::Eof,
            Value::Symbol(symbol) => Self::Symbol(symbol),
            Value::Keyword(symbol) => Self::Keyword(symbol),
            Value::Pair(_)
            | Value::Vector(_)
            | Value::String(_)
            | Value::Bytevector(_)
            | Value::Native(_)
            | Value::Closure(_)
            | Value::Record(_)
            | Value::RecordType(_)
            | Value::Opaque(_)
            | Value::ErrorObject(_)
            | Value::Promise(_)
            | Value::Comparator(_)
            | Value::Mapping(_)
            | Value::Hashmap(_)
            | Value::Set(_)
            | Value::Bag(_)
            | Value::Environment(_)
            | Value::Port(_)
            | Value::Box(_) => {
                Self::Object(HeapRef::of(value).expect("the value names a heap object"))
            }
        }
    }
}

/// Whether `a` and `b` are `eqv?`.
#[inline]
pub(crate) fn eqv(a: Value, b: Value) -> bool {
    EqvKey::of(a) == EqvKey::of(b)
}

#[cfg(test)]
mod tests;
