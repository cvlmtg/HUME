//! The part of the procedures of SRFI 146 (hash) that takes a caller's key:
//! locating it in a hashmap.
//!
//! A key is admitted and located by one sequence of asks, [`Hashing`]: its
//! type test, unless the comparator admits every value, then its hash, then
//! one equality ask against each entry of that hash, in the order they were
//! added, until one is true. The
//! sequence ends in a [`Position`]: the place of the entry in the run of
//! its hash, or the place at the run's end where an entry of the key goes.
//! A position stays valid for the hashmap it was found in, since the trie
//! of a hashmap never changes. What the procedure does at the position is
//! what it does at the position of a key of a mapping.

use super::update::{Place, Then, read, settle};
use super::{modify, relate, search, trie};
use crate::comparators::{Question, ask, ask_hash, hash_of, holds, reject_nan};
use crate::error::Error;
use crate::heap::{ComparatorHandle, HashedSlot};
use crate::operation::{Answer, Machine, Next, Pending};
use crate::value::Value;

/// What the search for a key came to.
#[derive(Clone, Copy)]
pub(super) struct Position {
    pub(super) hash: u32,
    /// The place in the entries of `hash` of the entry of the key when
    /// `found`, and else the number of entries of `hash`.
    pub(super) index: usize,
    pub(super) found: bool,
}

/// What a key's sequence of asks awaits an answer about.
#[derive(Clone, Copy)]
enum Stage {
    /// Whether the key passes the type test.
    Admit,
    /// The key's hash.
    Hash,
    /// Whether the key equals the entry `index` of the entries of `hash`.
    Match { hash: u32, index: usize },
}

/// The pending entry of a key's sequence of asks.
#[derive(Clone, Copy)]
pub(crate) struct Hashing {
    then: Then,
    stage: Stage,
}

/// What a key's sequence of asks reads of the hashmap it locates the key
/// in, and the key, once per answer.
#[derive(Clone, Copy)]
struct Subject {
    comparator: ComparatorHandle,
    root: trie::Root,
    key: Value,
}

impl Subject {
    fn of(machine: &Machine<'_>, then: Then) -> Self {
        let (collection, key) = then.hashed_subject(machine);
        let HashedSlot {
            comparator, root, ..
        } = *machine.heap.hashmap(collection);
        Self {
            comparator,
            root,
            key,
        }
    }
}

/// Starts the sequence of asks for the key of `then`, which is located in a
/// hashmap.
pub(super) fn locate(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    let Subject {
        comparator, key, ..
    } = Subject::of(machine, then);
    let hashing = Hashing {
        then,
        stage: Stage::Admit,
    };
    if machine
        .heap
        .comparator(comparator)
        .kind
        .admits_every_value()
    {
        return located(machine, hashing, Answer::Truth(true));
    }
    machine.push_entry(Pending::Hashed(hashing));
    ask(machine, comparator, Question::TypeTest(key))
}

/// Starts the search for the key of `then`, which was taken from a hashmap
/// of the comparator it is located under, so it has passed the type test and
/// has the hash it was stored with.
pub(super) fn locate_admitted(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    let subject = Subject::of(machine, then);
    let hash = then.stored_hash(machine);
    probe(machine, then, subject, hash, 0)
}

/// Resumes a key's sequence of asks with `answer` to what it awaits.
pub(crate) fn located(
    machine: &mut Machine<'_>,
    hashing: Hashing,
    answer: Answer,
) -> Result<Next, Error> {
    let Hashing { then, stage } = hashing;
    let subject = Subject::of(machine, then);
    match stage {
        Stage::Admit => {
            let Subject {
                comparator, key, ..
            } = subject;
            if !holds(answer) {
                return Err(Error::comparator_type_check_failed(key));
            }
            reject_nan(machine.heap, comparator, key)?;
            machine.push_entry(Pending::Hashed(Hashing {
                then,
                stage: Stage::Hash,
            }));
            ask_hash(machine, comparator, key)
        }
        Stage::Hash => probe(machine, then, subject, hash_of(answer), 0),
        Stage::Match { hash, index } => {
            if holds(answer) {
                found(
                    machine,
                    then,
                    Position {
                        hash,
                        index,
                        found: true,
                    },
                )
            } else {
                probe(machine, then, subject, hash, index + 1)
            }
        }
    }
}

/// Asks whether the key of `subject` equals the entry `index` of the
/// entries of `hash`, or ends the search when there is none.
fn probe(
    machine: &mut Machine<'_>,
    then: Then,
    subject: Subject,
    hash: u32,
    index: usize,
) -> Result<Next, Error> {
    let Subject {
        comparator,
        root,
        key,
    } = subject;
    let Some(entry) = trie::run(machine.heap, root, hash).get(index) else {
        return found(
            machine,
            then,
            Position {
                hash,
                index,
                found: false,
            },
        );
    };
    let stored = entry.key;
    machine.push_entry(Pending::Hashed(Hashing {
        then,
        stage: Stage::Match { hash, index },
    }));
    ask(machine, comparator, Question::Equality(stored, key))
}

/// What `then` does with the position of its key.
fn found(machine: &mut Machine<'_>, then: Then, position: Position) -> Result<Next, Error> {
    let place = Place::Hashed(position);
    match then {
        Then::Lookup(lookup) => read(machine, lookup, place),
        Then::Modify(modify) => modify::at(machine, modify, place),
        Then::Update { update, index } => settle(machine, update, index, place),
        Then::Search(_, twin) => Ok(search::at(machine, twin, place)),
        Then::Probe { .. } => relate::at(machine, place),
    }
}

#[cfg(test)]
mod tests;
