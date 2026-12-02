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
//! A key of a hashmap is located by [`hashed`], which ends in the same
//! edits.

use super::hashed;
use super::modify::{self, Modify};
use super::range::{self, Cut, Side};
use super::relate;
use super::search;
use super::{
    Collection, Kind, Twin, alist_entries, slot_collection, slot_mapping, take, take_all, tree,
    trie,
};
use crate::builtin::Builtin;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{
    ComparatorHandle, HashmapHandle, Heap, MappingHandle, MappingSlot, TreeNodeHandle,
};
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
shared!(HASHMAP_PROCEDURES, "hashmap", Kind::Hashed);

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
static HASHMAP_STORING: Update = Update::constructor(Kind::Hashed, "hashmap-map", Entries::Pairs);

/// The updater that stores one pair at a time into a collection of `kind`
/// for a stage of another operation: the collection built so far is the
/// first value above the slots, followed by the pair, and the earlier of two
/// equal keys stays.
pub(super) fn storing(kind: Kind) -> &'static Update {
    match kind {
        Kind::Ordered => &MAPPING_STORING,
        Kind::Hashed => &HASHMAP_STORING,
    }
}

static MAPPING_REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor(Kind::Ordered, "mapping-search", Entries::Pairs)
};
static HASHMAP_REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor(Kind::Hashed, "hashmap-search", Entries::Pairs)
};

/// As [`storing`], with the later of two equal keys prevailing.
pub(super) fn replacing(kind: Kind) -> &'static Update {
    match kind {
        Kind::Ordered => &MAPPING_REPLACING,
        Kind::Hashed => &HASHMAP_REPLACING,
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
    /// obj)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Contains(_) | Self::Range(..) | Self::Split(_) => argc == 2,
            Self::RefDefault(_) | Self::Neighbor(_) => argc == 3,
            Self::Ref(_) => (2..=4).contains(&argc),
        }
    }

    /// Which twin the procedure is: the linear one spends its mapping.
    fn twin(self) -> Twin {
        match self {
            Self::Range(_, twin) | Self::Split(twin) => twin,
            Self::Contains(_) | Self::RefDefault(_) | Self::Ref(_) | Self::Neighbor(_) => {
                Twin::Pure
            }
        }
    }

    /// What kind of collection the procedure reads.
    pub(super) fn kind(self) -> Kind {
        match self {
            Self::Contains(kind) | Self::RefDefault(kind) | Self::Ref(kind) => kind,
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
    /// first of them with a key prevails for. An entry of a hashmap also
    /// carries the hash its key has there.
    Others,
}

impl Entries {
    /// How many values an entry of an updater of `kind` takes on the stack.
    const fn stride(self, kind: Kind) -> usize {
        match (self, kind) {
            (Self::Others, Kind::Hashed) => 3,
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
    /// mapping1 mapping2 ...)`, `(mapping-xor mapping1 mapping2)`.
    pub(crate) fn accepts(&self, argc: usize) -> bool {
        match (self.entries, self.rule) {
            (Entries::Others, Rule::Toggle) => argc == 2,
            (Entries::Others, _) => argc >= 1,
            (Entries::Pairs, Rule::Replace) => argc == 3,
            (Entries::Pairs | Entries::Keys, _) => argc >= 1,
            (Entries::Alist | Entries::KeyList, _) => argc == 2,
        }
    }
}

/// What the descent for a key came to.
#[derive(Clone, Copy)]
pub(super) struct Position {
    /// The rank of the entry of the key when `found`, and else the rank at
    /// which an entry of the key goes.
    pub(super) rank: usize,
    pub(super) found: bool,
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
    /// Whether the key precedes the key of `node`, whose tree starts at
    /// rank `before`.
    Descend { node: TreeNodeHandle, before: usize },
    /// Whether the key equals the one of the entry below `rank`, where the
    /// descent ended.
    Match { rank: usize },
    /// Whether the key of an ordered batch follows the one before it, once
    /// its position is known.
    Follow(Position),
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

    /// The hashmap the key is located in, and the key.
    pub(super) fn hashed_subject(self, machine: &Machine<'_>) -> (HashmapHandle, Value) {
        match self {
            Self::Lookup(_) | Self::Modify(_) | Self::Search(..) => match machine.slot(0) {
                Value::Hashmap(collection) => (collection, machine.slot(1)),
                _ => unreachable!("a key is located in a hashmap that was checked"),
            },
            Self::Update { update, index } => match machine.held()[0] {
                Value::Hashmap(collection) => (collection, machine.held()[update.key_at(index)]),
                _ => unreachable!("a key is located in a hashmap that was checked"),
            },
            Self::Probe { base, .. } => match machine.held()[base + relate::TARGET] {
                Value::Hashmap(collection) => (collection, machine.held()[base + relate::KEY]),
                _ => unreachable!("a key is located in a hashmap that was checked"),
            },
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
        u32::try_from(hash.as_count()).expect("a saved hash is below 2^32")
    }

    /// The mapping the key is located in, and the key.
    pub(super) fn subject(self, machine: &Machine<'_>) -> (MappingHandle, Value) {
        match self {
            Self::Lookup(_) | Self::Modify(_) | Self::Search(..) => {
                (slot_mapping(machine, 0), machine.slot(1))
            }
            Self::Update { update, index } => match machine.held()[0] {
                Value::Mapping(collection) => (collection, machine.held()[update.key_at(index)]),
                _ => unreachable!("a key is located in a mapping that was checked"),
            },
            Self::Probe { base, .. } => match machine.held()[base + relate::TARGET] {
                Value::Mapping(collection) => (collection, machine.held()[base + relate::KEY]),
                _ => unreachable!("a key is located in a mapping that was checked"),
            },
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
        take_all(heap, slots, update.kind, update.twin)?;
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
            match arguments {
                [.., key] if arguments.len() % 2 == 1 => Err(Error::key_without_value(*key)),
                _ => Ok(Batch::Arguments),
            }
        }
        Entries::Keys => Ok(Batch::Arguments),
        Entries::Alist => alist_entries(machine.heap, machine.slot(1)).map(Batch::Read),
        Entries::KeyList => lists::elements(machine.heap, machine.slot(1)).map(Batch::Read),
        Entries::Others => Ok(Batch::Read(
            (1..machine.slots().len())
                .flat_map(|index| other_entries(machine, slot_collection(machine, index)))
                .collect(),
        )),
    }
}

/// The values an updater takes of the entries of `other`, a collection in
/// its slots: each key and value, and for a hashmap the hash of the key.
fn other_entries(machine: &Machine<'_>, other: Collection) -> Vec<Value> {
    match other {
        Collection::Ordered(mapping) => {
            let root = machine.heap.mapping(mapping).root;
            tree::entries(machine.heap, root)
                .flat_map(|(key, value)| [key, value])
                .collect()
        }
        Collection::Hashed(hashmap) => {
            let root = machine.heap.hashmap(hashmap).root;
            trie::runs(machine.heap, root)
                .flat_map(|(hash, run)| run.iter().map(move |entry| (hash, entry)))
                .flat_map(|(hash, entry)| [entry.key, entry.value, Value::count(hash as usize)])
                .collect()
        }
    }
}

/// Starts the sequence of asks for the key of `then`.
pub(super) fn locate(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    if then.kind() == Kind::Hashed {
        return hashed::locate(machine, then);
    }
    let (collection, key) = then.subject(machine);
    let comparator = machine.heap.mapping(collection).comparator;
    let locating = Locating {
        then,
        stage: Stage::Admit,
    };
    if machine
        .heap
        .comparator(comparator)
        .kind
        .admits_every_value()
    {
        return located(machine, locating, Answer::Truth(true));
    }
    machine.push_entry(Pending::Locate(locating));
    ask(machine, comparator, Question::TypeTest(key))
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
pub(super) fn locate_admitted(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    if then.kind() == Kind::Hashed {
        return hashed::locate_admitted(machine, then);
    }
    let (collection, key) = then.subject(machine);
    let MappingSlot {
        comparator, root, ..
    } = *machine.heap.mapping(collection);
    descend(machine, then, comparator, key, root, 0)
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
            if !holds(answer) {
                return Err(Error::comparator_type_check_failed(key));
            }
            comparators::reject_nan(machine.heap, comparator, key)?;
            descend(machine, then, comparator, key, root, 0)
        }
        Stage::Descend { node, before } => {
            let node = *machine.heap.tree_node(node);
            if holds(answer) {
                descend(machine, then, comparator, key, node.left, before)
            } else {
                let past = before + tree::len(machine.heap, node.left) + 1;
                descend(machine, then, comparator, key, node.right, past)
            }
        }
        Stage::Match { rank } => {
            let position = if holds(answer) {
                Position {
                    rank: rank - 1,
                    found: true,
                }
            } else {
                Position { rank, found: false }
            };
            found(machine, then, position)
        }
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
/// that starts at rank `before`, or ends the descent when there is none.
fn descend(
    machine: &mut Machine<'_>,
    then: Then,
    comparator: ComparatorHandle,
    key: Value,
    node: tree::Root,
    before: usize,
) -> Result<Next, Error> {
    let Some(node) = node else {
        return meet(machine, then, comparator, key, before);
    };
    let at = machine.heap.tree_node(node).key;
    machine.push_entry(Pending::Locate(Locating {
        then,
        stage: Stage::Descend { node, before },
    }));
    ask(machine, comparator, Question::Ordering(key, at))
}

/// Ends the descent at `rank`: asks whether the key equals the entry
/// below it, if there is one.
fn meet(
    machine: &mut Machine<'_>,
    then: Then,
    comparator: ComparatorHandle,
    key: Value,
    rank: usize,
) -> Result<Next, Error> {
    let Some(below) = rank.checked_sub(1) else {
        return found(machine, then, Position { rank, found: false });
    };
    let (collection, _) = then.subject(machine);
    let root = machine.heap.mapping(collection).root;
    let (stored, _) = tree::entry_at(machine.heap, root, below)
        .expect("a descent ends at a rank within the tree");
    machine.push_entry(Pending::Locate(Locating {
        then,
        stage: Stage::Match { rank },
    }));
    ask(machine, comparator, Question::Equality(stored, key))
}

/// What `then` does with the position of its key. A key of an ordered
/// batch after the first is asked to follow the one before it first.
fn found(machine: &mut Machine<'_>, then: Then, position: Position) -> Result<Next, Error> {
    match then {
        Then::Lookup(lookup) => read(machine, lookup, Place::Ordered(position)),
        Then::Modify(modify) => modify::at(machine, modify, Place::Ordered(position)),
        Then::Search(_, twin) => Ok(search::at(machine, twin, Place::Ordered(position))),
        Then::Probe { .. } => relate::at(machine, Place::Ordered(position)),
        Then::Update { update, index } if update.ordered && index > 0 => {
            let (collection, key) = then.subject(machine);
            let comparator = machine.heap.mapping(collection).comparator;
            let previous = machine.held()[update.key_at(index - 1)];
            machine.push_entry(Pending::Locate(Locating {
                then,
                stage: Stage::Follow(position),
            }));
            ask(machine, comparator, Question::Ordering(previous, key))
        }
        Then::Update { update, index } => settle(machine, update, index, Place::Ordered(position)),
    }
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
            Self::Ordered(Position { found, .. })
            | Self::Hashed(hashed::Position { found, .. }) => found,
        }
    }

    /// The position of a key located in a mapping.
    fn ranked(self) -> Position {
        match self {
            Self::Ordered(position) => position,
            Self::Hashed(_) => unreachable!("only the keys of a mapping are ranked"),
        }
    }

    /// The rank or index of the entry and the hash that [`Place::rebuilt`]
    /// reads back, for a search that keeps a place as numbers.
    pub(super) fn coordinates(self) -> (usize, u32) {
        match self {
            Self::Ordered(Position { rank, .. }) => (rank, 0),
            Self::Hashed(hashed::Position { hash, index, .. }) => (index, hash),
        }
    }

    /// The place of the entry of a collection of `kind` that has the
    /// `coordinates` of a place, which was or was not `found`.
    pub(super) fn rebuilt(kind: Kind, (at, hash): (usize, u32), found: bool) -> Self {
        match kind {
            Kind::Ordered => Self::Ordered(Position { rank: at, found }),
            Kind::Hashed => Self::Hashed(hashed::Position {
                hash,
                index: at,
                found,
            }),
        }
    }
}

/// Edits the accumulated collection for the entry `index` of an updater's
/// batch at `place`, then starts on the next entry or answers.
pub(super) fn settle(
    machine: &mut Machine<'_>,
    update: &'static Update,
    index: usize,
    place: Place,
) -> Result<Next, Error> {
    edit(machine, update, index, place);
    let next = index + 1;
    if update.key_at(next) == machine.held().len() {
        return Ok(finish(machine, update));
    }
    begin(machine, update, next)
}

/// The answer of `lookup` to the place of its key in the collection in
/// slot 0.
pub(super) fn read(machine: &mut Machine<'_>, lookup: Lookup, place: Place) -> Result<Next, Error> {
    let value = Collection::narrowed(machine.slot(0)).value_at(machine.heap, place);
    match lookup {
        Lookup::Contains(_) => Ok(machine.give(Value::Bool(place.found()))),
        Lookup::RefDefault(_) => Ok(machine.give(value.unwrap_or_else(|| machine.slot(2)))),
        Lookup::Ref(kind) => match (value, machine.slots().get(2..)) {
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
    pub(super) fn edit(self, found: bool) -> Edit {
        match (self, found) {
            (Self::Adjoin | Self::Set, false) | (Self::Set | Self::Replace, true) => Edit::Store,
            (Self::Delete | Self::Toggle, true) => Edit::Remove,
            (Self::Toggle, false) => Edit::Store,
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
    if position.found {
        tree::replace(heap, root, position.rank, key, value)
    } else {
        tree::insert(heap, root, position.rank, key, value)
    }
}

/// Changes the accumulated collection, which lies above the slots, as the
/// rule of `update` says for the entry `index` of its batch at `place`: a
/// changed tree or trie goes under a new header that takes the old one's
/// place.
fn edit(machine: &mut Machine<'_>, update: &'static Update, index: usize, place: Place) {
    let collection = Collection::narrowed(machine.held()[0]);
    let key_at = update.key_at(index);
    let edited = match update.rule.edit(place.found()) {
        Edit::Keep => return,
        Edit::Store => {
            let (key, value) = (machine.held()[key_at], machine.held()[key_at + 1]);
            collection.stored(machine.heap, place, key, value)
        }
        Edit::Remove => collection.removed(machine.heap, place),
    };
    machine.set_held(0, edited);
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
