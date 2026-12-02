//! The part of the procedures of SRFI 146 (hash) and SRFI 113 that takes a
//! caller's key or element: locating it in a hashmap, a set or a bag.
//!
//! A key is admitted and located by one sequence of asks, [`Hashing`]: its
//! type test, unless the comparator admits every value, then its hash, then
//! one equality ask against each entry of that hash, in the order they were
//! added, until one is true. For the last key a procedure locates, an
//! answer the comparator gives at once goes on in place, unless the heap
//! needs a collection, which the driver runs between two answers. Any other
//! key goes back to the driver after each answer: what its procedure does at
//! its position starts on the next key, so going on in place would take a
//! Rust frame per key. The sequence ends in a [`Position`]:
//! the place of the entry in the run of its hash, or the place at the run's
//! end where an entry of the key goes. A position stays valid for the
//! collection it was found in, since its trie never changes. What the
//! procedure does at the position is what it does at the position of a key
//! of a mapping.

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
        } = *collection.slot(machine.heap);
        Self {
            comparator,
            root,
            key,
        }
    }
}

/// Starts the sequence of asks for the key of `then`, which is located in a
/// hashmap, a set or a bag.
pub(super) fn locate(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    let subject = Subject::of(machine, then);
    if machine
        .heap
        .comparator(subject.comparator)
        .kind
        .admits_every_value()
    {
        return admitted(machine, then, subject);
    }
    machine.push_entry(Pending::Hashed(Hashing {
        then,
        stage: Stage::Admit,
    }));
    ask(machine, subject.comparator, Question::TypeTest(subject.key))
}

/// Goes on with the key of `subject`, which passed the type test: raises
/// on a NaN the comparator cannot take, then asks the key's hash.
fn admitted(machine: &mut Machine<'_>, then: Then, subject: Subject) -> Result<Next, Error> {
    let Subject {
        comparator, key, ..
    } = subject;
    reject_nan(machine.heap, comparator, key)?;
    let asked = asking(machine, then, Stage::Hash, |machine| {
        ask_hash(machine, comparator, key)
    })?;
    match asked {
        Ok(answer) => probe(machine, then, subject, hash_of(answer), 0),
        Err(next) => Ok(next),
    }
}

/// Pushes the entry of `stage` and asks the comparator through `ask`. Gives
/// the answer to the entry, taken back off, when the comparator answers it
/// at once and the search for the key of `then` goes on in place: the key
/// is the last its procedure locates, so what is done at its position
/// starts no other key, and the heap needs no collection. Otherwise gives
/// what the driver does next.
fn asking(
    machine: &mut Machine<'_>,
    then: Then,
    stage: Stage,
    ask: impl FnOnce(&mut Machine<'_>) -> Result<Next, Error>,
) -> Result<Result<Answer, Next>, Error> {
    machine.push_entry(Pending::Hashed(Hashing { then, stage }));
    let entries = machine.entry_count();
    Ok(match ask(machine)? {
        Next::Answer(answer)
            if machine.entry_count() == entries
                && then.is_last_key(machine)
                && !machine.heap.needs_collection() =>
        {
            machine.pop_entry();
            Ok(answer)
        }
        next => Err(next),
    })
}

/// Starts the search for the key of `then`, which was taken from a hashmap
/// of the comparator it is located under, so it has passed the type test and
/// has the hash it was stored with.
///
/// When no entry has that hash the search ends with no ask, and what
/// `then` does next may start the search for its next key. That goes back
/// to the driver as the answer to the key's hash, so a walk over many keys
/// that are all missing takes no Rust frame per key.
pub(super) fn locate_admitted(machine: &mut Machine<'_>, then: Then) -> Result<Next, Error> {
    let subject = Subject::of(machine, then);
    let hash = then.stored_hash(machine);
    if trie::run(machine.heap, subject.root, hash).len() == 0 {
        machine.push_entry(Pending::Hashed(Hashing {
            then,
            stage: Stage::Hash,
        }));
        return Ok(Next::Answer(Answer::Hash(hash)));
    }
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
            if !holds(answer) {
                return Err(Error::comparator_type_check_failed(subject.key));
            }
            admitted(machine, then, subject)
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
/// entries of `hash`, and each entry after it while the comparator answers
/// at once that it does not, or ends the search when there is none left.
fn probe(
    machine: &mut Machine<'_>,
    then: Then,
    subject: Subject,
    hash: u32,
    mut index: usize,
) -> Result<Next, Error> {
    let Subject {
        comparator,
        root,
        key,
    } = subject;
    loop {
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
        let asked = asking(machine, then, Stage::Match { hash, index }, |machine| {
            ask(machine, comparator, Question::Equality(stored, key))
        })?;
        match asked {
            Ok(answer) => {
                if holds(answer) {
                    return found(
                        machine,
                        then,
                        Position {
                            hash,
                            index,
                            found: true,
                        },
                    );
                }
                index += 1;
            }
            Err(next) => return Ok(next),
        }
    }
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
