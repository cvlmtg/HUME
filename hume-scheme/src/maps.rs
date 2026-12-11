//! SRFI 146 mappings and hashmaps, a key-to-value association, and SRFI 113
//! sets and bags, all persistent. A mapping is ordered by a comparator and
//! held as a [`tree`] of heap nodes under a header that names the
//! comparator. A hashmap finds its keys, and a set or a bag its elements, by
//! the comparator's hash and equality, and is held as a [`trie`] under such
//! a header. A bag's entry stores the element with the number of times it
//! occurs, a positive fixnum, in the place of a value.
//!
//! A key or element changed while a collection holds it is not checked.
//! SRFI 113 and 146 make that an error only while the object is contained,
//! which for a persistent collection only a garbage collection could tell.
//! A change the comparator reads leaves the collection's order or hashing
//! stale, so a lookup can miss. `equal?`, `write` and `default-hash` still
//! return on a key that comes to reach its own collection.
//!
//! The procedures here narrow their mapping argument through [`mapping`],
//! their hashmap argument through [`hashmap`], their set argument through
//! [`set`] and their bag argument through [`bag`], the one way a procedure
//! reads an argument the SRFI names `mapping`, `hashmap`, `set` or `bag`,
//! and a linear update takes it through [`take`]. A procedure that asks a
//! comparator is an [`Operation`], and every question goes through [`ask`].
//! The procedures that take a caller's key are in [`update`], and in
//! [`hashed`] for the part of them that locates a key in a hashmap; those
//! that also call a procedure back are in [`modify`], the
//! ranges and neighbours of a key in [`range`], and the joining of two
//! mappings in [`catenate`]. The walks that call a procedure on each entry
//! are in [`iterate`], the unfolds in [`unfold`], the searches in [`search`],
//! and the way the first two store the pairs they make in [`sink`]. The
//! procedures that find the entries of one mapping or hashmap in another are
//! in [`relate`], and the comparators of mappings and of hashmaps in
//! [`comparator`]. The procedures only bags have, which read or reshape the
//! counts, are in [`bags`], and the arithmetic of a count in [`counts`].

/// The name of the procedure of `kind` that SRFI 146 spells `mapping` and
/// then `$suffix`: `hashmap` and `$suffix` for the one of hashmaps, and
/// `set` or `bag` and `$suffix` for the one SRFI 113 has for sets or bags.
macro_rules! named {
    ($kind:expr, $suffix:literal) => {
        match $kind {
            $crate::maps::Kind::Ordered => concat!("mapping", $suffix),
            $crate::maps::Kind::Hashmap => concat!("hashmap", $suffix),
            $crate::maps::Kind::Set => concat!("set", $suffix),
            $crate::maps::Kind::Bag => concat!("bag", $suffix),
        }
    };
}
pub(crate) use named;

pub(crate) mod bags;
pub(crate) mod catenate;
pub(crate) mod comparator;
mod counts;
pub(crate) mod hashed;
pub(crate) mod iterate;
pub(crate) mod modify;
mod path;
mod range;
pub(crate) mod relate;
pub(crate) mod search;
pub(crate) mod sink;
pub(crate) mod tree;
pub(crate) mod trie;
pub(crate) mod unfold;
pub(crate) mod update;

use std::convert::Infallible;

use crate::builtin::Builtin;
use crate::code::Relation;
use crate::comparators::{self, ComparatorKind, Question, ask, hash, holds};
use crate::equivalence::equal;
use crate::error::Error;
use crate::heap::{
    BagHandle, ComparatorHandle, Entry, HashedSlot, HashmapHandle, Heap, HeapRef, MappingHandle,
    MappingSlot, SetHandle,
};
use crate::lists;
use crate::operation::{Answer, Machine, Next, Operation, Pending, Twin};
use crate::value::Value;
use tree::Direction;
use update::{Numbers, Place};

/// The whole-collection reads that every kind has, and the `$rows` of its
/// own, as a table of the procedures of `$kind` named from `$prefix`.
macro_rules! reads {
    ($table:ident, $prefix:literal, $kind:expr, [$($row:expr),* $(,)?]) => {
        pub(crate) const $table: &[Builtin] = &[
            Builtin::unary(concat!($prefix, "?"), |_, a| {
                Ok(Value::Bool($kind.holds(a)))
            }),
            Builtin::unary(concat!($prefix, "-size"), |heap, a| {
                narrow(heap, a, $kind)?.size(heap)
            }),
            Builtin::unary(concat!($prefix, "-empty?"), |heap, a| {
                Ok(Value::Bool(narrow(heap, a, $kind)?.len(heap) == 0))
            }),
            Builtin::unary(concat!($prefix, "-copy"), |heap, a| copy(heap, a, $kind)),
            $($row),*
        ];
    };
}

/// The whole-collection reads that mappings and hashmaps share, as a table
/// of the procedures of `$kind` named from `$prefix`.
macro_rules! entry_reads {
    ($table:ident, $prefix:literal, $kind:expr) => {
        reads!(
            $table,
            $prefix,
            $kind,
            [
                Builtin::unary(concat!($prefix, "-key-comparator"), |heap, a| {
                    comparator_of(heap, a, $kind)
                }),
                Builtin::unary(concat!($prefix, "-keys"), |heap, a| keys(heap, a, $kind)),
                Builtin::unary(concat!($prefix, "-values"), |heap, a| {
                    let mut values = Vec::new();
                    narrow(heap, a, $kind)?.for_each_entry(heap, |_, value| values.push(value));
                    Ok(lists::from_slice(heap, &values))
                }),
                Builtin::operation(concat!($prefix, "-entries"), Operation::Entries($kind)),
                Builtin::unary(concat!($prefix, "->alist"), |heap, a| {
                    to_alist(heap, a, $kind)
                }),
            ]
        );
    };
}

entry_reads!(MAPPING_READS, "mapping", Kind::Ordered);
entry_reads!(HASHMAP_READS, "hashmap", Kind::Hashmap);

/// The whole-collection reads of SRFI 113, as a table of the procedures of
/// `$kind` named from `$prefix`.
macro_rules! element_reads {
    ($table:ident, $prefix:literal, $kind:expr) => {
        reads!(
            $table,
            $prefix,
            $kind,
            [
                Builtin::unary(concat!($prefix, "-element-comparator"), |heap, a| {
                    comparator_of(heap, a, $kind)
                }),
                Builtin::unary(concat!($prefix, "->list"), |heap, a| {
                    elements(heap, a, $kind)
                }),
            ]
        );
    };
}

element_reads!(SET_READS, "set", Kind::Set);
element_reads!(BAG_READS, "bag", Kind::Bag);

/// The ordered constructors and the whole-mapping reads only `(srfi 146)`
/// has.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation("mapping/ordered", Operation::Ordered(Source::Arguments)),
    Builtin::operation("alist->mapping/ordered", Operation::Ordered(Source::Alist)),
    Builtin::unary("mapping-min-key", |heap, a| {
        Ok(extreme_entry(heap, a, End::Min)?.0)
    }),
    Builtin::unary("mapping-max-key", |heap, a| {
        Ok(extreme_entry(heap, a, End::Max)?.0)
    }),
    Builtin::unary("mapping-min-value", |heap, a| {
        Ok(extreme_entry(heap, a, End::Min)?.1)
    }),
    Builtin::unary("mapping-max-value", |heap, a| {
        Ok(extreme_entry(heap, a, End::Max)?.1)
    }),
    Builtin::operation("mapping-min-entry", Operation::Extreme(End::Min)),
    Builtin::operation("mapping-max-entry", Operation::Extreme(End::Max)),
];

/// Which collection a procedure takes: a mapping, whose tree holds the keys
/// in order, a hashmap, whose trie holds them by hash, or a set or a bag,
/// whose trie holds its elements by hash.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Ordered,
    Hashmap,
    Set,
    Bag,
}

impl Kind {
    /// What SRFI 146 and SRFI 113 call a collection of this kind:
    /// `mapping`, `hashmap`, `set` or `bag`.
    pub(crate) const fn name(self) -> &'static str {
        named!(self, "")
    }

    /// Whether `value` is a collection of this kind, whatever else is true
    /// of it.
    fn holds(self, value: Value) -> bool {
        Collection::of(value).is_some_and(|collection| collection.kind() == self)
    }

    /// Whether an entry of a collection of this kind has a value besides
    /// its key. A set's entry has none: what its trie stores beside the
    /// element is [`UNREAD`]. A bag's entry has none either: what its trie
    /// stores is the count of the element, which no procedure reads as a
    /// value.
    pub(crate) fn has_values(self) -> bool {
        match self {
            Self::Ordered | Self::Hashmap => true,
            Self::Set | Self::Bag => false,
        }
    }

    /// What a trie of this kind stores beside an element that occurs once.
    pub(crate) fn single(self) -> Value {
        match self {
            Self::Bag => Value::Fixnum(1),
            Self::Set => UNREAD,
            Self::Ordered | Self::Hashmap => unreachable!("a key of a mapping has a value"),
        }
    }

    /// How many times the element of an entry occurs in a collection of
    /// this kind whose trie stores `stored` beside it: a bag's count, and
    /// once in every other.
    pub(crate) fn occurrences(self, stored: Value) -> usize {
        match self {
            Self::Bag => usize::try_from(counts::of(stored)).expect("a bag's count is positive"),
            Self::Ordered | Self::Hashmap | Self::Set => 1,
        }
    }

    /// How many values an entry of a collection of this kind gives a
    /// procedure that is called on it: a key and a value, or the element of
    /// a set or a bag alone.
    pub(crate) fn width(self) -> usize {
        if self.has_values() { 2 } else { 1 }
    }

    /// Whether two collections of this kind that have distinct comparators
    /// are not equal, where every other relation between them raises: SRFI
    /// 146 gives `mapping=?` that answer, and SRFI 113 has every `set` and
    /// `bag` relation raise.
    pub(crate) fn distinct_comparators_unequal(self) -> bool {
        match self {
            Self::Ordered | Self::Hashmap => true,
            Self::Set | Self::Bag => false,
        }
    }

    /// `value` as a comparator a collection of this kind takes: one that
    /// orders for a mapping, and one that hashes for a hashmap, a set or a
    /// bag, by a hash function its maker gave or one the equality it names
    /// implies.
    pub(crate) fn comparator(self, heap: &Heap, value: Value) -> Result<ComparatorHandle, Error> {
        match self {
            Self::Ordered => ordered_comparator(heap, value),
            Self::Hashmap => hashed_comparator(heap, value, Error::comparator_unhashed),
            Self::Set => hashed_comparator(heap, value, Error::set_comparator_unhashed),
            Self::Bag => hashed_comparator(heap, value, Error::bag_comparator_unhashed),
        }
    }

    /// A new collection of this kind of no entries, under `comparator`.
    pub(crate) fn empty(self, heap: &mut Heap, comparator: ComparatorHandle) -> Value {
        match self {
            Self::Ordered => header(heap, comparator, None),
            Self::Hashmap | Self::Set | Self::Bag => trie_header(heap, self, comparator, None),
        }
    }

    /// The error of a collection of this kind that holds no association
    /// for `key`, where the call has no failure procedure to call.
    fn key_missing(self, key: Value) -> Error {
        match self {
            Self::Ordered => Error::mapping_key_missing(key),
            Self::Hashmap => Error::hashmap_key_missing(key),
            Self::Set | Self::Bag => {
                unreachable!("a lookup of a set or a bag element takes a default")
            }
        }
    }

    /// The error of `collection`, of this kind, that holds no entry to
    /// take, where the call has no failure procedure to call.
    fn collection_empty(self, collection: Value) -> Error {
        match self {
            Self::Ordered => Error::mapping_empty(collection),
            Self::Hashmap => Error::hashmap_empty(collection),
            Self::Set | Self::Bag => {
                unreachable!("no procedure takes an element out of a set or a bag")
            }
        }
    }

    /// The error of two collections of this kind that have the distinct
    /// comparators `first` and `second`.
    fn comparators_distinct(self, first: Value, second: Value) -> Error {
        match self {
            Self::Ordered => Error::mapping_comparators_distinct(first, second),
            Self::Hashmap => Error::hashmap_comparators_distinct(first, second),
            Self::Set => Error::set_comparators_distinct(first, second),
            Self::Bag => Error::bag_comparators_distinct(first, second),
        }
    }
}

/// What a set's trie stores beside each element, as the value of its entry.
const UNREAD: Value = Value::Unspecified;

/// A collection held as a trie: a hashmap, a set or a bag.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trie {
    Hashmap(HashmapHandle),
    Set(SetHandle),
    Bag(BagHandle),
}

impl From<Trie> for HeapRef {
    fn from(trie: Trie) -> Self {
        match trie {
            Trie::Hashmap(hashmap) => hashmap.into(),
            Trie::Set(set) => set.into(),
            Trie::Bag(bag) => bag.into(),
        }
    }
}

impl Trie {
    /// `value`, which is a hashmap, a set or a bag.
    pub(crate) fn narrowed(value: Value) -> Self {
        match Collection::of(value) {
            Some(Collection::Trie(trie)) => trie,
            _ => unreachable!("a hashed collection was checked to be one"),
        }
    }

    /// The header: the comparator and the root of the trie.
    #[inline]
    pub(crate) fn slot(self, heap: &Heap) -> &HashedSlot {
        match self {
            Self::Hashmap(hashmap) => heap.hashmap(hashmap),
            Self::Set(set) => heap.set(set),
            Self::Bag(bag) => heap.bag(bag),
        }
    }

    pub(crate) fn kind(self) -> Kind {
        match self {
            Self::Hashmap(_) => Kind::Hashmap,
            Self::Set(_) => Kind::Set,
            Self::Bag(_) => Kind::Bag,
        }
    }

    fn value(self) -> Value {
        match self {
            Self::Hashmap(hashmap) => Value::Hashmap(hashmap),
            Self::Set(set) => Value::Set(set),
            Self::Bag(bag) => Value::Bag(bag),
        }
    }
}

/// A walk of a collection's entries, in the order it reads in or, for a
/// mapping, in reverse: the tree's cursor or the trie's. It is the one place
/// that turns an entry of either structure into its key, its value and, for
/// a hashed collection, its stored hash. It stays valid while the
/// collection is held.
pub(crate) enum Cursor {
    Ordered(tree::Cursor),
    Hashed(trie::Cursor),
}

/// What a cursor reads of the entry it is at: the key, the value and, for a
/// hashed collection, the stored hash.
pub(crate) type Read = (Value, Value, Option<u32>);

impl Cursor {
    /// A cursor at the first entry of `collection` in `direction`, which is
    /// forward for a hashed collection.
    pub(crate) fn new(heap: &Heap, collection: Collection, direction: Direction) -> Self {
        match collection {
            Collection::Ordered(mapping) => Self::Ordered(tree::Cursor::new(
                heap,
                heap.mapping(mapping).root,
                direction,
            )),
            Collection::Trie(trie) => {
                debug_assert!(
                    direction == Direction::Forward,
                    "a trie reads in hash order"
                );
                Self::Hashed(trie::Cursor::new(heap, trie.slot(heap).root))
            }
        }
    }

    /// The entry the cursor is at, or `None` past the last.
    pub(crate) fn entry(&self, heap: &Heap) -> Option<Read> {
        match self {
            Self::Ordered(cursor) => cursor.entry(heap).map(|(key, value)| (key, value, None)),
            Self::Hashed(cursor) => cursor
                .entry(heap)
                .map(|(hash, entry)| (entry.key, entry.value, Some(hash))),
        }
    }

    pub(crate) fn step(&mut self, heap: &Heap) {
        match self {
            Self::Ordered(cursor) => cursor.step(heap),
            Self::Hashed(cursor) => cursor.step(heap),
        }
    }
}

/// A walk's progress through a collection: its cursor, how many entries it
/// has passed, and how many occurrences of the entry it is at it has taken,
/// for a walk that takes a bag's element once per occurrence.
pub(crate) struct Progress {
    cursor: Cursor,
    passed: usize,
    seen: usize,
}

impl Progress {
    pub(crate) fn new(heap: &Heap, collection: Collection, direction: Direction) -> Self {
        Self {
            cursor: Cursor::new(heap, collection, direction),
            passed: 0,
            seen: 0,
        }
    }

    /// The entry the walk is at, or `None` past the last.
    pub(crate) fn entry(&self, heap: &Heap) -> Option<Read> {
        self.cursor.entry(heap)
    }

    /// How many entries the walk has passed: the place of the entry it is
    /// at in the order it walks in.
    pub(crate) fn passed(&self) -> usize {
        self.passed
    }

    /// Steps past the occurrence the walk is at: to the next occurrence of
    /// a bag's element when `per_occurrence` and the entry has one left,
    /// and else to the next entry.
    pub(crate) fn step(&mut self, heap: &Heap, per_occurrence: bool) {
        let again = per_occurrence
            && self
                .entry(heap)
                .is_some_and(|(_, count, _)| self.seen + 1 < Kind::Bag.occurrences(count));
        if again {
            self.seen += 1;
        } else {
            self.seen = 0;
            self.passed += 1;
            self.cursor.step(heap);
        }
    }
}

/// A cursor read with the heap it walks: the borrowing traversal of a
/// collection's entries.
pub(crate) struct Entries<'h> {
    heap: &'h Heap,
    cursor: Cursor,
}

impl Iterator for Entries<'_> {
    type Item = Read;

    fn next(&mut self) -> Option<Read> {
        let read = self.cursor.entry(self.heap)?;
        self.cursor.step(self.heap);
        Some(read)
    }
}

/// A mapping, a hashmap, a set or a bag, narrowed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Collection {
    Ordered(MappingHandle),
    Trie(Trie),
}

impl From<Collection> for HeapRef {
    fn from(collection: Collection) -> Self {
        match collection {
            Collection::Ordered(mapping) => mapping.into(),
            Collection::Trie(trie) => trie.into(),
        }
    }
}

impl Collection {
    /// The collection `value` is, or `None` when it is none.
    pub(crate) fn of(value: Value) -> Option<Self> {
        match value {
            Value::Mapping(mapping) => Some(Self::Ordered(mapping)),
            Value::Hashmap(hashmap) => Some(Self::Trie(Trie::Hashmap(hashmap))),
            Value::Set(set) => Some(Self::Trie(Trie::Set(set))),
            Value::Bag(bag) => Some(Self::Trie(Trie::Bag(bag))),
            _ => None,
        }
    }

    /// Which kind of collection it is.
    pub(crate) fn kind(self) -> Kind {
        match self {
            Self::Ordered(_) => Kind::Ordered,
            Self::Trie(trie) => trie.kind(),
        }
    }

    /// The value that is the collection.
    pub(crate) fn value(self) -> Value {
        match self {
            Self::Ordered(mapping) => Value::Mapping(mapping),
            Self::Trie(trie) => trie.value(),
        }
    }

    /// `value`, which an operation narrowed, as a collection.
    fn narrowed(value: Value) -> Self {
        Self::of(value).expect("the operation narrowed its collection")
    }

    /// How many entries the collection holds.
    pub(crate) fn len(self, heap: &Heap) -> usize {
        match self {
            Self::Ordered(mapping) => tree::len(heap, heap.mapping(mapping).root),
            Self::Trie(trie) => trie::len(heap, trie.slot(heap).root),
        }
    }

    /// How many occurrences the collection holds: its entries, and for a
    /// bag the counts of its entries added up, which cannot overflow a
    /// `u128` since each count is a fixnum.
    fn occurrences(self, heap: &Heap) -> u128 {
        match self {
            Self::Trie(Trie::Bag(_)) => self
                .entries(heap)
                .map(|(_, count, _)| Kind::Bag.occurrences(count) as u128)
                .sum(),
            _ => self.len(heap) as u128,
        }
    }

    /// How many elements `set-size`, `bag-size` and the size of a mapping
    /// or a hashmap count: its entries, and for a bag every occurrence of
    /// each. It raises when the occurrences of a bag outnumber the fixnums.
    fn size(self, heap: &Heap) -> Result<Value, Error> {
        i64::try_from(self.occurrences(heap))
            .map(Value::Fixnum)
            .map_err(|_| Error::exact_overflow(&[]))
    }

    /// The elements of a set or a bag in the order it reads in, a bag's
    /// element once per occurrence.
    fn elements(self, heap: &Heap) -> Vec<Value> {
        let kind = self.kind();
        let mut elements = Vec::new();
        self.for_each_entry(heap, |element, stored| {
            elements.extend(std::iter::repeat_n(element, kind.occurrences(stored)));
        });
        elements
    }

    pub(crate) fn comparator(self, heap: &Heap) -> ComparatorHandle {
        match self {
            Self::Ordered(mapping) => heap.mapping(mapping).comparator,
            Self::Trie(trie) => trie.slot(heap).comparator,
        }
    }

    /// The entries, in the order the collection reads in.
    pub(crate) fn entries(self, heap: &Heap) -> Entries<'_> {
        Entries {
            heap,
            cursor: Cursor::new(heap, self, Direction::Forward),
        }
    }

    /// A new collection of the entries at the places `chosen` names, which
    /// ascend, into the order the collection reads in, or of the entries at
    /// no such place when `inside` is false. The entries keep their order
    /// and need no ask of the comparator. A pick of every entry shares the
    /// tree or trie.
    pub(crate) fn picked(self, heap: &mut Heap, chosen: &[usize], inside: bool) -> Value {
        let keeps_all = if inside {
            chosen.len() == self.len(heap)
        } else {
            chosen.is_empty()
        };
        if keeps_all {
            return self.share(heap);
        }
        let mut chosen = chosen.iter().copied().peekable();
        let mut keeps = |index| chosen.next_if_eq(&index).is_some() == inside;
        match self {
            Self::Ordered(mapping) => with_tree(heap, mapping, |heap, root| {
                let entries: Vec<(Value, Value)> = tree::entries(heap, root)
                    .enumerate()
                    .filter(|&(rank, _)| keeps(rank))
                    .map(|(_, entry)| entry)
                    .collect();
                tree::build(heap, &entries)
            }),
            Self::Trie(trie) => {
                let Ok(picked) = self.reshaped(heap, trie.kind(), |index, entry| {
                    Ok::<_, Infallible>(keeps(index).then_some(entry))
                });
                picked
            }
        }
    }

    /// A new collection of `kind` under the comparator of this one, which is
    /// a set, a hashmap or a bag, over the entries `change` makes of its
    /// own: it takes the place of an entry in the order the collection reads
    /// in and the entry, and returns the entry that stays in its place, or
    /// `None` to drop it. No ask of the comparator is needed, since every
    /// entry keeps its hash.
    fn reshaped<E>(
        self,
        heap: &mut Heap,
        kind: Kind,
        mut change: impl FnMut(usize, Entry) -> Result<Option<Entry>, E>,
    ) -> Result<Value, E> {
        let Self::Trie(trie) = self else {
            unreachable!("only a hashed collection is reshaped");
        };
        let mut kept = Vec::new();
        let entries = trie::hashed_entries(heap, trie.slot(heap).root).enumerate();
        for (index, (hash, entry)) in entries {
            if let Some(entry) = change(index, entry)? {
                kept.push((hash, entry));
            }
        }
        Ok(with_trie(heap, trie, kind, |heap, _| {
            trie::build(heap, &kept)
        }))
    }

    /// Calls `visit` on the key and value of each entry, in the order the
    /// collection reads in.
    fn for_each_entry(self, heap: &Heap, mut visit: impl FnMut(Value, Value)) {
        self.entries(heap)
            .for_each(|(key, value, _)| visit(key, value));
    }

    /// A new collection of the same entries, which shares their tree or
    /// trie.
    fn share(self, heap: &mut Heap) -> Value {
        match self {
            Self::Ordered(mapping) => with_tree(heap, mapping, |_, root| root),
            Self::Trie(trie) => with_trie(heap, trie, trie.kind(), |_, root| root),
        }
    }

    /// What a procedure of kind `twin` returns for the collection when it
    /// changes nothing: the collection itself, and a new one of the same
    /// entries from a linear twin, which spent its argument.
    fn unchanged(self, heap: &mut Heap, twin: Twin) -> Value {
        match twin {
            Twin::Pure => self.value(),
            Twin::Linear => self.share(heap),
        }
    }

    /// The entry the collection reads first, the least of a mapping and the
    /// first in hash order of a hashmap: its numbers, key and value, or
    /// `None` when there is none.
    fn first(self, heap: &Heap) -> Option<(Numbers, Value, Value)> {
        match self {
            Self::Ordered(mapping) => {
                let (key, value) = tree::extreme(heap, heap.mapping(mapping).root, End::Min)?;
                Some((Numbers { at: 0, hash: 0 }, key, value))
            }
            Self::Trie(trie) => {
                let (hash, entry) = trie::hashed_entries(heap, trie.slot(heap).root).next()?;
                Some((Numbers { at: 0, hash }, entry.key, entry.value))
            }
        }
    }

    /// Marks the collection spent, as a linear update of SRFI 146 does the
    /// collection it takes. A set or a bag stays as it was: SRFI 113 lets a
    /// linear update leave its argument usable. Only a procedure that
    /// narrows a spent collection raises: `mapping?`, `hashmap?`, `equal?`,
    /// `default-hash` and `write` still read it.
    fn spend(self, heap: &mut Heap) {
        match self {
            Self::Ordered(mapping) => heap.spend_mapping(mapping),
            Self::Trie(Trie::Hashmap(hashmap)) => heap.spend_hashmap(hashmap),
            Self::Trie(Trie::Set(_) | Trie::Bag(_)) => {}
        }
    }

    /// A new collection of the same comparator with `key` and `value` stored
    /// at `place`: added where the key goes, or replacing the entry that
    /// holds it.
    fn stored(self, heap: &mut Heap, place: Place, key: Value, value: Value) -> Value {
        match (self, place) {
            (Self::Ordered(mapping), Place::Ordered(position)) => {
                with_tree(heap, mapping, |heap, root| {
                    Some(if position.found() {
                        tree::replace(heap, root, position.rank, key, value)
                    } else {
                        tree::insert(heap, root, position.rank, key, value)
                    })
                })
            }
            (Self::Trie(trie), Place::Hashed(position)) => {
                with_trie(heap, trie, trie.kind(), |heap, root| {
                    Some(if position.found() {
                        trie::replace(heap, root, position.hash, position.index, key, value)
                    } else {
                        trie::append(heap, root, position.hash, key, value)
                    })
                })
            }
            _ => unreachable!("a key is placed in the kind of collection it was located in"),
        }
    }

    /// A new collection of the same comparator without the entry `numbers`
    /// name, which it holds.
    fn removed(self, heap: &mut Heap, Numbers { at, hash }: Numbers) -> Value {
        match self {
            Self::Ordered(mapping) => {
                with_tree(heap, mapping, |heap, root| tree::remove(heap, root, at).0)
            }
            Self::Trie(trie) => with_trie(heap, trie, trie.kind(), |heap, root| {
                trie::remove(heap, root, hash, at)
            }),
        }
    }
}

/// `value` as a collection of kind `kind`: it raises on a value that is
/// none, and on a collection a linear update spent.
fn narrow(heap: &Heap, value: Value, kind: Kind) -> Result<Collection, Error> {
    match kind {
        Kind::Ordered => mapping(heap, value).map(Collection::Ordered),
        Kind::Hashmap => {
            hashmap(heap, value).map(|hashmap| Collection::Trie(Trie::Hashmap(hashmap)))
        }
        Kind::Set => set(value).map(|set| Collection::Trie(Trie::Set(set))),
        Kind::Bag => bag(value).map(|bag| Collection::Trie(Trie::Bag(bag))),
    }
}

/// What `mapping/ordered` and `alist->mapping/ordered` take their entries
/// from.
#[derive(Clone, Copy)]
pub(crate) enum Source {
    /// The arguments after the comparator, alternating keys and values.
    Arguments,
    /// The association list that is the second argument.
    Alist,
}

/// Which end of the key order an entry read takes.
#[derive(Clone, Copy)]
pub(crate) enum End {
    Min,
    Max,
}

/// What an ordered construction awaits an answer about, for the key at
/// `index`.
#[derive(Clone, Copy)]
enum Append {
    /// Whether the key passes the comparator's type test.
    Admit(usize),
    /// Whether the key before it precedes it.
    Follow(usize),
}

/// What an ordered construction does once the last key above the slots is
/// checked.
#[derive(Clone, Copy)]
enum Ending {
    /// It builds the mapping of every entry above the slots.
    Build,
    /// It answers with no value, for the stage that is appending one
    /// entry at a time to go on.
    Resume,
}

/// The pending entry of an ordered construction: what it awaits an answer
/// about, under which comparator, and how it ends.
#[derive(Clone, Copy)]
pub(crate) struct Appending {
    append: Append,
    comparator: ComparatorHandle,
    ending: Ending,
}

/// `value` as a mapping, for an argument whose template is mapping: it
/// raises on a value that is none, and on a mapping a linear update spent.
fn mapping(heap: &Heap, value: Value) -> Result<MappingHandle, Error> {
    match value {
        Value::Mapping(mapping) if heap.mapping(mapping).spent => Err(Error::mapping_spent(value)),
        Value::Mapping(mapping) => Ok(mapping),
        _ => Err(Error::not_a_mapping(value)),
    }
}

/// Which value a key that occurs twice among a new hashmap's entries keeps.
/// The key object kept is the earlier one either way.
#[derive(Clone, Copy)]
pub(crate) enum RepeatedKey {
    /// The earlier entry's, as SRFI 146's constructors keep it.
    FirstValue,
    /// The later entry's.
    LastValue,
}

/// A new hashmap of `entries`, each a key and its value, under
/// `comparator`, built without asking it, or `None` when that would take a
/// question: a comparator of another kind than the default one's, or a key
/// that is no symbol or string. The default comparator gives the hash and
/// equality of those two kinds without a call. Of two entries with equal
/// keys, `repeated` says whose value stays.
pub(crate) fn of_atom_keys(
    heap: &mut Heap,
    comparator: ComparatorHandle,
    entries: impl IntoIterator<Item = (Value, Value), IntoIter: ExactSizeIterator>,
    repeated: RepeatedKey,
) -> Option<Value> {
    if !matches!(heap.comparator(comparator).kind, ComparatorKind::Default) {
        return None;
    }
    let entries = entries.into_iter();
    let mut hashed: Vec<(u32, Entry)> = Vec::with_capacity(entries.len());
    for (key, value) in entries {
        if !matches!(key, Value::Symbol(_) | Value::String(_)) {
            return None;
        }
        hashed.push((hash::atom_hash(heap, key), Entry { key, value }));
    }
    trie::order(&mut hashed);
    let mut kept: Vec<(u32, Entry)> = Vec::with_capacity(hashed.len());
    for (hash, entry) in hashed {
        let twin = kept
            .iter_mut()
            .rev()
            .take_while(|(other, _)| *other == hash)
            .find(|(_, other)| equal(heap, other.key, entry.key));
        match (twin, repeated) {
            (Some((_, other)), RepeatedKey::LastValue) => other.value = entry.value,
            (Some(_), RepeatedKey::FirstValue) => {}
            (None, _) => kept.push((hash, entry)),
        }
    }
    let root = trie::build(heap, &kept);
    Some(trie_header(heap, Kind::Hashmap, comparator, root))
}

/// The key and the value of each entry of the hashmap `value`, in the
/// order `hashmap->alist` lists them, or the error of a value that is no
/// hashmap or of a hashmap a linear update spent. It asks no comparator.
pub(crate) fn hashmap_entries(
    heap: &Heap,
    value: Value,
) -> Result<impl Iterator<Item = (Value, Value)> + '_, Error> {
    let root = heap.hashmap(hashmap(heap, value)?).root;
    Ok(trie::hashed_entries(heap, root).map(|(_, entry)| (entry.key, entry.value)))
}

/// `value` as a hashmap, for an argument whose template is hashmap: it
/// raises on a value that is none, and on a hashmap a linear update spent.
fn hashmap(heap: &Heap, value: Value) -> Result<HashmapHandle, Error> {
    match value {
        Value::Hashmap(hashmap) if heap.hashmap(hashmap).spent => Err(Error::hashmap_spent(value)),
        Value::Hashmap(hashmap) => Ok(hashmap),
        _ => Err(Error::not_a_hashmap(value)),
    }
}

/// `value` as a set, for an argument whose template is set: it raises on a
/// value that is none.
fn set(value: Value) -> Result<SetHandle, Error> {
    match value {
        Value::Set(set) => Ok(set),
        _ => Err(Error::not_a_set(value)),
    }
}

/// `value` as a bag, for an argument whose template is bag: it raises on a
/// value that is none.
fn bag(value: Value) -> Result<BagHandle, Error> {
    match value {
        Value::Bag(bag) => Ok(bag),
        _ => Err(Error::not_a_bag(value)),
    }
}

/// `value` as a collection of kind `kind` the procedure of kind `twin`
/// takes: a linear twin spends it, as SRFI 146's linear updates spend the
/// mappings they take, which is done once its argument is known to be one.
fn take(heap: &mut Heap, value: Value, kind: Kind, twin: Twin) -> Result<Collection, Error> {
    let taken = narrow(heap, value, kind)?;
    if twin == Twin::Linear {
        taken.spend(heap);
    }
    Ok(taken)
}

/// `values` as collections of kind `kind`, each narrowed as [`narrow`] does.
fn collections(heap: &Heap, values: &[Value], kind: Kind) -> Result<Vec<Collection>, Error> {
    values
        .iter()
        .map(|&value| narrow(heap, value, kind))
        .collect()
}

/// The comparator that all of `collections`, which are at least one, share,
/// or the error of collections that have two.
fn common_comparator(heap: &Heap, collections: &[Collection]) -> Result<ComparatorHandle, Error> {
    let (&first, rest) = collections
        .split_first()
        .expect("a procedure that compares collections takes one");
    for &other in rest {
        shared_comparator(heap, first, other)?;
    }
    Ok(first.comparator(heap))
}

/// Whether `collections`, at least one and of one kind, can stand in
/// `relation`: false for collections of distinct comparators that SRFI 146
/// calls not equal, and the error of collections that have two comparators
/// for every other relation, and in every relation of SRFI 113.
fn comparable(heap: &Heap, relation: Relation, collections: &[Collection]) -> Result<bool, Error> {
    let first = collections[0];
    if relation == Relation::Equal && first.kind().distinct_comparators_unequal() {
        let comparator = first.comparator(heap);
        return Ok(collections
            .iter()
            .all(|other| other.comparator(heap) == comparator));
    }
    common_comparator(heap, collections).map(|_| true)
}

/// `values` as collections of kind `kind` and of one comparator, which a
/// procedure of kind `twin` takes: a linear twin spends them all, once every
/// one is known to be a collection of that comparator.
fn take_all(
    heap: &mut Heap,
    values: &[Value],
    kind: Kind,
    twin: Twin,
) -> Result<Vec<Collection>, Error> {
    take_each(heap, values, kind, kind, twin)
}

/// `values` as collections of one comparator, the first of kind `first`
/// and the rest of kind `rest`, which a procedure of kind `twin` takes: a
/// linear twin spends them all, once every one is known to be a collection
/// of that comparator.
fn take_each(
    heap: &mut Heap,
    values: &[Value],
    first: Kind,
    rest: Kind,
    twin: Twin,
) -> Result<Vec<Collection>, Error> {
    let (head, tail) = values
        .split_first()
        .expect("a procedure that takes collections takes one");
    let mut taken = vec![narrow(heap, *head, first)?];
    taken.extend(collections(heap, tail, rest)?);
    common_comparator(heap, &taken)?;
    if twin == Twin::Linear {
        for &collection in &taken {
            collection.spend(heap);
        }
    }
    Ok(taken)
}

/// Answers a walk's yes-or-no question with `truth`, after the values it
/// kept above the slots from index `base` on come off the stack.
fn answer_truth(machine: &mut Machine<'_>, base: usize, truth: bool) -> Next {
    machine.discard(machine.held().len() - base);
    Next::Answer(Answer::Truth(truth))
}

/// The mapping in slot `index` of an operation that narrowed it.
fn slot_mapping(machine: &Machine<'_>, index: usize) -> MappingHandle {
    match machine.slot(index) {
        Value::Mapping(mapping) => mapping,
        _ => unreachable!("the operation narrowed its mapping"),
    }
}

/// The collection in slot `index` of an operation that narrowed it.
fn slot_collection(machine: &Machine<'_>, index: usize) -> Collection {
    Collection::narrowed(machine.slot(index))
}

/// A new mapping header over `root`, with the keys ordered by `comparator`.
fn header(heap: &mut Heap, comparator: ComparatorHandle, root: tree::Root) -> Value {
    Value::Mapping(heap.alloc_mapping(MappingSlot {
        comparator,
        root,
        spent: false,
    }))
}

/// A new mapping under the comparator of `mapping`, over the tree `edit`
/// makes of its tree.
fn with_tree(
    heap: &mut Heap,
    mapping: MappingHandle,
    edit: impl FnOnce(&mut Heap, tree::Root) -> tree::Root,
) -> Value {
    let MappingSlot {
        comparator, root, ..
    } = *heap.mapping(mapping);
    let root = edit(heap, root);
    header(heap, comparator, root)
}

/// A new hashmap, set or bag, as `kind` says, under the comparator of
/// `trie`, over the trie `edit` makes of its trie.
fn with_trie(
    heap: &mut Heap,
    trie: Trie,
    kind: Kind,
    edit: impl FnOnce(&mut Heap, trie::Root) -> trie::Root,
) -> Value {
    let HashedSlot {
        comparator, root, ..
    } = *trie.slot(heap);
    let root = edit(heap, root);
    trie_header(heap, kind, comparator, root)
}

/// `value` as a comparator that orders, which the constructions of ordered
/// mappings and the procedures that take a comparator for one need.
fn ordered_comparator(heap: &Heap, value: Value) -> Result<ComparatorHandle, Error> {
    let comparator = comparators::comparator(value)?;
    if heap.comparator(comparator).ordered {
        Ok(comparator)
    } else {
        Err(Error::comparator_unordered(value))
    }
}

/// `value` as a comparator that hashes, which the constructions of hashmaps,
/// sets and bags need: its maker gave it a hash function, it is one of the
/// comparators that hash by what they are, or its equality is one of the
/// standard equivalences, which implies the hash. A comparator that does
/// not hash raises the error `unhashed` makes of it.
fn hashed_comparator(
    heap: &Heap,
    value: Value,
    unhashed: fn(Value) -> Error,
) -> Result<ComparatorHandle, Error> {
    let comparator = comparators::comparator(value)?;
    if heap.comparator(comparator).hashes() {
        Ok(comparator)
    } else {
        Err(unhashed(value))
    }
}

/// A new header of a hashmap, a set or a bag, as `kind` says, over the trie
/// `root`, with the keys hashed and equated by `comparator`.
fn trie_header(
    heap: &mut Heap,
    kind: Kind,
    comparator: ComparatorHandle,
    root: trie::Root,
) -> Value {
    let slot = HashedSlot {
        comparator,
        root,
        spent: false,
    };
    match kind {
        Kind::Hashmap => Value::Hashmap(heap.alloc_hashmap_slot(slot)),
        Kind::Set => Value::Set(heap.alloc_set(slot)),
        Kind::Bag => Value::Bag(heap.alloc_bag(slot)),
        Kind::Ordered => unreachable!("a mapping holds a tree"),
    }
}

/// The comparator that `first` and `second`, two collections of one kind,
/// share, or the error of collections that have two: SRFI 146 requires it
/// of any call that takes more than one collection, and takes comparators
/// as the same when they are one object.
fn shared_comparator(
    heap: &Heap,
    first: Collection,
    second: Collection,
) -> Result<ComparatorHandle, Error> {
    let (first_comparator, second_comparator) = (first.comparator(heap), second.comparator(heap));
    if first_comparator == second_comparator {
        Ok(first_comparator)
    } else {
        Err(first.kind().comparators_distinct(
            Value::Comparator(first_comparator),
            Value::Comparator(second_comparator),
        ))
    }
}

/// The entry of the mapping `value` at `end` of its key order, or the
/// error of a mapping with none.
fn extreme_entry(heap: &Heap, value: Value, end: End) -> Result<(Value, Value), Error> {
    let root = heap.mapping(mapping(heap, value)?).root;
    tree::extreme(heap, root, end).ok_or_else(|| Error::mapping_empty(value))
}

/// SRFI 146's `mapping-key-comparator` and `hashmap-key-comparator`, and
/// SRFI 113's `set-element-comparator` and `bag-element-comparator`: the
/// comparator of the collection `a` of kind `kind`.
fn comparator_of(heap: &mut Heap, a: Value, kind: Kind) -> Result<Value, Error> {
    Ok(Value::Comparator(narrow(heap, a, kind)?.comparator(heap)))
}

/// SRFI 146's `mapping-keys` and `hashmap-keys`: the list of the keys of the
/// collection `a` of kind `kind`, in the order it reads in.
fn keys(heap: &mut Heap, a: Value, kind: Kind) -> Result<Value, Error> {
    let mut keys = Vec::new();
    narrow(heap, a, kind)?.for_each_entry(heap, |key, _| keys.push(key));
    Ok(lists::from_slice(heap, &keys))
}

/// SRFI 113's `set->list` and `bag->list`: the list of the elements of the
/// collection `a` of kind `kind`, in the order it reads in, a bag's element
/// once per occurrence.
fn elements(heap: &mut Heap, a: Value, kind: Kind) -> Result<Value, Error> {
    let elements = narrow(heap, a, kind)?.elements(heap);
    Ok(lists::from_slice(heap, &elements))
}

/// SRFI 146's `mapping->alist` and `hashmap->alist`: the list of the pairs
/// of the keys and values, in the order the collection reads in.
fn to_alist(heap: &mut Heap, a: Value, kind: Kind) -> Result<Value, Error> {
    let mut entries = Vec::new();
    narrow(heap, a, kind)?.for_each_entry(heap, |key, value| entries.push((key, value)));
    Ok(entries
        .into_iter()
        .rev()
        .fold(Value::EmptyList, |rest, (key, value)| {
            let entry = Value::Pair(heap.cons(key, value));
            Value::Pair(heap.cons(entry, rest))
        }))
}

/// SRFI 146's `mapping-copy` and `hashmap-copy`: a new collection of the
/// same entries, which shares their tree or trie.
fn copy(heap: &mut Heap, a: Value, kind: Kind) -> Result<Value, Error> {
    Ok(narrow(heap, a, kind)?.share(heap))
}

/// `mapping-entries` and `hashmap-entries`, whose slot is a collection of
/// `kind`: the list of its keys and the list of its values, in the order the
/// collection reads in.
pub(crate) fn entries_of(machine: &mut Machine<'_>, kind: Kind) -> Result<Next, Error> {
    let (mut keys, mut values) = (Vec::new(), Vec::new());
    narrow(machine.heap, machine.slot(0), kind)?.for_each_entry(machine.heap, |key, value| {
        keys.push(key);
        values.push(value);
    });
    let keys = lists::from_slice(machine.heap, &keys);
    let values = lists::from_slice(machine.heap, &values);
    Ok(machine.give_values(&[keys, values]))
}

/// `mapping-min-entry` and `mapping-max-entry`, whose slot is a mapping:
/// the key and the value at `end`.
pub(crate) fn extreme(machine: &mut Machine<'_>, end: End) -> Result<Next, Error> {
    let (key, value) = extreme_entry(machine.heap, machine.slot(0), end)?;
    Ok(machine.give_values(&[key, value]))
}

/// Starts `mapping/ordered` or `alist->mapping/ordered`, whose slots are a
/// comparator and what `source` says. SRFI 146: they are "the same as
/// `mapping`" and "`alist->mapping`, except that it is an error if the keys
/// are not in order". In order is strictly ascending, so an equal adjacent
/// key raises, as SRFI 146 says "strictly monotone" of `mapping-catenate`
/// and `mapping-map/monotone`.
///
/// The entries move to the stack above the slots, key then value, where a
/// collection finds them while a comparator's procedure runs. Each key is
/// asked its type test, then whether the key before it precedes it, one ask
/// each, before the tree is built.
pub(crate) fn ordered(machine: &mut Machine<'_>, source: Source) -> Result<Next, Error> {
    let comparator = ordered_comparator(machine.heap, machine.slot(0))?;
    match source {
        Source::Arguments => {
            alternating(&machine.slots()[1..])?;
            machine.push_slots(1);
        }
        Source::Alist => {
            let entries = alist_entries(machine.heap, machine.slot(1))?;
            machine.push_with(|_, values| values.extend(entries));
        }
    }
    admit(machine, comparator, Ending::Build, 0)
}

/// Checks that `arguments` alternate keys and values: a key with no value
/// after it raises.
fn alternating(arguments: &[Value]) -> Result<(), Error> {
    match arguments {
        [.., key] if arguments.len() % 2 == 1 => Err(Error::key_without_value(*key)),
        _ => Ok(()),
    }
}

/// The keys and values of the association list `alist`, alternating.
fn alist_entries(heap: &Heap, alist: Value) -> Result<Vec<Value>, Error> {
    let mut flat = Vec::new();
    let mut pairs = lists::pairs(alist);
    while let Some(pair) = pairs.next(heap) {
        let (key, value) = heap.pair(lists::entry(heap, alist, pair?)?);
        flat.extend([key, value]);
    }
    Ok(flat)
}

/// The key of entry `index` among those above the slots.
fn key(machine: &Machine<'_>, index: usize) -> Value {
    machine.held()[2 * index]
}

/// Asks whether the key at `index` passes the comparator's type test, or
/// ends when no key is left.
fn admit(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    ending: Ending,
    index: usize,
) -> Result<Next, Error> {
    if 2 * index == machine.held().len() {
        return Ok(match ending {
            Ending::Build => build(machine, comparator),
            Ending::Resume => Next::Answer(Answer::Values(0)),
        });
    }
    let appending = Appending {
        append: Append::Admit(index),
        comparator,
        ending,
    };
    let key = key(machine, index);
    comparators::ask_admission(machine, comparator, key, || Pending::Ordered(appending))
        .unwrap_or_else(|| appended(machine, appending, Answer::Truth(true)))
}

/// Resumes an ordered construction with `answer` to what `appending`
/// awaits.
pub(crate) fn appended(
    machine: &mut Machine<'_>,
    appending: Appending,
    answer: Answer,
) -> Result<Next, Error> {
    let Appending {
        append,
        comparator,
        ending,
    } = appending;
    match append {
        Append::Admit(index) => {
            let admitted = key(machine, index);
            comparators::admitted(machine.heap, comparator, admitted, answer)?;
            if index == 0 {
                return admit(machine, comparator, ending, 1);
            }
            machine.push_entry(Pending::Ordered(Appending {
                append: Append::Follow(index),
                comparator,
                ending,
            }));
            let previous = key(machine, index - 1);
            ask(machine, comparator, Question::Ordering(previous, admitted))
        }
        Append::Follow(index) => {
            if !holds(answer) {
                let (previous, followed) = (key(machine, index - 1), key(machine, index));
                return Err(Error::keys_out_of_order(previous, followed));
            }
            admit(machine, comparator, ending, index + 1)
        }
    }
}

/// Answers with the mapping of the entries above the slots, whose keys have
/// all been checked.
fn build(machine: &mut Machine<'_>, comparator: ComparatorHandle) -> Next {
    let entries: Vec<(Value, Value)> = machine
        .held()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[key, value]| (key, value))
        .collect();
    let root = tree::build(machine.heap, &entries);
    let mapping = header(machine.heap, comparator, root);
    machine.give(mapping)
}

#[cfg(test)]
mod tests;
