//! Libraries: what each importable library exports, and which library a
//! library name names.
//!
//! A standard library exports bindings of the standard environment, so a
//! standard identifier has one binding whichever standard library it is
//! imported from. A provided library exports bindings of an environment the
//! crate builds on the first import of any of them, which the interaction
//! environment does not import, and the standard environment's bindings of
//! the standard names it shares. A library of natives is one the embedder
//! defines, which exports natives that run with the context of the run.
//! Any other library comes from the embedder's resolver, as the source of
//! a `define-library`. A library is instantiated
//! on its first import, and every later import of it uses that one instance: a
//! library from a source enters the libraries once its loading completes,
//! so a loading that fails leaves nothing behind, and the next import
//! loads it afresh.

mod declaration;
mod import;
mod provided;
mod standard;

#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::builtin::located;
use crate::compiler::{Environment, Export};
use crate::embedding::Signature;
use crate::error::Error;
use crate::heap::{EnvironmentHandle, Heap};
use crate::lists::elements;
use crate::symbol::Symbol;
use crate::value::Value;
pub(crate) use declaration::{Declaration, Included, define_library};
pub(crate) use import::{ImportSet, import_declaration};
use provided::ProvidedLibrary;
pub use provided::provided_libraries;
use standard::StandardLibrary;

/// The first member of the name of every standard library.
const SCHEME: &str = "scheme";

/// The first member of the name of every SRFI library.
const SRFI: &str = "srfi";

/// One member of a library name. R7RS §5.6.1: "⟨library name⟩ is a list
/// whose members are identifiers and exact non-negative integers."
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LibraryNamePart {
    /// An identifier, by its name.
    Identifier(Box<str>),
    Integer(u64),
}

/// A library name: its members, and the datum it was read from. Two names
/// are the same when their members are.
pub(crate) struct LibraryName {
    parts: Box<[LibraryNamePart]>,
    datum: Value,
}

impl LibraryName {
    /// The library name `datum` stands for, `None` when it is no non-empty
    /// proper list of symbols and exact non-negative integers.
    pub(crate) fn parse(heap: &Heap, datum: Value) -> Option<Self> {
        let parts: Box<[LibraryNamePart]> = elements(heap, datum)
            .ok()?
            .into_iter()
            .map(|member| match member {
                Value::Symbol(name) => {
                    Some(LibraryNamePart::Identifier(heap.symbol_name(name).into()))
                }
                Value::Fixnum(integer) => u64::try_from(integer).ok().map(LibraryNamePart::Integer),
                _ => None,
            })
            .collect::<Option<_>>()?;
        (!parts.is_empty()).then_some(Self { parts, datum })
    }

    /// The datum the name was read from.
    pub(crate) fn datum(&self) -> Value {
        self.datum
    }
}

impl PartialEq for LibraryName {
    fn eq(&self, other: &Self) -> bool {
        self.parts == other.parts
    }
}

/// What a library exports, by the name each export is imported under
/// when no import set renames it, and the environment it exports from.
pub(crate) struct Library {
    exports: FxHashMap<Symbol, Export>,
    /// The environment whose bindings the exports are, or all but the
    /// standard names a provided library shares, which the top level roots,
    /// so a loaded library stays loaded and a later import hands its exports
    /// out.
    environment: EnvironmentHandle,
    #[cfg(test)]
    pub(crate) stats: LibraryStats,
}

/// The reads import sets made of a library, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct LibraryStats {
    /// How many exports import sets looked up or enumerated.
    pub(crate) reads: Cell<usize>,
    /// How many times a name passed through a modifier of an import set of
    /// the library.
    pub(crate) steps: Cell<usize>,
}

/// What `names` export: what each means in `environment`. Panics for a name
/// the environment does not bind.
fn exports_of<'a>(
    names: impl IntoIterator<Item = &'static str> + 'a,
    heap: &'a mut Heap,
    environment: EnvironmentHandle,
) -> impl Iterator<Item = (Symbol, Export)> + 'a {
    names.into_iter().map(move |spelled| {
        let name = heap.intern(spelled);
        let export = heap
            .environment(environment)
            .export(name, heap.locations())
            .unwrap_or_else(|| panic!("the environment binds {spelled}"));
        (name, export)
    })
}

/// What the standard library `table` describes exports: what its names
/// mean in the environment `standard`.
fn standard_exports<'a>(
    table: &'a StandardLibrary,
    heap: &'a mut Heap,
    standard: EnvironmentHandle,
) -> impl Iterator<Item = (Symbol, Export)> + 'a {
    exports_of(table.exports.iter().copied(), heap, standard)
}

impl Library {
    /// The standard library `table` describes, read from the environment
    /// `standard`.
    fn standard(table: &StandardLibrary, heap: &mut Heap, standard: EnvironmentHandle) -> Self {
        let exports = standard_exports(table, heap, standard).collect();
        Self::new(exports, standard)
    }

    /// The provided library `table` describes: what its `standard` names
    /// mean in the environment `standard`, and every other export in the
    /// environment `provided`.
    fn provided(
        table: &'static ProvidedLibrary,
        heap: &mut Heap,
        standard: EnvironmentHandle,
        provided: EnvironmentHandle,
    ) -> Self {
        let mut exports: FxHashMap<_, _> = exports_of(table.standard(), heap, standard).collect();
        exports.extend(exports_of(table.provided(), heap, provided));
        Self::new(exports, provided)
    }

    /// The library that exports `exports` from the environment
    /// `environment`.
    pub(crate) fn new(exports: FxHashMap<Symbol, Export>, environment: EnvironmentHandle) -> Self {
        Self {
            exports,
            environment,
            #[cfg(test)]
            stats: LibraryStats::default(),
        }
    }

    /// The environment the library exports from.
    pub(crate) fn environment(&self) -> EnvironmentHandle {
        self.environment
    }

    /// Each name the library exports, for a test that lists some.
    #[cfg(test)]
    pub(crate) fn names(&self) -> impl Iterator<Item = Symbol> + '_ {
        self.exports.keys().copied()
    }

    /// What the library exports as `name`, if it exports it.
    pub(crate) fn export(&self, name: Symbol) -> Option<&Export> {
        #[cfg(test)]
        self.stats.reads.set(self.stats.reads.get() + 1);
        self.exports.get(&name)
    }

    /// Each name the library exports, with what it exports under it.
    pub(crate) fn exports(&self) -> impl Iterator<Item = (Symbol, &Export)> {
        self.exports.iter().map(|(&name, export)| {
            #[cfg(test)]
            self.stats.reads.set(self.stats.reads.get() + 1);
            (name, export)
        })
    }
}

/// What `(scheme r5rs)` exports, read from the environment `standard`:
/// what the report environments bind.
pub(crate) fn r5rs_exports(heap: &mut Heap, standard: EnvironmentHandle) -> Vec<(Symbol, Export)> {
    exports_of(standard::R5RS.iter().copied(), heap, standard).collect()
}

/// What a library name names, the one place the order of the cases is
/// written.
enum Class {
    /// A library already instantiated.
    Loaded,
    /// A standard library this crate provides.
    Standard(&'static StandardLibrary),
    /// A library this crate provides that is not a standard one.
    Provided(&'static ProvidedLibrary),
    /// A library whose loading is in progress.
    Loading,
    /// A library whose source a `library` feature requirement had the
    /// resolver supply, which the next import loads from.
    Fetched,
    /// A library the resolver supplies: the name of its source, and the
    /// source's text.
    Source { source: String, text: String },
    /// No library: a name whose first member is `scheme` that no standard
    /// library has, or a name the resolver does not supply, with its
    /// reason, or any other name when no resolver is set.
    Unknown(Option<String>),
}

/// What [`Libraries::find`] finds for a library name.
pub(crate) enum Found<'a> {
    Library(&'a Library),
    /// The source of a library to load: its name, and its text.
    Source {
        source: String,
        text: String,
    },
}

/// The names of the libraries whose loading is in progress.
type Names = Rc<RefCell<FxHashSet<Box<[LibraryNamePart]>>>>;

/// A library whose loading is in progress: its name stays among those of
/// the libraries being loaded until this drops, however the loading ends.
pub(crate) struct Loading {
    names: Names,
    name: Box<[LibraryNamePart]>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.names.borrow_mut().remove(&self.name);
    }
}

/// How the embedder supplies a library: given the library's name, the name
/// that identifies its source, with the source's text, or the reason it
/// cannot.
pub(crate) type LibraryResolver = dyn Fn(&[LibraryNamePart]) -> Result<(String, String), String>;

/// The libraries an interpreter imports from.
#[derive(Default)]
pub(crate) struct Libraries {
    loaded: FxHashMap<Box<[LibraryNamePart]>, Library>,
    /// The source the resolver supplied for each library a `library`
    /// feature requirement asked for, which the next import of its name
    /// loads from in place of asking the resolver again.
    fetched: FxHashMap<Box<[LibraryNamePart]>, (String, String)>,
    /// The names of the libraries being loaded: an import of one of them
    /// while it loads is a library that imports itself.
    loading: Names,
    /// The environment the provided libraries export from, once the first
    /// of them is imported.
    provided: Option<EnvironmentHandle>,
    /// Supplies the source of a library that is neither loaded nor a
    /// standard or provided library.
    pub(crate) resolver: Option<Box<LibraryResolver>>,
    #[cfg(test)]
    pub(crate) stats: LibrariesStats,
}

/// The loading the libraries did, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct LibrariesStats {
    /// How many libraries from a source entered `loaded`.
    pub(crate) loads: usize,
}

impl Libraries {
    /// The environment of each loaded library, and the one the provided
    /// libraries export from.
    pub(crate) fn environments(&self) -> impl Iterator<Item = EnvironmentHandle> + '_ {
        self.loaded
            .values()
            .map(Library::environment)
            .chain(self.provided)
    }

    /// What `name` names. The resolver is asked only for a name that is
    /// neither loaded, nor standard, nor provided, nor being loaded, nor
    /// fetched.
    fn classify(&self, name: &LibraryName) -> Class {
        if self.loaded.contains_key(&name.parts) {
            return Class::Loaded;
        }
        if let [LibraryNamePart::Identifier(first), rest @ ..] = &*name.parts
            && &**first == SCHEME
        {
            return match standard::find(rest) {
                Some(table) => Class::Standard(table),
                None => Class::Unknown(None),
            };
        }
        if let Some(table) = provided::find(&name.parts) {
            return Class::Provided(table);
        }
        if self.loading.borrow().contains(&name.parts) {
            return Class::Loading;
        }
        if self.fetched.contains_key(&name.parts) {
            return Class::Fetched;
        }
        match self
            .resolver
            .as_deref()
            .map(|resolver| resolver(&name.parts))
        {
            Some(Ok((source, text))) => Class::Source { source, text },
            Some(Err(reason)) => Class::Unknown(Some(reason)),
            None => Class::Unknown(None),
        }
    }

    /// The library `name` names, a standard one instantiated on its first
    /// use from the bindings of the environment `standard`, a provided one
    /// from the environment the crate builds for them, or the source of one
    /// to load. A name that names no library is `unknown library`, with
    /// the resolver's reason when it gave one, and a library being loaded
    /// imports itself.
    pub(crate) fn find(
        &mut self,
        heap: &mut Heap,
        standard: EnvironmentHandle,
        name: &LibraryName,
    ) -> Result<Found<'_>, Error> {
        match self.classify(name) {
            Class::Loaded => Ok(Found::Library(&self.loaded[&name.parts])),
            Class::Standard(table) => {
                let library = Library::standard(table, heap, standard);
                Ok(Found::Library(self.enter(name.parts.clone(), library)))
            }
            Class::Provided(table) => {
                let provided = *self
                    .provided
                    .get_or_insert_with(|| provided::environment(heap));
                let library = Library::provided(table, heap, standard, provided);
                Ok(Found::Library(self.enter(name.parts.clone(), library)))
            }
            Class::Loading => Err(Error::library_imports_itself(name.datum)),
            Class::Fetched => {
                let (source, text) = self
                    .fetched
                    .remove(&name.parts)
                    .expect("a fetched source is kept until an import takes it");
                Ok(Found::Source { source, text })
            }
            Class::Source { source, text } => Ok(Found::Source { source, text }),
            Class::Unknown(reason) => {
                let reason = reason.map(|reason| Value::String(heap.alloc_string(reason)));
                Err(Error::unknown_library(name.datum, reason))
            }
        }
    }

    /// Marks the library `name` as being loaded until the returned value
    /// drops.
    pub(crate) fn start_loading(&self, name: &LibraryName) -> Loading {
        let inserted = self.loading.borrow_mut().insert(name.parts.clone());
        debug_assert!(inserted, "a library being loaded is never found to load");
        Loading {
            names: Rc::clone(&self.loading),
            name: name.parts.clone(),
        }
    }

    /// Enters the library of natives `name` among the loaded libraries:
    /// each of `natives`, a name, the calls it takes and the
    /// index of its function among the interpreter's natives, is a native
    /// bound in a sealed environment of the library's own, in a location
    /// minted after the standard environment's, so a call through one is an
    /// ordinary call. Panics for an empty name, which no import can name,
    /// for a name whose first member is `scheme` or `srfi`, whose libraries
    /// are the crate's or a resolver's, for the name of a library already
    /// loaded, and for natives that share a name.
    pub(crate) fn define_natives(
        &mut self,
        heap: &mut Heap,
        name: &[LibraryNamePart],
        natives: impl IntoIterator<Item = (&'static str, Signature, usize)>,
    ) {
        assert!(!name.is_empty(), "a library of natives has an empty name");
        if let Some(LibraryNamePart::Identifier(first)) = name.first() {
            assert!(
                &**first != SCHEME && &**first != SRFI,
                "a library of natives is named under scheme or srfi"
            );
        }
        assert!(
            !self.loaded.contains_key(name),
            "a library of natives is named as a library already defined"
        );
        let mut names = Vec::new();
        let mut variables = Vec::new();
        for (spelled, signature, index) in natives {
            assert!(
                !names.contains(&spelled),
                "a library of natives exports {spelled} twice"
            );
            names.push(spelled);
            let symbol = heap.intern(spelled);
            let native = heap.alloc_library_native(symbol, signature, index);
            variables.push(located(heap, symbol, Value::Native(native)));
        }
        let environment = heap.alloc_environment(Environment::provided(variables, []));
        let exports = exports_of(names, heap, environment).collect();
        self.enter(name.into(), Library::new(exports, environment));
    }

    /// Enters `library`, whose loading `loading` is, among the libraries,
    /// so every later import of its name finds it.
    pub(crate) fn register(&mut self, loading: &Loading, library: Library) {
        #[cfg(test)]
        {
            self.stats.loads += 1;
        }
        self.enter(loading.name.clone(), library);
    }

    /// Enters `library` among the loaded libraries as `name`, which names
    /// none of them yet.
    fn enter(&mut self, name: Box<[LibraryNamePart]>, library: Library) -> &Library {
        let Entry::Vacant(vacant) = self.loaded.entry(name) else {
            unreachable!("a library is loaded once");
        };
        vacant.insert(library)
    }

    /// The library `parts` names, if it is loaded, for a test that reads its
    /// counters.
    #[cfg(test)]
    pub(crate) fn loaded(&self, parts: &[LibraryNamePart]) -> Option<&Library> {
        self.loaded.get(parts)
    }

    /// Whether `name` names a library, which a `library` feature
    /// requirement asks. It loads none, and asks the resolver for a name
    /// that is neither loaded, nor being loaded, nor one whose first member
    /// is `scheme`, nor provided, nor fetched already; the source it is given is kept for
    /// the next import.
    pub(crate) fn provides(&mut self, name: &LibraryName) -> bool {
        match self.classify(name) {
            Class::Source { source, text } => {
                self.fetched.insert(name.parts.clone(), (source, text));
                true
            }
            Class::Loaded
            | Class::Standard(_)
            | Class::Provided(_)
            | Class::Loading
            | Class::Fetched => true,
            Class::Unknown(_) => false,
        }
    }
}

#[cfg(test)]
mod tests;
