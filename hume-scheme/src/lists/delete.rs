//! `delete`, `alist-delete` and `delete-duplicates`, and their linear
//! twins: the procedures of SRFI 1 that drop the elements of a list an
//! equality holds of.
//!
//! Without an equality procedure the comparison is `equal?` and runs in
//! place, with no call. With one, an operation keeps a [`Builder`] of the
//! list it makes above its slots, then what its next call is about, then a
//! saved walk of the list.

use super::forward::{builder, next_pair, push_builder, push_kept, push_walk};
use super::operation::{ListOperation, ListPending};
use super::{Builder, Walk, entry, from_slice, pairs};
use crate::builtin::Builtin;
use crate::equivalence::Prepared;
use crate::error::Error;
use crate::heap::{Heap, PairHandle};
use crate::maps::Twin;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that delete.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::operation(Operation::List(ListOperation::Delete(
        Delete::Element,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::List(ListOperation::Delete(
        Delete::Element,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::List(ListOperation::Delete(
        Delete::Key,
        Twin::Pure,
    ))),
    Builtin::operation(Operation::List(ListOperation::Delete(
        Delete::Key,
        Twin::Linear,
    ))),
    Builtin::operation(Operation::List(ListOperation::DeleteDuplicates(Twin::Pure))),
    Builtin::operation(Operation::List(ListOperation::DeleteDuplicates(
        Twin::Linear,
    ))),
];

/// What `delete` compares its first argument with.
#[derive(Clone, Copy)]
pub(crate) enum Delete {
    /// `delete`: each element.
    Element,
    /// `alist-delete`: the car of each entry.
    Key,
}

impl Delete {
    pub(crate) const fn name(self, twin: Twin) -> &'static str {
        match (self, twin) {
            (Self::Element, Twin::Pure) => "delete",
            (Self::Element, Twin::Linear) => "delete!",
            (Self::Key, Twin::Pure) => "alist-delete",
            (Self::Key, Twin::Linear) => "alist-delete!",
        }
    }
}

/// The slot of the list: the value deleted comes before it, the equality
/// after.
const LIST: usize = 1;

/// The slot of the equality of `delete`.
const DELETE_EQUALITY: usize = 2;

/// Where `delete` keeps the item the equality is called on, above its
/// builder.
const ITEM: usize = Builder::SLOTS;

/// Where `delete` keeps its saved walk.
const DELETE_WALK: usize = ITEM + 1;

pub(super) fn start_delete(machine: &mut Machine<'_>, delete: Delete) -> Result<Next, Error> {
    if machine.slots().len() == LIST + 1 {
        return delete_by_equal(machine, delete);
    }
    procedure(machine.slot(DELETE_EQUALITY))?;
    push_builder(machine);
    machine.push(Value::Unspecified);
    push_walk(machine, Walk::new(machine.slot(LIST)));
    delete_round(machine, delete)
}

/// The kept item of the pair `pair` of `list`, and the value the deleted
/// value is compared with.
fn item(
    heap: &Heap,
    delete: Delete,
    list: Value,
    pair: PairHandle,
) -> Result<(Value, Value), Error> {
    match delete {
        Delete::Element => {
            let element = heap.car(pair);
            Ok((element, element))
        }
        Delete::Key => {
            let entry = entry(heap, list, pair)?;
            Ok((Value::Pair(entry), heap.car(entry)))
        }
    }
}

/// `delete` and `alist-delete` without an equality: the items `equal?` to
/// the first argument go.
fn delete_by_equal(machine: &mut Machine<'_>, delete: Delete) -> Result<Next, Error> {
    let list = machine.slot(LIST);
    let heap = &*machine.heap;
    let deleted = Prepared::of(heap, machine.slot(0));
    let mut kept = Vec::new();
    let mut walk = pairs(list);
    while let Some(pair) = walk.next(heap) {
        let (item, compared) = item(heap, delete, list, pair?)?;
        if !deleted.equal(heap, compared) {
            kept.push(item);
        }
    }
    let kept = from_slice(machine.heap, &kept);
    Ok(machine.give(kept))
}

/// Calls the equality on the value deleted and the next item, or answers
/// when the list has ended.
fn delete_round(machine: &mut Machine<'_>, delete: Delete) -> Result<Next, Error> {
    let list = machine.slot(LIST);
    let Some(pair) = next_pair(machine, LIST, DELETE_WALK)? else {
        let kept = builder(machine, 0).finish(machine.heap, Value::EmptyList);
        return Ok(machine.give(kept));
    };
    let (item, compared) = item(machine.heap, delete, list, pair)?;
    machine.set_held(ITEM, item);
    let (equality, deleted) = (machine.slot(DELETE_EQUALITY), machine.slot(0));
    machine.push_entry(Pending::List(ListPending::Deleting(delete)));
    Ok(machine.call(equality, &[deleted, compared]))
}

pub(super) fn deleted(machine: &mut Machine<'_>, delete: Delete) -> Result<Next, Error> {
    if !machine.pop().is_true() {
        let item = machine.held()[ITEM];
        push_kept(machine, 0, item);
    }
    delete_round(machine, delete)
}

/// How `delete-duplicates` finds an element equal to an earlier one.
enum Equality {
    /// `equal?`, in place.
    Default,
    /// The procedure of the second argument, called on the kept element
    /// first.
    Procedure,
}

/// Where `delete-duplicates` keeps the element it is deciding on, above its
/// builder.
const ELEMENT: usize = Builder::SLOTS;

/// Where it keeps the pair of the kept list the equality was called on.
const CURSOR: usize = ELEMENT + 1;

/// Where it keeps its saved walk.
const DUPLICATES_WALK: usize = CURSOR + 1;

pub(super) fn start_deduplicate(machine: &mut Machine<'_>) -> Result<Next, Error> {
    if let Equality::Procedure = equality(machine) {
        procedure(machine.slot(1))?;
    }
    push_builder(machine);
    machine.push(Value::Unspecified);
    machine.push(Value::Unspecified);
    push_walk(machine, Walk::new(machine.slot(0)));
    deduplicate_round(machine)
}

fn equality(machine: &Machine<'_>) -> Equality {
    if machine.slots().len() == 2 {
        Equality::Procedure
    } else {
        Equality::Default
    }
}

/// Takes the next element of the list: keeps it unless it equals a kept
/// one, which takes a call of the equality for each kept one.
fn deduplicate_round(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let Some(pair) = next_pair(machine, 0, DUPLICATES_WALK)? else {
        let kept = builder(machine, 0).finish(machine.heap, Value::EmptyList);
        return Ok(machine.give(kept));
    };
    let element = machine.heap.car(pair);
    machine.set_held(ELEMENT, element);
    let first = builder(machine, 0).first();
    match (equality(machine), first) {
        (Equality::Default, first) => {
            if !equals_kept(machine.heap, first, element) {
                push_kept(machine, 0, element);
            }
            machine.push_entry(Pending::List(ListPending::Deduplicating));
            // The next element waits for the VM's turn, which checks for an
            // interrupt and a collection between two answers.
            Ok(Next::Answer(Answer::Values(0)))
        }
        (Equality::Procedure, None) => {
            push_kept(machine, 0, element);
            deduplicate_round(machine)
        }
        (Equality::Procedure, Some(first)) => Ok(compare(machine, first)),
    }
}

/// Whether `element` is `equal?` to an element of the kept list that
/// begins at `first`.
fn equals_kept(heap: &Heap, first: Option<PairHandle>, element: Value) -> bool {
    let element = Prepared::of(heap, element);
    let mut at = first;
    while let Some(pair) = at {
        if element.equal(heap, heap.car(pair)) {
            return true;
        }
        at = next_kept(heap, pair);
    }
    false
}

/// The pair after `pair` in the list being kept.
fn next_kept(heap: &Heap, pair: PairHandle) -> Option<PairHandle> {
    match heap.cdr(pair) {
        Value::Pair(next) => Some(next),
        _ => None,
    }
}

/// Calls the equality on the kept element in `cursor` and the element
/// being decided on.
fn compare(machine: &mut Machine<'_>, cursor: PairHandle) -> Next {
    machine.set_held(CURSOR, Value::Pair(cursor));
    let (kept, element) = (machine.heap.car(cursor), machine.held()[ELEMENT]);
    let equality = machine.slot(1);
    machine.push_entry(Pending::List(ListPending::Deduplicating));
    machine.call(equality, &[kept, element])
}

pub(super) fn deduplicated(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let Equality::Procedure = equality(machine) else {
        return deduplicate_round(machine);
    };
    if machine.pop().is_true() {
        return deduplicate_round(machine);
    }
    let Value::Pair(cursor) = machine.held()[CURSOR] else {
        unreachable!("a comparison holds the kept pair it was called on");
    };
    match next_kept(machine.heap, cursor) {
        Some(next) => Ok(compare(machine, next)),
        None => {
            let element = machine.held()[ELEMENT];
            push_kept(machine, 0, element);
            deduplicate_round(machine)
        }
    }
}
