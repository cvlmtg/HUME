//! SRFI 146 mappings and hashmaps, a key-to-value association, and SRFI 113
//! sets and bags, all persistent. A mapping is ordered by a comparator and
//! held as a [`tree`] of heap nodes under a header that names the
//! comparator. A hashmap finds its keys, and a set or a bag its elements, by
//! the comparator's hash and equality, and is held as a [`trie`] under such
//! a header. A bag's entry stores the element with the number of times it
//! occurs, a positive fixnum, in the place of a value.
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
mod range;
pub(crate) mod relate;
pub(crate) mod search;
pub(crate) mod sink;
pub(crate) mod tree;
pub(crate) mod trie;
pub(crate) mod unfold;
pub(crate) mod update;

use crate::builtin::Builtin;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{
    BagHandle, ComparatorHandle, Entry, HashedSlot, HashmapHandle, Heap, HeapRef, MappingHandle,
    MappingSlot, SetHandle,
};
use crate::lists;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;
use update::Place;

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
                    let values: Vec<Value> = narrow(heap, a, $kind)?
                        .entries(heap)
                        .into_iter()
                        .map(|(_, value)| value)
                        .collect();
                    Ok(lists::from_slice(heap, &values))
                }),
                Builtin::operation(Operation::Entries($kind)),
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
    Builtin::operation(Operation::Ordered(Source::Arguments)),
    Builtin::operation(Operation::Ordered(Source::Alist)),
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
    Builtin::operation(Operation::Extreme(End::Min)),
    Builtin::operation(Operation::Extreme(End::Max)),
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
    /// Whether `value` is a collection of this kind, whatever else is true
    /// of it.
    fn holds(self, value: Value) -> bool {
        match self {
            Self::Ordered => matches!(value, Value::Mapping(_)),
            Self::Hashmap => matches!(value, Value::Hashmap(_)),
            Self::Set => matches!(value, Value::Set(_)),
            Self::Bag => matches!(value, Value::Bag(_)),
        }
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
            Self::Bag => stored.as_count(),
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
        match value {
            Value::Hashmap(hashmap) => Self::Hashmap(hashmap),
            Value::Set(set) => Self::Set(set),
            Value::Bag(bag) => Self::Bag(bag),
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
            Self::Trie(Trie::Bag(bag)) => trie::entries(heap, heap.bag(bag).root)
                .map(|entry| entry.value.as_count() as u128)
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
        self.entries(heap)
            .into_iter()
            .flat_map(|(element, stored)| std::iter::repeat_n(element, kind.occurrences(stored)))
            .collect()
    }

    pub(crate) fn comparator(self, heap: &Heap) -> ComparatorHandle {
        match self {
            Self::Ordered(mapping) => heap.mapping(mapping).comparator,
            Self::Trie(trie) => trie.slot(heap).comparator,
        }
    }

    /// The entry `index` places into the order the collection reads in:
    /// key order for a mapping, hash order for a hashmap.
    pub(crate) fn entry_at(self, heap: &Heap, index: usize) -> Option<(Value, Value)> {
        match self {
            Self::Ordered(mapping) => tree::entry_at(heap, heap.mapping(mapping).root, index),
            Self::Trie(trie) => trie::entry_at(heap, trie.slot(heap).root, index)
                .map(|(_, entry)| (entry.key, entry.value)),
        }
    }

    /// The key and value of the entry `index` places into the order the
    /// collection reads in, and for a hashed collection the hash of the key
    /// as stored, which a walk that locates the key in another collection
    /// of the same comparator reuses.
    pub(crate) fn probe_at(self, heap: &Heap, index: usize) -> Option<(Value, Value, Option<u32>)> {
        match self {
            Self::Ordered(_) => self
                .entry_at(heap, index)
                .map(|(key, value)| (key, value, None)),
            Self::Trie(trie) => {
                let (hash, entry) = trie::entry_at(heap, trie.slot(heap).root, index)?;
                Some((entry.key, entry.value, Some(hash)))
            }
        }
    }

    /// A new collection of the entries at the places `chosen` names, which
    /// ascend, into the order the collection reads in, or of the entries at
    /// no such place when `inside` is false. The entries keep their order
    /// and need no ask of the comparator.
    pub(crate) fn picked(self, heap: &mut Heap, chosen: &[usize], inside: bool) -> Value {
        let mut chosen = chosen.iter().copied().peekable();
        match self {
            Self::Ordered(mapping) => {
                let MappingSlot {
                    comparator, root, ..
                } = *heap.mapping(mapping);
                let entries: Vec<(Value, Value)> = tree::entries(heap, root)
                    .enumerate()
                    .filter(|(rank, _)| chosen.next_if_eq(rank).is_some() == inside)
                    .map(|(_, entry)| entry)
                    .collect();
                let root = tree::build(heap, &entries);
                header(heap, comparator, root)
            }
            Self::Trie(trie) => {
                let HashedSlot {
                    comparator, root, ..
                } = *trie.slot(heap);
                let entries: Vec<(u32, Entry)> = trie::runs(heap, root)
                    .flat_map(|(hash, run)| run.iter().map(move |entry| (hash, entry)))
                    .enumerate()
                    .filter(|(index, _)| chosen.next_if_eq(index).is_some() == inside)
                    .map(|(_, entry)| entry)
                    .collect();
                let root = trie::build(heap, &entries);
                trie_header(heap, trie.kind(), comparator, root)
            }
        }
    }

    /// A new collection of `kind` under the comparator of this one, which is
    /// a set, a hashmap or a bag, over the entries `change` makes of its
    /// own: it takes the place of an entry in the order the collection reads
    /// in and the entry, and returns the entry that stays in its place, or
    /// `None` to drop it. No ask of the comparator is needed, since every
    /// entry keeps its hash.
    fn reshaped(
        self,
        heap: &mut Heap,
        kind: Kind,
        mut change: impl FnMut(usize, Entry) -> Result<Option<Entry>, Error>,
    ) -> Result<Value, Error> {
        let Self::Trie(trie) = self else {
            unreachable!("only a hashed collection is reshaped");
        };
        let HashedSlot {
            comparator, root, ..
        } = *trie.slot(heap);
        let mut kept = Vec::new();
        let entries = trie::runs(heap, root)
            .flat_map(|(hash, run)| run.iter().map(move |entry| (hash, entry)))
            .enumerate();
        for (index, (hash, entry)) in entries {
            if let Some(entry) = change(index, entry)? {
                kept.push((hash, entry));
            }
        }
        let root = trie::build(heap, &kept);
        Ok(trie_header(heap, kind, comparator, root))
    }

    /// The entries, in the order the collection reads in.
    fn entries(self, heap: &Heap) -> Vec<(Value, Value)> {
        match self {
            Self::Ordered(mapping) => tree::entries(heap, heap.mapping(mapping).root).collect(),
            Self::Trie(trie) => trie::entries(heap, trie.slot(heap).root)
                .map(|entry| (entry.key, entry.value))
                .collect(),
        }
    }

    /// A new collection of the same entries, which shares their tree or
    /// trie.
    fn share(self, heap: &mut Heap) -> Value {
        match self {
            Self::Ordered(mapping) => share(heap, mapping),
            Self::Trie(trie) => {
                let HashedSlot {
                    comparator, root, ..
                } = *trie.slot(heap);
                trie_header(heap, trie.kind(), comparator, root)
            }
        }
    }

    /// The entry the collection reads first, the least of a mapping and the
    /// first in hash order of a hashmap: its place, key and value, or `None`
    /// when there is none.
    fn first(self, heap: &Heap) -> Option<(Place, Value, Value)> {
        match self {
            Self::Ordered(mapping) => {
                let (key, value) = tree::entry_at(heap, heap.mapping(mapping).root, 0)?;
                let position = update::Position {
                    rank: 0,
                    found: true,
                };
                Some((Place::Ordered(position), key, value))
            }
            Self::Trie(trie) => {
                let (hash, run) = trie::runs(heap, trie.slot(heap).root).next()?;
                let entry = run.get(0).expect("a run holds an entry");
                let position = hashed::Position {
                    hash,
                    index: 0,
                    found: true,
                };
                Some((Place::Hashed(position), entry.key, entry.value))
            }
        }
    }

    /// Marks the collection spent, as a linear update of SRFI 146 does the
    /// collection it takes. A set or a bag stays as it was: SRFI 113 lets a
    /// linear update leave its argument usable.
    fn spend(self, heap: &mut Heap) {
        match self {
            Self::Ordered(mapping) => heap.spend_mapping(mapping),
            Self::Trie(Trie::Hashmap(hashmap)) => heap.spend_hashmap(hashmap),
            Self::Trie(Trie::Set(_) | Trie::Bag(_)) => {}
        }
    }

    /// The key and value of the entry at `place`, where a key was located in
    /// the collection, or `None` when the key was missing.
    fn entry_at_place(self, heap: &Heap, place: Place) -> Option<(Value, Value)> {
        match (self, place) {
            (Self::Ordered(mapping), Place::Ordered(position)) => position.found.then(|| {
                tree::entry_at(heap, heap.mapping(mapping).root, position.rank)
                    .expect("a found rank is within the tree")
            }),
            (Self::Trie(trie), Place::Hashed(position)) => position.found.then(|| {
                let entry = trie::run(heap, trie.slot(heap).root, position.hash)
                    .get(position.index)
                    .expect("a found index is within the run of its hash");
                (entry.key, entry.value)
            }),
            _ => unreachable!("a key is placed in the kind of collection it was located in"),
        }
    }

    /// The value of the entry at `place`, where a key was located in the
    /// collection, or `None` when the key was missing.
    fn value_at(self, heap: &Heap, place: Place) -> Option<Value> {
        self.entry_at_place(heap, place).map(|(_, value)| value)
    }

    /// A new collection of the same comparator with `key` and `value` stored
    /// at `place`: added where the key goes, or replacing the entry that
    /// holds it.
    fn stored(self, heap: &mut Heap, place: Place, key: Value, value: Value) -> Value {
        match (self, place) {
            (Self::Ordered(mapping), Place::Ordered(position)) => {
                let MappingSlot {
                    comparator, root, ..
                } = *heap.mapping(mapping);
                let root = update::stored(heap, root, position, key, value);
                header(heap, comparator, Some(root))
            }
            (Self::Trie(trie), Place::Hashed(position)) => {
                let HashedSlot {
                    comparator, root, ..
                } = *trie.slot(heap);
                let root = if position.found {
                    trie::replace(heap, root, position.hash, position.index, key, value)
                } else {
                    trie::append(heap, root, position.hash, key, value)
                };
                trie_header(heap, trie.kind(), comparator, Some(root))
            }
            _ => unreachable!("a key is placed in the kind of collection it was located in"),
        }
    }

    /// A new collection of the same comparator without the entry at
    /// `place`, where a key was found.
    fn removed(self, heap: &mut Heap, place: Place) -> Value {
        match (self, place) {
            (Self::Ordered(mapping), Place::Ordered(position)) => {
                let MappingSlot {
                    comparator, root, ..
                } = *heap.mapping(mapping);
                let root = tree::remove(heap, root, position.rank);
                header(heap, comparator, root)
            }
            (Self::Trie(trie), Place::Hashed(position)) => {
                let HashedSlot {
                    comparator, root, ..
                } = *trie.slot(heap);
                let root = trie::remove(heap, root, position.hash, position.index);
                trie_header(heap, trie.kind(), comparator, root)
            }
            _ => unreachable!("a key is placed in the kind of collection it was located in"),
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

/// Whether a procedure of SRFI 146 is the pure one or its linear twin, which
/// spends the mappings it takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Twin {
    Pure,
    Linear,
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
/// takes: a linear twin spends it, which is done once its argument is known
/// to be one.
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

/// As [`take_all`], for a first collection of kind `first` and the rest of
/// kind `rest`.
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

/// A new mapping header over the tree of `mapping`, under its comparator.
fn share(heap: &mut Heap, mapping: MappingHandle) -> Value {
    let MappingSlot {
        comparator, root, ..
    } = *heap.mapping(mapping);
    header(heap, comparator, root)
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
        Kind::Hashmap => Value::Hashmap(heap.alloc_hashmap(slot)),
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

/// The root of the tree of the mapping `value`.
fn root(heap: &Heap, value: Value) -> Result<tree::Root, Error> {
    Ok(heap.mapping(mapping(heap, value)?).root)
}

/// The entry of the mapping `value` at `end` of its key order, or the
/// error of a mapping with none.
fn extreme_entry(heap: &Heap, value: Value, end: End) -> Result<(Value, Value), Error> {
    let root = root(heap, value)?;
    let rank = match end {
        End::Min => Some(0),
        End::Max => tree::len(heap, root).checked_sub(1),
    };
    rank.and_then(|rank| tree::entry_at(heap, root, rank))
        .ok_or_else(|| Error::mapping_empty(value))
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
    let keys: Vec<Value> = narrow(heap, a, kind)?
        .entries(heap)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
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
    let pairs: Vec<Value> = narrow(heap, a, kind)?
        .entries(heap)
        .into_iter()
        .map(|(key, value)| Value::Pair(heap.cons(key, value)))
        .collect();
    Ok(lists::from_slice(heap, &pairs))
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
    let (keys, values): (Vec<Value>, Vec<Value>) = narrow(machine.heap, machine.slot(0), kind)?
        .entries(machine.heap)
        .into_iter()
        .unzip();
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
/// key raises.
///
/// The entries move to the stack above the slots, key then value, where a
/// collection finds them while a comparator's procedure runs. Each key is
/// asked its type test, then whether the key before it precedes it, one ask
/// each, before the tree is built.
pub(crate) fn ordered(machine: &mut Machine<'_>, source: Source) -> Result<Next, Error> {
    let comparator = ordered_comparator(machine.heap, machine.slot(0))?;
    let flat = match source {
        Source::Arguments => {
            let arguments = &machine.slots()[1..];
            if let [.., key] = arguments
                && arguments.len() % 2 == 1
            {
                return Err(Error::key_without_value(*key));
            }
            arguments.to_vec()
        }
        Source::Alist => alist_entries(machine.heap, machine.slot(1))?,
    };
    for value in flat {
        machine.push(value);
    }
    admit(machine, comparator, Ending::Build, 0)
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
    machine.push_entry(Pending::Ordered(Appending {
        append: Append::Admit(index),
        comparator,
        ending,
    }));
    let key = key(machine, index);
    ask(machine, comparator, Question::TypeTest(key))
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
            if !holds(answer) {
                return Err(Error::comparator_type_check_failed(admitted));
            }
            comparators::reject_nan(machine.heap, comparator, admitted)?;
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
