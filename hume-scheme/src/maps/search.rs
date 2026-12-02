//! `mapping-search`, `mapping-search!`, `hashmap-search`, `hashmap-search!`,
//! `set-search!` and `bag-search!`: look a key up, then let a procedure decide
//! what happens to it by invoking a continuation.
//!
//! SRFI 146: `failure` gets `insert` and `ignore`, `success` the matching
//! key, its value, `update` and `remove`, and each must invoke one of them in
//! tail position; the search returns the two values the continuation returned.
//! SRFI 113 gives a set's `success` the matching element alone, and its
//! continuations no value: `(insert obj)`, `(update new-element obj)`. A bag's
//! `update` moves the count of the matching element to the new element, and
//! its `remove` removes every occurrence.
//! The continuations are natives with the search's record bound as their
//! first argument, a vector only they and the search's stack hold. It names
//! the collection, the key and where the key stands, and says whether a
//! continuation was invoked and what values it computed. A second invocation
//! raises, and so does a search whose procedure returns other values than the
//! ones its continuation computed, which is a procedure that invoked none, or
//! invoked one outside tail position.

use super::update::{self, Numbers, Place, Then};
use super::{Collection, Kind, Trie, Twin, slot_collection, take, trie};
use crate::builtin::Builtin;
use crate::comparators::hash::{hash_value, stored_hash};
use crate::error::Error;
use crate::heap::{VectorHandle, Writable};
use crate::operation::{Answer, Awaits, Machine, Next, Operation, Pending};
use crate::value::{Value, eqv, procedure};

/// SRFI 146: `(mapping-search mapping key failure success)`.
pub(crate) const ARITY: usize = 4;

/// The searches of the collections of `$kind`, as a table.
macro_rules! shared {
    ($table:ident, $kind:expr) => {
        pub(crate) const $table: &[Builtin] = &[
            Builtin::operation(Operation::Search($kind, Twin::Pure)),
            Builtin::operation(Operation::Search($kind, Twin::Linear)),
        ];
    };
}

shared!(MAPPING_PROCEDURES, Kind::Ordered);
shared!(HASHMAP_PROCEDURES, Kind::Hashmap);

/// SRFI 113 has `set-search!` and no pure twin.
pub(crate) const SET_PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Search(
    Kind::Set,
    Twin::Linear,
))];

/// The same of bags.
pub(crate) const BAG_PROCEDURES: &[Builtin] = &[Builtin::operation(Operation::Search(
    Kind::Bag,
    Twin::Linear,
))];

pub(crate) const fn name(kind: Kind, twin: Twin) -> &'static str {
    match twin {
        Twin::Pure => super::named!(kind, "-search"),
        Twin::Linear => super::named!(kind, "-search!"),
    }
}

/// The elements of a search's record.
mod record {
    /// The collection that was searched.
    pub(super) const COLLECTION: usize = 0;
    /// The key searched for.
    pub(super) const KEY: usize = 1;
    /// The rank of the entry of the key in a mapping, or its index among the
    /// entries of its hash in a hashmap, or where an entry of it goes.
    pub(super) const AT: usize = 2;
    /// The hash of the key in a hashmap.
    pub(super) const HASH: usize = 3;
    /// Whether the search is a linear one.
    pub(super) const LINEAR: usize = 4;
    /// Whether a continuation was invoked.
    pub(super) const INVOKED: usize = 5;
    /// The collection the continuation returned.
    pub(super) const RESULT: usize = 6;
    /// The `obj` the continuation returned.
    pub(super) const OBJ: usize = 7;
    pub(super) const LENGTH: usize = 8;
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
    pub(crate) const fn name(self, kind: Kind) -> &'static str {
        match self {
            Self::Insert => super::named!(kind, "-search-insert"),
            Self::Ignore => super::named!(kind, "-search-ignore"),
            Self::Update => super::named!(kind, "-search-update"),
            Self::Remove => super::named!(kind, "-search-remove"),
        }
    }

    /// Whether a call with `argc` arguments besides the record is one the
    /// continuation of a search of a collection of `kind` takes: a value
    /// beside the key only where the collection has values.
    pub(crate) fn accepts_bound(self, kind: Kind, argc: usize) -> bool {
        let value = usize::from(kind.has_values());
        argc == match self {
            Self::Insert => 1 + value,
            Self::Ignore | Self::Remove => 1,
            Self::Update => 2 + value,
        }
    }
}

/// Starts a search of a collection of `kind`, whose slots are the
/// collection, the key, `failure` and `success`. Its arguments are checked
/// before the linear twin spends the collection.
pub(crate) fn start(machine: &mut Machine<'_>, kind: Kind, twin: Twin) -> Result<Next, Error> {
    procedure(machine.slot(2))?;
    procedure(machine.slot(3))?;
    take(machine.heap, machine.slot(0), kind, twin)?;
    update::locate(machine, Then::Search(kind, twin))
}

/// A native that invokes `continuation` of the search of a collection of
/// `kind` whose record is `record`.
fn bound(
    machine: &mut Machine<'_>,
    kind: Kind,
    continuation: Continuation,
    record: Value,
) -> Value {
    Value::Native(
        machine
            .heap
            .alloc_bound(Operation::Continue(kind, continuation), record),
    )
}

/// Calls `failure` or `success` once the key stands at `place`, with the
/// continuations of a new record, which lies above the slots.
pub(super) fn at(machine: &mut Machine<'_>, twin: Twin, place: Place) -> Next {
    let collection = slot_collection(machine, 0);
    let kind = collection.kind();
    let Numbers { at, hash } = place.numbers();
    let mut elements = vec![Value::Bool(false); record::LENGTH];
    elements[record::COLLECTION] = machine.slot(0);
    elements[record::KEY] = machine.slot(1);
    elements[record::AT] = Value::count(at);
    elements[record::HASH] = hash_value(hash);
    elements[record::LINEAR] = Value::Bool(twin == Twin::Linear);
    let record = Value::Vector(machine.heap.vector_of(elements));
    machine.push(record);
    machine.push_entry(Pending::Search);
    if let Some((key, value)) = place.entry(machine.heap) {
        let update = bound(machine, kind, Continuation::Update, record);
        let remove = bound(machine, kind, Continuation::Remove, record);
        let success = machine.slot(3);
        let entry = [key, value];
        let mut arguments = [Value::Unspecified; 4];
        let width = kind.width();
        arguments[..width].copy_from_slice(&entry[..width]);
        arguments[width] = update;
        arguments[width + 1] = remove;
        machine.call_awaiting(success, &arguments[..width + 2], Awaits::Any)
    } else {
        let insert = bound(machine, kind, Continuation::Insert, record);
        let ignore = bound(machine, kind, Continuation::Ignore, record);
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
        Err(Error::search_unfinished())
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
    let (searched, key) = (elements[record::COLLECTION], elements[record::KEY]);
    let numbers = Numbers {
        at: elements[record::AT].as_count(),
        hash: stored_hash(elements[record::HASH]),
    };
    let linear = elements[record::LINEAR].is_true();
    let writable = machine.heap.writable(record)?;
    machine
        .heap
        .store_element(writable, record::INVOKED, Value::Bool(true));
    let collection = Collection::narrowed(searched);
    let kind = collection.kind();
    let (result, obj) = match continuation {
        Continuation::Insert => {
            let place = Place::missing(kind, numbers);
            let (value, obj) = if kind.has_values() {
                (machine.slot(1), machine.slot(2))
            } else {
                (kind.single(), machine.slot(1))
            };
            let stored = collection.stored(machine.heap, place, key, value);
            (stored, obj)
        }
        Continuation::Ignore => {
            let twin = if linear { Twin::Linear } else { Twin::Pure };
            (collection.unchanged(machine.heap, twin), machine.slot(1))
        }
        Continuation::Remove => {
            let rest = collection.removed(machine.heap, numbers);
            (rest, machine.slot(1))
        }
        Continuation::Update => {
            let carried = match collection {
                Collection::Trie(Trie::Bag(bag)) => {
                    let root = machine.heap.bag(bag).root;
                    let run = trie::run(machine.heap, root, numbers.hash);
                    Some(
                        run.get(numbers.at)
                            .expect("a continuation of a found key")
                            .value,
                    )
                }
                _ if kind.has_values() => Some(machine.slot(2)),
                _ => None,
            };
            let without = collection.removed(machine.heap, numbers);
            machine.push(without);
            machine.push(machine.slot(1));
            if let Some(carried) = carried {
                machine.push(carried);
            }
            machine.push_entry(Pending::Continuation);
            return update::locate(
                machine,
                Then::Update {
                    update: update::replacing(kind),
                    index: 0,
                },
            );
        }
    };
    Ok(computed(machine, writable, result, obj))
}

/// Resumes the `update` continuation with `answer`, the collection its new
/// key was stored in, which is the first value above the slots.
pub(crate) fn continued(machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
    let Answer::Values(1) = answer else {
        unreachable!("the store of a new key answers with the collection");
    };
    let result = machine.pop();
    let record = record_of(machine.slot(0));
    let writable = machine.heap.writable(record)?;
    let obj = *machine
        .slots()
        .last()
        .expect("the continuation takes an obj");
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
