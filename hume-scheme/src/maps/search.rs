//! `mapping-search` and `mapping-search!`: look a key up, then let a
//! procedure decide what happens to it by invoking a continuation.
//!
//! SRFI 146: `failure` gets `insert` and `ignore`, `success` the matching
//! key, its value, `update` and `remove`, and each must invoke one of them in
//! tail position; the search returns the two values the continuation returned.
//! The continuations are natives with the search's record bound as their
//! first argument, a vector only they and the search's stack hold. It names
//! the mapping, the key and where the key stands, and says whether a
//! continuation was invoked and what values it computed. A second invocation
//! raises, and so does a search whose procedure returns other values than the
//! ones its continuation computed, which is a procedure that invoked none, or
//! invoked one outside tail position.

use super::update::{self, Position, Then};
use super::{Twin, header, share, slot_mapping, take, tree};
use crate::builtin::Builtin;
use crate::comparators::procedure;
use crate::error::Error;
use crate::heap::{MappingSlot, VectorHandle, Writable};
use crate::operation::{Answer, Awaits, Machine, Next, Operation, Pending};
use crate::value::{Value, eqv};

/// SRFI 146: `(mapping-search mapping key failure success)`.
pub(crate) const ARITY: usize = 4;

pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::Search(Twin::Pure)),
    Builtin::operation(Operation::Search(Twin::Linear)),
];

pub(crate) const fn name(twin: Twin) -> &'static str {
    match twin {
        Twin::Pure => "mapping-search",
        Twin::Linear => "mapping-search!",
    }
}

/// The elements of a search's record.
mod record {
    /// The mapping that was searched.
    pub(super) const MAPPING: usize = 0;
    /// The key searched for.
    pub(super) const KEY: usize = 1;
    /// The rank of the entry of the key, or where an entry of it goes.
    pub(super) const RANK: usize = 2;
    /// Whether the search is a linear one.
    pub(super) const LINEAR: usize = 3;
    /// Whether a continuation was invoked.
    pub(super) const INVOKED: usize = 4;
    /// The mapping the continuation returned.
    pub(super) const RESULT: usize = 5;
    /// The `obj` the continuation returned.
    pub(super) const OBJ: usize = 6;
    pub(super) const LENGTH: usize = 7;
}

/// One of the four continuations of a search.
#[derive(Clone, Copy)]
pub(crate) enum Continuation {
    /// `(insert value obj)`.
    Insert,
    /// `(ignore obj)`.
    Ignore,
    /// `(update new-key new-value obj)`.
    Update,
    /// `(remove obj)`.
    Remove,
}

impl Continuation {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Insert => "mapping-search-insert",
            Self::Ignore => "mapping-search-ignore",
            Self::Update => "mapping-search-update",
            Self::Remove => "mapping-search-remove",
        }
    }

    /// Whether a call with `argc` arguments besides the record is one the
    /// continuation takes.
    pub(crate) fn accepts_bound(self, argc: usize) -> bool {
        argc == match self {
            Self::Insert => 2,
            Self::Ignore | Self::Remove => 1,
            Self::Update => 3,
        }
    }
}

/// Starts a search, whose slots are the mapping, the key, `failure` and
/// `success`. Its arguments are checked before the linear twin spends the
/// mapping.
pub(crate) fn start(machine: &mut Machine<'_>, twin: Twin) -> Result<Next, Error> {
    procedure(machine.slot(2))?;
    procedure(machine.slot(3))?;
    take(machine.heap, machine.slot(0), twin)?;
    update::locate(machine, Then::Search(twin))
}

/// A native that invokes `continuation` of the search whose record is
/// `record`.
fn bound(machine: &mut Machine<'_>, continuation: Continuation, record: Value) -> Value {
    Value::Native(
        machine
            .heap
            .alloc_bound(Operation::Continue(continuation), record),
    )
}

/// Calls `failure` or `success` once the key stands at `position`, with the
/// continuations of a new record, which lies above the slots.
pub(super) fn at(machine: &mut Machine<'_>, twin: Twin, position: Position) -> Next {
    let mut elements = vec![Value::Bool(false); record::LENGTH];
    elements[record::MAPPING] = machine.slot(0);
    elements[record::KEY] = machine.slot(1);
    elements[record::RANK] = Value::count(position.rank);
    elements[record::LINEAR] = Value::Bool(twin == Twin::Linear);
    let record = Value::Vector(machine.heap.vector_of(elements));
    machine.push(record);
    machine.push_entry(Pending::Search);
    if position.found {
        let collection = slot_mapping(machine, 0);
        let root = machine.heap.mapping(collection).root;
        let (key, value) = tree::entry_at(machine.heap, root, position.rank)
            .expect("a found rank is within the tree");
        let update = bound(machine, Continuation::Update, record);
        let remove = bound(machine, Continuation::Remove, record);
        let success = machine.slot(3);
        machine.call_awaiting(success, &[key, value, update, remove], Awaits::Any)
    } else {
        let insert = bound(machine, Continuation::Insert, record);
        let ignore = bound(machine, Continuation::Ignore, record);
        let failure = machine.slot(2);
        machine.call_awaiting(failure, &[insert, ignore], Awaits::Any)
    }
}

/// The record `value` is, which only a search makes.
fn record_of(value: Value) -> VectorHandle {
    match value {
        Value::Vector(record) => record,
        _ => unreachable!("a search record is a vector"),
    }
}

/// Resumes a search with `answer`, the count of the values its `failure` or
/// `success` procedure returned, which lie on top of the stack.
pub(crate) fn searched(machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
    let Answer::Values(count) = answer else {
        unreachable!("a search's call answers with values");
    };
    let record = machine.heap.vector(record_of(machine.held()[0]));
    let invoked = record[record::INVOKED].is_true();
    let computed = (record[record::RESULT], record[record::OBJ]);
    if count == 2 && invoked && eqv(computed.0, machine.peek(1)) && eqv(computed.1, machine.peek(0))
    {
        Ok(Next::Answer(Answer::Values(2)))
    } else {
        Err(Error::mapping_search_unfinished())
    }
}

/// Carries out `continuation`, whose slots are the search's record and its
/// arguments.
pub(crate) fn invoke(machine: &mut Machine<'_>, continuation: Continuation) -> Result<Next, Error> {
    let record = record_of(machine.slot(0));
    let elements = machine.heap.vector(record);
    if elements[record::INVOKED].is_true() {
        return Err(Error::search_continuation_reused());
    }
    let (mapping, key) = (elements[record::MAPPING], elements[record::KEY]);
    let rank = elements[record::RANK].as_count();
    let linear = elements[record::LINEAR].is_true();
    let writable = machine.heap.writable(record)?;
    machine
        .heap
        .store_element(writable, record::INVOKED, Value::Bool(true));
    let Value::Mapping(collection) = mapping else {
        unreachable!("a search record names the mapping it searched");
    };
    let MappingSlot {
        comparator, root, ..
    } = *machine.heap.mapping(collection);
    let (result, obj) = match continuation {
        Continuation::Insert => {
            let position = Position { rank, found: false };
            let node = update::stored(machine.heap, root, position, key, machine.slot(1));
            (
                header(machine.heap, comparator, Some(node)),
                machine.slot(2),
            )
        }
        Continuation::Ignore => {
            let kept = if linear {
                share(machine.heap, collection)
            } else {
                mapping
            };
            (kept, machine.slot(1))
        }
        Continuation::Remove => {
            let rest = tree::remove(machine.heap, root, rank);
            (header(machine.heap, comparator, rest), machine.slot(1))
        }
        Continuation::Update => {
            let rest = tree::remove(machine.heap, root, rank);
            let without = header(machine.heap, comparator, rest);
            let (new_key, new_value) = (machine.slot(1), machine.slot(2));
            machine.push(without);
            machine.push(new_key);
            machine.push(new_value);
            machine.push_entry(Pending::Continuation);
            return update::locate(
                machine,
                Then::Update {
                    update: &update::REPLACING,
                    index: 0,
                },
            );
        }
    };
    Ok(computed(machine, writable, result, obj))
}

/// Resumes the `update` continuation with `answer`, the mapping its new key
/// was stored in, which is the first value above the slots.
pub(crate) fn continued(machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
    let Answer::Values(1) = answer else {
        unreachable!("the store of a new key answers with the mapping");
    };
    let result = machine.pop();
    let record = record_of(machine.slot(0));
    let writable = machine.heap.writable(record)?;
    let obj = machine.slot(3);
    Ok(computed(machine, writable, result, obj))
}

/// Records `result` and `obj` as what the continuation computed, and
/// answers with them.
fn computed(
    machine: &mut Machine<'_>,
    record: Writable<VectorHandle>,
    result: Value,
    obj: Value,
) -> Next {
    machine.heap.store_element(record, record::RESULT, result);
    machine.heap.store_element(record, record::OBJ, obj);
    machine.give_values(&[result, obj])
}

#[cfg(test)]
mod tests;
