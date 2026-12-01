//! The procedures of SRFI 146 that change a mapping at a key by calling a
//! procedure back: `mapping-intern`, `mapping-update`,
//! `mapping-update/default`, and `mapping-pop`, which has no key.
//!
//! A key is located as in [`update`], and the position it ends in names
//! what the procedure goes on to do. Each call it makes leaves a
//! [`Modifying`] entry that says what the call's value is for: the argument
//! of the updater, or the value to store. The mapping, the key and the
//! procedures stay in the slots, so a collection during a call finds them.

use super::update::{self, Position, Then};
use super::{Twin, header, share, slot_mapping, take, tree};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::heap::MappingSlot;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The procedures that change a mapping by calling a procedure back.
pub(crate) const PROCEDURES: &[Builtin] = &[
    modifier(Modify::Intern(Twin::Pure)),
    modifier(Modify::Intern(Twin::Linear)),
    modifier(Modify::Update(Twin::Pure)),
    modifier(Modify::Update(Twin::Linear)),
    modifier(Modify::UpdateDefault(Twin::Pure)),
    modifier(Modify::UpdateDefault(Twin::Linear)),
    Builtin::operation(Operation::Pop(Twin::Pure)),
    Builtin::operation(Operation::Pop(Twin::Linear)),
];

const fn modifier(modify: Modify) -> Builtin {
    Builtin::operation(Operation::Modify(modify))
}

/// A procedure that changes a mapping at the key in slot 1 of the mapping
/// in slot 0, with the twin it is.
#[derive(Clone, Copy)]
pub(crate) enum Modify {
    /// `mapping-intern mapping key failure`: the mapping and the value of
    /// the key, which is what `failure` returns, stored, when it is missing.
    Intern(Twin),
    /// `mapping-update mapping key updater [failure [success]]`: stores
    /// what `updater` returns for the value of the key, which `success`
    /// maps when given, and `failure` supplies when it is missing.
    Update(Twin),
    /// `mapping-update/default mapping key updater default`.
    UpdateDefault(Twin),
}

impl Modify {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Intern(Twin::Pure) => "mapping-intern",
            Self::Intern(Twin::Linear) => "mapping-intern!",
            Self::Update(Twin::Pure) => "mapping-update",
            Self::Update(Twin::Linear) => "mapping-update!",
            Self::UpdateDefault(Twin::Pure) => "mapping-update/default",
            Self::UpdateDefault(Twin::Linear) => "mapping-update!/default",
        }
    }

    /// SRFI 146: `(mapping-intern mapping key failure)`, `(mapping-update
    /// mapping key updater [failure [success]])`, `(mapping-update/default
    /// mapping key updater default)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Intern(_) => argc == 3,
            Self::Update(_) => (3..=5).contains(&argc),
            Self::UpdateDefault(_) => argc == 4,
        }
    }

    fn twin(self) -> Twin {
        match self {
            Self::Intern(twin) | Self::Update(twin) | Self::UpdateDefault(twin) => twin,
        }
    }
}

/// What the value of the call a [`Modifying`] entry awaits is for.
#[derive(Clone, Copy)]
enum Awaiting {
    /// The argument of the updater.
    Argument,
    /// The value to store at the key.
    Stored,
}

/// The pending entry of a call that `modify` made at the key whose position
/// is `position`.
#[derive(Clone, Copy)]
pub(crate) struct Modifying {
    modify: Modify,
    position: Position,
    awaiting: Awaiting,
}

/// Starts `modify`, whose slots are a mapping, a key and what `modify`
/// takes besides.
pub(crate) fn start(machine: &mut Machine<'_>, modify: Modify) -> Result<Next, Error> {
    take(machine.heap, machine.slot(0), modify.twin())?;
    update::locate(machine, Then::Modify(modify))
}

/// What `modify` does at the position of its key: answers, or makes the
/// call whose value it goes on with.
pub(super) fn at(
    machine: &mut Machine<'_>,
    modify: Modify,
    position: Position,
) -> Result<Next, Error> {
    let collection = slot_mapping(machine, 0);
    let present = position.found.then(|| {
        let root = machine.heap.mapping(collection).root;
        tree::entry_at(machine.heap, root, position.rank)
            .expect("a found rank is within the tree")
            .1
    });
    match (modify, present) {
        (Modify::Intern(twin), Some(value)) => {
            let result = match twin {
                Twin::Pure => machine.slot(0),
                Twin::Linear => share(machine.heap, collection),
            };
            Ok(machine.give_values(&[result, value]))
        }
        (Modify::Intern(_), None) => {
            let failure = machine.slot(2);
            Ok(call(
                machine,
                modify,
                position,
                Awaiting::Stored,
                failure,
                None,
            ))
        }
        (Modify::UpdateDefault(_), _) => {
            let value = present.unwrap_or_else(|| machine.slot(3));
            Ok(apply(machine, modify, position, value))
        }
        (Modify::Update(_), Some(value)) => match machine.slots().get(4) {
            Some(&success) => Ok(call(
                machine,
                modify,
                position,
                Awaiting::Argument,
                success,
                Some(value),
            )),
            None => Ok(apply(machine, modify, position, value)),
        },
        (Modify::Update(_), None) => match machine.slots().get(3) {
            Some(&failure) => Ok(call(
                machine,
                modify,
                position,
                Awaiting::Argument,
                failure,
                None,
            )),
            None => Err(Error::mapping_key_missing(machine.slot(1))),
        },
    }
}

/// Calls `procedure` on `argument`, if there is one, and awaits its value
/// for `awaiting`.
fn call(
    machine: &mut Machine<'_>,
    modify: Modify,
    position: Position,
    awaiting: Awaiting,
    procedure: Value,
    argument: Option<Value>,
) -> Next {
    machine.push_entry(Pending::Modify(Modifying {
        modify,
        position,
        awaiting,
    }));
    machine.call(procedure, argument.as_slice())
}

/// Calls the updater in slot 2 on `value` and awaits what it returns as the
/// value to store.
fn apply(machine: &mut Machine<'_>, modify: Modify, position: Position, value: Value) -> Next {
    let updater = machine.slot(2);
    call(
        machine,
        modify,
        position,
        Awaiting::Stored,
        updater,
        Some(value),
    )
}

/// Resumes `modifying` with `answer`, the one value its call returned.
pub(crate) fn resumed(
    machine: &mut Machine<'_>,
    modifying: Modifying,
    answer: Answer,
) -> Result<Next, Error> {
    let Answer::Values(1) = answer else {
        unreachable!("an operation's call delivers one value");
    };
    let Modifying {
        modify,
        position,
        awaiting,
    } = modifying;
    let value = machine.pop();
    match awaiting {
        Awaiting::Argument => Ok(apply(machine, modify, position, value)),
        Awaiting::Stored => {
            let collection = slot_mapping(machine, 0);
            let MappingSlot {
                comparator, root, ..
            } = *machine.heap.mapping(collection);
            let key = machine.slot(1);
            let stored = update::stored(machine.heap, root, position, key, value);
            let result = header(machine.heap, comparator, Some(stored));
            match modify {
                Modify::Intern(_) => Ok(machine.give_values(&[result, value])),
                Modify::Update(_) | Modify::UpdateDefault(_) => Ok(machine.give(result)),
            }
        }
    }
}

/// `mapping-pop` or `mapping-pop!`, whose slots are a mapping and
/// optionally a failure procedure: the mapping without its least entry, and
/// the key and value of that entry. An empty mapping tail-calls `failure`.
pub(crate) fn pop(machine: &mut Machine<'_>, twin: Twin) -> Result<Next, Error> {
    let collection = take(machine.heap, machine.slot(0), twin)?;
    let MappingSlot {
        comparator, root, ..
    } = *machine.heap.mapping(collection);
    let Some((key, value)) = tree::entry_at(machine.heap, root, 0) else {
        return match machine.slots().get(1) {
            Some(&failure) => Ok(machine.tail_call(failure, &[])),
            None => Err(Error::mapping_empty(machine.slot(0))),
        };
    };
    let rest = tree::remove(machine.heap, root, 0);
    let popped = header(machine.heap, comparator, rest);
    Ok(machine.give_values(&[popped, key, value]))
}

#[cfg(test)]
mod tests;
