//! The comparators of mappings: `make-mapping-comparator`, and
//! `mapping-comparator`, which it makes over the default comparator.
//!
//! The comparator's type test is `mapping?`, its equality is `mapping=?`
//! under the comparator of the values, and it has no hash. It orders two
//! mappings of one key comparator by their keys, compared as sequences in
//! key order with a proper prefix first, and, when the keys are the same
//! sequence, by their values in that order under the value comparator.

use super::{answer_truth, mapping, relate, shared_comparator, tree};
use crate::builtin::{Builtin, Variable};
use crate::code::Relation;
use crate::comparators::{self, ComparatorKind, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, ComparatorSlot, Heap, MappingHandle};
use crate::operation::{Answer, Machine, Next, Pending};
use crate::value::Value;

pub(crate) const PROCEDURES: &[Builtin] = &[Builtin::unary("make-mapping-comparator", make)];

pub(crate) const VARIABLES: &[Variable] = &[Variable::new("mapping-comparator", over_default)];

/// SRFI 146's `make-mapping-comparator`: ordered when `values` is.
fn make(heap: &mut Heap, values: Value) -> Result<Value, Error> {
    let values = comparators::comparator(values)?;
    Ok(over(heap, values))
}

/// The value of `mapping-comparator`.
fn over_default(heap: &mut Heap) -> Value {
    let default = heap.default_comparator();
    over(heap, default)
}

/// A new comparator of mappings whose values `values` compares.
fn over(heap: &mut Heap, values: ComparatorHandle) -> Value {
    let ordered = heap.comparator(values).ordered;
    Value::Comparator(heap.alloc_comparator(ComparatorSlot {
        kind: ComparatorKind::Mapping { values },
        ordered,
        hashable: false,
    }))
}

/// Starts the comparator of mappings whose values `values` compares
/// answering `question`.
pub(crate) fn start(
    machine: &mut Machine<'_>,
    values: ComparatorHandle,
    question: Question,
) -> Result<Next, Error> {
    match question {
        Question::TypeTest(object) => Ok(Next::Answer(Answer::Truth(matches!(
            object,
            Value::Mapping(_)
        )))),
        Question::Equality(first, second) => {
            let (first, second) = (
                mapping(machine.heap, first)?,
                mapping(machine.heap, second)?,
            );
            if machine.heap.mapping(first).comparator != machine.heap.mapping(second).comparator {
                return Ok(Next::Answer(Answer::Truth(false)));
            }
            relate::pair(machine, Relation::Equal, values, first, second)
        }
        Question::Ordering(first, second) => {
            let (first, second) = (
                mapping(machine.heap, first)?,
                mapping(machine.heap, second)?,
            );
            shared_comparator(machine.heap, first, second)?;
            let base = machine.held().len();
            machine.push(Value::Mapping(first));
            machine.push(Value::Mapping(second));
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
        Question::Hash(_) => unreachable!("a comparator of mappings is not hashable"),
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
