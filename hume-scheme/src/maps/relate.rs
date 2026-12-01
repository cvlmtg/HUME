//! The procedures of SRFI 146 that find the entries of one mapping in
//! another: `mapping-disjoint?`, the five relations `mapping=?`,
//! `mapping<?`, `mapping>?`, `mapping<=?` and `mapping>=?`, and
//! `mapping-intersection` and `mapping-difference` with their linear twins.
//! `mapping-union` and `mapping-xor` edit the first mapping instead, and are
//! in [`update`].
//!
//! One walk serves them all. It takes the entries of a source mapping in key
//! order and locates each key in a target mapping of the same comparator, with
//! no type test, since the key already passed its own. The walk's values lie
//! above the slots in a block: the source, the target, the key being
//! located and its value. The [`Probing`] entry says what the answer for each
//! key means.

use super::update::{self, Position, Then};
use super::{
    Twin, answer_truth, common_comparator, header, mappings, share, slot_mapping, take_all, tree,
};
use crate::builtin::Builtin;
use crate::code::Relation;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, MappingHandle, MappingSlot};
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The index within the block of the mapping the entries come from.
const SOURCE: usize = 0;
/// The index within the block of the mapping the key is located in.
pub(super) const TARGET: usize = 1;
/// The index within the block of the key being located.
pub(super) const KEY: usize = 2;
/// The index within the block of the value of the key being located.
const VALUE: usize = 3;
/// How many values the block holds.
const BLOCK: usize = 4;

/// The procedures that relate two mappings or more by their keys.
pub(crate) const PROCEDURES: &[Builtin] = &[
    related(Relate::Disjoint),
    related(Relate::Subset(Relation::Equal)),
    related(Relate::Subset(Relation::Less)),
    related(Relate::Subset(Relation::Greater)),
    related(Relate::Subset(Relation::LessOrEqual)),
    related(Relate::Subset(Relation::GreaterOrEqual)),
    related(Relate::Select(Select::Intersection, Twin::Pure)),
    related(Relate::Select(Select::Intersection, Twin::Linear)),
    related(Relate::Select(Select::Difference, Twin::Pure)),
    related(Relate::Select(Select::Difference, Twin::Linear)),
];

const fn related(relate: Relate) -> Builtin {
    Builtin::operation(Operation::Relate(relate))
}

/// A procedure that finds the entries of one mapping in another.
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

/// Which entries of the first mapping a selection keeps.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Select {
    /// Those whose keys every other mapping has.
    Intersection,
    /// Those whose keys no other mapping has.
    Difference,
}

impl Relate {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Disjoint => "mapping-disjoint?",
            Self::Subset(Relation::Equal) => "mapping=?",
            Self::Subset(Relation::Less) => "mapping<?",
            Self::Subset(Relation::Greater) => "mapping>?",
            Self::Subset(Relation::LessOrEqual) => "mapping<=?",
            Self::Subset(Relation::GreaterOrEqual) => "mapping>=?",
            Self::Select(Select::Intersection, Twin::Pure) => "mapping-intersection",
            Self::Select(Select::Intersection, Twin::Linear) => "mapping-intersection!",
            Self::Select(Select::Difference, Twin::Pure) => "mapping-difference",
            Self::Select(Select::Difference, Twin::Linear) => "mapping-difference!",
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
    /// says the source is the second mapping of the pair.
    Subset {
        values: ComparatorHandle,
        flipped: bool,
    },
    /// It locates each key in the mapping of slot `target`, then in the
    /// next, and keeps the entries whose keys every other mapping has or no
    /// other has, as `select` says.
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

/// Starts `relate`, whose slots are its arguments.
pub(crate) fn start(machine: &mut Machine<'_>, relate: Relate) -> Result<Next, Error> {
    match relate {
        Relate::Disjoint => {
            let taken = mappings(machine.heap, machine.slots())?;
            common_comparator(machine.heap, &taken)?;
            machine.push_entry(Pending::Verdict);
            begin(machine, Probe::Disjoint, taken[0], taken[1])
        }
        Relate::Subset(relation) => subsets(machine, relation),
        Relate::Select(select, twin) => selected(machine, select, twin),
    }
}

/// Starts `mapping=?` and its siblings, whose slots are the comparator of
/// the values and the mappings. Mappings of distinct comparators are not
/// equal, and no other relation holds between them.
fn subsets(machine: &mut Machine<'_>, relation: Relation) -> Result<Next, Error> {
    comparators::comparator(machine.slot(0))?;
    let taken = mappings(machine.heap, &machine.slots()[1..])?;
    let heap = &*machine.heap;
    if relation == Relation::Equal {
        let first = heap.mapping(taken[0]).comparator;
        if taken.iter().any(|&m| heap.mapping(m).comparator != first) {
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

/// Asks whether the mappings in slots `right - 1` and `right` stand in
/// `relation`, under the comparator of the values in slot 0.
fn chain(machine: &mut Machine<'_>, relation: Relation, right: usize) -> Result<Next, Error> {
    let values = comparators::held(machine);
    let (first, second) = (
        slot_mapping(machine, right - 1),
        slot_mapping(machine, right),
    );
    machine.push_entry(Pending::Subset { relation, right });
    pair(machine, relation, values, first, second)
}

/// Resumes a chain of relations with the `answer` about the mappings in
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

/// Asks whether `first` and `second`, two mappings of one comparator, stand
/// in `relation`: the sizes decide when they can, and else every entry of
/// the smaller side must be found in the other with a value `values` takes
/// for it. The answer is a truth value.
pub(super) fn pair(
    machine: &mut Machine<'_>,
    relation: Relation,
    values: ComparatorHandle,
    first: MappingHandle,
    second: MappingHandle,
) -> Result<Next, Error> {
    let size = |machine: &Machine<'_>, mapping: MappingHandle| {
        tree::len(machine.heap, machine.heap.mapping(mapping).root)
    };
    let (first_size, second_size) = (size(machine, first), size(machine, second));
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
/// whose slots are the mappings.
fn selected(machine: &mut Machine<'_>, select: Select, twin: Twin) -> Result<Next, Error> {
    let (heap, slots) = machine.heap_and_slots();
    let taken = take_all(heap, slots, twin)?;
    if let [only] = taken[..] {
        let copy = share(machine.heap, only);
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
    source: MappingHandle,
    target: MappingHandle,
) -> Result<Next, Error> {
    let base = machine.held().len();
    machine.push(Value::Mapping(source));
    machine.push(Value::Mapping(target));
    machine.push(Value::Unspecified);
    machine.push(Value::Unspecified);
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
fn source(machine: &Machine<'_>, base: usize) -> MappingHandle {
    match machine.held()[base + SOURCE] {
        Value::Mapping(source) => source,
        _ => unreachable!("a walk's source is a mapping"),
    }
}

/// Locates the key of the source entry `probing` is at, or ends the walk
/// when the source has no such entry.
fn step(machine: &mut Machine<'_>, probing: Probing) -> Result<Next, Error> {
    let Probing { base, rank, .. } = probing;
    let root = machine.heap.mapping(source(machine, base)).root;
    let Some((key, value)) = tree::entry_at(machine.heap, root, rank) else {
        return Ok(ended(machine, probing));
    };
    machine.set_held(base + KEY, key);
    machine.set_held(base + VALUE, value);
    machine.push_entry(Pending::Probe(probing));
    update::locate_admitted(machine, Then::Probe { base })
}

/// The walk has met every entry of the source.
fn ended(machine: &mut Machine<'_>, probing: Probing) -> Next {
    match probing.probe {
        Probe::Disjoint | Probe::Subset { .. } => answer_truth(machine, probing.base, true),
        Probe::Select { .. } => {
            let kept = machine.held()[probing.base + BLOCK..].to_vec();
            let MappingSlot {
                comparator, root, ..
            } = *machine.heap.mapping(source(machine, probing.base));
            let entries: Vec<(Value, Value)> = kept
                .iter()
                .map(|rank| {
                    tree::entry_at(machine.heap, root, rank.as_count())
                        .expect("a kept rank is within the source")
                })
                .collect();
            let root = tree::build(machine.heap, &entries);
            let selected = header(machine.heap, comparator, root);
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

/// What the walk does with the position of the key it located, which the
/// descent leaves with its entry on top.
pub(super) fn at(machine: &mut Machine<'_>, position: Position) -> Result<Next, Error> {
    let Pending::Probe(probing) = machine.pop_entry() else {
        unreachable!("a walk's descent resumes the walk");
    };
    let Probing { probe, base, rank } = probing;
    match probe {
        Probe::Disjoint if position.found => Ok(answer_truth(machine, base, false)),
        Probe::Disjoint => advance(machine, probing),
        Probe::Subset { .. } if !position.found => Ok(answer_truth(machine, base, false)),
        Probe::Subset { values, flipped } => {
            let target = slot_target(machine, base);
            let (_, found) = tree::entry_at(machine.heap, target, position.rank)
                .expect("a found rank is within the target");
            let own = machine.held()[base + VALUE];
            let question = if flipped {
                Question::Equality(found, own)
            } else {
                Question::Equality(own, found)
            };
            machine.push_entry(Pending::Probe(probing));
            ask(machine, values, question)
        }
        Probe::Select { select, target } => {
            let keeps_looking = (select == Select::Intersection) == position.found;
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

/// The root of the target of the walk `base` names.
fn slot_target(machine: &Machine<'_>, base: usize) -> tree::Root {
    match machine.held()[base + TARGET] {
        Value::Mapping(target) => machine.heap.mapping(target).root,
        _ => unreachable!("a walk's target is a mapping"),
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
