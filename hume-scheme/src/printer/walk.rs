//! The order a print visits the parts of a value in: the value itself; then
//! for an entered pair its car, then its cdr; for an entered vector its
//! elements in index order. Both passes of a print follow this one walk.
//!
//! The walk keeps its open containers on a frame stack, so a value nested
//! to any depth walks in constant Rust stack. It knows nothing about labels
//! or text: the driver decides which containers to enter.
//!
//! Which values are containers is decided once, by [`Datum::of`], the
//! printer's one match on [`Value`] outside its tests. The rest of the
//! printer reads a value's kind through [`Container`] and [`Leaf`], so a new
//! [`Value`] variant fails to compile here and then wherever its kind is
//! handled.

use std::iter;

use crate::heap::{
    BytevectorHandle, ClosureHandle, ErrorObjectHandle, Heap, HeapRef, NativeHandle, PairHandle,
    RecordHandle, RecordTypeHandle, StringHandle, VectorHandle,
};
use crate::symbol::Symbol;
use crate::value::Value;

/// A value as the walk sees it: a container it can enter, or a leaf.
#[derive(Clone, Copy)]
pub(super) enum Datum {
    Container(Container),
    Leaf(Leaf),
}

/// A value that holds other values.
#[derive(Clone, Copy)]
pub(super) enum Container {
    Pair(PairHandle),
    Vector(VectorHandle),
}

/// A value the walk never enters.
#[derive(Clone, Copy)]
pub(super) enum Leaf {
    Fixnum(i64),
    Flonum(f64),
    Char(char),
    Bool(bool),
    EmptyList,
    Unspecified,
    Eof,
    Symbol(Symbol),
    String(StringHandle),
    Bytevector(BytevectorHandle),
    Native(NativeHandle),
    Closure(ClosureHandle),
    Record(RecordHandle),
    RecordType(RecordTypeHandle),
    ErrorObject(ErrorObjectHandle),
    Promise,
    Environment,
    Port,
}

impl Datum {
    fn of(value: Value) -> Self {
        match value {
            Value::Pair(pair) => Self::Container(Container::Pair(pair)),
            Value::Vector(vector) => Self::Container(Container::Vector(vector)),
            Value::Fixnum(n) => Self::Leaf(Leaf::Fixnum(n)),
            Value::Flonum(x) => Self::Leaf(Leaf::Flonum(x)),
            Value::Char(c) => Self::Leaf(Leaf::Char(c)),
            Value::Bool(b) => Self::Leaf(Leaf::Bool(b)),
            Value::EmptyList => Self::Leaf(Leaf::EmptyList),
            Value::Unspecified => Self::Leaf(Leaf::Unspecified),
            Value::Eof => Self::Leaf(Leaf::Eof),
            Value::Symbol(symbol) => Self::Leaf(Leaf::Symbol(symbol)),
            Value::String(string) => Self::Leaf(Leaf::String(string)),
            Value::Bytevector(bytevector) => Self::Leaf(Leaf::Bytevector(bytevector)),
            Value::Native(native) => Self::Leaf(Leaf::Native(native)),
            Value::Closure(closure) => Self::Leaf(Leaf::Closure(closure)),
            Value::Record(record) => Self::Leaf(Leaf::Record(record)),
            Value::RecordType(record_type) => Self::Leaf(Leaf::RecordType(record_type)),
            Value::ErrorObject(error_object) => Self::Leaf(Leaf::ErrorObject(error_object)),
            Value::Promise(_) => Self::Leaf(Leaf::Promise),
            Value::Environment(_) => Self::Leaf(Leaf::Environment),
            Value::Port(_) => Self::Leaf(Leaf::Port),
        }
    }
}

impl From<Container> for HeapRef {
    fn from(container: Container) -> Self {
        match container {
            Container::Pair(pair) => pair.into(),
            Container::Vector(vector) => vector.into(),
        }
    }
}

/// Where a datum sits in the container it was read from.
#[derive(Clone, Copy)]
pub(super) enum Position {
    /// A datum with nothing before it: the root, or the first element of a
    /// list or vector.
    First,
    /// An element after the first.
    Later,
    /// The cdr of the pair a list frame is at, `()` included.
    Tail,
}

/// What the walk visits next.
pub(super) enum Step {
    Datum(Datum, Position),
    /// An entered container has no datum left.
    Leave(Left),
}

/// The container a frame was opened for, as its frame leaves.
pub(super) enum Left {
    /// A list, with every pair its frame continued to.
    List(Spine),
    Vector(VectorHandle),
}

/// The pairs whose cars a list frame yielded: the pair it was opened for,
/// then each tail it continued to.
pub(super) struct Spine {
    first: PairHandle,
    last: PairHandle,
}

impl Spine {
    /// The pairs of the spine, from the first to the last.
    pub(super) fn pairs(self, heap: &Heap) -> impl Iterator<Item = PairHandle> {
        let Self { first, last } = self;
        iter::successors(Some(first), move |&pair| {
            (pair != last).then(|| match heap.cdr(pair) {
                Value::Pair(next) => next,
                _ => unreachable!("a list frame continues only to a pair"),
            })
        })
    }
}

/// The next datum of a pair frame.
#[derive(Clone, Copy)]
enum Slot {
    /// The car, and whether it is the list's first element.
    Car {
        first: bool,
    },
    Cdr,
    /// Both yielded: the frame leaves next, unless it continues.
    Done,
}

enum Frame {
    List {
        /// The pair the frame was opened for.
        opened: PairHandle,
        /// The pair whose car and cdr the frame yields.
        at: PairHandle,
        next: Slot,
    },
    Vector {
        vector: VectorHandle,
        next: usize,
    },
}

pub(super) struct Walk {
    /// The value to yield first, until it is yielded.
    root: Option<Value>,
    frames: Vec<Frame>,
}

impl Walk {
    pub(super) fn new(root: Value) -> Self {
        Self {
            root: Some(root),
            frames: Vec::new(),
        }
    }

    pub(super) fn next(&mut self, heap: &Heap) -> Option<Step> {
        if let Some(root) = self.root.take() {
            return Some(Step::Datum(Datum::of(root), Position::First));
        }
        let (datum, position) = match self.frames.last_mut()? {
            Frame::List { opened, at, next } => match *next {
                Slot::Car { first } => {
                    *next = Slot::Cdr;
                    let position = if first {
                        Position::First
                    } else {
                        Position::Later
                    };
                    (heap.car(*at), position)
                }
                Slot::Cdr => {
                    *next = Slot::Done;
                    (heap.cdr(*at), Position::Tail)
                }
                Slot::Done => {
                    let spine = Spine {
                        first: *opened,
                        last: *at,
                    };
                    self.frames.pop();
                    return Some(Step::Leave(Left::List(spine)));
                }
            },
            Frame::Vector { vector, next } => match heap.vector(*vector).get(*next) {
                Some(&element) => {
                    let position = if *next == 0 {
                        Position::First
                    } else {
                        Position::Later
                    };
                    *next += 1;
                    (element, position)
                }
                None => {
                    let vector = *vector;
                    self.frames.pop();
                    return Some(Step::Leave(Left::Vector(vector)));
                }
            },
        };
        Some(Step::Datum(Datum::of(datum), position))
    }

    /// Opens a frame for `container`, which the walk has just yielded: its
    /// contents come next, then its leave.
    pub(super) fn enter(&mut self, container: Container) {
        self.frames.push(match container {
            Container::Pair(pair) => Frame::List {
                opened: pair,
                at: pair,
                next: Slot::Car { first: true },
            },
            Container::Vector(vector) => Frame::Vector { vector, next: 0 },
        });
    }

    /// Moves the current list frame to the tail the walk has just yielded,
    /// so its car comes next as a later element of the same list and no
    /// leave is owed for it. Panics unless the current frame is a list frame
    /// that has yielded its tail and that tail is a pair.
    pub(super) fn continue_list(&mut self, heap: &Heap) {
        let Some(Frame::List { at, next, .. }) = self.frames.last_mut() else {
            panic!("a list continues only from a tail");
        };
        assert!(
            matches!(next, Slot::Done),
            "a list continues only from a tail"
        );
        let Value::Pair(tail) = heap.cdr(*at) else {
            panic!("a list continues only to a pair");
        };
        *at = tail;
        *next = Slot::Car { first: false };
    }
}
