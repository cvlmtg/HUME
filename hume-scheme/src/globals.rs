//! The top-level environment: one slot per global variable, resolved when
//! code is compiled, so running code reads a slot and never looks a name
//! up, and the keywords top-level syntax definitions bind.

use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::compiler::{Identifier, Macro};
use crate::symbol::Symbol;
use crate::value::Value;

/// The slot of one global variable in [`Globals`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GlobalSlot(u32);

/// What an identifier an expansion inserted is bound to at the top level.
pub(crate) enum TopBinding {
    Variable(GlobalSlot),
    Keyword(Rc<Macro>),
}

/// The top-level environment: every global variable compiled code has
/// named, bound or not, every keyword a top-level syntax definition bound,
/// and what each identifier an expansion inserted and a top-level
/// definition bound names.
#[derive(Default)]
pub(crate) struct Globals {
    /// Indexed by slot. `None` while the variable is unbound, a state no
    /// Scheme value can stand for.
    values: Vec<Option<Value>>,
    /// Indexed by slot.
    names: Vec<Symbol>,
    /// The slot of each name. A hidden variable's slot is not here, so no
    /// name reaches it.
    slots: FxHashMap<Symbol, GlobalSlot>,
    keywords: FxHashMap<Symbol, Rc<Macro>>,
    /// Keyed by inserted identifiers only, which only the expansion that
    /// inserted each can name.
    hidden: FxHashMap<Identifier, TopBinding>,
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
        if let Some(&slot) = self.slots.get(&name) {
            return slot;
        }
        let slot = self.hidden_slot(name);
        self.slots.insert(name, slot);
        slot
    }

    /// A new unbound slot of a variable named `name` that no name reaches,
    /// for a hidden binding, until [`Globals::slot`] maps the name to it.
    pub(crate) fn hidden_slot(&mut self, name: Symbol) -> GlobalSlot {
        let slot = GlobalSlot(
            u32::try_from(self.names.len()).expect("there are at most u32::MAX globals"),
        );
        self.names.push(name);
        self.values.push(None);
        slot
    }

    /// Whether the global `name` is bound, without minting its slot.
    pub(crate) fn is_bound(&self, name: Symbol) -> bool {
        self.slots
            .get(&name)
            .is_some_and(|&slot| self.get(slot).is_some())
    }

    /// Whether no name reaches `slot`.
    pub(crate) fn is_hidden(&self, slot: GlobalSlot) -> bool {
        self.slots.get(&self.name(slot)) != Some(&slot)
    }

    /// The variable's value, or `None` while it is unbound.
    pub(crate) fn get(&self, slot: GlobalSlot) -> Option<Value> {
        self.values[slot.0 as usize]
    }

    /// Binds the variable to `value`, whether it was bound or not.
    pub(crate) fn assign(&mut self, slot: GlobalSlot, value: Value) {
        self.values[slot.0 as usize] = Some(value);
    }

    /// Binds the variable to `value` as a definition does, so its name is
    /// a variable from now on, a keyword's name included.
    pub(crate) fn define(&mut self, slot: GlobalSlot, value: Value) {
        self.assign(slot, value);
        if !self.is_hidden(slot) {
            self.keywords.remove(&self.name(slot));
        }
    }

    pub(crate) fn name(&self, slot: GlobalSlot) -> Symbol {
        self.names[slot.0 as usize]
    }

    /// The macro the keyword `name` is bound to, if it is one.
    pub(crate) fn keyword(&self, name: Symbol) -> Option<&Rc<Macro>> {
        self.keywords.get(&name)
    }

    /// Binds the keyword `name` to `transformer`, in place of any macro it
    /// was bound to.
    pub(crate) fn define_keyword(&mut self, name: Symbol, transformer: Rc<Macro>) {
        self.keywords.insert(name, transformer);
    }

    /// What the inserted identifier `identifier` is bound to at the top
    /// level, if a top-level definition bound it.
    pub(crate) fn hidden(&self, identifier: &Identifier) -> Option<&TopBinding> {
        self.hidden.get(identifier)
    }

    /// Binds the inserted identifier `identifier` to `binding`, in place of
    /// what it was bound to.
    pub(crate) fn define_hidden(&mut self, identifier: Identifier, binding: TopBinding) {
        self.hidden.insert(identifier, binding);
    }

    /// The value of every bound variable.
    pub(crate) fn values(&self) -> impl Iterator<Item = Value> + '_ {
        self.values.iter().flatten().copied()
    }
}
