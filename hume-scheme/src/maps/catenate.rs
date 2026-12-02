//! `mapping-catenate` and `mapping-catenate!`: the entries of one mapping,
//! one more entry, and the entries of a second mapping, whose keys must
//! ascend in that order.
//!
//! Under the comparator the two mappings share, their keys already ascend,
//! so only the new key is checked: it passes the type test and falls
//! between the greatest key of the first mapping and the least of the
//! second. Under another comparator every key is checked, as the keys of an
//! ordered construction are.

use super::{
    Collection, Ending, Twin, admit, header, mapping, ordered_comparator, shared_comparator,
    slot_mapping, tree,
};
use crate::builtin::Builtin;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, Heap, MappingHandle};
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::Catenate(Twin::Pure)),
    Builtin::operation(Operation::Catenate(Twin::Linear)),
];

pub(crate) const fn name(twin: Twin) -> &'static str {
    match twin {
        Twin::Pure => "mapping-catenate",
        Twin::Linear => "mapping-catenate!",
    }
}

/// SRFI 146: `(mapping-catenate comparator mapping1 key value mapping2)`,
/// `(mapping-catenate! mapping1 key value mapping2)`.
pub(crate) fn accepts(twin: Twin, argc: usize) -> bool {
    argc == match twin {
        Twin::Pure => 5,
        Twin::Linear => 4,
    }
}

/// What the check of the new key awaits an answer about.
#[derive(Clone, Copy)]
enum Check {
    /// Whether the key passes the comparator's type test.
    Admit,
    /// Whether the greatest key of the first mapping precedes the key.
    Follow,
    /// Whether the key precedes the least key of the second mapping.
    Precede,
}

/// The pending entry of the check of the new key.
#[derive(Clone, Copy)]
pub(crate) struct Checking {
    twin: Twin,
    check: Check,
}

/// The mappings, the key and the value of a call, which lie in its slots
/// after the comparator the pure procedure takes.
struct Parts {
    first: MappingHandle,
    key: Value,
    value: Value,
    second: MappingHandle,
}

impl Parts {
    fn of(machine: &Machine<'_>, twin: Twin) -> Self {
        let at = match twin {
            Twin::Pure => 1,
            Twin::Linear => 0,
        };
        Self {
            first: slot_mapping(machine, at),
            key: machine.slot(at + 1),
            value: machine.slot(at + 2),
            second: slot_mapping(machine, at + 3),
        }
    }

    /// The greatest key of the first mapping, if it has one.
    fn greatest(&self, heap: &Heap) -> Option<Value> {
        let root = heap.mapping(self.first).root;
        let last = tree::len(heap, root).checked_sub(1)?;
        tree::entry_at(heap, root, last).map(|(key, _)| key)
    }

    /// The least key of the second mapping, if it has one.
    fn least(&self, heap: &Heap) -> Option<Value> {
        tree::entry_at(heap, heap.mapping(self.second).root, 0).map(|(key, _)| key)
    }

    /// The entries of the first mapping, the new entry and the entries of
    /// the second, in the order their keys must ascend in.
    fn entries(&self, heap: &Heap) -> Vec<(Value, Value)> {
        let entries = |mapping: MappingHandle| tree::entries(heap, heap.mapping(mapping).root);
        entries(self.first)
            .chain([(self.key, self.value)])
            .chain(entries(self.second))
            .collect()
    }
}

/// Starts a catenation, whose slots are what `twin` takes.
pub(crate) fn start(machine: &mut Machine<'_>, twin: Twin) -> Result<Next, Error> {
    let at = usize::from(twin == Twin::Pure);
    let first = mapping(machine.heap, machine.slot(at))?;
    let second = mapping(machine.heap, machine.slot(at + 3))?;
    let shared = shared_comparator(
        machine.heap,
        Collection::Ordered(first),
        Collection::Ordered(second),
    )?;
    let comparator = match twin {
        Twin::Pure => ordered_comparator(machine.heap, machine.slot(0))?,
        Twin::Linear => shared,
    };
    if twin == Twin::Linear {
        machine.heap.spend_mapping(first);
        machine.heap.spend_mapping(second);
    }
    if comparator != shared {
        return append_all(machine, comparator, twin);
    }
    machine.push_entry(Pending::Catenate(Checking {
        twin,
        check: Check::Admit,
    }));
    let key = Parts::of(machine, twin).key;
    ask(machine, comparator, Question::TypeTest(key))
}

/// Starts the ordered construction of the keys of the first mapping, the
/// new key and the keys of the second under `comparator`, which is slot 0.
fn append_all(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    twin: Twin,
) -> Result<Next, Error> {
    for (key, value) in Parts::of(machine, twin).entries(machine.heap) {
        machine.push(key);
        machine.push(value);
    }
    admit(machine, comparator, Ending::Build, 0)
}

/// Resumes the check of the new key with `answer` to what `checking`
/// awaits.
pub(crate) fn checked(
    machine: &mut Machine<'_>,
    checking: Checking,
    answer: Answer,
) -> Result<Next, Error> {
    let Checking { twin, check } = checking;
    let parts = Parts::of(machine, twin);
    let comparator = machine.heap.mapping(parts.first).comparator;
    match check {
        Check::Admit => {
            if !holds(answer) {
                return Err(Error::comparator_type_check_failed(parts.key));
            }
            comparators::reject_nan(machine.heap, comparator, parts.key)?;
            match parts.greatest(machine.heap) {
                Some(greatest) => ask_before(
                    machine,
                    comparator,
                    twin,
                    Check::Follow,
                    greatest,
                    parts.key,
                ),
                None => precede(machine, comparator, twin, &parts),
            }
        }
        Check::Follow => {
            if !holds(answer) {
                let greatest = parts
                    .greatest(machine.heap)
                    .expect("the first mapping has keys");
                return Err(Error::keys_out_of_order(greatest, parts.key));
            }
            precede(machine, comparator, twin, &parts)
        }
        Check::Precede => {
            if !holds(answer) {
                let least = parts
                    .least(machine.heap)
                    .expect("the second mapping has keys");
                return Err(Error::keys_out_of_order(parts.key, least));
            }
            Ok(build(machine, comparator, &parts))
        }
    }
}

/// Asks whether the key precedes the least key of the second mapping, or
/// builds the result when it has none.
fn precede(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    twin: Twin,
    parts: &Parts,
) -> Result<Next, Error> {
    match parts.least(machine.heap) {
        Some(least) => ask_before(machine, comparator, twin, Check::Precede, parts.key, least),
        None => Ok(build(machine, comparator, parts)),
    }
}

/// Asks whether `before` precedes `after`, which `check` awaits.
fn ask_before(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    twin: Twin,
    check: Check,
    before: Value,
    after: Value,
) -> Result<Next, Error> {
    machine.push_entry(Pending::Catenate(Checking { twin, check }));
    ask(machine, comparator, Question::Ordering(before, after))
}

/// Answers with the mapping of every entry of the call, whose keys have
/// all been checked.
fn build(machine: &mut Machine<'_>, comparator: ComparatorHandle, parts: &Parts) -> Next {
    let entries = parts.entries(machine.heap);
    let root = tree::build(machine.heap, &entries);
    let joined = header(machine.heap, comparator, root);
    machine.give(joined)
}

#[cfg(test)]
mod tests;
