//! The order a print visits the parts of a value in: the value itself; then
//! for an entered pair its car, then its cdr; for an entered vector its
//! elements in index order; for an entered box its one value; for an
//! entered mapping, hashmap, set or bag its entries in the order it reads
//! in, each as the pair of its key and value would be, so a value that is a
//! list continues it. Both passes of a print follow this one walk.
//!
//! The walk keeps its open containers on a frame stack, so a value nested
//! to any depth walks in constant Rust stack. It knows nothing about labels
//! or text: the driver decides which containers to enter.
//!
//! Which values are containers is decided by [`Datum::of`], which names
//! every [`Value`] variant. The rest of the printer reads a value's kind
//! through [`Container`] and [`Leaf`], so a new variant fails to compile
//! here and then wherever its kind is handled. The walk that remembers
//! nothing in [`mod@super::labels`] is the exception: it names the
//! containers itself and takes any other value for a leaf.

use std::iter;

use crate::heap::{
    BoxHandle, BytevectorHandle, ClosureHandle, ErrorObjectHandle, Heap, HeapRef, NativeHandle,
    OpaqueHandle, PairHandle, RecordHandle, RecordTypeHandle, StringHandle, VectorHandle,
};
use crate::maps::tree::Direction;
use crate::maps::{Collection, Kind, Progress};
use crate::symbol::Symbol;
use crate::value::Value;

/// A value as the walk sees it: a container it can enter, or a leaf.
#[derive(Clone, Copy)]
enum Datum {
    Container(Container),
    Leaf(Leaf),
}

/// A value that holds other values.
#[derive(Clone, Copy)]
pub(super) enum Container {
    Pair(PairHandle),
    Vector(VectorHandle),
    Box(BoxHandle),
    Collection(Collection),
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
    Keyword(Symbol),
    String(StringHandle),
    Bytevector(BytevectorHandle),
    Native(NativeHandle),
    Closure(ClosureHandle),
    Record(RecordHandle),
    RecordType(RecordTypeHandle),
    Opaque(OpaqueHandle),
    ErrorObject(ErrorObjectHandle),
    Promise,
    Comparator,
    Environment,
    Port,
}

impl Datum {
    fn of(value: Value) -> Self {
        match value {
            Value::Pair(pair) => Self::Container(Container::Pair(pair)),
            Value::Vector(vector) => Self::Container(Container::Vector(vector)),
            Value::Box(handle) => Self::Container(Container::Box(handle)),
            Value::Mapping(_) | Value::Hashmap(_) | Value::Set(_) | Value::Bag(_) => {
                Self::Container(Container::Collection(
                    Collection::of(value).expect("a mapping, hashmap, set or bag is a collection"),
                ))
            }
            Value::Fixnum(n) => Self::Leaf(Leaf::Fixnum(n)),
            Value::Flonum(x) => Self::Leaf(Leaf::Flonum(x)),
            Value::Char(c) => Self::Leaf(Leaf::Char(c)),
            Value::Bool(b) => Self::Leaf(Leaf::Bool(b)),
            Value::EmptyList => Self::Leaf(Leaf::EmptyList),
            Value::Unspecified => Self::Leaf(Leaf::Unspecified),
            Value::Eof => Self::Leaf(Leaf::Eof),
            Value::Symbol(symbol) => Self::Leaf(Leaf::Symbol(symbol)),
            Value::Keyword(symbol) => Self::Leaf(Leaf::Keyword(symbol)),
            Value::String(string) => Self::Leaf(Leaf::String(string)),
            Value::Bytevector(bytevector) => Self::Leaf(Leaf::Bytevector(bytevector)),
            Value::Native(native) => Self::Leaf(Leaf::Native(native)),
            Value::Closure(closure) => Self::Leaf(Leaf::Closure(closure)),
            Value::Record(record) => Self::Leaf(Leaf::Record(record)),
            Value::RecordType(record_type) => Self::Leaf(Leaf::RecordType(record_type)),
            Value::Opaque(opaque) => Self::Leaf(Leaf::Opaque(opaque)),
            Value::ErrorObject(error_object) => Self::Leaf(Leaf::ErrorObject(error_object)),
            Value::Promise(_) => Self::Leaf(Leaf::Promise),
            Value::Comparator(_) => Self::Leaf(Leaf::Comparator),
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
            Container::Box(handle) => handle.into(),
            Container::Collection(collection) => collection.into(),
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
    /// The cdr of the pair a list frame is at, `()` included, when it is not
    /// a pair.
    Tail,
}

/// What the walk visits next. A container comes with the guard that enters
/// it, and dropping the guard skips the container.
pub(super) enum Step<'w> {
    Leaf(Leaf, Position),
    Container(Enter<'w>, Position),
    /// The cdr of the pair a list frame is at, when it is a pair.
    Tail(Tail<'w>),
    /// A mapping's entry, entered: its key comes next, then its value as
    /// the cdr of a pair.
    Entry,
    /// An entered container has no datum left.
    Leave(Left),
}

/// A container the walk has just yielded.
pub(super) struct Enter<'w> {
    frames: &'w mut Vec<Frame>,
    container: Container,
}

impl Enter<'_> {
    pub(super) fn container(&self) -> Container {
        self.container
    }

    /// Opens a frame for the container: its contents come next, then its
    /// leave.
    pub(super) fn enter(self) {
        self.frames.push(match self.container {
            Container::Pair(pair) => Frame::List {
                opened: pair,
                at: pair,
                next: Slot::Car { first: true },
            },
            Container::Vector(vector) => Frame::Vector { vector, next: 0 },
            Container::Box(handle) => Frame::Box {
                handle,
                yielded: false,
            },
            Container::Collection(collection) => Frame::Collection {
                collection,
                started: false,
            },
        });
    }
}

/// A pair the walk has just yielded as the tail of a list. The list's frame
/// is the top one of `frames`.
pub(super) struct Tail<'w> {
    frames: &'w mut Vec<Frame>,
    /// The pair the list's frame was opened for.
    opened: PairHandle,
    pair: PairHandle,
}

impl Tail<'_> {
    pub(super) fn pair(&self) -> PairHandle {
        self.pair
    }

    /// Opens a frame for the pair, as for any container.
    pub(super) fn enter(self) {
        Enter {
            frames: self.frames,
            container: Container::Pair(self.pair),
        }
        .enter();
    }

    /// Moves the list's frame to the pair, so its car comes next as a later
    /// element of the same list and no leave is owed for it.
    pub(super) fn continue_list(self) {
        self.frames.pop();
        self.frames.push(Frame::List {
            opened: self.opened,
            at: self.pair,
            next: Slot::Car { first: false },
        });
    }
}

/// The container a frame was opened for, as its frame leaves.
pub(super) enum Left {
    /// A list, with every pair its frame continued to.
    List(Spine),
    Vector(VectorHandle),
    Box(BoxHandle),
    Collection(Collection),
    /// An entry of a mapping or a hashmap.
    Entry,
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
    Box {
        handle: BoxHandle,
        /// Whether the box's value has been yielded.
        yielded: bool,
    },
    Collection {
        collection: Collection,
        /// Whether the walk made the collection's progress, at its first
        /// step.
        started: bool,
    },
    /// An entry of a mapping or a hashmap, which no object holds: the pair
    /// of its key and its value.
    Entry {
        key: Value,
        value: Value,
        next: Slot,
    },
}

pub(super) struct Walk {
    /// The value to yield first, until it is yielded.
    root: Option<Value>,
    frames: Vec<Frame>,
    /// The progress through the innermost collection the walk is inside.
    innermost: Option<Progress>,
    /// The progress through each other collection the walk is inside, the
    /// innermost last, so a value with no collection in a collection
    /// allocates nothing for them.
    outer: Vec<Progress>,
}

impl Walk {
    pub(super) fn new(root: Value) -> Self {
        Self {
            root: Some(root),
            frames: Vec::new(),
            innermost: None,
            outer: Vec::new(),
        }
    }

    pub(super) fn next(&mut self, heap: &Heap) -> Option<Step<'_>> {
        let (value, position) = if let Some(root) = self.root.take() {
            (root, Position::First)
        } else {
            match self.frames.last_mut()? {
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
                        let opened = *opened;
                        match heap.cdr(*at) {
                            Value::Pair(pair) => {
                                return Some(Step::Tail(Tail {
                                    frames: &mut self.frames,
                                    opened,
                                    pair,
                                }));
                            }
                            value => (value, Position::Tail),
                        }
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
                Frame::Collection { .. } => return Some(self.next_in_collection(heap)),
                Frame::Entry { key, value, next } => match *next {
                    Slot::Car { .. } => {
                        *next = Slot::Cdr;
                        (*key, Position::First)
                    }
                    Slot::Cdr => {
                        *next = Slot::Done;
                        match *value {
                            Value::Pair(pair) => {
                                return Some(Step::Tail(Tail {
                                    frames: &mut self.frames,
                                    opened: pair,
                                    pair,
                                }));
                            }
                            value => (value, Position::Tail),
                        }
                    }
                    Slot::Done => {
                        self.frames.pop();
                        return Some(Step::Leave(Left::Entry));
                    }
                },
                Frame::Box { handle, yielded } => {
                    if *yielded {
                        let handle = *handle;
                        self.frames.pop();
                        return Some(Step::Leave(Left::Box(handle)));
                    }
                    *yielded = true;
                    (heap.box_value(*handle), Position::Later)
                }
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
            }
        };
        Some(self.visit(value, position))
    }

    /// The step of a collection frame: its next entry, or its leave. It
    /// runs out of line, as the call that reads an entry would otherwise
    /// make every step of [`Walk::next`] save the registers it keeps.
    #[inline(never)]
    fn next_in_collection(&mut self, heap: &Heap) -> Step<'_> {
        let Some(&mut Frame::Collection {
            collection,
            ref mut started,
        }) = self.frames.last_mut()
        else {
            unreachable!("the walk is at a collection frame");
        };
        if !*started {
            *started = true;
            let progress = Progress::new(heap, collection, Direction::Forward);
            if let Some(outer) = self.innermost.replace(progress) {
                self.outer.push(outer);
            }
        }
        let progress = self
            .innermost
            .as_mut()
            .expect("a collection frame that started has its progress");
        let Some((key, value, _)) = progress.entry(heap) else {
            self.innermost = self.outer.pop();
            self.frames.pop();
            return Step::Leave(Left::Collection(collection));
        };
        progress.step(heap, collection.kind() == Kind::Bag);
        if collection.kind().has_values() {
            self.frames.push(Frame::Entry {
                key,
                value,
                next: Slot::Car { first: true },
            });
            return Step::Entry;
        }
        self.visit(key, Position::Later)
    }

    /// `value` at `position`: a container the caller can enter, or a leaf.
    #[inline(always)]
    fn visit(&mut self, value: Value, position: Position) -> Step<'_> {
        match Datum::of(value) {
            Datum::Container(container) => Step::Container(
                Enter {
                    frames: &mut self.frames,
                    container,
                },
                position,
            ),
            Datum::Leaf(leaf) => Step::Leaf(leaf, position),
        }
    }
}
