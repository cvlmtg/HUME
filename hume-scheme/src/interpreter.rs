//! The embedding API: an [`Interpreter`] owns a heap, a symbol table, its
//! environments and a VM, and evaluates source text in its interaction
//! environment or as a program.

use std::rc::Rc;

use crate::code::Arity;
use crate::compiler::{Environment, Imports, Origin, TopLevelForm, top_level_form};
use crate::error::{Error, Halt};
use crate::heap::{EnvironmentHandle, Heap, NativeFn, Rooted};
use crate::host::Host;
use crate::library::LibraryNamePart;
use crate::reader::Reader;
use crate::symbol::SymbolTable;
use crate::toplevel::TopLevel;
use crate::value::Value;
use crate::vm::{DEFAULT_LIMIT, OVERFLOW_HEADROOM, Vm};

/// A Scheme interpreter.
///
/// The values [`Interpreter::eval`] returns and an error's irritants are
/// not rooted: one kept across a later evaluation must be rooted with
/// [`Interpreter::root`] first.
pub struct Interpreter {
    heap: Heap,
    symbols: SymbolTable,
    top: TopLevel,
    vm: Vm,
}

impl Interpreter {
    /// How many frames can be active at once until
    /// [`Interpreter::set_recursion_limit`] sets another limit.
    pub const DEFAULT_RECURSION_LIMIT: usize = DEFAULT_LIMIT;

    /// How many frames past the recursion limit
    /// [`Interpreter::set_recursion_limit`] allows a raise, an escape or the
    /// leaving of `dynamic-wind`s that starts next to the limit.
    pub const RECURSION_HEADROOM: usize = OVERFLOW_HEADROOM;

    /// An interpreter whose interaction environment binds every standard
    /// binding, with no host: its current ports are open and raise on any
    /// input or output, and `current-second`, `current-jiffy`,
    /// `command-line` and the environment procedures raise an error that
    /// names the missing capability.
    pub fn new() -> Self {
        Self::build(None)
    }

    /// An interpreter as [`Interpreter::new`] builds it, whose initial
    /// current input port reads the input stream of `host`, whose initial
    /// current output and error ports write through its streams, and whose
    /// clock, command line and environment procedures answer from it.
    pub fn with_host(host: impl Host) -> Self {
        Self::build(Some(Box::new(host)))
    }

    fn build(host: Option<Box<dyn Host>>) -> Self {
        let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
        let top = TopLevel::new(&mut heap, &mut symbols, host);
        Self {
            heap,
            symbols,
            top,
            vm: Vm::default(),
        }
    }

    /// Evaluates the forms of `source` in the interaction environment, in
    /// order, reading, compiling and running one before reading the next,
    /// and returns the last one's value, or the unspecified value when there
    /// is none or the last one is an import declaration. A form headed by
    /// the symbol `import` is an import declaration, `(import ⟨import
    /// set⟩ ...)`, which binds each name its import sets yield in the
    /// interaction environment for the forms after it, in place of what the
    /// name was bound to. A `set!` of an imported name is an error, and a
    /// definition of one binds the name anew. The first error stops
    /// evaluation, and the effects of the forms before it stay. A backtrace
    /// entry the evaluation makes names `source_name`, or, for a form read
    /// from an included file, the name the include resolver returned for it.
    ///
    /// An error ends the evaluation with [`Halt::Error`]. A call of `exit`
    /// or `emergency-exit` ends it with [`Halt::Exit`] of its status, after
    /// the outstanding `dynamic-wind` after thunks, which `emergency-exit`
    /// skips, and the flush of the open output ports. The process goes on,
    /// and the interpreter evaluates normally afterwards.
    pub fn eval(&mut self, source_name: &str, source: &str) -> Result<Value, Halt> {
        let environment = self.top.interaction();
        self.run_forms(source_name, source, environment, Imports::Anywhere)
    }

    /// Evaluates `source` as a program, R7RS §5.1: one or more import
    /// declarations, then commands and definitions, in a new environment
    /// that binds nothing but what the imports bind. Its forms are
    /// evaluated as [`Interpreter::eval`] evaluates its, and the value is
    /// the last form's, or the unspecified value when the program has
    /// imports alone. A program with no import declaration, or with one
    /// after a command or a definition, is an error. A `set!` or a
    /// definition of a name bound to an import is an error too, and so is
    /// importing one name with two different bindings. A program's
    /// definitions are not visible to the interaction environment or to
    /// another program. A call of `exit` or `emergency-exit` ends it as it
    /// ends [`Interpreter::eval`].
    pub fn run_program(&mut self, source_name: &str, source: &str) -> Result<Value, Halt> {
        let environment = self.heap.alloc_environment(Environment::open());
        let _root = self.heap.root(Value::Environment(environment));
        let imports = Imports::Leading {
            imported: false,
            started: false,
        };
        self.run_forms(source_name, source, environment, imports)
    }

    /// Evaluates the forms of `source` in `environment`, one at a time as
    /// [`Interpreter::eval`] says, where `imports` says which import
    /// declarations are allowed.
    fn run_forms(
        &mut self,
        source_name: &str,
        source: &str,
        environment: EnvironmentHandle,
        mut imports: Imports,
    ) -> Result<Value, Halt> {
        let source_name: Rc<str> = Rc::from(source_name);
        let mut reader = Reader::new(source);
        let mut value = Value::Unspecified;
        while let Some(datum) = reader
            .read(&mut self.heap, &mut self.symbols)
            .map_err(|error| Error::read(error, &source_name))?
        {
            let form = top_level_form(
                &mut self.heap,
                datum,
                Origin::Text {
                    spans: reader.spans(),
                    source: &source_name,
                },
                &mut self.top,
                environment,
                &mut self.symbols,
                &mut imports,
            )?;
            value = match form {
                TopLevelForm::Import(sets) => self.vm.run_import(
                    &mut self.heap,
                    &mut self.symbols,
                    &mut self.top,
                    environment,
                    sets,
                )?,
                TopLevelForm::Run(form) => self.vm.run(
                    &mut self.heap,
                    &mut self.symbols,
                    &mut self.top,
                    Value::Closure(form),
                    &[],
                )?,
            };
        }
        imports.finish(&source_name)?;
        Ok(value)
    }

    /// Calls `procedure` with `arguments` and returns its value. An error,
    /// or a call of `exit` or `emergency-exit`, ends it as it ends
    /// [`Interpreter::eval`].
    pub fn call(&mut self, procedure: Value, arguments: &[Value]) -> Result<Value, Halt> {
        self.vm.run(
            &mut self.heap,
            &mut self.symbols,
            &mut self.top,
            procedure,
            arguments,
        )
    }

    /// Binds `name` in the interaction environment to a native procedure
    /// that accepts `arity` argument counts and runs `function`, as a
    /// definition of `name` there would: code already compiled there that
    /// names the variable `name` calls the native from then on, unless an
    /// import binds `name`, whose binding that code keeps.
    ///
    /// A native reaches the heap and the symbol table and nothing that runs
    /// code or collects. An `Err` it returns is raised at the call.
    pub fn define_native(&mut self, name: &str, arity: Arity, function: impl NativeFn) {
        let name = self.symbols.intern(name);
        let native = self.heap.alloc_native(name, arity, None, function);
        self.top.bind(&mut self.heap, name, Value::Native(native));
    }

    /// Sets how many frames can be active at once; the default is
    /// [`Interpreter::DEFAULT_RECURSION_LIMIT`].
    /// The form being evaluated takes one, and so does each call to a
    /// procedure written in Scheme, or to a builtin that calls procedures
    /// back, such as `map`, `call-with-values` or `with-exception-handler`,
    /// until it returns, each raise while it calls a handler, each call of
    /// an escape procedure while it calls the after thunks of the
    /// `dynamic-wind`s it leaves, and an error no handler takes while it
    /// calls those of the `dynamic-wind`s still active. A call in a tail
    /// context takes its caller's frame, and a native takes none. A form or
    /// a call that would need a frame past the limit raises `recursion
    /// limit exceeded`, which a handler can catch. A raise, a call of an
    /// escape procedure, or the leaving of `dynamic-wind`s for an error no
    /// handler takes, that starts in the last two frames under the limit,
    /// that error's raise included, has up to
    /// [`Interpreter::RECURSION_HEADROOM`] frames past the limit until it is
    /// over, for itself and the handlers and after thunks it calls. A call
    /// that would need a frame past those raises the same error, and a raise
    /// past them ends the evaluation and calls no handler.
    pub fn set_recursion_limit(&mut self, limit: usize) {
        self.vm.set_limit(limit);
    }

    /// Sets how `include`, `include-ci` and `load` find a file: `resolver`
    /// takes the file's name as the form wrote it and the name of the
    /// source that includes it, and returns the name that identifies the
    /// file, such as its path, with its text, or the reason it cannot supply
    /// it. The source name is `source_name` for a form of
    /// [`Interpreter::eval`]'s own source and the name the resolver
    /// returned for a form read from an included file, which also names that
    /// file in backtraces; a `load` and a datum given to `eval` have no
    /// including source, so they pass `None`. Until a resolver is set, every
    /// include and every load is an error. So is an include of a file the
    /// resolver names as the including source, or as a source that source
    /// was included from, directly or not.
    pub fn set_include_resolver(
        &mut self,
        resolver: impl Fn(&str, Option<&str>) -> Result<(String, String), String> + 'static,
    ) {
        self.top.include_resolver = Some(Box::new(resolver));
    }

    /// Sets how an import finds a library that is neither loaded nor
    /// standard: `resolver` takes the library's name, as its parts, and
    /// returns the name that identifies the library's source, which names
    /// the library's code in backtraces, with the source's text, or the
    /// reason it cannot supply it. The text holds one datum, a
    /// `define-library` of that name. A library loads on its first import,
    /// and every later import in the interpreter uses that one loading; a
    /// loading that fails leaves the library to load afresh at the next
    /// import. A `cond-expand` requirement `(library ⟨library name⟩)` asks
    /// the resolver too, and loads nothing: the source it is given serves
    /// the next import of that name, and until then the requirement asks
    /// no more. A name whose first part is `scheme` names a standard library
    /// or none, and is never passed to the resolver. Until a resolver is
    /// set, an import of a library that is not standard is an error.
    pub fn set_library_resolver(
        &mut self,
        resolver: impl Fn(&[LibraryNamePart]) -> Result<(String, String), String> + 'static,
    ) {
        self.top.libraries.resolver = Some(Box::new(resolver));
    }

    /// Keeps `value` alive across collections until the last clone of the
    /// returned holder drops.
    pub fn root(&mut self, value: Value) -> Rooted {
        self.heap.root(value)
    }

    pub fn heap(&self) -> &Heap {
        &self.heap
    }

    pub fn symbols(&self) -> &SymbolTable {
        &self.symbols
    }
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
