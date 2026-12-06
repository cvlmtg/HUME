//! What strings, vectors and bytevectors share: the procedures each kind
//! names alike, written once for every [`Indexed`] kind, and the narrowing of
//! an index or a range of one. Also [`pairwise`], which reads the arguments
//! of a variadic predicate as a sequence of keys.

use std::cmp::Ordering;
use std::ops::Range;

use crate::builtin::index;
use crate::code::Relation;
use crate::error::Error;
use crate::heap::{Freezable, Heap, Pooled, Refused, Writable};
use crate::value::Value;

/// A string, vector or bytevector: an object whose elements the indices
/// below its length name.
pub(crate) trait Indexed: Freezable {
    /// What a write stores in one element.
    type Element: Copy;

    /// `value` as this kind of object, for an argument whose template names
    /// the kind.
    fn narrow(value: Value) -> Result<Self, Error>;

    /// `value` as an element, for an argument whose template names the
    /// kind's element.
    fn narrow_element(value: Value) -> Result<Self::Element, Error>;

    /// The number of elements.
    fn length(self, heap: &Heap) -> usize;

    /// Element `k`, or `None` when `k` is not below the length.
    fn get(self, heap: &Heap, k: usize) -> Option<Value>;

    /// Replaces element `k` for a program, in one access of the object:
    /// refuses a `k` that is not below the length, then a literal constant.
    fn put(heap: &mut Heap, object: Self, k: usize, element: Self::Element) -> Result<(), Refused>;

    /// Copies the elements `range` of `from` to those of `to` from `at`, as
    /// they were before the copy when the two are one object. Panics when
    /// either range runs past its object's end.
    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>);

    /// A new object of the elements of `parts` in order, as a value. Raises
    /// the first part's error before any storage is asked for, then
    /// out of memory when the elements' count passes `usize` or their
    /// storage cannot be had.
    fn concat(
        heap: &mut Heap,
        parts: impl Iterator<Item = Result<Self, Error>> + Clone,
    ) -> Result<Value, Error>;
}

/// A string or a vector: an [`Indexed`] object a program can fill.
pub(crate) trait Fillable: Indexed {
    /// Stores `element` in the elements `range`. Panics when `range` runs
    /// past the end.
    fn fill(heap: &mut Heap, object: Writable<Self>, range: Range<usize>, element: Self::Element);
}

/// A vector or a bytevector: an [`Indexed`] object that stores its elements
/// as a slice.
pub(crate) trait Sliced: Indexed<Element: Pooled> {
    fn elements(self, heap: &Heap) -> &[Self::Element];

    /// A new object of `elements`, as a value.
    fn alloc(heap: &mut Heap, elements: Box<[Self::Element]>) -> Value;
}

/// `string-length`, `vector-length` and `bytevector-length`.
pub(crate) fn length<S: Indexed>(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::count(S::narrow(a)?.length(heap)))
}

/// `string-ref`, `vector-ref` and `bytevector-u8-ref`.
pub(crate) fn get<S: Indexed>(heap: &mut Heap, a: Value, k: Value) -> Result<Value, Error> {
    let object = S::narrow(a)?;
    object
        .get(heap, index(k)?)
        .ok_or_else(|| Error::index_out_of_range(k, object.value()))
}

/// `string-set!`, `vector-set!` and `bytevector-u8-set!`. "(vector-set!
/// '#(0 1 2) 1 "doe") ⟹ error ; constant vector": a literal constant raises
/// once the index and the element are checked.
pub(crate) fn set<S: Indexed>(
    heap: &mut Heap,
    a: Value,
    b: Value,
    c: Value,
) -> Result<Value, Error> {
    let object = S::narrow(a)?;
    let k = index(b)?;
    let past_end = || Error::index_out_of_range(b, object.value());
    let element = match S::narrow_element(c) {
        Ok(element) => element,
        Err(_) if k >= object.length(heap) => return Err(past_end()),
        Err(error) => return Err(error),
    };
    match S::put(heap, object, k, element) {
        Ok(()) => Ok(Value::Unspecified),
        Err(Refused::PastEnd) => Err(past_end()),
        Err(Refused::Immutable) => Err(Error::immutable_object(object.value())),
    }
}

/// `string-fill!` and `vector-fill!`.
pub(crate) fn fill<S: Fillable>(
    heap: &mut Heap,
    a: Value,
    fill: Value,
    bounds: Bounds,
) -> Result<Value, Error> {
    let object = S::narrow(a)?;
    let element = S::narrow_element(fill)?;
    let range = index_range(heap, object, bounds)?;
    let object = heap.writable(object)?;
    S::fill(heap, object, range, element);
    Ok(Value::Unspecified)
}

/// `string-copy!`, `vector-copy!` and `bytevector-copy!`. "It is an error if
/// at is less than zero or greater than the length of to. It is also an
/// error if (- (vector-length to) at) is less than (- end start)." An
/// overlapping copy within one object takes place "as if the source is first
/// copied into a temporary vector and then into the destination", which
/// [`Indexed::copy`] does without one.
pub(crate) fn copy_into<S: Indexed>(
    heap: &mut Heap,
    to_value: Value,
    at_value: Value,
    from: Value,
    bounds: Bounds,
) -> Result<Value, Error> {
    let to = S::narrow(to_value)?;
    let out_of_range = || Error::index_out_of_range(at_value, to_value);
    // `at` may be the length itself. It is narrowed before the source
    // arguments, so an `at` past the end is reported before them.
    let at = index(at_value)?;
    let room = to.length(heap).checked_sub(at).ok_or_else(out_of_range)?;
    let (from, source) = range_of::<S>(heap, from, bounds)?;
    if room < source.len() {
        return Err(out_of_range());
    }
    let to = heap.writable(to)?;
    S::copy(heap, to, at, from, source);
    Ok(Value::Unspecified)
}

/// `vector-copy` and `bytevector-copy`: the elements of the range, in a new
/// object.
pub(crate) fn copy<S: Sliced>(heap: &mut Heap, a: Value, bounds: Bounds) -> Result<Value, Error> {
    let (object, range) = range_of::<S>(heap, a, bounds)?;
    let elements = heap.spare().copied(&object.elements(heap)[range]);
    Ok(S::alloc(heap, elements))
}

/// `string-append`, `vector-append` and `bytevector-append`: the elements of
/// every argument in order, in a new object. The first argument outside the
/// template raises, before any storage is asked for.
pub(crate) fn append<S: Indexed>(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    S::concat(heap, arguments.iter().map(|&argument| S::narrow(argument)))
}

/// The optional `start` and `end` a procedure takes after the object whose
/// elements they name (§1.3.3), as a call passed them.
#[derive(Clone, Copy)]
pub(crate) enum Bounds {
    Whole,
    From(Value),
    Within(Value, Value),
}

impl Bounds {
    /// The bounds the trailing optional arguments of a call name: none,
    /// `start`, or `start` and `end`.
    pub(crate) fn trailing(optional: &[Value]) -> Self {
        match *optional {
            [] => Self::Whole,
            [start] => Self::From(start),
            [start, end] => Self::Within(start, end),
            _ => unreachable!("a procedure with optional bounds takes at most two"),
        }
    }

    /// The bounds the arguments of a call from the one at `from` on name,
    /// as [`Bounds::trailing`]: none when the call has fewer arguments.
    pub(crate) fn after(arguments: &[Value], from: usize) -> Self {
        Self::trailing(arguments.get(from..).unwrap_or_default())
    }

    /// The bounds of two sequences whose optional `start` and `end` follow
    /// one another in `optional`: the first sequence's, then the second's.
    pub(crate) fn pair(optional: &[Value]) -> (Self, Self) {
        let (first, second) = optional.split_at(optional.len().min(2));
        (Self::trailing(first), Self::trailing(second))
    }

    fn start(self) -> Option<Value> {
        match self {
            Self::Whole => None,
            Self::From(start) | Self::Within(start, _) => Some(start),
        }
    }

    fn end(self) -> Option<Value> {
        match self {
            Self::Whole | Self::From(_) => None,
            Self::Within(_, end) => Some(end),
        }
    }
}

/// The elements of `object` that `bounds` name: `start` then `end`, which
/// default to 0 and to the length. Each is narrowed in that order, then
/// `end` is checked against the length and `start` against `end`.
pub(crate) fn index_range(
    heap: &Heap,
    object: impl Indexed,
    bounds: Bounds,
) -> Result<Range<usize>, Error> {
    let length = object.length(heap);
    let narrow = |argument: Option<Value>, default| match argument {
        Some(value) => Ok::<_, Error>((value, index(value)?)),
        None => Ok(default),
    };
    let (start_value, start) = narrow(bounds.start(), (Value::Fixnum(0), 0))?;
    let (end_value, end) = narrow(bounds.end(), (Value::count(length), length))?;
    let out_of_range = |value| Error::index_out_of_range(value, object.value());
    if end > length {
        return Err(out_of_range(end_value));
    }
    if start > end {
        return Err(out_of_range(start_value));
    }
    Ok(start..end)
}

/// The object `argument` is, as an `S`, with the elements of it that
/// `bounds` name by [`index_range`].
pub(crate) fn range_of<S: Indexed>(
    heap: &Heap,
    argument: Value,
    bounds: Bounds,
) -> Result<(S, Range<usize>), Error> {
    let object = S::narrow(argument)?;
    Ok((object, index_range(heap, object, bounds)?))
}

/// Whether `holds` is true of the keys of each two adjacent arguments, which
/// `narrow` takes to the template's type and `key` to what `holds` compares.
/// Every argument is narrowed before the answer is known, so one outside the
/// template raises even where an earlier pair decides the result. A key is
/// computed once, and none after the first pair that fails.
pub(crate) fn pairwise<T, K>(
    arguments: &[Value],
    narrow: impl Fn(Value) -> Result<T, Error>,
    key: impl Fn(T) -> K,
    holds: impl Fn(&K, &K) -> bool,
) -> Result<Value, Error> {
    let mut previous = None;
    let mut all_hold = true;
    for &argument in arguments {
        let argument = narrow(argument)?;
        if !all_hold {
            continue;
        }
        let current = key(argument);
        all_hold = previous
            .as_ref()
            .is_none_or(|previous| holds(previous, &current));
        previous = Some(current);
    }
    Ok(Value::Bool(all_hold))
}

impl Relation {
    /// Whether the keys of each two adjacent arguments stand in this
    /// relation, as `order` orders them, by [`pairwise`]. Keys that `order`
    /// leaves unordered stand in no relation.
    pub(crate) fn chain<T, K>(
        self,
        arguments: &[Value],
        narrow: impl Fn(Value) -> Result<T, Error>,
        key: impl Fn(T) -> K,
        order: impl Fn(&K, &K) -> Option<Ordering>,
    ) -> Result<Value, Error> {
        pairwise(arguments, narrow, key, |a, b| {
            order(a, b).is_some_and(|ordering| self.admits(ordering))
        })
    }
}
