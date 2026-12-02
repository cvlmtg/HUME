//! The procedures of SRFI 146 that take a caller's key: the lookups and
//! the updaters.
//!
//! A key is admitted and located by one sequence of asks, [`Locating`]: its
//! type test, unless the comparator admits every value, then one ordering
//! ask per level of the descent through the tree, then one equality ask
//! against the entry just below where the descent ended, the only one that
//! can equal it. The sequence ends in a [`Position`]: the rank of the entry,
//! or the rank at which the key would be inserted. A position stays valid
//! for the mapping it was found in, since the tree of a mapping never
//! changes.
//!
//! An updater takes a run of keys, each with its value or alone. They lie on
//! the stack above the slots behind the accumulated mapping, which each
//! edit replaces with a new header over the edited tree, so a collection at
//! any ask finds every object the batch holds.
//!
//! A key of a hashmap, or an element of a set or a bag, is located by
//! [`hashed`], which ends in the same edits. What an edit does to the count
//! of a bag's element is decided in [`counts`].

use super::hashed;
use super::modify::{self, Modify};
use super::range::{self, Cut, Side};
use super::relate;
use super::search;
use super::{
    Collection, Kind, Trie, Twin, UNREAD, alist_entries, alternating, counts, slot_collection,
    slot_mapping, take, take_each, tree, trie,
};
use crate::builtin::{self, Builtin};
use crate::comparators::hash::{hash_value, stored_hash};
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, Heap, MappingHandle, MappingSlot, TreeNode, TreeNodeHandle};
use crate::lists;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The procedures that mappings and hashmaps share and that take a caller's
/// key or build from keys, as a table of those of `$kind` named from
/// `$prefix`.
macro_rules! shared {
    ($table:ident, $prefix:literal, $kind:expr) => {
        pub(crate) const $table: &[Builtin] = &[
            Builtin::operation(Operation::Lookup(Lookup::Contains($kind))),
            Builtin::operation(Operation::Lookup(Lookup::RefDefault($kind))),
            Builtin::operation(Operation::Lookup(Lookup::Ref($kind))),
            updater(&Update::constructor($kind, $prefix, Entries::Pairs)),
            updater(&Update::constructor(
                $kind,
                concat!("alist->", $prefix),
                Entries::Alist,
            )),
            updater(&Update::linear(
                $kind,
                concat!("alist->", $prefix, "!"),
                Rule::Adjoin,
                Entries::Alist,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-adjoin"),
                Rule::Adjoin,
                Entries::Pairs,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-adjoin!"),
                Rule::Adjoin,
                Entries::Pairs,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-set"),
                Rule::Set,
                Entries::Pairs,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-set!"),
                Rule::Set,
                Entries::Pairs,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-replace"),
                Rule::Replace,
                Entries::Pairs,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-replace!"),
                Rule::Replace,
                Entries::Pairs,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-delete"),
                Rule::Delete,
                Entries::Keys,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-delete!"),
                Rule::Delete,
                Entries::Keys,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-delete-all"),
                Rule::Delete,
                Entries::KeyList,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-delete-all!"),
                Rule::Delete,
                Entries::KeyList,
            )),
            updater(&Update::combining(
                $kind,
                concat!($prefix, "-union"),
                Rule::Adjoin,
                Twin::Pure,
            )),
            updater(&Update::combining(
                $kind,
                concat!($prefix, "-union!"),
                Rule::Adjoin,
                Twin::Linear,
            )),
            updater(&Update::combining(
                $kind,
                concat!($prefix, "-xor"),
                Rule::Toggle,
                Twin::Pure,
            )),
            updater(&Update::combining(
                $kind,
                concat!($prefix, "-xor!"),
                Rule::Toggle,
                Twin::Linear,
            )),
        ];
    };
}

shared!(MAPPING_PROCEDURES, "mapping", Kind::Ordered);
shared!(HASHMAP_PROCEDURES, "hashmap", Kind::Hashmap);

/// The procedures of SRFI 113 that take a caller's element or build from
/// elements, as a table of those of `$kind` named from `$prefix`.
macro_rules! elements {
    ($table:ident, $prefix:literal, $kind:expr) => {
        pub(crate) const $table: &[Builtin] = &[
            Builtin::operation(Operation::Lookup(Lookup::Contains($kind))),
            Builtin::operation(Operation::Lookup(Lookup::Member($kind))),
            updater(&Update::constructor($kind, $prefix, Entries::Keys)),
            updater(&Update::constructor(
                $kind,
                concat!("list->", $prefix),
                Entries::KeyList,
            )),
            updater(&Update::linear(
                $kind,
                concat!("list->", $prefix, "!"),
                Rule::Adjoin,
                Entries::KeyList,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-adjoin"),
                Rule::Adjoin,
                Entries::Keys,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-adjoin!"),
                Rule::Adjoin,
                Entries::Keys,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-replace"),
                Rule::Replace,
                Entries::Keys,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-replace!"),
                Rule::Replace,
                Entries::Keys,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-delete"),
                Rule::Delete,
                Entries::Keys,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-delete!"),
                Rule::Delete,
                Entries::Keys,
            )),
            updater(&Update::pure(
                $kind,
                concat!($prefix, "-delete-all"),
                Rule::Delete,
                Entries::KeyList,
            )),
            updater(&Update::linear(
                $kind,
                concat!($prefix, "-delete-all!"),
                Rule::Delete,
                Entries::KeyList,
            )),
        ];
    };
}

elements!(SET_PROCEDURES, "set", Kind::Set);
elements!(BAG_PROCEDURES, "bag", Kind::Bag);

/// The union and the symmetric difference of sets, and their linear twins.
pub(crate) const SET_THEORY: &[Builtin] = &[
    updater(&Update::combining(
        Kind::Set,
        "set-union",
        Rule::Adjoin,
        Twin::Pure,
    )),
    updater(&Update::combining(
        Kind::Set,
        "set-union!",
        Rule::Adjoin,
        Twin::Linear,
    )),
    updater(&Update::combining(
        Kind::Set,
        "set-xor",
        Rule::Toggle,
        Twin::Pure,
    )),
    updater(&Update::combining(
        Kind::Set,
        "set-xor!",
        Rule::Toggle,
        Twin::Linear,
    )),
];

/// The union, the symmetric difference and the sum of bags, and their linear
/// twins, which combine the counts of an element in each bag.
pub(crate) const BAG_THEORY: &[Builtin] = &[
    updater(&Update::combining(
        Kind::Bag,
        "bag-union",
        Rule::Max,
        Twin::Pure,
    )),
    updater(&Update::combining(
        Kind::Bag,
        "bag-union!",
        Rule::Max,
        Twin::Linear,
    )),
    updater(&Update::combining(
        Kind::Bag,
        "bag-xor",
        Rule::Toggle,
        Twin::Pure,
    )),
    updater(&Update::combining(
        Kind::Bag,
        "bag-xor!",
        Rule::Toggle,
        Twin::Linear,
    )),
    updater(&Update::combining(
        Kind::Bag,
        "bag-sum",
        Rule::Adjoin,
        Twin::Pure,
    )),
    updater(&Update::combining(
        Kind::Bag,
        "bag-sum!",
        Rule::Adjoin,
        Twin::Linear,
    )),
];

/// The other procedures only bags have that take a caller's element: the
/// count of an element, the construction from an association list of
/// counts, the change of a count, and the sum of a bag and a set.
pub(crate) const BAG_COUNTS: &[Builtin] = &[
    Builtin::operation(Operation::Lookup(Lookup::Occurrences)),
    updater(&Update::constructor(
        Kind::Bag,
        "alist->bag",
        Entries::Alist,
    )),
    updater(&Update::linear(
        Kind::Bag,
        "bag-increment!",
        Rule::Raise,
        Entries::Pairs,
    )),
    updater(&Update::linear(
        Kind::Bag,
        "bag-decrement!",
        Rule::Lower,
        Entries::Pairs,
    )),
    updater(&Update::absorbing(Kind::Bag, "set->bag!", Kind::Set)),
];

/// The procedures that locate and update only mappings have, besides the
/// constructors of ordered runs.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::Lookup(Lookup::Neighbor(Side::Before))),
    Builtin::operation(Operation::Lookup(Lookup::Neighbor(Side::After))),
    Builtin::operation(Operation::Lookup(Lookup::Split(Twin::Pure))),
    Builtin::operation(Operation::Lookup(Lookup::Split(Twin::Linear))),
    updater(&Update::ordered(
        "alist->mapping/ordered!",
        Rule::Adjoin,
        Entries::Alist,
    )),
];

const fn updater(update: &'static Update) -> Builtin {
    Builtin::operation(Operation::Update(update))
}

static MAPPING_STORING: Update = Update::constructor(Kind::Ordered, "mapping-map", Entries::Pairs);
static HASHMAP_STORING: Update = Update::constructor(Kind::Hashmap, "hashmap-map", Entries::Pairs);
static SET_STORING: Update = Update::constructor(Kind::Set, "set-map", Entries::Keys);
static BAG_STORING: Update = Update::constructor(Kind::Bag, "bag-map", Entries::Keys);

/// The updater that stores one pair at a time, or one element for a set or
/// a bag, into a collection of `kind` for a stage of another operation: the
/// collection built so far is the first value above the slots, followed by
/// the pair or the element, and the earlier of two equal keys stays.
pub(super) fn storing(kind: Kind) -> &'static Update {
    match kind {
        Kind::Ordered => &MAPPING_STORING,
        Kind::Hashmap => &HASHMAP_STORING,
        Kind::Set => &SET_STORING,
        Kind::Bag => &BAG_STORING,
    }
}

static MAPPING_REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor(Kind::Ordered, "mapping-search", Entries::Pairs)
};
static HASHMAP_REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor(Kind::Hashmap, "hashmap-search", Entries::Pairs)
};
static SET_REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor(Kind::Set, "set-search!", Entries::Keys)
};
static BAG_REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor(Kind::Bag, "bag-search!", Entries::Pairs)
};

/// As [`storing`], with the later of two equal keys prevailing.
pub(super) fn replacing(kind: Kind) -> &'static Update {
    match kind {
        Kind::Ordered => &MAPPING_REPLACING,
        Kind::Hashmap => &HASHMAP_REPLACING,
        Kind::Set => &SET_REPLACING,
        Kind::Bag => &BAG_REPLACING,
    }
}

/// The procedures that read by where a key stands, one per cut and twin.
pub(crate) const RANGES: &[Builtin] = &[
    ranged(Cut::Less, Twin::Pure),
    ranged(Cut::Less, Twin::Linear),
    ranged(Cut::LessOrEqual, Twin::Pure),
    ranged(Cut::LessOrEqual, Twin::Linear),
    ranged(Cut::Equal, Twin::Pure),
    ranged(Cut::Equal, Twin::Linear),
    ranged(Cut::GreaterOrEqual, Twin::Pure),
    ranged(Cut::GreaterOrEqual, Twin::Linear),
    ranged(Cut::Greater, Twin::Pure),
    ranged(Cut::Greater, Twin::Linear),
];

const fn ranged(cut: Cut, twin: Twin) -> Builtin {
    Builtin::operation(Operation::Lookup(Lookup::Range(cut, twin)))
}

/// A procedure that reads a collection by one key: the key in slot 1 of the
/// collection in slot 0.
#[derive(Clone, Copy)]
pub(crate) enum Lookup {
    /// `mapping-contains?` or `hashmap-contains?`.
    Contains(Kind),
    /// `mapping-ref/default` or `hashmap-ref/default`.
    RefDefault(Kind),
    /// `mapping-ref` or `hashmap-ref`: the value, handed to the `success`
    /// procedure when there is one, or else what the `failure` procedure
    /// returns.
    Ref(Kind),
    /// `set-member`: the element stored, or the default in slot 2.
    Member(Kind),
    /// `bag-element-count`: the number of occurrences of the element.
    Occurrences,
    /// `mapping-key-predecessor` or `mapping-key-successor`.
    Neighbor(Side),
    /// A `mapping-range` procedure, or its linear twin.
    Range(Cut, Twin),
    /// `mapping-split`, or its linear twin: the five ranges as five values.
    Split(Twin),
}

impl Lookup {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Contains(kind) => super::named!(kind, "-contains?"),
            Self::RefDefault(kind) => super::named!(kind, "-ref/default"),
            Self::Ref(kind) => super::named!(kind, "-ref"),
            Self::Member(kind) => super::named!(kind, "-member"),
            Self::Occurrences => "bag-element-count",
            Self::Neighbor(side) => side.name(),
            Self::Range(cut, twin) => cut.name(twin),
            Self::Split(Twin::Pure) => "mapping-split",
            Self::Split(Twin::Linear) => "mapping-split!",
        }
    }

    /// SRFI 146: `(mapping-contains? mapping key)`,
    /// `(mapping-ref/default mapping key default)`, `(mapping-ref mapping
    /// key [failure [success]])`, `(mapping-key-predecessor mapping obj
    /// failure)`, `(mapping-range< mapping obj)`, `(mapping-split mapping
    /// obj)`. SRFI 113: `(set-member set element default)`, `(bag-element-count
    /// bag element)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Contains(_) | Self::Occurrences | Self::Range(..) | Self::Split(_) => argc == 2,
            Self::RefDefault(_) | Self::Member(_) | Self::Neighbor(_) => argc == 3,
            Self::Ref(_) => (2..=4).contains(&argc),
        }
    }

    /// Which twin the procedure is: the linear one spends its mapping.
    fn twin(self) -> Twin {
        match self {
            Self::Range(_, twin) | Self::Split(twin) => twin,
            Self::Contains(_)
            | Self::RefDefault(_)
            | Self::Ref(_)
            | Self::Member(_)
            | Self::Occurrences
            | Self::Neighbor(_) => Twin::Pure,
        }
    }

    /// What kind of collection the procedure reads.
    pub(super) fn kind(self) -> Kind {
        match self {
            Self::Contains(kind)
            | Self::RefDefault(kind)
            | Self::Ref(kind)
            | Self::Member(kind) => kind,
            Self::Occurrences => Kind::Bag,
            Self::Neighbor(_) | Self::Range(..) | Self::Split(_) => Kind::Ordered,
        }
    }
}

/// Where an updater gets the collection it starts from.
#[derive(Clone, Copy)]
enum Origin {
    /// The empty collection of the comparator in slot 0.
    Comparator,
    /// The collection in slot 0.
    Collection,
    /// The collection in slot 0, which is one of the collections in the
    /// slots, all of which the updater takes.
    Slots,
}

/// What an updater does with a key, by whether the mapping holds it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// Add it when missing: the earlier association prevails.
    Adjoin,
    /// Add it, or replace the association it has: the later prevails.
    Set,
    /// Replace the association it has, if any.
    Replace,
    /// Remove its association, if any.
    Delete,
    /// Remove its association, or add it when there is none.
    Toggle,
    /// For bags: keep the larger of the count held and the count brought.
    Max,
    /// For bags: add the count brought, which may be negative, stopping at
    /// zero.
    Raise,
    /// For bags: take away the count brought, which may be negative,
    /// stopping at zero.
    Lower,
}

/// What the keys of an updater come from.
#[derive(Clone, Copy)]
enum Entries {
    /// The arguments after slot 0, alternating keys and values.
    Pairs,
    /// The arguments after slot 0, keys.
    Keys,
    /// The association list in slot 1.
    Alist,
    /// The list of keys in slot 1.
    KeyList,
    /// The entries of the collections in the slots after slot 0, which the
    /// first of them with a key prevails for. An entry of a hashmap, a set or
    /// a bag also carries the hash its key has there.
    Others,
}

impl Entries {
    /// How many values an entry of an updater of `kind` takes on the stack.
    const fn stride(self, kind: Kind) -> usize {
        match (self, kind) {
            (Self::Others, Kind::Hashmap | Kind::Set | Kind::Bag) => 3,
            (Self::Pairs | Self::Alist | Self::Others, _) => 2,
            (Self::Keys | Self::KeyList, _) => 1,
        }
    }
}

/// An updating procedure, or a constructor that is one over an empty
/// collection.
pub(crate) struct Update {
    name: &'static str,
    /// What kind of collection it takes and makes.
    pub(super) kind: Kind,
    origin: Origin,
    pub(super) rule: Rule,
    entries: Entries,
    /// Whether it is a linear update, which spends the collection it takes.
    twin: Twin,
    /// Whether the keys it takes must ascend, each after the one before.
    ordered: bool,
    /// What kind the collections after the first are, for an updater whose
    /// entries come from collections.
    others: Kind,
}

impl Update {
    /// A constructor: `Adjoin` over the empty collection of a comparator.
    const fn constructor(kind: Kind, name: &'static str, entries: Entries) -> Self {
        Self {
            name,
            kind,
            origin: Origin::Comparator,
            rule: Rule::Adjoin,
            entries,
            twin: Twin::Pure,
            ordered: false,
            others: kind,
        }
    }

    /// An updater of a collection of `kind` that leaves it as it is.
    const fn pure(kind: Kind, name: &'static str, rule: Rule, entries: Entries) -> Self {
        Self {
            name,
            kind,
            origin: Origin::Collection,
            rule,
            entries,
            twin: Twin::Pure,
            ordered: false,
            others: kind,
        }
    }

    /// An updater of a collection of `kind` that spends it.
    const fn linear(kind: Kind, name: &'static str, rule: Rule, entries: Entries) -> Self {
        Self {
            twin: Twin::Linear,
            ..Self::pure(kind, name, rule, entries)
        }
    }

    /// An updater of the collection of `kind` in slot 0 by the entries of
    /// the collections after it.
    const fn combining(kind: Kind, name: &'static str, rule: Rule, twin: Twin) -> Self {
        Self {
            name,
            kind,
            origin: Origin::Slots,
            rule,
            entries: Entries::Others,
            twin,
            ordered: false,
            others: kind,
        }
    }

    /// The linear updater of a collection of `kind` by the elements of the
    /// one collection of kind `others` after it.
    const fn absorbing(kind: Kind, name: &'static str, others: Kind) -> Self {
        Self {
            others,
            ..Self::combining(kind, name, Rule::Adjoin, Twin::Linear)
        }
    }

    /// A linear updater of a mapping whose keys must ascend.
    const fn ordered(name: &'static str, rule: Rule, entries: Entries) -> Self {
        Self {
            ordered: true,
            ..Self::linear(Kind::Ordered, name, rule, entries)
        }
    }

    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    /// The index above the slots of the key of the entry `index` of the
    /// batch, which follows the accumulated collection.
    pub(super) fn key_at(&self, index: usize) -> usize {
        1 + self.entries.stride(self.kind) * index
    }

    /// SRFI 146: `(mapping comparator arg ...)`, `(alist->mapping
    /// comparator alist)`, `(mapping-adjoin mapping arg ...)`,
    /// `(mapping-replace mapping key value)`, `(mapping-delete mapping key
    /// ...)`, `(mapping-delete-all mapping key-list)`, `(mapping-union
    /// mapping1 mapping2 ...)`, `(mapping-xor mapping1 mapping2)`. SRFI 113:
    /// `(set comparator element ...)`, `(set-replace set element)`, `(bag-sum
    /// bag1 bag2 ...)`, `(bag-increment! bag element count)`, `(set->bag!
    /// bag set)`.
    pub(crate) fn accepts(&self, argc: usize) -> bool {
        match (self.entries, self.rule) {
            (Entries::Others, Rule::Toggle) => argc == 2,
            (Entries::Others, _) if self.others != self.kind => argc == 2,
            (Entries::Others, _) => argc >= 1,
            (Entries::Pairs, Rule::Replace | Rule::Raise | Rule::Lower) => argc == 3,
            (Entries::Keys, Rule::Replace) => argc == 2,
            (Entries::Pairs | Entries::Keys, _) => argc >= 1,
            (Entries::Alist | Entries::KeyList, _) => argc == 2,
        }
    }
}

/// What the descent for a key came to.
#[derive(Clone, Copy)]
pub(super) struct Position {
    /// The rank of the entry of the key when it is found, and else the rank
    /// at which an entry of the key goes.
    pub(super) rank: usize,
    /// The node of the entry of the key when it is found.
    pub(super) node: Option<TreeNodeHandle>,
}

impl Position {
    pub(super) fn found(self) -> bool {
        self.node.is_some()
    }
}

/// What a position is for.
#[derive(Clone, Copy)]
pub(super) enum Then {
    /// The read `lookup` of the key in slot 1 of the collection in slot 0.
    Lookup(Lookup),
    /// The change `modify` makes at the key in slot 1 of the collection in
    /// slot 0.
    Modify(Modify),
    /// The search of the key in slot 1 of the collection in slot 0, which
    /// the `twin` procedure of that kind makes.
    Search(Kind, Twin),
    /// The edit by `update` for the entry `index` of its batch.
    Update {
        update: &'static Update,
        index: usize,
    },
    /// The walk of the entries of one collection of `kind` through another,
    /// whose values start at index `base` above the slots: the source, the
    /// collection the key is located in, the key, its value and, for a
    /// hashmap, the hash the key has in the source.
    Probe { base: usize, kind: Kind },
}

/// What a key's sequence of asks awaits an answer about.
#[derive(Clone, Copy)]
enum Stage {
    /// Whether the key passes the type test.
    Admit,
    /// Whether the key precedes the key of `node`, the root of the tree
    /// `descent` is at.
    Descend {
        node: TreeNodeHandle,
        descent: Descent,
    },
    /// Whether the key equals the one of the entry of `below`, the entry
    /// below `rank`, where the descent ended.
    Match { rank: usize, below: TreeNodeHandle },
    /// Nothing: the mapping is empty, and the key goes back to the driver to
    /// be found missing at rank 0.
    Missing,
    /// Whether the key of an ordered batch follows the one before it, once
    /// its position is known.
    Follow(Position),
}

/// Where a descent is: at a tree that starts at rank `before`, below the
/// node `below` of the entry of rank `before - 1`, which is the last node
/// the descent went right at, or none at rank 0.
#[derive(Clone, Copy)]
struct Descent {
    before: usize,
    below: Option<TreeNodeHandle>,
}

impl Descent {
    const TOP: Self = Self {
        before: 0,
        below: None,
    };
}

/// The pending entry of a key's sequence of asks.
#[derive(Clone, Copy)]
pub(crate) struct Locating {
    then: Then,
    stage: Stage,
}

impl Then {
    /// What kind of collection the key is located in.
    fn kind(self) -> Kind {
        match self {
            Self::Lookup(lookup) => lookup.kind(),
            Self::Update { update, .. } => update.kind,
            Self::Modify(modify) => modify.kind(),
            Self::Search(kind, _) | Self::Probe { kind, .. } => kind,
        }
    }

    /// The collection the key is located in, and the key.
    #[inline]
    fn subject_values(self, machine: &Machine<'_>) -> (Value, Value) {
        match self {
            Self::Lookup(_) | Self::Modify(_) | Self::Search(..) => {
                (machine.slot(0), machine.slot(1))
            }
            Self::Update { update, index } => {
                (machine.held()[0], machine.held()[update.key_at(index)])
            }
            Self::Probe { base, .. } => (
                machine.held()[base + relate::TARGET],
                machine.held()[base + relate::KEY],
            ),
        }
    }

    /// The hashmap, set or bag the key is located in, and the key.
    pub(super) fn hashed_subject(self, machine: &Machine<'_>) -> (Trie, Value) {
        let (collection, key) = self.subject_values(machine);
        (Trie::narrowed(collection), key)
    }

    /// Whether the key is the last its procedure locates: the one key of a
    /// lookup, a change or a search, or the last of an updater's batch. A
    /// walk of the entries of another collection goes on to its next entry.
    pub(super) fn is_last_key(self, machine: &Machine<'_>) -> bool {
        match self {
            Self::Lookup(_) | Self::Modify(_) | Self::Search(..) => true,
            Self::Update { update, index } => update.key_at(index + 1) == machine.held().len(),
            Self::Probe { .. } => false,
        }
    }

    /// The hash the key of an entry taken from another hashmap of the same
    /// comparator has there, which its location in this one reuses.
    pub(super) fn stored_hash(self, machine: &Machine<'_>) -> u32 {
        let hash = match self {
            Self::Probe { base, .. } => machine.held()[base + relate::HASH],
            Self::Update { update, index } => machine.held()[update.key_at(index) + 2],
            Self::Lookup(_) | Self::Modify(_) | Self::Search(..) => {
                unreachable!("only the entries of another hashmap carry a hash")
            }
        };
        stored_hash(hash)
    }

    /// The mapping the key is located in, and the key.
    pub(super) fn subject(self, machine: &Machine<'_>) -> (MappingHandle, Value) {
        match self.subject_values(machine) {
            (Value::Mapping(collection), key) => (collection, key),
            _ => unreachable!("a key is located in a mapping that was checked"),
        }
    }

    /// What it does with the place of its key.
    pub(super) fn at(self, machine: &mut Machine<'_>, place: Place) -> Result<Next, Error> {
        match self {
            Self::Lookup(lookup) => read(machine, lookup, place),
            Self::Modify(modify) => modify::at(machine, modify, place),
            Self::Update { update, index } => settle(machine, update, index, place),
            Self::Search(_, twin) => Ok(search::at(machine, twin, place)),
            Self::Probe { .. } => relate::at(machine, place),
        }
    }
}

/// Starts a lookup, whose slots are a collection, a key and what `lookup`
/// takes besides.
pub(crate) fn lookup(machine: &mut Machine<'_>, lookup: Lookup) -> Result<Next, Error> {
    take(machine.heap, machine.slot(0), lookup.kind(), lookup.twin())?;
    locate(machine, Then::Lookup(lookup))
}

/// Starts an updater, whose slots are the collection or comparator it
/// starts from and what its entries come from.
///
/// SRFI 146: a linear update marks the collection it takes spent, which it
/// does once its arguments are checked and before it asks anything.
pub(crate) fn start(machine: &mut Machine<'_>, update: &'static Update) -> Result<Next, Error> {
    if let Origin::Slots = update.origin {
        let (heap, slots) = machine.heap_and_slots();
        take_each(heap, slots, update.kind, update.others, update.twin)?;
    }
    let batch = batch(machine, update)?;
    let start = match update.origin {
        Origin::Comparator => {
            let comparator = update.kind.comparator(machine.heap, machine.slot(0))?;
            update.kind.empty(machine.heap, comparator)
        }
        Origin::Collection => {
            take(machine.heap, machine.slot(0), update.kind, update.twin)?;
            machine.slot(0)
        }
        Origin::Slots => machine.slot(0),
    };
    machine.push(start);
    match batch {
        Batch::Arguments => machine.push_slots(1),
        Batch::Read(values) => values.into_iter().for_each(|value| machine.push(value)),
    }
    if machine.held().len() == 1 {
        return Ok(finish(machine, update));
    }
    begin(machine, update, 0)
}

/// Where the keys of an updater, each followed by its value when it has
/// one, come from.
enum Batch {
    /// The arguments after slot 0.
    Arguments,
    /// The values read from a list or from mappings.
    Read(Vec<Value>),
}

/// Where the keys of `update` are, once they are known to be well formed.
fn batch(machine: &Machine<'_>, update: &Update) -> Result<Batch, Error> {
    match update.entries {
        Entries::Pairs => {
            let arguments = &machine.slots()[1..];
            alternating(arguments)?;
            match arguments {
                [_, count] if matches!(update.rule, Rule::Raise | Rule::Lower) => {
                    counts::signed(*count).map(|_| Batch::Arguments)
                }
                _ => Ok(Batch::Arguments),
            }
        }
        Entries::Keys => Ok(Batch::Arguments),
        Entries::Alist => {
            let entries = alist_entries(machine.heap, machine.slot(1))?;
            if update.kind == Kind::Bag {
                entries
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .try_for_each(|&[_, count]| builtin::index(count).map(drop))?;
            }
            Ok(Batch::Read(entries))
        }
        Entries::KeyList => lists::elements(machine.heap, machine.slot(1)).map(Batch::Read),
        Entries::Others => Ok(Batch::Read(
            (1..machine.slots().len())
                .flat_map(|index| other_entries(machine, slot_collection(machine, index)))
                .collect(),
        )),
    }
}

/// The values an updater takes of the entries of `other`, a collection in
/// its slots: each key and value, and for a hashmap, a set or a bag the hash
/// of the key. A set's element, which has no value, comes with the count of
/// one occurrence, for the updater that adds it to a bag.
fn other_entries(machine: &Machine<'_>, other: Collection) -> Vec<Value> {
    let unread = other.kind() == Kind::Set;
    let mut values = Vec::new();
    for (key, value, hash) in other.entries(machine.heap) {
        let value = if unread { Kind::Bag.single() } else { value };
        values.extend([key, value]);
        values.extend(hash.map(hash_value));
    }
    values
}

/// Starts the sequence of asks for the key of `then`.
pub(super) fn locate(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    if then.kind() != Kind::Ordered {
        return hashed::locate(machine, then);
    }
    let (collection, key) = then.subject(machine);
    let comparator = machine.heap.mapping(collection).comparator;
    let locating = Locating {
        then,
        stage: Stage::Admit,
    };
    if let Some(asked) =
        comparators::ask_admission(machine, comparator, key, || Pending::Locate(locating))
    {
        return asked;
    }
    if machine.heap.mapping(collection).root.is_none() {
        return Ok(through_driver(machine, locating, Answer::Truth(true)));
    }
    located(machine, locating, Answer::Truth(true))
}

/// Starts the asks for the entry `index` of an updater's batch. The entries
/// of other mappings are located without a type test.
fn begin(machine: &mut Machine<'_>, update: &'static Update, index: usize) -> Result<Next, Error> {
    let then = Then::Update { update, index };
    match update.entries {
        Entries::Others => locate_admitted(machine, then),
        _ => locate(machine, then),
    }
}

/// Starts the descent for the key of `then`, which was taken from a
/// collection of the comparator it is located under, so it has passed the
/// type test and, in a hashmap, has the hash it was stored with.
///
/// In an empty mapping the key is missing, as the equality ask of an entry
/// below rank 0 that is not there would answer.
pub(super) fn locate_admitted(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    if then.kind() != Kind::Ordered {
        return hashed::locate_admitted(machine, then);
    }
    let (collection, key) = then.subject(machine);
    let MappingSlot {
        comparator, root, ..
    } = *machine.heap.mapping(collection);
    if root.is_none() {
        let locating = Locating {
            then,
            stage: Stage::Missing,
        };
        return Ok(through_driver(machine, locating, Answer::Truth(false)));
    }
    descend(machine, then, comparator, key, root, Descent::TOP)
}

/// Resumes a key's sequence of asks with `answer` to what it awaits. It is
/// inlined into the one arm of [`Machine::resume`] that calls it.
#[inline(always)]
pub(crate) fn located(
    machine: &mut Machine<'_>,
    locating: Locating,
    answer: Answer,
) -> Result<Next, Error> {
    let Locating { then, stage } = locating;
    let (collection, key) = then.subject(machine);
    let MappingSlot {
        comparator, root, ..
    } = *machine.heap.mapping(collection);
    match stage {
        Stage::Admit => {
            comparators::admitted(machine.heap, comparator, key, answer)?;
            descend(machine, then, comparator, key, root, Descent::TOP)
        }
        Stage::Descend { node, descent } => {
            let TreeNode { left, right, .. } = *machine.heap.tree_node(node);
            if holds(answer) {
                descend(machine, then, comparator, key, left, descent)
            } else {
                let past = Descent {
                    before: descent.before + tree::len(machine.heap, left) + 1,
                    below: Some(node),
                };
                descend(machine, then, comparator, key, right, past)
            }
        }
        Stage::Match { rank, below } => {
            let position = if holds(answer) {
                Position {
                    rank: rank - 1,
                    node: Some(below),
                }
            } else {
                Position { rank, node: None }
            };
            found(machine, then, position)
        }
        Stage::Missing => found(
            machine,
            then,
            Position {
                rank: 0,
                node: None,
            },
        ),
        Stage::Follow(position) => {
            let Then::Update { update, index } = then else {
                unreachable!("only the keys of a batch follow one another");
            };
            if !holds(answer) {
                let previous = machine.held()[update.key_at(index - 1)];
                return Err(Error::keys_out_of_order(previous, key));
            }
            settle(machine, update, index, Place::Ordered(position))
        }
    }
}

/// Asks whether the key precedes the key of `node`, the root of the tree
/// `descent` is at, or ends the descent when there is none.
fn descend(
    machine: &mut Machine<'_>,
    then: Then,
    comparator: ComparatorHandle,
    key: Value,
    node: tree::Root,
    descent: Descent,
) -> Result<Next, Error> {
    let Some(node) = node else {
        return meet(machine, then, comparator, key, descent);
    };
    let at = machine.heap.tree_node(node).key;
    machine.push_entry(Pending::Locate(Locating {
        then,
        stage: Stage::Descend { node, descent },
    }));
    ask(machine, comparator, Question::Ordering(key, at))
}

/// Ends `descent` at the rank it reached: asks whether the key equals the
/// entry below it, if there is one.
fn meet(
    machine: &mut Machine<'_>,
    then: Then,
    comparator: ComparatorHandle,
    key: Value,
    descent: Descent,
) -> Result<Next, Error> {
    let rank = descent.before;
    let Some(below) = descent.below else {
        return found(machine, then, Position { rank, node: None });
    };
    let stored = machine.heap.tree_node(below).key;
    machine.push_entry(Pending::Locate(Locating {
        then,
        stage: Stage::Match { rank, below },
    }));
    ask(machine, comparator, Question::Equality(stored, key))
}

/// Resumes the entry of `locating` with `answer` through the driver, which
/// leaves no Rust frame of the keys located before it. A search that needs no
/// ask goes on this way when what `then` does next starts the search for its
/// next key.
fn through_driver(machine: &mut Machine<'_>, locating: Locating, answer: Answer) -> Next {
    machine.push_entry(Pending::Locate(locating));
    Next::Answer(answer)
}

/// What `then` does with the position of its key. A key of an ordered
/// batch after the first is asked to follow the one before it first.
fn found(machine: &mut Machine<'_>, then: Then, position: Position) -> Result<Next, Error> {
    if let Then::Update { update, index } = then
        && update.ordered
        && index > 0
    {
        let (collection, key) = then.subject(machine);
        let comparator = machine.heap.mapping(collection).comparator;
        let previous = machine.held()[update.key_at(index - 1)];
        machine.push_entry(Pending::Locate(Locating {
            then,
            stage: Stage::Follow(position),
        }));
        return ask(machine, comparator, Question::Ordering(previous, key));
    }
    then.at(machine, Place::Ordered(position))
}

/// Where a key stands in the collection it was located in.
#[derive(Clone, Copy)]
pub(super) enum Place {
    Ordered(Position),
    Hashed(hashed::Position),
}

impl Place {
    /// Whether the collection holds the key.
    pub(super) fn found(self) -> bool {
        match self {
            Self::Ordered(position) => position.found(),
            Self::Hashed(position) => position.found(),
        }
    }

    /// The key and value of the entry where the key was found, or `None`
    /// when it was missing.
    pub(super) fn entry(self, heap: &Heap) -> Option<(Value, Value)> {
        match self {
            Self::Ordered(Position { node, .. }) => node.map(|node| {
                let node = heap.tree_node(node);
                (node.key, node.value)
            }),
            Self::Hashed(hashed::Position { index, run, .. }) => run.map(|address| {
                let entry = trie::run_at(heap, address)
                    .get(index)
                    .expect("a found index is within its run");
                (entry.key, entry.value)
            }),
        }
    }

    /// The value of the entry where the key was found, or `None` when it
    /// was missing.
    pub(super) fn value(self, heap: &Heap) -> Option<Value> {
        self.entry(heap).map(|(_, value)| value)
    }

    /// The position of a key located in a mapping.
    fn ranked(self) -> Position {
        match self {
            Self::Ordered(position) => position,
            Self::Hashed(_) => unreachable!("only the keys of a mapping are ranked"),
        }
    }

    /// The numbers of the place: the rank of a mapping's entry, or the
    /// index in its run and the hash of a hashed collection's, which say
    /// where the entry is or would go.
    pub(super) fn numbers(self) -> Numbers {
        match self {
            Self::Ordered(Position { rank, .. }) => Numbers { at: rank, hash: 0 },
            Self::Hashed(hashed::Position { hash, index, .. }) => Numbers { at: index, hash },
        }
    }

    /// The place where a missing key of a collection of `kind` goes, which
    /// `numbers` name.
    pub(super) fn missing(kind: Kind, Numbers { at, hash }: Numbers) -> Self {
        match kind {
            Kind::Ordered => Self::Ordered(Position {
                rank: at,
                node: None,
            }),
            Kind::Hashmap | Kind::Set | Kind::Bag => Self::Hashed(hashed::Position {
                hash,
                index: at,
                run: None,
            }),
        }
    }
}

/// Where an entry is or would go, without its node or run: the rank `at` of
/// a mapping's entry, or the index `at` in the run of `hash` of a hashed
/// collection's.
#[derive(Clone, Copy)]
pub(super) struct Numbers {
    pub(super) at: usize,
    pub(super) hash: u32,
}

/// Edits the accumulated collection for the entry `index` of an updater's
/// batch at `place`, then starts on the next entry or answers.
pub(super) fn settle(
    machine: &mut Machine<'_>,
    update: &'static Update,
    index: usize,
    place: Place,
) -> Result<Next, Error> {
    edit(machine, update, index, place)?;
    let next = index + 1;
    if update.key_at(next) == machine.held().len() {
        return Ok(finish(machine, update));
    }
    begin(machine, update, next)
}

/// The answer of `lookup` to the place of its key in the collection in
/// slot 0.
pub(super) fn read(machine: &mut Machine<'_>, lookup: Lookup, place: Place) -> Result<Next, Error> {
    match lookup {
        Lookup::Contains(_) => Ok(machine.give(Value::Bool(place.found()))),
        Lookup::Member(_) => {
            let element = place.entry(machine.heap);
            Ok(machine.give(element.map_or_else(|| machine.slot(2), |(element, _)| element)))
        }
        Lookup::Occurrences => {
            let count = place.value(machine.heap).unwrap_or(Value::Fixnum(0));
            Ok(machine.give(count))
        }
        Lookup::RefDefault(_) => {
            let value = place.value(machine.heap);
            Ok(machine.give(value.unwrap_or_else(|| machine.slot(2))))
        }
        Lookup::Ref(kind) => match (place.value(machine.heap), machine.slots().get(2..)) {
            (Some(value), Some(&[_, success])) => Ok(machine.tail_call(success, &[value])),
            (Some(value), _) => Ok(machine.give(value)),
            (None, Some(&[failure, ..])) => Ok(machine.tail_call(failure, &[])),
            (None, _) => Err(kind.key_missing(machine.slot(1))),
        },
        Lookup::Neighbor(side) => {
            let root = machine.heap.mapping(slot_mapping(machine, 0)).root;
            match side
                .rank(place.ranked())
                .and_then(|rank| tree::entry_at(machine.heap, root, rank))
            {
                Some((neighbor, _)) => Ok(machine.give(neighbor)),
                None => Ok(machine.tail_call(machine.slot(2), &[])),
            }
        }
        Lookup::Range(cut, _) => {
            let collection = slot_mapping(machine, 0);
            let kept = range::range(machine.heap, collection, cut, place.ranked());
            Ok(machine.give(kept))
        }
        Lookup::Split(_) => {
            let collection = slot_mapping(machine, 0);
            let kept =
                Cut::ALL.map(|cut| range::range(machine.heap, collection, cut, place.ranked()));
            Ok(machine.give_values(&kept))
        }
    }
}

/// How an updater changes the accumulated collection at one key.
pub(super) enum Edit {
    Keep,
    Store,
    Remove,
}

impl Rule {
    /// What the rule does to a mapping, a hashmap or a set at a key that is
    /// or is not found. A bag's counts are [`counts::change`]'s.
    pub(super) fn edit(self, found: bool) -> Edit {
        match (self, found) {
            (Self::Adjoin | Self::Set, false) | (Self::Set | Self::Replace, true) => Edit::Store,
            (Self::Delete | Self::Toggle, true) => Edit::Remove,
            (Self::Toggle, false) => Edit::Store,
            (Self::Max | Self::Raise | Self::Lower, _) => {
                unreachable!("only the counts of a bag combine this way")
            }
            _ => Edit::Keep,
        }
    }
}

/// The tree of `root` with `key` and `value` stored at `position`: added
/// where the key goes, or replacing the entry that holds it.
pub(super) fn stored(
    heap: &mut Heap,
    root: tree::Root,
    position: Position,
    key: Value,
    value: Value,
) -> TreeNodeHandle {
    if position.found() {
        tree::replace(heap, root, position.rank, key, value)
    } else {
        tree::insert(heap, root, position.rank, key, value)
    }
}

/// Changes the accumulated collection, which lies above the slots, as the
/// rule of `update` says for the entry `index` of its batch at `place`: a
/// changed tree or trie goes under a new header that takes the old one's
/// place.
fn edit(
    machine: &mut Machine<'_>,
    update: &'static Update,
    index: usize,
    place: Place,
) -> Result<(), Error> {
    let edited = if update.kind == Kind::Bag {
        edit_counts(machine, update, index, place)?
    } else {
        edit_entry(machine, update, index, place)
    };
    if let Some(edited) = edited {
        machine.set_held(0, edited);
    }
    Ok(())
}

/// The mapping, hashmap or set that results from the rule of `update` at the
/// entry `index` of its batch at `place`, or `None` when it stays as it is.
fn edit_entry(
    machine: &mut Machine<'_>,
    update: &'static Update,
    index: usize,
    place: Place,
) -> Option<Value> {
    let collection = Collection::narrowed(machine.held()[0]);
    match update.rule.edit(place.found()) {
        Edit::Keep => None,
        Edit::Store => {
            let key_at = update.key_at(index);
            let key = machine.held()[key_at];
            let value = if update.kind.has_values() {
                machine.held()[key_at + 1]
            } else {
                UNREAD
            };
            Some(collection.stored(machine.heap, place, key, value))
        }
        Edit::Remove => Some(collection.removed(machine.heap, place.numbers())),
    }
}

/// The bag that results from the rule of `update` at the entry `index` of
/// its batch at `place`, or `None` when the bag stays as it is. The count
/// the batch brings is one for an element alone, and the value that follows
/// the element otherwise.
fn edit_counts(
    machine: &mut Machine<'_>,
    update: &'static Update,
    index: usize,
    place: Place,
) -> Result<Option<Value>, Error> {
    let collection = Collection::narrowed(machine.held()[0]);
    let key_at = update.key_at(index);
    let key = machine.held()[key_at];
    let brought = match update.entries {
        Entries::Keys | Entries::KeyList => 1,
        Entries::Pairs | Entries::Alist | Entries::Others => counts::of(machine.held()[key_at + 1]),
    };
    let held = place.entry(machine.heap);
    let change = counts::change(
        update.rule,
        held.map(|(_, count)| counts::of(count)),
        brought,
    )
    .ok_or_else(|| {
        let (element, count) = held.unwrap_or((key, Value::Fixnum(brought)));
        Error::exact_overflow(&[element, count])
    })?;
    Ok(match change {
        counts::Change::Keep => None,
        counts::Change::Remove => Some(collection.removed(machine.heap, place.numbers())),
        counts::Change::Store {
            brought: true,
            count,
        } => Some(collection.stored(machine.heap, place, key, Value::Fixnum(count))),
        counts::Change::Store { count, .. } => {
            let (element, _) = held.expect("a count that is held is stored for a held element");
            Some(collection.stored(machine.heap, place, element, Value::Fixnum(count)))
        }
    })
}

/// Answers with the collection an updater built. SRFI 146: `mapping-replace`
/// with no such key returns its argument; every other result is a new
/// collection, even when nothing changed.
fn finish(machine: &mut Machine<'_>, update: &'static Update) -> Next {
    let accumulated = machine.held()[0];
    let argument = machine.slot(0);
    let result = match update.origin {
        Origin::Collection | Origin::Slots
            if Collection::narrowed(accumulated) == Collection::narrowed(argument) =>
        {
            if update.rule == Rule::Replace && update.twin == Twin::Pure {
                argument
            } else {
                Collection::narrowed(argument).share(machine.heap)
            }
        }
        _ => accumulated,
    };
    machine.give(result)
}

#[cfg(test)]
mod tests;
