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

use super::tree::{self, Direction};
use super::{Collection, Kind, answer_truth, comparable, narrow, relate, shared_comparator};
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
            if !comparable(machine.heap, Relation::Equal, &[first, second])? {
                return Ok(Next::Answer(Answer::Truth(false)));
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
            let cursor = |heap: &Heap, collection: Collection| {
                let Collection::Ordered(mapping) = collection else {
                    unreachable!("an ordering compares two mappings");
                };
                tree::Cursor::new(heap, heap.mapping(mapping).root, Direction::Forward)
            };
            let ordering = Box::new(Lexical {
                values,
                base,
                phase: Phase::Keys,
                first: cursor(machine.heap, first),
                second: cursor(machine.heap, second),
            });
            order(machine, ordering)
        }
        Question::Hash(object) => default_hash(machine, object),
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
/// slots from index `base` on: a cursor of each, at the entry it compares.
pub(crate) struct Lexical {
    values: ComparatorHandle,
    base: usize,
    phase: Phase,
    first: tree::Cursor,
    second: tree::Cursor,
}

/// The mappings of the ordering whose block starts at `base`.
fn pair(machine: &Machine<'_>, base: usize) -> (MappingHandle, MappingHandle) {
    match machine.held()[base..base + 2] {
        [Value::Mapping(first), Value::Mapping(second)] => (first, second),
        _ => unreachable!("an ordering's block holds two mappings"),
    }
}

/// What `ordering` compares at the entries its cursors are at, which both
/// have: the two objects and the comparator of them.
fn compared_at(machine: &Machine<'_>, ordering: &Lexical) -> (Value, Value, ComparatorHandle) {
    let heap = &*machine.heap;
    let read = |cursor: &tree::Cursor| {
        cursor
            .entry(heap)
            .expect("an ordering compares where both mappings have an entry")
    };
    let (a, b) = (read(&ordering.first), read(&ordering.second));
    match ordering.phase {
        Phase::Keys => (
            a.0,
            b.0,
            heap.mapping(pair(machine, ordering.base).0).comparator,
        ),
        Phase::Values => (a.1, b.1, ordering.values),
    }
}

/// Asks whether the objects `ordering` is at are equal, or answers when a
/// mapping has no entry left to compare: the shorter key sequence first,
/// then, for equal key sequences, the values, which stand equal when both
/// end.
fn order(machine: &mut Machine<'_>, mut ordering: Box<Lexical>) -> Result<Next, Error> {
    let heap = &*machine.heap;
    let ended = (
        ordering.first.entry(heap).is_none(),
        ordering.second.entry(heap).is_none(),
    );
    match (ordering.phase, ended) {
        (_, (false, false)) => {}
        (Phase::Keys, (true, true)) => {
            ordering.first.reset(heap);
            ordering.second.reset(heap);
            ordering.phase = Phase::Values;
            return order(machine, ordering);
        }
        (Phase::Keys, (first_ended, _)) => {
            return Ok(answer_truth(machine, ordering.base, first_ended));
        }
        (Phase::Values, _) => return Ok(answer_truth(machine, ordering.base, false)),
    }
    let (a, b, comparator) = compared_at(machine, &ordering);
    machine.push_entry(Pending::Lexical(ordering));
    ask(machine, comparator, Question::Equality(a, b))
}

/// Resumes an ordering with the `answer` to whether the objects it is at
/// are equal: it goes on when they are, and else they decide, by the
/// comparator's ordering.
pub(crate) fn ordered(
    machine: &mut Machine<'_>,
    mut ordering: Box<Lexical>,
    answer: Answer,
) -> Result<Next, Error> {
    if holds(answer) {
        ordering.first.step(machine.heap);
        ordering.second.step(machine.heap);
        return order(machine, ordering);
    }
    let (a, b, comparator) = compared_at(machine, &ordering);
    machine.discard(machine.held().len() - ordering.base);
    ask(machine, comparator, Question::Ordering(a, b))
}

#[cfg(test)]
mod tests;
