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
//! to a location that is unbound until the definition has run. The name
//! means that location at once, as a name no definition bound does, so the
//! definition's own expression and the rest of its form refer to it.
//!
//! A procedure compiled before the definition follows it when it can. The
//! first procedure of an interaction environment that reads an imported
//! variable decides where the environment's procedures read it, as
//! [`Reads`] has it. A constant that is no standard location is read at a
//! location of the environment's own that holds its value, which the
//! definition binds. A standard location is read where it is, since a call
//! of one is compiled into the op or the native it runs, and so is a
//! variable its library may assign, since a copy of it would not follow
//! the assignment: a definition of either after such a read is refused. A
//! reference no scope encloses runs once with its form, so it decides
//! nothing.
//!
//! An open environment, which a program's or a library's forms are compiled
//! in, refuses both: an import of a name that another import bound
//! differently, or that a definition or a reference bound first, stops the
//! import, and a definition of an imported name is refused. A sealed
//! environment, which the standard environment and the ones `environment`
//! returns are, refuses every definition and binds no new name.
//!
//! A top-level form's expansion binds names in its environment through
//! [`Effects`], which the environment takes once the form has expanded, so
//! a form that fails to expand leaves it as it was.
//!
//! An interaction environment the embedder makes binds procedures of its
//! own in place of the standard `load` and `interaction-environment`, which
//! name the interpreter's: an import of either, under any name, binds the
//! environment's own, so its code loads into it and finds it.
//!
//! An environment is a heap object, and keeps alive the locations it binds
//! and the environments it imports from, which keep what its imported
//! bindings name: their locations, and the environments their macros
//! resolve in.

use std::mem;
use std::rc::Rc;

use rustc_hash::{FxBuildHasher, FxHashMap};

use super::core::{AUXILIARY, Core};
use super::stx::Identifier;
use super::syntax_rules::Macro;
use crate::globals::{GlobalSlot, Locations};
use crate::heap::{EnvironmentHandle, Heap};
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

/// A binding a name or an inserted identifier means, with how the
/// environment holds it.
pub(super) struct Bound {
    pub(super) binding: Binding,
    pub(super) hold: Hold,
}

/// How an environment holds a binding.
#[derive(Clone, Copy)]
pub(super) enum Hold {
    /// A variable of the environment's own that is no constant, which a
    /// `set!` assigns.
    Own,
    /// Syntax, or a constant of the environment's own.
    Fixed,
    /// An import, which no `set!` assigns.
    Imported(Reads),
}

/// Where the code of an environment reads a variable the environment
/// imports.
#[derive(Clone, Copy)]
pub(super) enum Reads {
    /// No procedure of an interaction environment has read it. The first
    /// that does decides.
    Undecided,
    /// At the import's own location.
    Direct,
    /// At this location of the environment's own, which holds the value of
    /// the import, a constant.
    Own(GlobalSlot),
}

/// The location a top-level definition binds.
#[derive(Clone, Copy)]
pub(super) struct Target {
    pub(super) slot: GlobalSlot,
    /// Whether procedures compiled before the definition read the location
    /// as the import its name was. The definition unbinds it before its
    /// expression runs.
    pub(super) read: bool,
}

/// The binding of one name.
#[derive(Clone)]
enum Entry {
    /// A binding of the environment's own.
    Own(Binding),
    /// The binding of the library an import brought it from, which the
    /// environment's code reads where it is: [`Reads::Direct`].
    Imported(Binding),
    /// An import of an interaction environment that, when it is a variable,
    /// none of its procedures has read: [`Reads::Undecided`].
    Undecided(Binding),
    /// An imported variable that the procedures of an interaction
    /// environment read at `own`: [`Reads::Own`].
    Copied { binding: Binding, own: GlobalSlot },
    /// The syntax binding `binding`, the environment's own or imported, of
    /// a name that a definition bound to the location `pending` while it
    /// was syntax. The location becomes the binding once it holds a value.
    Syntax {
        binding: Binding,
        pending: GlobalSlot,
    },
}

// An environment holds one per name it binds, and an interaction environment
// binds every name it imports.
const _: () = assert!(mem::size_of::<Entry>() == 24);

impl Entry {
    fn binding(&self) -> &Binding {
        match self {
            Self::Own(binding)
            | Self::Imported(binding)
            | Self::Undecided(binding)
            | Self::Copied { binding, .. }
            | Self::Syntax { binding, .. } => binding,
        }
    }
}

/// What an environment lets forms do to the names it binds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A REPL's: an import rebinds a name, and a definition binds an
    /// imported name to a location its procedures read.
    Interaction,
    /// A program's, a library's or an `environment` call's while it is
    /// built: an import and a definition never replace an imported
    /// binding.
    Open,
    /// An environment that accepts no definition and binds no new name.
    Sealed,
}

impl Kind {
    /// `Ok` when the environment accepts definitions, as all but a sealed
    /// one do.
    fn accepts_definitions(self) -> Result<(), Refusal> {
        match self {
            Self::Interaction | Self::Open => Ok(()),
            Self::Sealed => Err(Refusal::Sealed),
        }
    }

    /// `Ok` when a definition may bind the name `entry` binds, in an
    /// environment that accepts definitions: an open one refuses to replace
    /// an import.
    fn admits(self, entry: &Entry) -> Result<(), Refusal> {
        match (self, entry) {
            (Self::Open, Entry::Imported(_)) => Err(Refusal::Imported),
            _ => Ok(()),
        }
    }

    /// The entry of a name an environment of this kind has just imported
    /// as `binding`.
    fn imported(self, binding: Binding) -> Entry {
        match self {
            Self::Interaction => Entry::Undecided(binding),
            Self::Open | Self::Sealed => Entry::Imported(binding),
        }
    }
}

/// Why an import into an open environment stops, with the name it stops
/// at.
#[derive(Debug)]
pub(crate) enum ImportConflict {
    /// An import bound the name to another binding.
    ImportedTwice(Symbol),
    /// A definition or a reference bound the name before the import.
    BoundBeforeImport(Symbol),
}

/// Why an environment refuses to bind a name.
pub(super) enum Refusal {
    /// The name is bound to an import.
    Imported,
    /// The name is bound to an import that procedures of the environment
    /// read at the import's own location.
    Read,
    /// The environment accepts no definition.
    Sealed,
}

/// A standard procedure an interaction environment binds a procedure of its
/// own in place of, wherever an import would bind the standard one.
#[derive(Clone, Copy)]
struct Replacement {
    /// The standard location.
    standard: GlobalSlot,
    /// The environment's own location, a constant that holds its procedure.
    own: GlobalSlot,
}

/// `binding`, or the own location of the replacement of `replacements`
/// whose standard location it is.
fn replaced(replacements: &[Replacement], binding: Binding) -> Binding {
    let Binding::Variable(slot) = binding else {
        return binding;
    };
    replacements
        .iter()
        .find(|replacement| replacement.standard == slot)
        .map_or(binding, |replacement| Binding::Variable(replacement.own))
}

pub(crate) struct Environment {
    kind: Kind,
    entries: FxHashMap<Symbol, Entry>,
    /// What each inserted identifier that a top-level definition of a form
    /// of this environment bound is bound to. Keyed by inserted identifiers
    /// only, which only the expansion that inserted each can name. Each is
    /// a variable or a macro.
    hidden: FxHashMap<Identifier, Binding>,
    /// The environments its imported bindings come from, each once.
    exporters: Vec<EnvironmentHandle>,
    /// What its imports bind in place of a standard procedure, empty but in
    /// an interaction environment the embedder made.
    replacements: Box<[Replacement]>,
    #[cfg(test)]
    pub(crate) stats: EnvironmentStats,
}

/// The work an environment's maps did, which tests bound.
#[cfg(test)]
pub(crate) struct EnvironmentStats {
    /// How many entries were put in the map.
    pub(crate) insertions: usize,
    /// How many times the maps were searched for a name or an identifier.
    pub(crate) probes: std::cell::Cell<usize>,
}

/// Each name of `variables` with the binding that is its location.
fn variables_bound(
    variables: impl IntoIterator<Item = (Symbol, GlobalSlot)>,
) -> impl Iterator<Item = (Symbol, Binding)> {
    variables
        .into_iter()
        .map(|(name, slot)| (name, Binding::Variable(slot)))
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
        Self::sealed(syntax.chain(variables_bound(variables)))
    }

    /// The sealed environment that binds each name of `variables` to its
    /// location and each keyword of `syntax` to its form, which the
    /// provided libraries export. Panics for a keyword no provided library
    /// form has.
    pub(crate) fn provided(
        variables: impl IntoIterator<Item = (Symbol, GlobalSlot)>,
        syntax: impl IntoIterator<Item = Symbol>,
    ) -> Self {
        let syntax = syntax.into_iter().map(|keyword| {
            let core = Core::provided(keyword).expect("a provided keyword names a form");
            (keyword, Binding::Core(core))
        });
        Self::sealed(syntax.chain(variables_bound(variables)))
    }

    /// The sealed environment that binds each name of `bindings` to its own
    /// binding.
    fn sealed(bindings: impl Iterator<Item = (Symbol, Binding)>) -> Self {
        let mut entries =
            FxHashMap::with_capacity_and_hasher(bindings.size_hint().0, FxBuildHasher);
        for (name, binding) in bindings {
            let previous = entries.insert(name, Entry::Own(binding));
            debug_assert!(previous.is_none(), "a sealed name has one binding");
        }
        Self::with(Kind::Sealed, entries, Vec::new())
    }

    /// An open environment that binds nothing.
    pub(crate) fn open() -> Self {
        Self::with(Kind::Open, FxHashMap::default(), Vec::new())
    }

    /// An environment of `kind` that binds what `entries` holds, imported
    /// from `exporters`.
    fn with(
        kind: Kind,
        entries: FxHashMap<Symbol, Entry>,
        exporters: Vec<EnvironmentHandle>,
    ) -> Self {
        Self {
            kind,
            #[cfg(test)]
            stats: EnvironmentStats {
                insertions: entries.len(),
                probes: std::cell::Cell::new(0),
            },
            entries,
            hidden: FxHashMap::default(),
            exporters,
            replacements: Box::default(),
        }
    }

    /// Counts a search of a map, for a test.
    fn probe(&self) {
        #[cfg(test)]
        self.stats.probes.set(self.stats.probes.get() + 1);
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

    /// An interaction environment, which imports every binding the
    /// standard environment `standard` of `heap` has: a builtin is the
    /// standard location, which nothing assigns, and a definition of its
    /// name binds a new location. Each name of `own` is a standard
    /// procedure the environment imports from its paired location in place
    /// of the standard one, then and in every later import. Panics for a
    /// name the standard environment binds to no variable.
    pub(crate) fn interaction(
        standard: EnvironmentHandle,
        own: &[(Symbol, GlobalSlot)],
        heap: &Heap,
    ) -> Self {
        let kind = Kind::Interaction;
        let exporter = heap.environment(standard);
        let replacements: Box<[Replacement]> = own
            .iter()
            .map(|&(name, own)| match exporter.entries.get(&name) {
                Some(&Entry::Own(Binding::Variable(standard))) => Replacement { standard, own },
                _ => panic!("a replaced procedure is a standard variable"),
            })
            .collect();
        let entries = exporter
            .entries
            .iter()
            .map(|(&name, entry)| {
                let binding = replaced(&replacements, entry.binding().clone());
                (name, kind.imported(binding))
            })
            .collect();
        let mut environment = Self::with(kind, entries, vec![standard]);
        environment.replacements = replacements;
        environment
    }

    /// What `name` means here now.
    pub(super) fn get(&self, name: Symbol, locations: &Locations) -> Meaning {
        self.probe();
        meaning(self.entries.get(&name), locations)
    }

    /// The entry of `name`, whose pending location is its binding once it
    /// holds a value.
    fn settled(&mut self, name: Symbol, locations: &Locations) -> Option<&mut Entry> {
        self.probe();
        let entry = self.entries.get_mut(&name)?;
        *entry = settle(entry, locations);
        Some(entry)
    }

    /// Puts `entry` in the map as the binding of `name`.
    fn insert(&mut self, name: Symbol, entry: Entry) -> Option<Entry> {
        #[cfg(test)]
        {
            self.stats.insertions += 1;
        }
        self.entries.insert(name, entry)
    }

    /// The location of `name`, which nothing binds here, for code that
    /// references it, as [`referenced`] gives it.
    pub(super) fn reference(&mut self, name: Symbol, locations: &mut Locations) -> GlobalSlot {
        let (slot, entry) = referenced(self.kind, name, locations);
        if let Some(entry) = entry {
            let previous = self.insert(name, entry);
            debug_assert!(previous.is_none(), "a referenced name had no binding");
        }
        slot
    }

    /// Binds `name` to `value`, as a definition does: assigns the variable
    /// of its own it is bound to, or the location of its own its procedures
    /// read an import at, which becomes that variable, or binds it to a new
    /// location that holds `value`, in place of the syntax or the import it
    /// was bound to. Panics for an import its procedures read at the
    /// import's own location, whose definition is refused.
    pub(crate) fn bind(&mut self, name: Symbol, value: Value, locations: &mut Locations) {
        let slot = match self.settled(name, locations) {
            Some(&mut Entry::Own(Binding::Variable(slot))) => {
                locations.assign(slot, value);
                return;
            }
            Some(&mut Entry::Imported(Binding::Variable(_))) => {
                panic!("an embedder binds an import that procedures read")
            }
            Some(&mut Entry::Copied { own, .. }) => {
                locations.assign(own, value);
                own
            }
            Some(_) | None => locations.bound(name, value),
        };
        self.insert(name, Entry::Own(Binding::Variable(slot)));
    }

    /// What `name` is bound to here, as a library that exports it exports
    /// it, `None` while it is unbound.
    pub(crate) fn export(&self, name: Symbol, locations: &Locations) -> Option<Export> {
        match self.get(name, locations) {
            Meaning::Bound(Bound { binding, .. }) => Some(Export(binding)),
            Meaning::Unbound(_) => None,
        }
    }

    /// Binds each name of `imports`, exports of the environment `exporter`,
    /// to what it is paired with, as an import, in the order of the pairs,
    /// or to the environment's own procedure that replaces it. A name an
    /// import bound to the same binding keeps it, with where its code reads
    /// it. An interaction environment rebinds any other name, so
    /// a name paired more than once ends with its last pair, and an open
    /// environment stops the import at one.
    pub(crate) fn import_all(
        &mut self,
        exporter: EnvironmentHandle,
        imports: impl IntoIterator<Item = (Symbol, Export)>,
    ) -> Result<(), ImportConflict> {
        let kind = self.kind;
        debug_assert!(kind != Kind::Sealed, "a sealed environment imports nothing");
        if !self.exporters.contains(&exporter) {
            self.exporters.push(exporter);
        }
        let imports = imports.into_iter();
        self.entries.reserve(imports.size_hint().0);
        for (name, Export(binding)) in imports {
            let binding = replaced(&self.replacements, binding);
            self.probe();
            match self.entries.get(&name) {
                Some(
                    Entry::Imported(imported)
                    | Entry::Undecided(imported)
                    | Entry::Copied {
                        binding: imported, ..
                    },
                ) if *imported == binding => continue,
                Some(Entry::Imported(_)) if kind == Kind::Open => {
                    return Err(ImportConflict::ImportedTwice(name));
                }
                Some(Entry::Own(_) | Entry::Syntax { .. }) if kind == Kind::Open => {
                    return Err(ImportConflict::BoundBeforeImport(name));
                }
                Some(_) | None => {}
            }
            self.insert(name, kind.imported(binding));
        }
        Ok(())
    }

    /// What the inserted identifier `identifier` means here, if a top-level
    /// definition of a form of this environment bound it: a variable of the
    /// environment's own, or a macro.
    pub(super) fn hidden(&self, identifier: &Identifier) -> Option<Bound> {
        self.probe();
        self.hidden.get(identifier).map(hidden_meaning)
    }

    /// The locations the environment keeps alive: its own variables, its
    /// pending locations, the locations of its own its procedures read
    /// imports at, its hidden variables, and the locations of the
    /// procedures that replace standard ones. An imported variable's
    /// location is kept by the environment it was imported from, one of
    /// [`Environment::exporters`].
    pub(crate) fn locations(&self) -> impl Iterator<Item = GlobalSlot> + '_ {
        let named = self.entries.values().filter_map(|entry| match *entry {
            Entry::Own(Binding::Variable(slot))
            | Entry::Syntax { pending: slot, .. }
            | Entry::Copied { own: slot, .. } => Some(slot),
            Entry::Own(_) | Entry::Imported(_) | Entry::Undecided(_) => None,
        });
        let hidden = self.hidden.values().filter_map(|binding| match *binding {
            Binding::Variable(slot) => Some(slot),
            Binding::Macro(_) | Binding::Core(_) | Binding::Auxiliary(_) => None,
        });
        let replacing = self.replacements.iter().map(|replacement| replacement.own);
        named.chain(hidden).chain(replacing)
    }

    /// Each name the environment binds, for a test that lists them.
    #[cfg(test)]
    pub(crate) fn names(&self) -> impl Iterator<Item = Symbol> + '_ {
        self.entries.keys().copied()
    }

    /// The environments the environment keeps alive: those its imported
    /// bindings come from.
    pub(crate) fn exporters(&self) -> &[EnvironmentHandle] {
        &self.exporters
    }

    /// Takes the bindings a form made in its expansion, `effects`.
    pub(super) fn commit(&mut self, effects: Effects) {
        let Effects {
            entries,
            hidden,
            rebound: _,
        } = effects;
        for (name, entry) in entries {
            self.insert(name, entry);
        }
        self.hidden.extend(hidden);
    }

    /// The bytes the environment's tables own.
    pub(crate) fn owned_bytes(&self) -> usize {
        self.entries.capacity() * mem::size_of::<(Symbol, Entry)>()
            + self.hidden.capacity() * mem::size_of::<(Identifier, Binding)>()
            + self.exporters.capacity() * mem::size_of::<EnvironmentHandle>()
            + self.replacements.len() * mem::size_of::<Replacement>()
    }
}

/// What the expansion of a top-level form binds in the environment it is
/// expanded in. The form sees these bindings over the environment's own,
/// and the environment takes them through [`Environment::commit`] once the
/// form has expanded, so a form that fails to expand changes nothing.
#[derive(Default)]
pub(super) struct Effects {
    entries: FxHashMap<Symbol, Entry>,
    hidden: FxHashMap<Identifier, Binding>,
    /// The names a definition earlier in the form defines, each the
    /// variable at its location for the rest of the form. The environment
    /// does not take these: its own entries say what the names are bound to.
    rebound: FxHashMap<Symbol, GlobalSlot>,
}

impl Effects {
    /// The entry of `name` as the form sees it in `environment`.
    fn entry<'e>(&'e self, environment: &'e Environment, name: Symbol) -> Option<&'e Entry> {
        environment.probe();
        self.entries
            .get(&name)
            .or_else(|| environment.entries.get(&name))
    }

    /// What `name` means in `environment` to the form.
    pub(super) fn get(
        &self,
        environment: &Environment,
        name: Symbol,
        locations: &Locations,
    ) -> Meaning {
        if let Some(&slot) = self.rebound.get(&name) {
            return Meaning::Bound(Bound {
                binding: Binding::Variable(slot),
                hold: Hold::Own,
            });
        }
        meaning(self.entry(environment, name), locations)
    }

    /// Notes that a definition of the form defines `name` as the variable
    /// at `slot` for the rest of the form.
    pub(super) fn rebind(&mut self, name: Symbol, slot: GlobalSlot) {
        self.rebound.insert(name, slot);
    }

    /// What the inserted identifier `identifier` means in `environment` to
    /// the form, if a top-level definition of a form of the environment
    /// bound it: a variable of the environment's own, or a macro.
    pub(super) fn hidden(
        &self,
        environment: &Environment,
        identifier: &Identifier,
    ) -> Option<Bound> {
        environment.probe();
        self.hidden
            .get(identifier)
            .or_else(|| environment.hidden.get(identifier))
            .map(hidden_meaning)
    }

    /// The location a definition of `name` in `environment` binds: the
    /// variable of its own `name` is bound to, else the location of its own
    /// its procedures read the imported variable `name` at, else a new
    /// location. An imported variable's name means the location at once,
    /// and a syntax name once it holds a value. An imported variable its
    /// procedures read at the import's own location is refused.
    pub(super) fn define_target(
        &mut self,
        environment: &Environment,
        name: Symbol,
        locations: &mut Locations,
    ) -> Result<Target, Refusal> {
        let kind = environment.kind;
        kind.accepts_definitions()?;
        let unread = |slot| Target { slot, read: false };
        let Some(entry) = self.entry(environment, name) else {
            return Ok(unread(self.reference(environment, name, locations)));
        };
        let entry = settle(entry, locations);
        if let Entry::Own(Binding::Variable(slot)) | Entry::Syntax { pending: slot, .. } = entry {
            return Ok(unread(slot));
        }
        kind.admits(&entry)?;
        match entry {
            Entry::Imported(Binding::Variable(_)) => return Err(Refusal::Read),
            Entry::Copied { own: slot, .. } => {
                self.entries
                    .insert(name, Entry::Own(Binding::Variable(slot)));
                return Ok(Target { slot, read: true });
            }
            Entry::Own(_) | Entry::Imported(_) | Entry::Undecided(_) | Entry::Syntax { .. } => {}
        }
        let slot = locations.mint(name);
        let defined = match entry.binding() {
            Binding::Variable(_) => Entry::Own(Binding::Variable(slot)),
            syntax @ (Binding::Macro(_) | Binding::Core(_) | Binding::Auxiliary(_)) => {
                Entry::Syntax {
                    binding: syntax.clone(),
                    pending: slot,
                }
            }
        };
        self.entries.insert(name, defined);
        Ok(unread(slot))
    }

    /// The location the procedures of the form's environment, an
    /// interaction one, read the variable at `import` at, which `name`
    /// imports there and none has read: a new one of the environment's own
    /// that holds its value when it is a constant and no standard location,
    /// and `import` otherwise.
    pub(super) fn read(
        &mut self,
        name: Symbol,
        import: GlobalSlot,
        locations: &mut Locations,
    ) -> GlobalSlot {
        let binding = Binding::Variable(import);
        let (read, entry) = if locations.is_constant(import) && !locations.is_standard(import) {
            let value = *locations
                .get(import)
                .expect("a constant location holds a value");
            let own = locations.bound(name, value);
            (own, Entry::Copied { binding, own })
        } else {
            (import, Entry::Imported(binding))
        };
        self.entries.insert(name, entry);
        read
    }

    /// Binds `name` in `environment` to `transformer`, in place of what it
    /// was bound to.
    pub(super) fn define_keyword(
        &mut self,
        environment: &Environment,
        name: Symbol,
        transformer: Rc<Macro>,
    ) -> Result<(), Refusal> {
        let kind = environment.kind;
        kind.accepts_definitions()?;
        if let Some(entry) = self.entry(environment, name) {
            kind.admits(entry)?;
        }
        self.rebound.remove(&name);
        self.entries
            .insert(name, Entry::Own(Binding::Macro(transformer)));
        Ok(())
    }

    /// Binds the inserted identifier `identifier` in `environment` to a new
    /// location, in place of what it was bound to.
    pub(super) fn define_hidden_variable(
        &mut self,
        environment: &Environment,
        identifier: Identifier,
        locations: &mut Locations,
    ) -> Result<GlobalSlot, Refusal> {
        environment.kind.accepts_definitions()?;
        let slot = locations.mint(identifier.plain());
        self.hidden.insert(identifier, Binding::Variable(slot));
        Ok(slot)
    }

    /// Binds the inserted identifier `identifier` in `environment` to
    /// `transformer`, in place of what it was bound to.
    pub(super) fn define_hidden_keyword(
        &mut self,
        environment: &Environment,
        identifier: Identifier,
        transformer: Rc<Macro>,
    ) -> Result<(), Refusal> {
        environment.kind.accepts_definitions()?;
        self.hidden.insert(identifier, Binding::Macro(transformer));
        Ok(())
    }

    /// The location of `name`, which nothing binds in `environment`, for
    /// code that references it, as [`referenced`] gives it.
    pub(super) fn reference(
        &mut self,
        environment: &Environment,
        name: Symbol,
        locations: &mut Locations,
    ) -> GlobalSlot {
        let (slot, entry) = referenced(environment.kind, name, locations);
        if let Some(entry) = entry {
            let previous = self.entries.insert(name, entry);
            debug_assert!(previous.is_none(), "a referenced name had no binding");
        }
        slot
    }
}

/// What a name whose entry is `entry` means.
fn meaning(entry: Option<&Entry>, locations: &Locations) -> Meaning {
    let Some(entry) = entry else {
        return Meaning::Unbound(None);
    };
    match settle(entry, locations) {
        Entry::Own(Binding::Variable(slot)) if locations.get(slot).is_none() => {
            Meaning::Unbound(Some(slot))
        }
        Entry::Own(binding) => Meaning::Bound(Bound {
            hold: match binding {
                Binding::Variable(slot) if !locations.is_constant(slot) => Hold::Own,
                _ => Hold::Fixed,
            },
            binding,
        }),
        Entry::Imported(binding) => Meaning::Bound(Bound {
            binding,
            hold: Hold::Imported(Reads::Direct),
        }),
        Entry::Undecided(binding) => Meaning::Bound(Bound {
            binding,
            hold: Hold::Imported(Reads::Undecided),
        }),
        Entry::Copied { binding, own } => Meaning::Bound(Bound {
            binding,
            hold: Hold::Imported(Reads::Own(own)),
        }),
        Entry::Syntax { binding, .. } => Meaning::Bound(Bound {
            binding,
            hold: Hold::Fixed,
        }),
    }
}

/// `entry`, with a pending location that holds a value as the variable it
/// is from then on.
fn settle(entry: &Entry, locations: &Locations) -> Entry {
    match *entry {
        Entry::Syntax { pending, .. } if locations.get(pending).is_some() => {
            Entry::Own(Binding::Variable(pending))
        }
        _ => entry.clone(),
    }
}

/// What an inserted identifier a top-level definition bound to `binding`
/// means.
fn hidden_meaning(binding: &Binding) -> Bound {
    Bound {
        binding: binding.clone(),
        hold: match binding {
            Binding::Variable(_) => Hold::Own,
            Binding::Macro(_) | Binding::Core(_) | Binding::Auxiliary(_) => Hold::Fixed,
        },
    }
}

/// The location of `name`, which nothing binds in an environment of
/// `kind`, for code that references it, with the entry that binds `name`
/// to it there: a new location, unbound until a definition of `name` fills
/// it. A sealed environment binds no name, so the location is the
/// referencing code's alone.
fn referenced(kind: Kind, name: Symbol, locations: &mut Locations) -> (GlobalSlot, Option<Entry>) {
    let slot = locations.mint(name);
    let entry = (kind != Kind::Sealed).then_some(Entry::Own(Binding::Variable(slot)));
    (slot, entry)
}

#[cfg(test)]
mod tests;
