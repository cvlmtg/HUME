//! The procedures of SRFI 146 that change a mapping or a hashmap at a key
//! by calling a procedure back: `mapping-intern`, `mapping-update`,
//! `mapping-update/default`, their hashmap twins, and `mapping-pop` and
//! `hashmap-pop`, which have no key.
//!
//! A key is located as in [`update`], and the place it ends in names what
//! the procedure goes on to do. Each call it makes leaves a [`Modifying`]
//! entry that says what the call's value is for: the argument of the
//! updater, or the value to store. The collection, the key and the
//! procedures stay in the slots, so a collection during a call finds them.

use super::update::{self, Place, Then};
use super::{Collection, Kind, Twin, take};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The procedures that change a collection of `$kind` by calling a
/// procedure back, as a table.
macro_rules! shared {
    ($table:ident, $kind:expr) => {
        pub(crate) const $table: &[Builtin] = &[
            modifier(Modify::Intern($kind, Twin::Pure)),
            modifier(Modify::Intern($kind, Twin::Linear)),
            modifier(Modify::Update($kind, Twin::Pure)),
            modifier(Modify::Update($kind, Twin::Linear)),
            modifier(Modify::UpdateDefault($kind, Twin::Pure)),
            modifier(Modify::UpdateDefault($kind, Twin::Linear)),
            Builtin::operation(Operation::Pop($kind, Twin::Pure)),
            Builtin::operation(Operation::Pop($kind, Twin::Linear)),
        ];
    };
}

shared!(MAPPING_PROCEDURES, Kind::Ordered);
shared!(HASHMAP_PROCEDURES, Kind::Hashmap);

const fn modifier(modify: Modify) -> Builtin {
    Builtin::operation(Operation::Modify(modify))
}

/// A procedure that changes a collection of the kind it names at the key in
/// slot 1 of the collection in slot 0, with the twin it is.
#[derive(Clone, Copy)]
pub(crate) enum Modify {
    /// `mapping-intern mapping key failure`: the mapping and the value of
    /// the key, which is what `failure` returns, stored, when it is missing.
    Intern(Kind, Twin),
    /// `mapping-update mapping key updater [failure [success]]`: stores
    /// what `updater` returns for the value of the key, which `success`
    /// maps when given, and `failure` supplies when it is missing.
    Update(Kind, Twin),
    /// `mapping-update/default mapping key updater default`.
    UpdateDefault(Kind, Twin),
}

impl Modify {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Intern(kind, Twin::Pure) => super::named!(kind, "-intern"),
            Self::Intern(kind, Twin::Linear) => super::named!(kind, "-intern!"),
            Self::Update(kind, Twin::Pure) => super::named!(kind, "-update"),
            Self::Update(kind, Twin::Linear) => super::named!(kind, "-update!"),
            Self::UpdateDefault(kind, Twin::Pure) => super::named!(kind, "-update/default"),
            Self::UpdateDefault(kind, Twin::Linear) => super::named!(kind, "-update!/default"),
        }
    }

    /// SRFI 146: `(mapping-intern mapping key failure)`, `(mapping-update
    /// mapping key updater [failure [success]])`, `(mapping-update/default
    /// mapping key updater default)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Intern(..) => argc == 3,
            Self::Update(..) => (3..=5).contains(&argc),
            Self::UpdateDefault(..) => argc == 4,
        }
    }

    /// What kind of collection the procedure changes.
    pub(super) fn kind(self) -> Kind {
        match self {
            Self::Intern(kind, _) | Self::Update(kind, _) | Self::UpdateDefault(kind, _) => kind,
        }
    }

    fn twin(self) -> Twin {
        match self {
            Self::Intern(_, twin) | Self::Update(_, twin) | Self::UpdateDefault(_, twin) => twin,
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

/// The pending entry of a call that `modify` made at the key whose place
/// is `place`.
#[derive(Clone, Copy)]
pub(crate) struct Modifying {
    modify: Modify,
    place: Place,
    awaiting: Awaiting,
}

/// Starts `modify`, whose slots are a collection, a key and what `modify`
/// takes besides.
pub(crate) fn start(machine: &mut Machine<'_>, modify: Modify) -> Result<Next, Error> {
    take(machine.heap, machine.slot(0), modify.kind(), modify.twin())?;
    update::locate(machine, Then::Modify(modify))
}

/// What `modify` does at the place of its key: answers, or makes the call
/// whose value it goes on with.
pub(super) fn at(machine: &mut Machine<'_>, modify: Modify, place: Place) -> Result<Next, Error> {
    let collection = Collection::narrowed(machine.slot(0));
    let present = collection.value_at(machine.heap, place);
    match (modify, present) {
        (Modify::Intern(_, twin), Some(value)) => {
            let result = match twin {
                Twin::Pure => machine.slot(0),
                Twin::Linear => collection.share(machine.heap),
            };
            Ok(machine.give_values(&[result, value]))
        }
        (Modify::Intern(..), None) => {
            let failure = machine.slot(2);
            Ok(call(
                machine,
                modify,
                place,
                Awaiting::Stored,
                failure,
                None,
            ))
        }
        (Modify::UpdateDefault(..), _) => {
            let value = present.unwrap_or_else(|| machine.slot(3));
            Ok(apply(machine, modify, place, value))
        }
        (Modify::Update(..), Some(value)) => match machine.slots().get(4) {
            Some(&success) => Ok(call(
                machine,
                modify,
                place,
                Awaiting::Argument,
                success,
                Some(value),
            )),
            None => Ok(apply(machine, modify, place, value)),
        },
        (Modify::Update(kind, _), None) => match machine.slots().get(3) {
            Some(&failure) => Ok(call(
                machine,
                modify,
                place,
                Awaiting::Argument,
                failure,
                None,
            )),
            None => Err(kind.key_missing(machine.slot(1))),
        },
    }
}

/// Calls `procedure` on `argument`, if there is one, and awaits its value
/// for `awaiting`.
fn call(
    machine: &mut Machine<'_>,
    modify: Modify,
    place: Place,
    awaiting: Awaiting,
    procedure: Value,
    argument: Option<Value>,
) -> Next {
    machine.push_entry(Pending::Modify(Modifying {
        modify,
        place,
        awaiting,
    }));
    machine.call(procedure, argument.as_slice())
}

/// Calls the updater in slot 2 on `value` and awaits what it returns as the
/// value to store.
fn apply(machine: &mut Machine<'_>, modify: Modify, place: Place, value: Value) -> Next {
    let updater = machine.slot(2);
    call(
        machine,
        modify,
        place,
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
        place,
        awaiting,
    } = modifying;
    let value = machine.pop();
    match awaiting {
        Awaiting::Argument => Ok(apply(machine, modify, place, value)),
        Awaiting::Stored => {
            let collection = Collection::narrowed(machine.slot(0));
            let key = machine.slot(1);
            let result = collection.stored(machine.heap, place, key, value);
            match modify {
                Modify::Intern(..) => Ok(machine.give_values(&[result, value])),
                Modify::Update(..) | Modify::UpdateDefault(..) => Ok(machine.give(result)),
            }
        }
    }
}

/// `mapping-pop`, `hashmap-pop` or a linear twin, whose slots are a
/// collection of `kind` and optionally a failure procedure: the collection
/// without its first entry, the least of a mapping and the first in hash
/// order of a hashmap, and the key and value of that entry. An empty
/// collection tail-calls `failure`.
pub(crate) fn pop(machine: &mut Machine<'_>, kind: Kind, twin: Twin) -> Result<Next, Error> {
    let collection = take(machine.heap, machine.slot(0), kind, twin)?;
    let Some((place, key, value)) = collection.first(machine.heap) else {
        return match machine.slots().get(1) {
            Some(&failure) => Ok(machine.tail_call(failure, &[])),
            None => Err(kind.collection_empty(machine.slot(0))),
        };
    };
    let popped = collection.removed(machine.heap, place);
    Ok(machine.give_values(&[popped, key, value]))
}

#[cfg(test)]
mod tests;
