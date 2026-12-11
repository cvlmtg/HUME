//! `list=`: whether lists have the elements an equality holds of, pair by
//! pair. A circular list raises once its walk comes back to a pair, unless
//! a `#f` answer or a shorter list decided first.
//!
//! The operation keeps a saved walk of each of the two lists it compares,
//! then the count of pairs of lists it has compared, above its slots.

use super::forward::{next_pair, push_walk, set_walk};
use super::operation::{ListOperation, ListPending};
use super::{Walk, proper_length};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::operation::{Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// `list=`.
pub(crate) const PROCEDURES: &[Builtin] = &[Builtin::operation(
    "list=",
    Operation::List(ListOperation::ListEquals),
)];

/// The slot of the first list: the equality comes before it.
const FIRST: usize = 1;

/// Where the walk of the earlier list of the two lies.
const EARLIER: usize = 0;

/// Where the walk of the later list of the two lies.
const LATER: usize = Walk::SLOTS;

/// Where the count of pairs of lists compared lies.
const COMPARED: usize = 2 * Walk::SLOTS;

pub(super) fn start(machine: &mut Machine<'_>) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    match machine.slots().len() - FIRST {
        0 => return Ok(machine.give(Value::Bool(true))),
        1 => {
            proper_length(machine.heap, machine.slot(FIRST))?;
            return Ok(machine.give(Value::Bool(true)));
        }
        _ => {}
    }
    push_walk(machine, Walk::new(machine.slot(FIRST)));
    push_walk(machine, Walk::new(machine.slot(FIRST + 1)));
    machine.push(Value::count(0));
    round(machine)
}

/// Calls the equality on the next elements of the two lists being compared,
/// the earlier list's first, or goes on to the next two lists when both have
/// ended.
fn round(machine: &mut Machine<'_>) -> Result<Next, Error> {
    loop {
        let compared = machine.held()[COMPARED].as_count();
        let earlier = next_pair(machine, FIRST + compared, EARLIER)?;
        let later = next_pair(machine, FIRST + compared + 1, LATER)?;
        match (earlier, later) {
            (Some(earlier), Some(later)) => {
                let (a, b) = (machine.heap.car(earlier), machine.heap.car(later));
                let equality = machine.slot(0);
                machine.push_entry(Pending::List(ListPending::Equating));
                return Ok(machine.call(equality, &[a, b]));
            }
            (None, None) => {
                let compared = compared + 1;
                if FIRST + compared + 1 == machine.slots().len() {
                    return Ok(machine.give(Value::Bool(true)));
                }
                machine.set_held(COMPARED, Value::count(compared));
                set_walk(machine, EARLIER, machine.slot(FIRST + compared));
                set_walk(machine, LATER, machine.slot(FIRST + compared + 1));
            }
            _ => return Ok(machine.give(Value::Bool(false))),
        }
    }
}

pub(super) fn equated(machine: &mut Machine<'_>) -> Result<Next, Error> {
    if machine.pop().is_true() {
        round(machine)
    } else {
        Ok(machine.give(Value::Bool(false)))
    }
}
