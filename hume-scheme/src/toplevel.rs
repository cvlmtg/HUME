//! What the compiler and the VM share besides the heap and the symbol
//! table: the environments every interpreter has, its libraries, the
//! include resolver, and the source name of the data `eval` runs.

use std::rc::Rc;

use crate::builtin::{self, Environments};
use crate::compiler::{Environment, IncludeResolver};
use crate::error::Error;
use crate::heap::{EnvironmentHandle, Heap, Rooted, StringHandle};
use crate::host::Host;
use crate::library::{self, Found, Libraries, LibraryName};
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;

/// The interpreter's top-level state.
pub(crate) struct TopLevel {
    /// Each standard binding: the core forms, the auxiliary keywords and
    /// the builtins, whose locations nothing assigns.
    standard: EnvironmentHandle,
    /// The REPL's environment: every standard binding, imported, and what
    /// the embedder and the evaluated forms define.
    interaction: EnvironmentHandle,
    /// Keeps the environments alive for the interpreter's life.
    _roots: [Rooted; 4],
    /// The libraries imports find.
    pub(crate) libraries: Libraries,
    /// Finds the files of an `include`.
    pub(crate) include_resolver: Option<Box<IncludeResolver>>,
    /// The name of the source of every unit `eval` compiles.
    eval_source: Rc<str>,
    /// How many top-level variables a reference, a definition or
    /// [`TopLevel::bind`] resolved.
    #[cfg(test)]
    pub(crate) resolutions: usize,
    /// How many steps the analyses after expansion and emission took,
    /// over every form.
    #[cfg(test)]
    pub(crate) analysis_steps: usize,
}

impl TopLevel {
    /// The standard and the interaction environment, with the builtins
    /// allocated in `heap` and named in `symbols`, over `host` when there is
    /// one.
    pub(crate) fn new(
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        host: Option<Box<dyn Host>>,
    ) -> Self {
        // A procedure that returns an environment names its handle, so the
        // environments exist before the builtins do and hold nothing until
        // they have.
        let environments = Environments {
            interaction: heap.alloc_environment(Environment::open()),
            report: heap.alloc_environment(Environment::open()),
            null: heap.alloc_environment(Environment::open()),
        };
        let standard = Environment::standard(builtin::standard_variables(
            heap,
            symbols,
            environments,
            host,
        ));
        heap.locations_mut().close_standard();
        let interaction = Environment::interaction(&standard);
        let standard = heap.alloc_environment(standard);
        let report = library::r5rs_exports(heap, symbols, standard);
        let null = report
            .iter()
            .filter(|(_, export)| !export.is_variable())
            .cloned()
            .collect::<Vec<_>>();
        for (handle, imports) in [(environments.report, report), (environments.null, null)] {
            heap.environment_mut(handle, |environment, _| {
                environment
                    .import_all(imports)
                    .expect("the names of a library are distinct");
                environment.seal();
            });
        }
        heap.environment_mut(environments.interaction, |environment, _| {
            *environment = interaction;
        });
        let interaction = environments.interaction;
        Self {
            standard,
            interaction,
            _roots: [
                standard,
                interaction,
                environments.report,
                environments.null,
            ]
            .map(|environment| heap.root(Value::Environment(environment))),
            libraries: Libraries::default(),
            include_resolver: None,
            eval_source: Rc::from("eval"),
            #[cfg(test)]
            resolutions: 0,
            #[cfg(test)]
            analysis_steps: 0,
        }
    }

    pub(crate) fn standard(&self) -> EnvironmentHandle {
        self.standard
    }

    /// The library `name` names, a standard one instantiated on its first
    /// use from the standard environment, or the source of one to load, as
    /// [`Libraries::find`] finds it.
    pub(crate) fn find_library(
        &mut self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        name: &LibraryName,
    ) -> Result<Found<'_>, Error> {
        self.libraries.find(heap, symbols, self.standard, name)
    }

    pub(crate) fn interaction(&self) -> EnvironmentHandle {
        self.interaction
    }

    pub(crate) fn eval_source(&self) -> &Rc<str> {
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
    /// supplies it; `including` is `None` for a datum given to `eval`. A file
    /// the resolver does not supply, or one that `is_open` says the include
    /// is already reading, is `cannot include`, which the caller places.
    pub(crate) fn find_include(
        &self,
        heap: &mut Heap,
        filename: StringHandle,
        including: Option<&str>,
        is_open: impl FnOnce(&str) -> bool,
    ) -> Result<(String, String), Error> {
        let name = heap.string(filename).to_str().into_owned();
        let found = self
            .find_file(&name, including)
            .and_then(|(resolved, text)| {
                if is_open(&resolved) {
                    return Err("the file includes itself".to_owned());
                }
                Ok((resolved, text))
            });
        found.map_err(|reason| {
            let reason = Value::String(heap.alloc_string(reason));
            Error::include_failed(Value::String(filename), reason)
        })
    }

    /// Binds `name` to `value` in the interaction environment, as the
    /// embedder defines it.
    pub(crate) fn bind(&mut self, heap: &mut Heap, name: Symbol, value: Value) {
        heap.environment_mut(self.interaction, |environment, locations| {
            environment.bind(name, value, locations);
        });
        #[cfg(test)]
        {
            self.resolutions += 1;
        }
    }
}
