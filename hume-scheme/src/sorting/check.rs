//! `list-sorted?` and `vector-sorted?`.

use super::operation::SortPending;
use super::{Held, ORDERING, Sequence};
use crate::error::Error;
use crate::operation::{Machine, Next, Pending};
use crate::value::{Value, procedure};

pub(super) fn start(machine: &mut Machine<'_>, sequence: Sequence) -> Result<Next, Error> {
    procedure(machine.slot(ORDERING))?;
    sequence.push_elements(machine, Held::Elements)?;
    Ok(ask(machine, 1))
}

/// Calls the ordering on the element at `next` and the one before it, or
/// answers when there is none.
fn ask(machine: &mut Machine<'_>, next: usize) -> Next {
    let held = machine.held();
    if next >= held.len() {
        let count = held.len();
        machine.discard(count);
        return machine.give(Value::Bool(true));
    }
    let arguments = [held[next], held[next - 1]];
    machine.push_entry(Pending::Sort(SortPending::Checking { next }));
    machine.call(machine.slot(ORDERING), &arguments)
}

/// Takes the answer to the call about the element at `next`: one that
/// precedes the element before it is out of order.
pub(super) fn checked(machine: &mut Machine<'_>, next: usize, precedes: bool) -> Next {
    if precedes {
        let count = machine.held().len();
        machine.discard(count);
        return machine.give(Value::Bool(false));
    }
    ask(machine, next + 1)
}
