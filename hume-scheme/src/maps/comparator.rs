//! The comparators of mappings, of hashmaps, of sets and of bags:
//! `make-mapping-comparator` and `make-hashmap-comparator`, and
//! `mapping-comparator` and `hashmap-comparator`, which they make over the
//! default comparator, and `set-comparator` and `bag-comparator`.
//!
//! The type test of either is `mapping?` or `hashmap?`, and its equality is
//! `mapping=?` or `hashmap=?` under the comparator of the values. A mapping
//! comparator has no hash. It orders two mappings of one key comparator by
//! their keys, compared as sequences in key order with a proper prefix
//! first, and, when the keys are the same sequence, by their values in that
//! order under the value comparator. A hashmap comparator has no ordering.
//! Its hash is `default-hash`'s, which reads a hashmap's size and the hashes
//! its comparator gave its keys, in hash order: two hashmaps that
//! `hashmap=?` calls equal share one comparator, so they share that hash
//! whatever comparator their values have. A set comparator is a hashmap
//! comparator with no values to compare: two sets of distinct element
//! comparators raise where two hashmaps are not equal. A bag comparator is a
//! set comparator for bags.

use super::{Collection, Kind, answer_truth, narrow, relate, shared_comparator, tree};
use crate::builtin::{Builtin, Variable};
use crate::code::Relation;
use crate::comparators::hash::default_hash;
use crate::comparators::{self, ComparatorKind, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, ComparatorSlot, Heap, MappingHandle};
use crate::operation::{Answer, Machine, Next, Pending};
use crate::value::Value;

/// The makers of comparators of collections of one kind, and the variable
/// that names one over the default comparator, as tables. `$over` makes the
/// comparator of the collections whose values a comparator compares.
macro_rules! shared {
    ($procedures:ident, $variables:ident, $over:expr, $maker:literal, $variable:literal) => {
        pub(crate) const $procedures: &[Builtin] = &[Builtin::unary($maker, |heap, values| {
            make(heap, values, $over)
        })];

        pub(crate) const $variables: &[Variable] =
            &[Variable::new($variable, |heap| over_default(heap, $over))];
    };
}

shared!(
    MAPPING_PROCEDURES,
    MAPPING_VARIABLES,
    over_mappings,
    "make-mapping-comparator",
    "mapping-comparator"
);
shared!(
    HASHMAP_PROCEDURES,
    HASHMAP_VARIABLES,
    over_hashmaps,
    "make-hashmap-comparator",
    "hashmap-comparator"
);

/// A new comparator of the collections of `kind`, which a set or a bag is.
fn over_elements(heap: &mut Heap, kind: ComparatorKind) -> Value {
    Value::Comparator(heap.alloc_comparator(ComparatorSlot {
        kind,
        ordered: false,
        hashable: true,
    }))
}

/// The variables SRFI 113 binds to the comparators of sets and of bags.
pub(crate) const VARIABLES: &[Variable] = &[
    Variable::new("set-comparator", |heap| {
        over_elements(heap, ComparatorKind::Set)
    }),
    Variable::new("bag-comparator", |heap| {
        over_elements(heap, ComparatorKind::Bag)
    }),
];

/// SRFI 146's `make-mapping-comparator` and `make-hashmap-comparator`: a
/// mapping comparator is ordered when `values` is.
fn make(
    heap: &mut Heap,
    values: Value,
    over: fn(&mut Heap, ComparatorHandle) -> Value,
) -> Result<Value, Error> {
    let values = comparators::comparator(values)?;
    Ok(over(heap, values))
}

/// The value of `mapping-comparator` and of `hashmap-comparator`.
fn over_default(heap: &mut Heap, over: fn(&mut Heap, ComparatorHandle) -> Value) -> Value {
    let default = heap.default_comparator();
    over(heap, default)
}

/// A new comparator of mappings, whose values `values` compares.
fn over_mappings(heap: &mut Heap, values: ComparatorHandle) -> Value {
    let ordered = heap.comparator(values).ordered;
    Value::Comparator(heap.alloc_comparator(ComparatorSlot {
        kind: ComparatorKind::Mapping { values },
        ordered,
        hashable: false,
    }))
}

/// A new comparator of hashmaps, whose values `values` compares.
fn over_hashmaps(heap: &mut Heap, values: ComparatorHandle) -> Value {
    Value::Comparator(heap.alloc_comparator(ComparatorSlot {
        kind: ComparatorKind::Hashmap { values },
        ordered: false,
        hashable: true,
    }))
}

/// Starts the comparator of collections of `kind` whose values `values`
/// compares, which a set has none of, answering `question`.
pub(crate) fn start(
    machine: &mut Machine<'_>,
    kind: Kind,
    values: Option<ComparatorHandle>,
    question: Question,
) -> Result<Next, Error> {
    match question {
        Question::TypeTest(object) => Ok(Next::Answer(Answer::Truth(kind.holds(object)))),
        Question::Equality(first, second) => {
            let (first, second) = (
                narrow(machine.heap, first, kind)?,
                narrow(machine.heap, second, kind)?,
            );
            if kind.distinct_comparators_unequal() {
                if first.comparator(machine.heap) != second.comparator(machine.heap) {
                    return Ok(Next::Answer(Answer::Truth(false)));
                }
            } else {
                shared_comparator(machine.heap, first, second)?;
            }
            relate::pair(machine, Relation::Equal, values, first, second)
        }
        Question::Ordering(first, second) => {
            let (first, second) = (
                narrow(machine.heap, first, kind)?,
                narrow(machine.heap, second, kind)?,
            );
            let (Collection::Ordered(_), Collection::Ordered(_), Some(values)) =
                (first, second, values)
            else {
                unreachable!("a comparator of hashed collections is not ordered");
            };
            shared_comparator(machine.heap, first, second)?;
            let base = machine.held().len();
            machine.push(first.value());
            machine.push(second.value());
            order(
                machine,
                Lexical {
                    values,
                    base,
                    phase: Phase::Keys,
                    at: 0,
                },
            )
        }
        Question::Hash(object) => Ok(Next::Answer(Answer::Hash(default_hash(
            machine.heap,
            object,
        )))),
    }
}

/// What an ordering compares.
#[derive(Clone, Copy)]
enum Phase {
    /// The keys of the two mappings, entry by entry.
    Keys,
    /// The values, once the keys are the same sequence.
    Values,
}

/// The pending entry of an ordering of two mappings, which lie above the
/// slots from index `base` on: the entry of both that it is at.
#[derive(Clone, Copy)]
pub(crate) struct Lexical {
    values: ComparatorHandle,
    base: usize,
    phase: Phase,
    at: usize,
}

/// The mappings of the ordering whose block starts at `base`.
fn pair(machine: &Machine<'_>, base: usize) -> (MappingHandle, MappingHandle) {
    match machine.held()[base..base + 2] {
        [Value::Mapping(first), Value::Mapping(second)] => (first, second),
        _ => unreachable!("an ordering's block holds two mappings"),
    }
}

/// The entry at `at` of the mapping `mapping`.
fn entry(machine: &Machine<'_>, mapping: MappingHandle, at: usize) -> (Value, Value) {
    let root = machine.heap.mapping(mapping).root;
    tree::entry_at(machine.heap, root, at).expect("an ordering stays within the shorter mapping")
}

/// What `ordering` compares at its entry in both mappings: the two objects
/// and the comparator of them.
fn compared_at(machine: &Machine<'_>, ordering: Lexical) -> (Value, Value, ComparatorHandle) {
    let (first, second) = pair(machine, ordering.base);
    let (a, b) = (
        entry(machine, first, ordering.at),
        entry(machine, second, ordering.at),
    );
    match ordering.phase {
        Phase::Keys => (a.0, b.0, machine.heap.mapping(first).comparator),
        Phase::Values => (a.1, b.1, ordering.values),
    }
}

/// Asks whether the objects `ordering` is at are equal, or answers when it
/// has no entry left to compare.
fn order(machine: &mut Machine<'_>, ordering: Lexical) -> Result<Next, Error> {
    let (first, second) = pair(machine, ordering.base);
    let size = |machine: &Machine<'_>, mapping: MappingHandle| {
        tree::len(machine.heap, machine.heap.mapping(mapping).root)
    };
    let (first_size, second_size) = (size(machine, first), size(machine, second));
    match ordering.phase {
        Phase::Keys if ordering.at == first_size.min(second_size) => {
            if first_size != second_size {
                return Ok(answer_truth(
                    machine,
                    ordering.base,
                    first_size < second_size,
                ));
            }
            return order(
                machine,
                Lexical {
                    phase: Phase::Values,
                    at: 0,
                    ..ordering
                },
            );
        }
        Phase::Values if ordering.at == first_size => {
            return Ok(answer_truth(machine, ordering.base, false));
        }
        Phase::Keys | Phase::Values => {}
    }
    let (a, b, comparator) = compared_at(machine, ordering);
    machine.push_entry(Pending::Lexical(ordering));
    ask(machine, comparator, Question::Equality(a, b))
}

/// Resumes an ordering with the `answer` to whether the objects it is at
/// are equal: it goes on when they are, and else they decide, by the
/// comparator's ordering.
pub(crate) fn ordered(
    machine: &mut Machine<'_>,
    ordering: Lexical,
    answer: Answer,
) -> Result<Next, Error> {
    if holds(answer) {
        return order(
            machine,
            Lexical {
                at: ordering.at + 1,
                ..ordering
            },
        );
    }
    let (a, b, comparator) = compared_at(machine, ordering);
    machine.discard(machine.held().len() - ordering.base);
    ask(machine, comparator, Question::Ordering(a, b))
}

#[cfg(test)]
mod tests;
