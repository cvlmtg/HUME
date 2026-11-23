//! Environments: what each top-level name means in one environment, and
//! what the identifiers the expansions of its forms inserted mean there.
//!
//! An environment maps a name to its binding: a variable, which is a
//! location, a macro, a core form, or auxiliary syntax. A definition of a
//! name bound to syntax binds a new location, as R7RS §5.3.1 has it: "if
//! ⟨variable⟩ is not bound, or is a syntactic keyword, then the definition
//! will bind ⟨variable⟩ to a new location before performing the
//! assignment". The name keeps its syntax binding until that location holds
//! a value, which is when the definition has run, and means the variable
//! from then on. A name that code referenced and no definition bound has a
//! location that holds no value, and is unbound until a definition fills
//! it.
//!
//! An imported binding is the binding of the library it came from, and no
//! assignment of the importing environment changes it. R7RS §5.2: "In a
//! program or library declaration, it is an error to import the same
//! identifier more than once with different bindings, or to redefine or
//! mutate an imported binding with a definition or with set!, or to refer
//! to an identifier before it is imported. However, a REPL should permit
//! these actions." The interaction environment permits the import and the
//! definition: a later import rebinds the name, and a definition binds it
//! to a new location, as it does a name bound to syntax. An open
//! environment, which a program's or a library's forms are compiled in,
//! refuses both: an import of a name bound to a different binding stops
//! the import, and a definition of an imported name is refused. A sealed
//! environment, which the standard environment and the ones `environment`
//! returns are, refuses every definition and binds no new name.
//!
//! An environment is a heap object, and keeps the locations it binds
//! alive, which are not those of its imported bindings.

use std::collections::hash_map;
use std::mem;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::core::{AUXILIARY, Core};
use super::stx::Identifier;
use super::syntax_rules::Macro;
use crate::globals::{GlobalSlot, Locations};
use crate::symbol::Symbol;
use crate::value::Value;

/// What a top-level name is bound to. Two bindings are the same when they
/// hold the same location, the same macro, the same core form or the same
/// auxiliary keyword.
#[derive(Clone)]
pub(super) enum Binding {
    Variable(GlobalSlot),
    Macro(Rc<Macro>),
    Core(Core),
    /// Auxiliary syntax, by its standard name.
    Auxiliary(Symbol),
}

impl PartialEq for Binding {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Variable(slot), Self::Variable(other)) => slot == other,
            (Self::Macro(transformer), Self::Macro(other)) => Rc::ptr_eq(transformer, other),
            (Self::Core(core), Self::Core(other)) => core == other,
            (Self::Auxiliary(name), Self::Auxiliary(other)) => name == other,
            _ => false,
        }
    }
}

/// A binding as a library exports it, opaque outside the expander. Two
/// exports are the same when their bindings are.
#[derive(Clone, PartialEq)]
pub(crate) struct Export(Binding);

impl Export {
    /// Whether the binding is a variable, as opposed to syntax.
    pub(crate) fn is_variable(&self) -> bool {
        matches!(self.0, Binding::Variable(_))
    }
}

/// What a name means in an environment now.
pub(super) enum Meaning {
    Bound(Bound),
    /// No definition has bound the name: `Some` holds the location the
    /// code that referenced it reads, which a definition of the name fills.
    Unbound(Option<GlobalSlot>),
}

/// A binding a name or an inserted identifier means, `assignable` when it
/// is a variable of the environment's own, not an imported one nor one of
/// the standard environment, whose locations nothing assigns.
pub(super) struct Bound {
    pub(super) binding: Binding,
    pub(super) assignable: bool,
}

/// The binding of one name.
struct Entry {
    binding: Binding,
    /// An import bound the name.
    imported: bool,
    /// The location a definition of the name bound while it was bound to
    /// syntax or to an import. It becomes the binding once it holds a
    /// value.
    pending: Option<GlobalSlot>,
}

impl Entry {
    fn own(binding: Binding) -> Self {
        Self {
            binding,
            imported: false,
            pending: None,
        }
    }

    fn variable(slot: GlobalSlot) -> Self {
        Self::own(Binding::Variable(slot))
    }
}

/// What an environment lets forms do to the names it binds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A REPL's: an import rebinds a name, and a definition binds an
    /// imported name to a new location.
    Interaction,
    /// A program's, a library's or an `environment` call's while it is
    /// built: an import and a definition never replace an imported
    /// binding.
    Open,
    /// An environment that accepts no definition and binds no new name.
    Sealed,
}

impl Kind {
    /// Whether a definition of the name `entry` binds, or of a name that
    /// has no entry, is refused, and why.
    fn refusal(self, entry: Option<&Entry>) -> Option<Refusal> {
        match self {
            Self::Interaction => None,
            Self::Open => entry
                .is_some_and(|entry| entry.imported)
                .then_some(Refusal::Imported),
            Self::Sealed => Some(Refusal::Sealed),
        }
    }
}

/// Why an environment refuses to bind a name.
pub(super) enum Refusal {
    /// The name is bound to an import.
    Imported,
    /// The environment accepts no definition.
    Sealed,
}

pub(crate) struct Environment {
    kind: Kind,
    entries: FxHashMap<Symbol, Entry>,
    /// What each inserted identifier that a top-level definition of a form
    /// of this environment bound is bound to. Keyed by inserted identifiers
    /// only, which only the expansion that inserted each can name. Each is
    /// a variable or a macro.
    hidden: FxHashMap<Identifier, Binding>,
    /// How many entries were put in the map.
    #[cfg(test)]
    pub(crate) insertions: usize,
    /// How many times the maps were searched for a name or an identifier.
    #[cfg(test)]
    pub(crate) probes: std::cell::Cell<usize>,
}

impl Environment {
    /// The sealed environment that binds each core form's keyword, each
    /// auxiliary keyword, and each name of `variables` to its location. No
    /// form is compiled in it, so no definition or assignment changes it,
    /// and its variables are the locations the standard libraries export.
    pub(crate) fn standard(variables: impl IntoIterator<Item = (Symbol, GlobalSlot)>) -> Self {
        let syntax = Core::all()
            .map(|(core, name)| (name, Binding::Core(core)))
            .chain(AUXILIARY.map(|name| (name, Binding::Auxiliary(name))));
        let variables = variables
            .into_iter()
            .map(|(name, slot)| (name, Binding::Variable(slot)));
        let mut entries = FxHashMap::default();
        for (name, binding) in syntax.chain(variables) {
            let previous = entries.insert(name, Entry::own(binding));
            debug_assert!(previous.is_none(), "a standard name has one binding");
        }
        Self::with(Kind::Sealed, entries)
    }

    /// An open environment that binds nothing.
    pub(crate) fn open() -> Self {
        Self::with(Kind::Open, FxHashMap::default())
    }

    /// An environment of `kind` that binds what `entries` holds.
    fn with(kind: Kind, entries: FxHashMap<Symbol, Entry>) -> Self {
        Self {
            kind,
            #[cfg(test)]
            insertions: entries.len(),
            #[cfg(test)]
            probes: std::cell::Cell::new(0),
            entries,
            hidden: FxHashMap::default(),
        }
    }

    /// Counts a search of a map, for a test.
    fn probe(&self) {
        #[cfg(test)]
        self.probes.set(self.probes.get() + 1);
    }

    /// Whether this is the interaction environment, which takes import
    /// declarations among its forms.
    pub(crate) fn is_interaction(&self) -> bool {
        self.kind == Kind::Interaction
    }

    /// Seals the environment: it accepts no definition from now on.
    pub(crate) fn seal(&mut self) {
        self.kind = Kind::Sealed;
    }

    /// An environment that binds what `standard` binds as its own bindings,
    /// each variable at a new location of its own that holds the same
    /// value.
    pub(crate) fn interaction(standard: &Self, locations: &mut Locations) -> Self {
        let entries = standard
            .entries
            .iter()
            .map(|(&name, entry)| {
                let binding = match entry.binding {
                    Binding::Variable(slot) => {
                        let value = locations.get(slot).expect("a standard variable is bound");
                        Binding::Variable(locations.bound(name, value))
                    }
                    ref syntax => syntax.clone(),
                };
                (name, Entry::own(binding))
            })
            .collect();
        Self::with(Kind::Interaction, entries)
    }

    /// What `name` means here now.
    pub(super) fn get(&self, name: Symbol, locations: &Locations) -> Meaning {
        self.probe();
        let Some(entry) = self.entries.get(&name) else {
            return Meaning::Unbound(None);
        };
        match (entry.pending, &entry.binding) {
            (Some(slot), _) if locations.get(slot).is_some() => Meaning::Bound(Bound {
                binding: Binding::Variable(slot),
                assignable: true,
            }),
            (_, &Binding::Variable(slot)) if !entry.imported && locations.get(slot).is_none() => {
                Meaning::Unbound(Some(slot))
            }
            (_, binding) => Meaning::Bound(Bound {
                binding: binding.clone(),
                assignable: matches!(
                    binding,
                    &Binding::Variable(slot) if !entry.imported && !locations.is_standard(slot)
                ),
            }),
        }
    }

    /// The entry of `name`, whose pending location is its binding once it
    /// holds a value.
    fn settled(&mut self, name: Symbol, locations: &Locations) -> Option<&mut Entry> {
        self.probe();
        let entry = self.entries.get_mut(&name)?;
        if let Some(slot) = entry.pending
            && locations.get(slot).is_some()
        {
            *entry = Entry::variable(slot);
        }
        Some(entry)
    }

    /// The location a definition of `name` binds: the variable of its own
    /// `name` is bound to, else a new location, which `name` means once it
    /// holds a value.
    pub(super) fn define_target(
        &mut self,
        name: Symbol,
        locations: &mut Locations,
    ) -> Result<GlobalSlot, Refusal> {
        let kind = self.kind;
        if let Some(refusal) = kind.refusal(None) {
            return Err(refusal);
        }
        match self.settled(name, locations) {
            Some(
                &mut (Entry {
                    binding: Binding::Variable(slot),
                    imported: false,
                    ..
                }
                | Entry {
                    pending: Some(slot),
                    ..
                }),
            ) => Ok(slot),
            Some(entry) => match kind.refusal(Some(entry)) {
                Some(refusal) => Err(refusal),
                None => {
                    let slot = locations.mint(name);
                    entry.pending = Some(slot);
                    Ok(slot)
                }
            },
            None => Ok(self.reference(name, locations)),
        }
    }

    /// Binds `name` to `transformer`, in place of what it was bound to.
    pub(super) fn define_keyword(
        &mut self,
        name: Symbol,
        transformer: Rc<Macro>,
    ) -> Result<(), Refusal> {
        self.probe();
        if let Some(refusal) = self.kind.refusal(self.entries.get(&name)) {
            return Err(refusal);
        }
        self.insert(name, Entry::own(Binding::Macro(transformer)));
        Ok(())
    }

    /// Puts `entry` in the map as the binding of `name`.
    fn insert(&mut self, name: Symbol, entry: Entry) -> Option<Entry> {
        #[cfg(test)]
        {
            self.insertions += 1;
        }
        self.entries.insert(name, entry)
    }

    /// The location of `name`, which nothing binds here, for code that
    /// references it: a new one, unbound until a definition of `name`
    /// fills it. A sealed environment binds no name, so the location is
    /// the referencing code's alone.
    pub(super) fn reference(&mut self, name: Symbol, locations: &mut Locations) -> GlobalSlot {
        let slot = locations.mint(name);
        if self.kind != Kind::Sealed {
            let previous = self.insert(name, Entry::variable(slot));
            debug_assert!(previous.is_none(), "a referenced name had no binding");
        }
        slot
    }

    /// Binds `name` to `value`: assigns the variable of its own it is bound
    /// to, or binds it to a new location that holds `value`, in place of
    /// the syntax or the import it was bound to.
    pub(crate) fn bind(&mut self, name: Symbol, value: Value, locations: &mut Locations) {
        match self.settled(name, locations) {
            Some(&mut Entry {
                binding: Binding::Variable(slot),
                imported: false,
                ..
            }) => locations.assign(slot, value),
            Some(_) | None => {
                let slot = locations.bound(name, value);
                self.insert(name, Entry::variable(slot));
            }
        }
    }

    /// What `name` is bound to here, as a library that exports it exports
    /// it, `None` while it is unbound.
    pub(crate) fn export(&self, name: Symbol, locations: &Locations) -> Option<Export> {
        match self.get(name, locations) {
            Meaning::Bound(Bound { binding, .. }) => Some(Export(binding)),
            Meaning::Unbound(_) => None,
        }
    }

    /// Binds each name of `imports` to what it is paired with, as an
    /// import, in the order of the pairs. An interaction environment
    /// rebinds a name, so a name paired more than once ends with its last
    /// pair. An open environment keeps what a name is bound to when the pair
    /// has the same binding, and otherwise stops the import with the name
    /// that has two bindings.
    pub(crate) fn import_all(
        &mut self,
        imports: impl IntoIterator<Item = (Symbol, Export)>,
    ) -> Result<(), Symbol> {
        let kind = self.kind;
        debug_assert!(kind != Kind::Sealed, "a sealed environment imports nothing");
        let imports = imports.into_iter();
        self.entries.reserve(imports.size_hint().0);
        for (name, Export(binding)) in imports {
            let import = Entry {
                binding,
                imported: true,
                pending: None,
            };
            self.probe();
            match self.entries.entry(name) {
                hash_map::Entry::Occupied(entry) if kind == Kind::Open => {
                    if entry.get().binding != import.binding {
                        return Err(name);
                    }
                }
                hash_map::Entry::Occupied(mut entry) => {
                    entry.insert(import);
                    #[cfg(test)]
                    {
                        self.insertions += 1;
                    }
                }
                hash_map::Entry::Vacant(entry) => {
                    entry.insert(import);
                    #[cfg(test)]
                    {
                        self.insertions += 1;
                    }
                }
            }
        }
        Ok(())
    }

    /// What the inserted identifier `identifier` means here, if a top-level
    /// definition of a form of this environment bound it: a variable of the
    /// environment's own, or a macro.
    pub(super) fn hidden(&self, identifier: &Identifier) -> Option<Bound> {
        self.probe();
        let binding = self.hidden.get(identifier)?;
        Some(Bound {
            binding: binding.clone(),
            assignable: matches!(binding, Binding::Variable(_)),
        })
    }

    /// Binds the inserted identifier `identifier` to a new location, in
    /// place of what it was bound to.
    pub(super) fn define_hidden_variable(
        &mut self,
        identifier: Identifier,
        locations: &mut Locations,
    ) -> Result<GlobalSlot, Refusal> {
        if let Some(refusal) = self.kind.refusal(None) {
            return Err(refusal);
        }
        let slot = locations.mint(identifier.plain());
        self.hidden.insert(identifier, Binding::Variable(slot));
        Ok(slot)
    }

    /// Binds the inserted identifier `identifier` to `transformer`, in
    /// place of what it was bound to.
    pub(super) fn define_hidden_keyword(
        &mut self,
        identifier: Identifier,
        transformer: Rc<Macro>,
    ) -> Result<(), Refusal> {
        if let Some(refusal) = self.kind.refusal(None) {
            return Err(refusal);
        }
        self.hidden.insert(identifier, Binding::Macro(transformer));
        Ok(())
    }

    /// The locations the environment keeps alive: its own variables, its
    /// pending locations and its hidden variables. An imported variable's
    /// location is kept by the environment it was imported from.
    pub(crate) fn locations(&self) -> impl Iterator<Item = GlobalSlot> + '_ {
        let named = self
            .entries
            .values()
            .filter_map(|entry| match entry.binding {
                Binding::Variable(slot) if !entry.imported => Some(slot),
                Binding::Variable(_)
                | Binding::Macro(_)
                | Binding::Core(_)
                | Binding::Auxiliary(_) => entry.pending,
            });
        let hidden = self.hidden.values().filter_map(|binding| match *binding {
            Binding::Variable(slot) => Some(slot),
            Binding::Macro(_) | Binding::Core(_) | Binding::Auxiliary(_) => None,
        });
        named.chain(hidden)
    }

    /// The bytes the environment's tables own.
    pub(crate) fn owned_bytes(&self) -> usize {
        self.entries.capacity() * mem::size_of::<(Symbol, Entry)>()
            + self.hidden.capacity() * mem::size_of::<(Identifier, Binding)>()
    }
}

#[cfg(test)]
mod tests;
