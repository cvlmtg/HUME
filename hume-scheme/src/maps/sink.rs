//! Where the pairs a procedure produces go, for the procedures that make a
//! collection from them one at a time: `mapping-map`, `hashmap-map`,
//! `set-map`, `mapping-map/monotone`, `mapping-unfold`, `hashmap-unfold`,
//! `set-unfold` and `mapping-unfold/ordered`.
//!
//! A stage that produces pairs leaves each one on top of the stack, key then
//! value, or the element alone for a set, and the sink stores it before the
//! stage asks for the next. A `Located` sink keeps the collection built so far
//! as the first value above the slots and stores a pair by locating its key
//! there, as `mapping` and `hashmap` do; the earlier of two equal keys stays.
//! An `Ordered` sink keeps every pair above the slots and checks each key
//! against the one before it, as `mapping/ordered` does, building the tree
//! once the stage has no pair left.

use super::update::{self, Then};
use super::{Ending, Kind, admit, build};
use crate::error::Error;
use crate::heap::ComparatorHandle;
use crate::operation::{Machine, Next};

#[derive(Clone, Copy)]
pub(crate) enum Sink {
    /// The pairs go into a collection of this kind, each located by its key.
    Located(Kind),
    Ordered,
}

impl Sink {
    /// What kind of collection the sink makes.
    pub(super) const fn kind(self) -> Kind {
        match self {
            Self::Located(kind) => kind,
            Self::Ordered => Kind::Ordered,
        }
    }

    /// Prepares the stack for the first pair.
    pub(super) fn open(self, machine: &mut Machine<'_>, comparator: ComparatorHandle) {
        match self {
            Self::Located(kind) => {
                let empty = kind.empty(machine.heap, comparator);
                machine.push(empty);
            }
            Self::Ordered => {}
        }
    }

    /// Starts storing the pair on top of the stack. The answer is the
    /// sink's own: [`Sink::stored`] takes what it left.
    pub(super) fn store(
        self,
        machine: &mut Machine<'_>,
        comparator: ComparatorHandle,
    ) -> Result<Next, Error> {
        match self {
            Self::Located(kind) => update::locate(
                machine,
                Then::Update {
                    update: update::storing(kind),
                    index: 0,
                },
            ),
            Self::Ordered => {
                let last = machine.held().len() / 2 - 1;
                admit(machine, comparator, Ending::Resume, last)
            }
        }
    }

    /// Takes off the stack what a finished store left above what the sink
    /// keeps: the pair, or the element of a set, and the collection that
    /// answered.
    pub(super) fn stored(self, machine: &mut Machine<'_>) {
        match self {
            Self::Located(kind) => machine.discard(1 + kind.width()),
            Self::Ordered => {}
        }
    }

    /// Answers with the mapping of the pairs stored.
    pub(super) fn finish(self, machine: &mut Machine<'_>, comparator: ComparatorHandle) -> Next {
        match self {
            Self::Located(_) => {
                let collection = machine.held()[0];
                machine.give(collection)
            }
            Self::Ordered => build(machine, comparator),
        }
    }
}
