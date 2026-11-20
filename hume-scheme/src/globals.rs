//! The global variables: one slot per name, resolved when code is compiled,
//! so running code reads a slot and never looks a name up.

use rustc_hash::FxHashMap;

use crate::symbol::Symbol;
use crate::value::Value;

/// The slot of one global variable in [`Globals`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlobalSlot(u32);

/// Every global variable compiled code has named, bound or not.
#[derive(Default)]
pub(crate) struct Globals {
    /// Indexed by slot. `None` while the variable is unbound, a state no
    /// Scheme value can stand for.
    values: Vec<Option<Value>>,
    /// Indexed by slot.
    names: Vec<Symbol>,
    slots: FxHashMap<Symbol, GlobalSlot>,
    /// How many times [`Globals::slot`] ran.
    #[cfg(test)]
    pub(crate) resolutions: usize,
}

impl Globals {
    /// The slot of the global `name`, minting an unbound one on first use,
    /// so a reference compiled before its `define` has the slot the
    /// `define` later fills.
    pub(crate) fn slot(&mut self, name: Symbol) -> GlobalSlot {
        #[cfg(test)]
        {
            self.resolutions += 1;
        }
        *self.slots.entry(name).or_insert_with(|| {
            let slot = GlobalSlot(
                u32::try_from(self.names.len()).expect("there are at most u32::MAX globals"),
            );
            self.names.push(name);
            self.values.push(None);
            slot
        })
    }

    /// Whether the global `name` is bound, without minting its slot.
    pub(crate) fn is_bound(&self, name: Symbol) -> bool {
        self.slots
            .get(&name)
            .is_some_and(|&slot| self.get(slot).is_some())
    }

    /// The variable's value, or `None` while it is unbound.
    pub(crate) fn get(&self, slot: GlobalSlot) -> Option<Value> {
        self.values[slot.0 as usize]
    }

    /// Binds the variable to `value`, whether it was bound or not.
    pub(crate) fn assign(&mut self, slot: GlobalSlot, value: Value) {
        self.values[slot.0 as usize] = Some(value);
    }

    pub(crate) fn name(&self, slot: GlobalSlot) -> Symbol {
        self.names[slot.0 as usize]
    }

    /// The value of every bound variable.
    pub(crate) fn values(&self) -> impl Iterator<Item = Value> + '_ {
        self.values.iter().flatten().copied()
    }
}
