//! Where the pairs a procedure produces go, for the procedures that make a
//! mapping from them one at a time: `mapping-map`, `mapping-map/monotone`,
//! `mapping-unfold` and `mapping-unfold/ordered`.
//!
//! A stage that produces pairs leaves each one on top of the stack, key then
//! value, and the sink stores it before the stage asks for the next. A
//! `Located` sink keeps the mapping built so far as the first value above the
//! slots and stores a pair by locating its key there, as `mapping` does; the
//! earlier of two equal keys stays. An `Ordered` sink keeps every pair above
//! the slots and checks each key against the one before it, as
//! `mapping/ordered` does, building the tree once the stage has no pair left.

use super::update::{self, Then};
use super::{Ending, admit, build, header};
use crate::error::Error;
use crate::heap::ComparatorHandle;
use crate::operation::{Machine, Next};

#[derive(Clone, Copy)]
pub(crate) enum Sink {
    Located,
    Ordered,
}

impl Sink {
    /// Prepares the stack for the first pair.
    pub(super) fn open(self, machine: &mut Machine<'_>, comparator: ComparatorHandle) {
        match self {
            Self::Located => {
                let empty = header(machine.heap, comparator, None);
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
            Self::Located => update::locate(
                machine,
                Then::Update {
                    update: &update::STORING,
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
    /// keeps: the pair and the mapping that answered.
    pub(super) fn stored(self, machine: &mut Machine<'_>) {
        match self {
            Self::Located => machine.discard(3),
            Self::Ordered => {}
        }
    }

    /// Answers with the mapping of the pairs stored.
    pub(super) fn finish(self, machine: &mut Machine<'_>, comparator: ComparatorHandle) -> Next {
        match self {
            Self::Located => {
                let mapping = machine.held()[0];
                machine.give(mapping)
            }
            Self::Ordered => build(machine, comparator),
        }
    }
}
