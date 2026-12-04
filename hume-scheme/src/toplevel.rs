//! What the compiler and the VM share besides the heap: the environments every interpreter has, its libraries, the
//! include resolver, and the source name of the data `eval` runs.

use std::rc::Rc;

use crate::builtin::{self, Environments};
use crate::compiler::{Environment, IncludeResolver};
use crate::error::{Error, Source};
use crate::heap::{EnvironmentHandle, Heap, HeapRef, StringHandle};
use crate::host::Host;
use crate::keywords;
use crate::library::{self, Found, Libraries, LibraryName};
use crate::reader::{Reader, SpanTable};
use crate::symbol::Symbol;
use crate::value::Value;

/// The interpreter's top-level state. What it holds is what a collection
/// roots besides the running VM: [`TopLevel::roots`].
pub(crate) struct TopLevel {
    /// Each standard binding: the core forms, the auxiliary keywords and
    /// the builtins, whose locations nothing assigns.
    standard: EnvironmentHandle,
    /// The REPL's environment: every standard binding, imported, and what
    /// the embedder and the evaluated forms define.
    interaction: EnvironmentHandle,
    /// The libraries imports find.
    pub(crate) libraries: Libraries,
    /// Finds the files of an `include`.
    pub(crate) include_resolver: Option<Box<IncludeResolver>>,
    /// The name of the source of every unit `eval` compiles.
    eval_source: Rc<Source>,
    #[cfg(test)]
    pub(crate) stats: TopLevelStats,
}

/// The work compiling at the top level did, which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TopLevelStats {
    /// How many top-level variables a reference, a definition or
    /// [`TopLevel::bind`] resolved.
    pub(crate) resolutions: usize,
    /// How many steps the analyses after expansion and emission took,
    /// over every form.
    pub(crate) analysis_steps: usize,
}

impl TopLevel {
    /// The standard and the interaction environment, with the builtins
    /// allocated and named in `heap`, over `host` when there is one.
    pub(crate) fn new(heap: &mut Heap, host: Option<Box<dyn Host>>) -> Self {
        // A procedure that returns an environment names its handle, so the
        // environments exist before the builtins do and hold nothing until
        // they have.
        let environments = Environments {
            interaction: heap.alloc_environment(Environment::open()),
            report: heap.alloc_environment(Environment::open()),
            null: heap.alloc_environment(Environment::open()),
        };
        let standard = Environment::standard(builtin::standard_variables(heap, environments, host));
        heap.locations_mut().close_standard();
        let standard = heap.alloc_environment(standard);
        let interaction = Environment::interaction(standard, heap);
        let report = library::r5rs_exports(heap, standard);
        let null = report
            .iter()
            .filter(|(_, export)| !export.is_variable())
            .cloned()
            .collect::<Vec<_>>();
        for (handle, imports) in [(environments.report, report), (environments.null, null)] {
            heap.environment_mut(handle, |environment, _| {
                environment
                    .import_all(standard, imports)
                    .expect("the names of a library are distinct");
                environment.seal();
            });
        }
        heap.environment_mut(environments.interaction, |environment, _| {
            *environment = interaction;
        });
        let mut top = Self {
            standard,
            interaction: environments.interaction,
            libraries: Libraries::default(),
            include_resolver: None,
            eval_source: Source::new("eval", ""),
            #[cfg(test)]
            stats: TopLevelStats::default(),
        };
        for builtin in keywords::PROCEDURES {
            let (name, native) = builtin.alloc(heap);
            top.bind(heap, name, Value::Native(native));
        }
        top
    }

    pub(crate) fn standard(&self) -> EnvironmentHandle {
        self.standard
    }

    /// The objects the top level holds: the standard and the interaction
    /// environment and the environment of each loaded library. The
    /// environments `scheme-report-environment` and `null-environment`
    /// return are reached through those natives, which the standard
    /// environment binds.
    pub(crate) fn roots(&self) -> impl Iterator<Item = HeapRef> + '_ {
        [self.standard, self.interaction]
            .into_iter()
            .chain(self.libraries.environments())
            .map(HeapRef::from)
    }

    /// The library `name` names, a standard one instantiated on its first
    /// use from the standard environment, or the source of one to load, as
    /// [`Libraries::find`] finds it.
    pub(crate) fn find_library(
        &mut self,
        heap: &mut Heap,
        name: &LibraryName,
    ) -> Result<Found<'_>, Error> {
        self.libraries.find(heap, self.standard, name)
    }

    pub(crate) fn interaction(&self) -> EnvironmentHandle {
        self.interaction
    }

    pub(crate) fn eval_source(&self) -> &Rc<Source> {
        &self.eval_source
    }

    /// The name that identifies the file `name`, with its text, as the
    /// include resolver supplies it for the source `including`, `None` for
    /// a `load` and a datum given to `eval`; or the reason it cannot.
    pub(crate) fn find_file(
        &self,
        name: &str,
        including: Option<&str>,
    ) -> Result<(String, String), String> {
        match self.include_resolver.as_deref() {
            Some(resolver) => resolver(name, including),
            None => Err("no include resolver".to_owned()),
        }
    }

    /// The name that identifies the file `filename`, which an include in
    /// the source `including` names, with its text, as the include resolver
    /// supplies it; `including` is `None` for a datum given to `eval`, which
    /// is read from no file. A file the resolver does not supply, or one the
    /// include is already reading, is `cannot include`, which the caller
    /// places.
    pub(crate) fn find_include(
        &self,
        heap: &mut Heap,
        filename: StringHandle,
        including: Option<&Reading>,
    ) -> Result<(String, String), Error> {
        let name = heap.string(filename).to_str().into_owned();
        let (resolved, text) = self
            .find_file(&name, including.map(|reading| reading.source().name()))
            .map_err(|reason| {
                let reason = Value::String(heap.alloc_string(reason));
                Error::include_failed(Value::String(filename), reason)
            })?;
        if including.is_some_and(|reading| reading.includes(&resolved)) {
            let reason = "the file includes itself".to_owned();
            let reason = Value::String(heap.alloc_string(reason));
            return Err(Error::include_of_itself(Value::String(filename), reason));
        }
        Ok((resolved, text))
    }

    /// Binds `name` to `value` in the interaction environment, as a
    /// definition there would.
    pub(crate) fn bind(&mut self, heap: &mut Heap, name: Symbol, value: Value) {
        heap.environment_mut(self.interaction, |environment, locations| {
            environment.bind(name, value, locations);
        });
        #[cfg(test)]
        {
            self.stats.resolutions += 1;
        }
    }
}

/// A file a form is read from, with each file an include read it from,
/// directly or not. An include of any of them would never end.
#[derive(Clone)]
pub(crate) struct Reading(Rc<Open>);

struct Open {
    source: Rc<Source>,
    outer: Option<Reading>,
}

impl Reading {
    /// The file `source`, which no include read.
    pub(crate) fn root(source: Rc<Source>) -> Self {
        Self(Rc::new(Open {
            source,
            outer: None,
        }))
    }

    /// The file `source`, which an include read from this one.
    pub(crate) fn enter(&self, source: Rc<Source>) -> Self {
        Self(Rc::new(Open {
            source,
            outer: Some(self.clone()),
        }))
    }

    /// The file.
    pub(crate) fn source(&self) -> &Rc<Source> {
        &self.0.source
    }

    /// Whether the file `name` is this one or one it was included from.
    pub(crate) fn includes(&self, name: &str) -> bool {
        let mut reading = Some(self);
        while let Some(Reading(open)) = reading {
            if open.source.name() == name {
                return true;
            }
            reading = open.outer.as_ref();
        }
        false
    }
}

/// The file names of an include of `items`, when there is one or more and
/// each is a string. R7RS §4.1.7: "Both include and include-ci take one or
/// more filenames expressed as string literals", as `include` and
/// `include-library-declarations` library declarations do (§5.6.1).
pub(crate) fn filenames(items: impl IntoIterator<Item = Value>) -> Option<Vec<StringHandle>> {
    let filenames: Vec<StringHandle> = items
        .into_iter()
        .map(|item| match item {
            Value::String(filename) => Some(filename),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!filenames.is_empty()).then_some(filenames)
}

/// Every datum of the text of the file `source`, each with the spans the
/// reader recorded for it, read as if the text began with `#!fold-case`
/// when `fold_case` is set. R7RS §4.1.7: an include reads its files "as if
/// by repeated applications of read".
pub(crate) fn read_data(
    heap: &mut Heap,
    source: &Rc<Source>,
    fold_case: bool,
) -> Result<Vec<(Value, SpanTable)>, Error> {
    let mut reader = Reader::new(source.text());
    if fold_case {
        reader = reader.folding_case();
    }
    let mut data = Vec::new();
    while let Some(read) = reader
        .read(heap)
        .map_err(|error| Error::read(error, source))?
    {
        data.push(read);
    }
    Ok(data)
}
