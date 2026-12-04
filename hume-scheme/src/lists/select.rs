//! `filter`, `remove` and `partition`, and their linear twins: the
//! procedures of SRFI 1 that call a predicate on each element of a list and
//! split it by the answers.
//!
//! The operation keeps a [`Builder`] of each list it makes, then the element
//! the predicate is called on, then a saved walk of the list, above its
//! slots.

use super::Builder;
use super::forward::{Items, Tuple, builder, push_builder, push_kept, push_tuple, push_walks};
use super::operation::{ListOperation, ListPending};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::maps::Twin;
use crate::operation::{Awaits, Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that filter and partition.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::List(ListOperation::Select(
        Select::Filter,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::List(ListOperation::Select(
        Select::Filter,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::List(ListOperation::Select(
        Select::Remove,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::List(ListOperation::Select(
        Select::Remove,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::List(ListOperation::Select(
        Select::Partition,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::List(ListOperation::Select(
        Select::Partition,
        Twin::Linear,
    ))),
];

/// How a predicate's answer splits a list.
#[derive(Clone, Copy)]
pub(crate) enum Select {
    /// `filter`: the elements it is true of.
    Filter,
    /// `remove`: the elements it is false of.
    Remove,
    /// `partition`: the elements it is true of, then those it is false of,
    /// as two values.
    Partition,
}

/// The slot of the list: the predicate comes before it.
const LIST: usize = 1;

/// The most lists one operation makes: a partition's two.
const MOST_LISTS: usize = 2;

impl Select {
    pub(crate) const fn name(self, twin: Twin) -> &'static str {
        match (self, twin) {
            (Self::Filter, Twin::Pure) => "filter",
            (Self::Filter, Twin::Linear) => "filter!",
            (Self::Remove, Twin::Pure) => "remove",
            (Self::Remove, Twin::Linear) => "remove!",
            (Self::Partition, Twin::Pure) => "partition",
            (Self::Partition, Twin::Linear) => "partition!",
        }
    }

    /// How many lists the operation makes.
    const fn lists(self) -> usize {
        match self {
            Self::Filter | Self::Remove => 1,
            Self::Partition => MOST_LISTS,
        }
    }

    /// Where the operation keeps the element its predicate is called on.
    const fn element(self) -> usize {
        self.lists() * Builder::SLOTS
    }

    /// The list `verdict`, the predicate's answer, adds the element to: 0
    /// for the elements the operation answers with first, 1 for the rest of
    /// a partition.
    const fn target(self, verdict: bool) -> Option<usize> {
        match (self, verdict) {
            (Self::Filter | Self::Partition, true) | (Self::Remove, false) => Some(0),
            (Self::Partition, false) => Some(1),
            (Self::Filter, false) | (Self::Remove, true) => None,
        }
    }
}

pub(super) fn start(machine: &mut Machine<'_>, select: Select) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    for _ in 0..select.lists() {
        push_builder(machine);
    }
    machine.push(Value::Unspecified);
    push_walks(machine, LIST);
    round(machine, select)
}

/// Calls the predicate on the next element, or answers when the list has
/// ended.
fn round(machine: &mut Machine<'_>, select: Select) -> Result<Next, Error> {
    let prefix = select.element() + 1;
    let Tuple::Pushed(argc) = push_tuple(machine, LIST, prefix, Items::Elements)? else {
        return Ok(finish(machine, select));
    };
    let element = machine.peek(0);
    machine.set_held(select.element(), element);
    machine.push_entry(Pending::List(ListPending::Selecting(select)));
    Ok(Next::Call {
        argc,
        awaits: Awaits::Count(1),
    })
}

fn finish(machine: &mut Machine<'_>, select: Select) -> Next {
    let mut lists = [Value::EmptyList; MOST_LISTS];
    let lists = &mut lists[..select.lists()];
    for (list, answer) in lists.iter_mut().enumerate() {
        *answer = builder(machine, list * Builder::SLOTS).finish(machine.heap, Value::EmptyList);
    }
    machine.give_values(lists)
}

pub(super) fn selected(machine: &mut Machine<'_>, select: Select) -> Result<Next, Error> {
    let verdict = machine.pop().is_true();
    if let Some(list) = select.target(verdict) {
        let element = machine.held()[select.element()];
        let at = list * Builder::SLOTS;
        push_kept(machine, at, element);
    }
    round(machine, select)
}
