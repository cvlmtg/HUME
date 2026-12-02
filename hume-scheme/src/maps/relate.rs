//! The procedures of SRFI 146 that find the entries of one mapping or
//! hashmap in another: `mapping-disjoint?`, the five relations
//! `mapping=?`, `mapping<?`, `mapping>?`, `mapping<=?` and `mapping>=?`, and
//! `mapping-intersection` and `mapping-difference` with their linear twins,
//! and the same of hashmaps. `mapping-union` and `mapping-xor` edit the
//! first collection instead, and are in [`update`].
//!
//! One walk serves them all. It takes the entries of a source collection in
//! the order it reads in and locates each key in a target collection of the
//! same comparator, with no type test, since the key already passed its own,
//! and for a hashmap with no hash ask, since the key brings the hash it was
//! stored with. The walk's values lie above the slots in a block: the
//! source, the target, the key being located, its value and its hash. The
//! [`Probing`] entry says what the answer for each key means.

use super::update::{self, Place, Then};
use super::{
    Collection, Kind, Twin, answer_truth, collections, common_comparator, slot_collection, take_all,
};
use crate::builtin::Builtin;
use crate::code::Relation;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::ComparatorHandle;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The index within the block of the collection the entries come from.
const SOURCE: usize = 0;
/// The index within the block of the collection the key is located in.
pub(super) const TARGET: usize = 1;
/// The index within the block of the key being located.
pub(super) const KEY: usize = 2;
/// The index within the block of the value of the key being located.
const VALUE: usize = 3;
/// The index within the block of the hash the key being located has in the
/// source, when the source is a hashmap.
pub(super) const HASH: usize = 4;
/// How many values the block holds.
const BLOCK: usize = 5;

/// The procedures that relate two collections of `$kind` or more by their
/// keys, as a table.
macro_rules! shared {
    ($table:ident, $kind:expr) => {
        pub(crate) const $table: &[Builtin] = &[
            related($kind, Relate::Disjoint),
            related($kind, Relate::Subset(Relation::Equal)),
            related($kind, Relate::Subset(Relation::Less)),
            related($kind, Relate::Subset(Relation::Greater)),
            related($kind, Relate::Subset(Relation::LessOrEqual)),
            related($kind, Relate::Subset(Relation::GreaterOrEqual)),
            related($kind, Relate::Select(Select::Intersection, Twin::Pure)),
            related($kind, Relate::Select(Select::Intersection, Twin::Linear)),
            related($kind, Relate::Select(Select::Difference, Twin::Pure)),
            related($kind, Relate::Select(Select::Difference, Twin::Linear)),
        ];
    };
}

shared!(MAPPING_PROCEDURES, Kind::Ordered);
shared!(HASHMAP_PROCEDURES, Kind::Hashed);

const fn related(kind: Kind, relate: Relate) -> Builtin {
    Builtin::operation(Operation::Relate(kind, relate))
}

/// A procedure that finds the entries of one collection in another.
#[derive(Clone, Copy)]
pub(crate) enum Relate {
    /// `mapping-disjoint? mapping1 mapping2`.
    Disjoint,
    /// `mapping=?`, `mapping<?`, `mapping>?`, `mapping<=?` or `mapping>=?`,
    /// which take the comparator of the values first.
    Subset(Relation),
    /// `mapping-intersection` or `mapping-difference`, or a linear twin.
    Select(Select, Twin),
}

/// Which entries of the first collection a selection keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Select {
    /// Those whose keys every other collection has.
    Intersection,
    /// Those whose keys no other collection has.
    Difference,
}

impl Relate {
    pub(crate) const fn name(self, kind: Kind) -> &'static str {
        match self {
            Self::Disjoint => super::named!(kind, "-disjoint?"),
            Self::Subset(Relation::Equal) => super::named!(kind, "=?"),
            Self::Subset(Relation::Less) => super::named!(kind, "<?"),
            Self::Subset(Relation::Greater) => super::named!(kind, ">?"),
            Self::Subset(Relation::LessOrEqual) => super::named!(kind, "<=?"),
            Self::Subset(Relation::GreaterOrEqual) => super::named!(kind, ">=?"),
            Self::Select(Select::Intersection, Twin::Pure) => {
                super::named!(kind, "-intersection")
            }
            Self::Select(Select::Intersection, Twin::Linear) => {
                super::named!(kind, "-intersection!")
            }
            Self::Select(Select::Difference, Twin::Pure) => super::named!(kind, "-difference"),
            Self::Select(Select::Difference, Twin::Linear) => {
                super::named!(kind, "-difference!")
            }
        }
    }

    /// SRFI 146: `(mapping-disjoint? mapping1 mapping2)`, `(mapping=?
    /// comparator mapping1 mapping2 ...)`, `(mapping-intersection mapping1
    /// mapping2 ...)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Disjoint => argc == 2,
            Self::Subset(_) => argc >= 2,
            Self::Select(..) => argc >= 1,
        }
    }
}

/// What a walk does with the answer for each key of the source.
#[derive(Clone, Copy)]
enum Probe {
    /// It ends with no when a key is found.
    Disjoint,
    /// It ends with no when a key is missing, or found with a value that
    /// the comparator `values` does not take for the source's. `flipped`
    /// says the source is the second collection of the pair.
    Subset {
        values: ComparatorHandle,
        flipped: bool,
    },
    /// It locates each key in the collection of slot `target`, then in the
    /// next, and keeps the entries whose keys every other collection has or
    /// no other has, as `select` says.
    Select { select: Select, target: usize },
}

/// The pending entry of a walk: its place in the source.
#[derive(Clone, Copy)]
pub(crate) struct Probing {
    probe: Probe,
    /// The index above the slots of the walk's block.
    base: usize,
    /// The rank of the source entry being located.
    rank: usize,
}

/// Starts `relate` of the collections of `kind`, whose slots are its
/// arguments.
pub(crate) fn start(machine: &mut Machine<'_>, kind: Kind, relate: Relate) -> Result<Next, Error> {
    match relate {
        Relate::Disjoint => {
            let taken = collections(machine.heap, machine.slots(), kind)?;
            common_comparator(machine.heap, &taken)?;
            machine.push_entry(Pending::Verdict);
            begin(machine, Probe::Disjoint, taken[0], taken[1])
        }
        Relate::Subset(relation) => subsets(machine, kind, relation),
        Relate::Select(select, twin) => selected(machine, kind, select, twin),
    }
}

/// Starts `mapping=?` and its siblings, whose slots are the comparator of
/// the values and the collections. Collections of distinct comparators are
/// not equal, and no other relation holds between them.
fn subsets(machine: &mut Machine<'_>, kind: Kind, relation: Relation) -> Result<Next, Error> {
    comparators::comparator(machine.slot(0))?;
    let taken = collections(machine.heap, &machine.slots()[1..], kind)?;
    let heap = &*machine.heap;
    if relation == Relation::Equal {
        let first = taken[0].comparator(heap);
        if taken.iter().any(|other| other.comparator(heap) != first) {
            return Ok(machine.give(Value::Bool(false)));
        }
    } else {
        common_comparator(heap, &taken)?;
    }
    if taken.len() == 1 {
        return Ok(machine.give(Value::Bool(true)));
    }
    chain(machine, relation, 2)
}

/// Asks whether the collections in slots `right - 1` and `right` stand in
/// `relation`, under the comparator of the values in slot 0.
fn chain(machine: &mut Machine<'_>, relation: Relation, right: usize) -> Result<Next, Error> {
    let values = comparators::held(machine);
    let (first, second) = (
        slot_collection(machine, right - 1),
        slot_collection(machine, right),
    );
    machine.push_entry(Pending::Subset { relation, right });
    pair(machine, relation, values, first, second)
}

/// Resumes a chain of relations with the `answer` about the collections in
/// slots `right - 1` and `right`: the next pair when they stand in the
/// relation and one is left, and the result otherwise.
pub(crate) fn chained(
    machine: &mut Machine<'_>,
    answer: Answer,
    relation: Relation,
    right: usize,
) -> Result<Next, Error> {
    let holds = holds(answer);
    if holds && right + 1 < machine.slots().len() {
        return chain(machine, relation, right + 1);
    }
    Ok(machine.give(Value::Bool(holds)))
}

/// Asks whether `first` and `second`, two collections of one kind and one
/// comparator, stand in `relation`: the sizes decide when they can, and else
/// every entry of the smaller side must be found in the other with a value
/// `values` takes for it. The answer is a truth value.
pub(super) fn pair(
    machine: &mut Machine<'_>,
    relation: Relation,
    values: ComparatorHandle,
    first: Collection,
    second: Collection,
) -> Result<Next, Error> {
    let (first_size, second_size) = (first.len(machine.heap), second.len(machine.heap));
    let sizes = match relation {
        Relation::Equal => first_size == second_size,
        Relation::Less => first_size < second_size,
        Relation::LessOrEqual => first_size <= second_size,
        Relation::Greater => first_size > second_size,
        Relation::GreaterOrEqual => first_size >= second_size,
    };
    if !sizes {
        return Ok(Next::Answer(Answer::Truth(false)));
    }
    let flipped = matches!(relation, Relation::Greater | Relation::GreaterOrEqual);
    let (source, target) = if flipped {
        (second, first)
    } else {
        (first, second)
    };
    begin(machine, Probe::Subset { values, flipped }, source, target)
}

/// Starts `mapping-intersection` or `mapping-difference`, or a linear twin,
/// of the collections of `kind`, whose slots are the collections.
fn selected(
    machine: &mut Machine<'_>,
    kind: Kind,
    select: Select,
    twin: Twin,
) -> Result<Next, Error> {
    let (heap, slots) = machine.heap_and_slots();
    let taken = take_all(heap, slots, kind, twin)?;
    if let [only] = taken[..] {
        let copy = only.share(machine.heap);
        return Ok(machine.give(copy));
    }
    begin(
        machine,
        Probe::Select { select, target: 1 },
        taken[0],
        taken[1],
    )
}

/// Pushes the block for a walk of the entries of `source` through `target`
/// and starts it at the first entry.
fn begin(
    machine: &mut Machine<'_>,
    probe: Probe,
    source: Collection,
    target: Collection,
) -> Result<Next, Error> {
    let base = machine.held().len();
    machine.push(source.value());
    machine.push(target.value());
    for _ in KEY..BLOCK {
        machine.push(Value::Unspecified);
    }
    step(
        machine,
        Probing {
            probe,
            base,
            rank: 0,
        },
    )
}

/// The source of the walk `base` names.
fn source(machine: &Machine<'_>, base: usize) -> Collection {
    Collection::narrowed(machine.held()[base + SOURCE])
}

/// Locates the key of the source entry `probing` is at, or ends the walk
/// when the source has no such entry.
fn step(machine: &mut Machine<'_>, probing: Probing) -> Result<Next, Error> {
    let Probing { base, rank, .. } = probing;
    let source = source(machine, base);
    let Some((key, value, hash)) = source.probe_at(machine.heap, rank) else {
        return Ok(ended(machine, probing));
    };
    machine.set_held(base + KEY, key);
    machine.set_held(base + VALUE, value);
    if let Some(hash) = hash {
        machine.set_held(base + HASH, Value::count(hash as usize));
    }
    machine.push_entry(Pending::Probe(probing));
    update::locate_admitted(
        machine,
        Then::Probe {
            base,
            kind: source.kind(),
        },
    )
}

/// The walk has met every entry of the source.
fn ended(machine: &mut Machine<'_>, probing: Probing) -> Next {
    match probing.probe {
        Probe::Disjoint | Probe::Subset { .. } => answer_truth(machine, probing.base, true),
        Probe::Select { .. } => {
            let kept: Vec<usize> = machine.held()[probing.base + BLOCK..]
                .iter()
                .map(|rank| rank.as_count())
                .collect();
            let selected = source(machine, probing.base).picked(machine.heap, &kept, true);
            machine.give(selected)
        }
    }
}

/// Goes on to the entry after the one `probing` is at.
fn advance(machine: &mut Machine<'_>, probing: Probing) -> Result<Next, Error> {
    let probe = match probing.probe {
        Probe::Select { select, .. } => {
            machine.set_held(probing.base + TARGET, machine.slot(1));
            Probe::Select { select, target: 1 }
        }
        other => other,
    };
    step(
        machine,
        Probing {
            probe,
            rank: probing.rank + 1,
            ..probing
        },
    )
}

/// What the walk does with the place of the key it located, which the
/// descent leaves with its entry on top.
pub(super) fn at(machine: &mut Machine<'_>, place: Place) -> Result<Next, Error> {
    let Pending::Probe(probing) = machine.pop_entry() else {
        unreachable!("a walk's descent resumes the walk");
    };
    let Probing { probe, base, rank } = probing;
    let found = place.found();
    match probe {
        Probe::Disjoint if found => Ok(answer_truth(machine, base, false)),
        Probe::Disjoint => advance(machine, probing),
        Probe::Subset { .. } if !found => Ok(answer_truth(machine, base, false)),
        Probe::Subset { values, flipped } => {
            let target = Collection::narrowed(machine.held()[base + TARGET]);
            let present = target
                .value_at(machine.heap, place)
                .expect("a found place is within the target");
            let own = machine.held()[base + VALUE];
            let question = if flipped {
                Question::Equality(present, own)
            } else {
                Question::Equality(own, present)
            };
            machine.push_entry(Pending::Probe(probing));
            ask(machine, values, question)
        }
        Probe::Select { select, target } => {
            let keeps_looking = (select == Select::Intersection) == found;
            if !keeps_looking {
                return advance(machine, probing);
            }
            if target + 1 < machine.slots().len() {
                machine.set_held(base + TARGET, machine.slot(target + 1));
                return step(
                    machine,
                    Probing {
                        probe: Probe::Select {
                            select,
                            target: target + 1,
                        },
                        ..probing
                    },
                );
            }
            machine.push(Value::count(rank));
            advance(machine, probing)
        }
    }
}

/// Resumes a walk with the `answer` to whether the value of the key it
/// found equals the source's: it goes on to the next key if so, and ends
/// with no otherwise.
pub(crate) fn compared(
    machine: &mut Machine<'_>,
    probing: Probing,
    answer: Answer,
) -> Result<Next, Error> {
    if holds(answer) {
        advance(machine, probing)
    } else {
        Ok(answer_truth(machine, probing.base, false))
    }
}

#[cfg(test)]
mod tests;
