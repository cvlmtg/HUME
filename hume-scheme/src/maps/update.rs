//! The procedures of SRFI 146 that take a caller's key: the lookups and
//! the updaters.
//!
//! A key is admitted and located by one sequence of asks, [`Locating`]: its
//! type test, then one ordering ask per level of the descent through the
//! tree, then one equality ask against the entry just below where the
//! descent ended, the only one that can equal it. The sequence ends in a
//! [`Position`]: the rank of the entry, or the rank at which the key would
//! be inserted. A position stays valid for the mapping it was found in,
//! since the tree of a mapping never changes.
//!
//! An updater takes a run of keys, each with its value or alone. They lie on
//! the stack above the slots behind the accumulated mapping, which each
//! edit replaces with a new header over the edited tree, so a collection at
//! any ask finds every object the batch holds.

use super::modify::{self, Modify};
use super::range::{self, Cut, Side};
use super::relate;
use super::search;
use super::{
    Twin, alist_entries, header, ordered_comparator, share, slot_mapping, take, take_all, tree,
};
use crate::builtin::Builtin;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, Heap, MappingHandle, MappingSlot, TreeNodeHandle};
use crate::lists;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The procedures that locate and update, besides the constructors of
/// ordered runs.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::Lookup(Lookup::Contains)),
    Builtin::operation(Operation::Lookup(Lookup::RefDefault)),
    Builtin::operation(Operation::Lookup(Lookup::Ref)),
    Builtin::operation(Operation::Lookup(Lookup::Neighbor(Side::Before))),
    Builtin::operation(Operation::Lookup(Lookup::Neighbor(Side::After))),
    Builtin::operation(Operation::Lookup(Lookup::Split(Twin::Pure))),
    Builtin::operation(Operation::Lookup(Lookup::Split(Twin::Linear))),
    updater(&Update::constructor("mapping", Entries::Pairs)),
    updater(&Update::constructor("alist->mapping", Entries::Alist)),
    updater(&Update::linear(
        "alist->mapping!",
        Rule::Adjoin,
        Entries::Alist,
    )),
    updater(&Update::ordered(
        "alist->mapping/ordered!",
        Rule::Adjoin,
        Entries::Alist,
    )),
    updater(&Update::pure(
        "mapping-adjoin",
        Rule::Adjoin,
        Entries::Pairs,
    )),
    updater(&Update::linear(
        "mapping-adjoin!",
        Rule::Adjoin,
        Entries::Pairs,
    )),
    updater(&Update::pure("mapping-set", Rule::Set, Entries::Pairs)),
    updater(&Update::linear("mapping-set!", Rule::Set, Entries::Pairs)),
    updater(&Update::pure(
        "mapping-replace",
        Rule::Replace,
        Entries::Pairs,
    )),
    updater(&Update::linear(
        "mapping-replace!",
        Rule::Replace,
        Entries::Pairs,
    )),
    updater(&Update::pure("mapping-delete", Rule::Delete, Entries::Keys)),
    updater(&Update::linear(
        "mapping-delete!",
        Rule::Delete,
        Entries::Keys,
    )),
    updater(&Update::pure(
        "mapping-delete-all",
        Rule::Delete,
        Entries::KeyList,
    )),
    updater(&Update::linear(
        "mapping-delete-all!",
        Rule::Delete,
        Entries::KeyList,
    )),
    updater(&Update::combining(
        "mapping-union",
        Rule::Adjoin,
        Twin::Pure,
    )),
    updater(&Update::combining(
        "mapping-union!",
        Rule::Adjoin,
        Twin::Linear,
    )),
    updater(&Update::combining("mapping-xor", Rule::Toggle, Twin::Pure)),
    updater(&Update::combining(
        "mapping-xor!",
        Rule::Toggle,
        Twin::Linear,
    )),
];

const fn updater(update: &'static Update) -> Builtin {
    Builtin::operation(Operation::Update(update))
}

/// The updater that stores one pair at a time for a stage of another
/// operation: the mapping built so far is the first value above the slots,
/// followed by the pair, and the earlier of two equal keys stays.
pub(super) static STORING: Update = Update::constructor("mapping-map", Entries::Pairs);

/// As [`STORING`], with the later of two equal keys prevailing.
pub(super) static REPLACING: Update = Update {
    rule: Rule::Set,
    ..Update::constructor("mapping-search", Entries::Pairs)
};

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

/// A procedure that reads a mapping by one key: the key in slot 1 of the
/// mapping in slot 0.
#[derive(Clone, Copy)]
pub(crate) enum Lookup {
    /// `mapping-contains?`.
    Contains,
    /// `mapping-ref/default`.
    RefDefault,
    /// `mapping-ref`: the value, handed to the `success` procedure when
    /// there is one, or else what the `failure` procedure returns.
    Ref,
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
            Self::Contains => "mapping-contains?",
            Self::RefDefault => "mapping-ref/default",
            Self::Ref => "mapping-ref",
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
            Self::Contains | Self::Range(..) | Self::Split(_) => argc == 2,
            Self::RefDefault | Self::Neighbor(_) => argc == 3,
            Self::Ref => (2..=4).contains(&argc),
        }
    }

    /// Which twin the procedure is: the linear one spends its mapping.
    fn twin(self) -> Twin {
        match self {
            Self::Range(_, twin) | Self::Split(twin) => twin,
            Self::Contains | Self::RefDefault | Self::Ref | Self::Neighbor(_) => Twin::Pure,
        }
    }
}

/// Where an updater gets the mapping it starts from.
#[derive(Clone, Copy)]
enum Origin {
    /// The empty mapping of the comparator in slot 0.
    Comparator,
    /// The mapping in slot 0.
    Mapping,
    /// The mapping in slot 0, which is one of the mappings in the slots, all
    /// of which the updater takes.
    Mappings,
}

/// What an updater does with a key, by whether the mapping holds it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rule {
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
    /// The entries of the mappings in the slots after slot 0, which the
    /// first of them with a key prevails for.
    Mappings,
}

impl Entries {
    /// How many values an entry takes on the stack.
    const fn stride(self) -> usize {
        match self {
            Self::Pairs | Self::Alist | Self::Mappings => 2,
            Self::Keys | Self::KeyList => 1,
        }
    }
}

/// An updating procedure, or a constructor that is one over an empty
/// mapping.
pub(crate) struct Update {
    name: &'static str,
    origin: Origin,
    rule: Rule,
    entries: Entries,
    /// Whether it is a linear update, which spends the mapping it takes.
    twin: Twin,
    /// Whether the keys it takes must ascend, each after the one before.
    ordered: bool,
}

impl Update {
    /// A constructor: `Adjoin` over the empty mapping of a comparator.
    const fn constructor(name: &'static str, entries: Entries) -> Self {
        Self {
            name,
            origin: Origin::Comparator,
            rule: Rule::Adjoin,
            entries,
            twin: Twin::Pure,
            ordered: false,
        }
    }

    /// An updater of a mapping that leaves it as it is.
    const fn pure(name: &'static str, rule: Rule, entries: Entries) -> Self {
        Self {
            name,
            origin: Origin::Mapping,
            rule,
            entries,
            twin: Twin::Pure,
            ordered: false,
        }
    }

    /// An updater of a mapping that spends it.
    const fn linear(name: &'static str, rule: Rule, entries: Entries) -> Self {
        Self {
            twin: Twin::Linear,
            ..Self::pure(name, rule, entries)
        }
    }

    /// An updater of the mapping in slot 0 by the entries of the mappings
    /// after it.
    const fn combining(name: &'static str, rule: Rule, twin: Twin) -> Self {
        Self {
            name,
            origin: Origin::Mappings,
            rule,
            entries: Entries::Mappings,
            twin,
            ordered: false,
        }
    }

    /// A linear updater whose keys must ascend.
    const fn ordered(name: &'static str, rule: Rule, entries: Entries) -> Self {
        Self {
            ordered: true,
            ..Self::linear(name, rule, entries)
        }
    }

    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    /// The index above the slots of the key of the entry `index` of the
    /// batch, which follows the accumulated mapping.
    fn key_at(&self, index: usize) -> usize {
        1 + self.entries.stride() * index
    }

    /// SRFI 146: `(mapping comparator arg ...)`, `(alist->mapping
    /// comparator alist)`, `(mapping-adjoin mapping arg ...)`,
    /// `(mapping-replace mapping key value)`, `(mapping-delete mapping key
    /// ...)`, `(mapping-delete-all mapping key-list)`, `(mapping-union
    /// mapping1 mapping2 ...)`, `(mapping-xor mapping1 mapping2)`.
    pub(crate) fn accepts(&self, argc: usize) -> bool {
        match (self.entries, self.rule) {
            (Entries::Mappings, Rule::Toggle) => argc == 2,
            (Entries::Mappings, _) => argc >= 1,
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
    /// The read `lookup` of the key in slot 1 of the mapping in slot 0.
    Lookup(Lookup),
    /// The change `modify` makes at the key in slot 1 of the mapping in
    /// slot 0.
    Modify(Modify),
    /// The search of the key in slot 1 of the mapping in slot 0, which the
    /// `twin` procedure makes.
    Search(Twin),
    /// The edit by `update` for the entry `index` of its batch.
    Update {
        update: &'static Update,
        index: usize,
    },
    /// The walk of the entries of one mapping through another, whose
    /// values start at index `base` above the slots: the source mapping,
    /// the mapping the key is located in, the key and its value.
    Probe { base: usize },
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
    /// The mapping the key is located in, and the key.
    pub(super) fn subject(self, machine: &Machine<'_>) -> (MappingHandle, Value) {
        match self {
            Self::Lookup(_) | Self::Modify(_) | Self::Search(_) => {
                (slot_mapping(machine, 0), machine.slot(1))
            }
            Self::Update { update, index } => match machine.held()[0] {
                Value::Mapping(collection) => (collection, machine.held()[update.key_at(index)]),
                _ => unreachable!("a key is located in a mapping that was checked"),
            },
            Self::Probe { base } => match machine.held()[base + relate::TARGET] {
                Value::Mapping(collection) => (collection, machine.held()[base + relate::KEY]),
                _ => unreachable!("a key is located in a mapping that was checked"),
            },
        }
    }
}

/// Starts a lookup, whose slots are a mapping, a key and what `lookup`
/// takes besides.
pub(crate) fn lookup(machine: &mut Machine<'_>, lookup: Lookup) -> Result<Next, Error> {
    take(machine.heap, machine.slot(0), lookup.twin())?;
    locate(machine, Then::Lookup(lookup))
}

/// Starts an updater, whose slots are the mapping or comparator it starts
/// from and what its entries come from.
///
/// SRFI 146: a linear update marks the mapping it takes spent, which it
/// does once its arguments are checked and before it asks anything.
pub(crate) fn start(machine: &mut Machine<'_>, update: &'static Update) -> Result<Next, Error> {
    if let Origin::Mappings = update.origin {
        let (heap, slots) = machine.heap_and_slots();
        take_all(heap, slots, update.twin)?;
    }
    let entries = flatten(machine, update.entries)?;
    let start = match update.origin {
        Origin::Comparator => {
            let comparator = ordered_comparator(machine.heap, machine.slot(0))?;
            header(machine.heap, comparator, None)
        }
        Origin::Mapping => {
            take(machine.heap, machine.slot(0), update.twin)?;
            machine.slot(0)
        }
        Origin::Mappings => machine.slot(0),
    };
    machine.push(start);
    let count = entries.len() / update.entries.stride();
    for value in entries {
        machine.push(value);
    }
    if count == 0 {
        return Ok(finish(machine, update));
    }
    begin(machine, update, 0)
}

/// The keys of an updater, each followed by its value when it has one.
fn flatten(machine: &Machine<'_>, entries: Entries) -> Result<Vec<Value>, Error> {
    match entries {
        Entries::Pairs => {
            let arguments = &machine.slots()[1..];
            match arguments {
                [.., key] if arguments.len() % 2 == 1 => Err(Error::key_without_value(*key)),
                _ => Ok(arguments.to_vec()),
            }
        }
        Entries::Keys => Ok(machine.slots()[1..].to_vec()),
        Entries::Alist => alist_entries(machine.heap, machine.slot(1)),
        Entries::KeyList => lists::elements(machine.heap, machine.slot(1)),
        Entries::Mappings => Ok((1..machine.slots().len())
            .flat_map(|index| {
                let root = machine.heap.mapping(slot_mapping(machine, index)).root;
                tree::entries(machine.heap, root).flat_map(|(key, value)| [key, value])
            })
            .collect()),
    }
}

/// Starts the sequence of asks for the key of `then`.
pub(super) fn locate(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    let (collection, key) = then.subject(machine);
    let comparator = machine.heap.mapping(collection).comparator;
    machine.push_entry(Pending::Locate(Locating {
        then,
        stage: Stage::Admit,
    }));
    ask(machine, comparator, Question::TypeTest(key))
}

/// Starts the asks for the entry `index` of an updater's batch. The entries
/// of other mappings are located without a type test.
fn begin(machine: &mut Machine<'_>, update: &'static Update, index: usize) -> Result<Next, Error> {
    let then = Then::Update { update, index };
    match update.entries {
        Entries::Mappings => locate_admitted(machine, then),
        _ => locate(machine, then),
    }
}

/// Starts the descent for the key of `then`, which was taken from a mapping
/// of the comparator it is located under, so it has passed the type test.
pub(super) fn locate_admitted(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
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
            settle(machine, update, index, position)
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
        Then::Lookup(lookup) => read(machine, lookup, position),
        Then::Modify(modify) => modify::at(machine, modify, position),
        Then::Search(twin) => Ok(search::at(machine, twin, position)),
        Then::Probe { .. } => relate::at(machine, position),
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
        Then::Update { update, index } => settle(machine, update, index, position),
    }
}

/// Edits the accumulated mapping for the entry `index` of an updater's
/// batch at `position`, then starts on the next entry or answers.
fn settle(
    machine: &mut Machine<'_>,
    update: &'static Update,
    index: usize,
    position: Position,
) -> Result<Next, Error> {
    edit(machine, update, index, position);
    let next = index + 1;
    if update.key_at(next) == machine.held().len() {
        return Ok(finish(machine, update));
    }
    begin(machine, update, next)
}

/// The answer of `lookup` to the position of its key.
fn read(machine: &mut Machine<'_>, lookup: Lookup, position: Position) -> Result<Next, Error> {
    let (collection, key) = Then::Lookup(lookup).subject(machine);
    let root = machine.heap.mapping(collection).root;
    let value = position.found.then(|| {
        tree::entry_at(machine.heap, root, position.rank)
            .expect("a found rank is within the tree")
            .1
    });
    match lookup {
        Lookup::Contains => Ok(machine.give(Value::Bool(position.found))),
        Lookup::RefDefault => Ok(machine.give(value.unwrap_or_else(|| machine.slot(2)))),
        Lookup::Ref => match (value, machine.slots().get(2..)) {
            (Some(value), Some(&[_, success])) => Ok(machine.tail_call(success, &[value])),
            (Some(value), _) => Ok(machine.give(value)),
            (None, Some(&[failure, ..])) => Ok(machine.tail_call(failure, &[])),
            (None, _) => Err(Error::mapping_key_missing(key)),
        },
        Lookup::Neighbor(side) => {
            match side
                .rank(position)
                .and_then(|rank| tree::entry_at(machine.heap, root, rank))
            {
                Some((neighbor, _)) => Ok(machine.give(neighbor)),
                None => Ok(machine.tail_call(machine.slot(2), &[])),
            }
        }
        Lookup::Range(cut, _) => {
            let kept = range::range(machine.heap, collection, cut, position);
            Ok(machine.give(kept))
        }
        Lookup::Split(_) => {
            let kept = Cut::ALL.map(|cut| range::range(machine.heap, collection, cut, position));
            Ok(machine.give_values(&kept))
        }
    }
}

/// How an updater changes the accumulated mapping at one key.
enum Edit {
    Keep,
    Store,
    Remove,
}

impl Rule {
    fn edit(self, found: bool) -> Edit {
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

/// Changes the accumulated mapping, which lies above the slots, as the
/// rule of `update` says for the entry `index` of its batch at `position`:
/// a changed tree goes under a new header that takes the old one's place.
fn edit(machine: &mut Machine<'_>, update: &'static Update, index: usize, position: Position) {
    let (collection, key) = Then::Update { update, index }.subject(machine);
    let MappingSlot {
        comparator, root, ..
    } = *machine.heap.mapping(collection);
    let root = match update.rule.edit(position.found) {
        Edit::Keep => return,
        Edit::Store => {
            let value = machine.held()[update.key_at(index) + 1];
            Some(stored(machine.heap, root, position, key, value))
        }
        Edit::Remove => tree::remove(machine.heap, root, position.rank),
    };
    let edited = header(machine.heap, comparator, root);
    machine.set_held(0, edited);
}

/// Answers with the mapping an updater built. SRFI 146: `mapping-replace`
/// with no such key returns its argument; every other result is a new
/// mapping, even when nothing changed.
fn finish(machine: &mut Machine<'_>, update: &'static Update) -> Next {
    let accumulated = machine.held()[0];
    let argument = machine.slot(0);
    let result = match (update.origin, accumulated, argument) {
        (Origin::Mapping | Origin::Mappings, Value::Mapping(held), Value::Mapping(taken))
            if held == taken =>
        {
            if update.rule == Rule::Replace && update.twin == Twin::Pure {
                argument
            } else {
                share(machine.heap, taken)
            }
        }
        _ => accumulated,
    };
    machine.give(result)
}

#[cfg(test)]
mod tests;
