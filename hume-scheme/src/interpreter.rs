//! The embedding API: an [`Interpreter`] owns a heap, which holds its
//! objects and symbols, its environments, its natives and a VM, and
//! evaluates source text in its interaction environment or as a program.
//! What an evaluation ends with comes back as a [`Fresh`].

use std::fmt;

use crate::compiler::{Environment, Imports, Stage};
use crate::embedding::{BoundNative, Calls, Embedding, Native, NativeFn, NativeKind, Signature};
use crate::error::Halt;
use crate::heap::{Heap, Rooted};
use crate::host::Host;
use crate::interrupt::Interrupter;
use crate::library::LibraryNamePart;
use crate::toplevel::TopLevel;
use crate::value::Value;
use crate::vm::{DEFAULT_LIMIT, OVERFLOW_HEADROOM, Text, Vm};

/// A Scheme interpreter, whose natives are given the context `E` names.
///
/// [`Interpreter::eval`], [`Interpreter::run_program`] and
/// [`Interpreter::call`] each lend the natives a context for the run, and
/// return their value or [`Halt`] as a [`Fresh`], which borrows the
/// interpreter, so no later evaluation runs while it lives. A value kept
/// past it, the value itself or one an error is about, is rooted with
/// [`Fresh::root`] first.
pub struct Interpreter<E: Embedding = ()> {
    heap: Heap,
    top: TopLevel,
    vm: Vm,
    /// The function of each native of the libraries of natives that takes
    /// its arguments as they are, by the index its heap native names.
    natives: Vec<NativeFn<E>>,
    /// Each native of the libraries of natives that takes parameters, by
    /// the index its heap native names.
    bound_natives: Vec<&'static dyn BoundNative<E>>,
}

impl Interpreter {
    /// An interpreter whose natives take no context, as
    /// [`Interpreter::default`] builds it.
    pub fn new() -> Self {
        Self::default()
    }
}

impl<E: Embedding> Interpreter<E> {
    /// How many frames can be active at once until
    /// [`Interpreter::set_recursion_limit`] sets another limit.
    pub const DEFAULT_RECURSION_LIMIT: usize = DEFAULT_LIMIT;

    /// How many frames past the recursion limit
    /// [`Interpreter::set_recursion_limit`] allows a raise, an escape or the
    /// leaving of `dynamic-wind`s that starts next to the limit.
    pub const RECURSION_HEADROOM: usize = OVERFLOW_HEADROOM;

    /// An interpreter as [`Interpreter::default`] builds it, whose initial
    /// current input port reads the input stream of `host`, whose initial
    /// current output and error ports write through its streams, and whose
    /// clock, command line and environment procedures answer from it.
    pub fn with_host(host: impl Host) -> Self {
        Self::build(Some(Box::new(host)))
    }

    fn build(host: Option<Box<dyn Host>>) -> Self {
        let mut heap = Heap::default();
        let top = TopLevel::new(&mut heap, host);
        Self {
            heap,
            top,
            vm: Vm::default(),
            natives: Vec::new(),
            bound_natives: Vec::new(),
        }
    }

    /// Evaluates the forms of `source` in the interaction environment, as a
    /// REPL does (R7RS §5.7), in order, reading, compiling and running one
    /// before reading the next, and returns the last one's value, or the
    /// unspecified value when there is none or the last one is an import
    /// declaration. The interaction environment imports every standard
    /// binding, so `source` is no program (§5.1): it needs no import
    /// declaration and may hold one anywhere among its forms. While the
    /// interaction environment binds no `import`, a form headed by the
    /// symbol `import` is an import declaration, `(import ⟨import set⟩
    /// ...)`, which binds each name its import sets yield in the
    /// interaction environment for the forms after it, in place of what the
    /// name was bound to. A `set!` of an imported name is an error, and a
    /// definition of one binds the name anew: the procedures compiled before
    /// it follow it, and it is an error where they cannot. The first error
    /// stops evaluation, and the effects of the forms before it stay. A
    /// backtrace entry the evaluation makes names `source_name`, or, for a
    /// form read from an included file, the name the include resolver
    /// returned for it.
    ///
    /// An error ends the evaluation with [`Halt::Error`]. A call of `exit`
    /// or `emergency-exit` ends it with [`Halt::Exit`] of its status, after
    /// the outstanding `dynamic-wind` after thunks, which `emergency-exit`
    /// skips, and the flush of the open output ports. The process goes on,
    /// and the interpreter evaluates normally afterwards. An interrupt
    /// raised through [`Interpreter::interrupter`] ends it with
    /// [`Halt::Interrupted`], and until [`Interpreter::clear_interrupt`]
    /// every evaluation and call ends so at its start.
    pub fn eval(
        &mut self,
        context: &mut E::Context<'_>,
        source_name: &str,
        source: &str,
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let environment = self.top.interaction();
        let text = Text::forms(environment, source_name, source, Imports::Anywhere);
        self.run_text(context, text)
    }

    /// Evaluates `source` as a program, R7RS §5.1: one or more import
    /// declarations, then commands and definitions, in a new environment
    /// that binds nothing but what the imports bind, so even a core form's
    /// keyword means nothing until an import binds it. Its forms are
    /// evaluated as [`Interpreter::eval`] evaluates its, and the value is
    /// the last form's, or the unspecified value when the program has
    /// imports alone. A program with no import declaration, or with one
    /// after a command or a definition, is an error; a form headed by
    /// `import` is a declaration only while the program binds no `import`,
    /// and a call of what it binds otherwise. A `set!` or a
    /// definition of a name bound to an import is an error too, and so is
    /// importing one name with two different bindings. A program's
    /// definitions are not visible to the interaction environment or to
    /// another program. The program's environment lives for the run, and
    /// its variables outlive the run only while a reachable procedure names
    /// them, such as one the program returned that the embedder roots. An
    /// error, a call of `exit` or `emergency-exit`, or an interrupt ends it
    /// as it ends [`Interpreter::eval`].
    pub fn run_program(
        &mut self,
        context: &mut E::Context<'_>,
        source_name: &str,
        source: &str,
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let environment = self.heap.alloc_environment(Environment::open());
        let imports = Imports::Leading(Stage::Expecting);
        let text = Text::forms(environment, source_name, source, imports);
        self.run_text(context, text)
    }

    /// Calls the procedure `procedure` holds with the values `arguments`
    /// hold, in order, and returns its value. An error, a call of `exit` or
    /// `emergency-exit`, or an interrupt ends it as it ends
    /// [`Interpreter::eval`].
    ///
    /// Panics if another interpreter made one of the holders, unless it
    /// holds a value no interpreter owns, such as a number. Every holder is
    /// read before the call starts, so the interpreter evaluates normally
    /// after such a panic.
    pub fn call(
        &mut self,
        context: &mut E::Context<'_>,
        procedure: &Rooted,
        arguments: &[&Rooted],
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let mut natives = Calls::<E> {
            functions: &self.natives,
            bound: &self.bound_natives,
            context,
        };
        let outcome = self.vm.run(
            &mut self.heap,
            &mut self.top,
            &mut natives,
            procedure,
            arguments,
        );
        self.fresh(outcome)
    }

    /// Evaluates the forms of `text` with the interpreter's natives.
    fn run_text(
        &mut self,
        context: &mut E::Context<'_>,
        text: Text,
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let mut natives = Calls::<E> {
            functions: &self.natives,
            bound: &self.bound_natives,
            context,
        };
        let outcome = self
            .vm
            .run_text(&mut self.heap, &mut self.top, &mut natives, text);
        self.fresh(outcome)
    }

    /// `outcome`'s value or halt, each with a borrow of the interpreter.
    fn fresh(&self, outcome: Result<Value, Halt>) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let heap = &self.heap;
        outcome
            .map(|item| Fresh { heap, item })
            .map_err(|item| Fresh { heap, item })
    }

    /// Defines the library of natives `name`, which exports each of
    /// `natives` under its name. A program, a library and the interaction
    /// environment import it as they import a standard library, and the
    /// library resolver is never asked for it.
    ///
    /// A native reaches the context of the run, the heap and nothing that
    /// runs code or collects. An `Err` it returns is raised at the call. A
    /// call panics if the native returns or raises with a symbol or an
    /// object of another interpreter, and so does a heap write that stores
    /// one. After a panic out of a native, these included, the interpreter
    /// evaluates normally: the next evaluation or call drops the run the
    /// panic left.
    ///
    /// Panics for an empty name, for a name whose first member is `scheme`
    /// or `srfi`, for the name of a library already defined or loaded, for
    /// natives that share a name, and for a native whose parameters name one
    /// twice.
    pub fn define_library(&mut self, name: &[LibraryNamePart], natives: &[Native<E>]) {
        let mut rows = Vec::with_capacity(natives.len());
        for native in natives {
            let row = match native.kind {
                NativeKind::Counts(arity, function) => {
                    self.natives.push(function);
                    (Signature::Counts(arity), self.natives.len() - 1)
                }
                NativeKind::Parameters(bound) => {
                    self.bound_natives.push(bound);
                    let parameters = Signature::Parameters(bound.parameters());
                    (parameters, self.bound_natives.len() - 1)
                }
            };
            rows.push((native.name, row.0, row.1));
        }
        self.top
            .libraries
            .define_natives(&mut self.heap, name, rows);
    }

    /// Collects the garbage that a later evaluation would otherwise stop
    /// to collect, for an embedder to call once it has been idle a while.
    /// A full collection takes time that grows with the live heap, so it
    /// runs here once enough old data has built up, well before an
    /// evaluation would run it, and a young one runs when anything was
    /// allocated since the last collection. The next collection an
    /// evaluation runs then waits for a fresh allocation budget.
    pub fn collect_idle(&mut self) {
        if let Some(collection) = self.heap.idle_collection() {
            self.vm.collect(&mut self.heap, &self.top, collection);
        }
    }

    /// Runs a full collection now, with the roots a run's safe point has:
    /// it frees every object nothing reaches, whatever its age. An
    /// embedder's tests call it to check that what they keep is rooted.
    #[cfg(any(test, feature = "test-util"))]
    pub fn collect(&mut self) {
        self.vm
            .collect(&mut self.heap, &self.top, crate::heap::Collection::Full);
    }

    /// A handle that interrupts the interpreter's runs from any thread.
    pub fn interrupter(&self) -> Interrupter {
        self.vm.interrupter()
    }

    /// Lets runs go on again after an [`Interrupter`] interrupted them.
    pub fn clear_interrupt(&self) {
        self.vm.clear_interrupt();
    }

    /// Sets how many frames can be active at once; the default is
    /// [`Interpreter::DEFAULT_RECURSION_LIMIT`].
    /// The source [`Interpreter::eval`] or [`Interpreter::run_program`]
    /// evaluates takes one, and so does the form of it being evaluated, each
    /// call to a procedure written in Scheme, or to a builtin that calls
    /// procedures back, such as `map`, `call-with-values` or
    /// `with-exception-handler`, until it returns, each call of `write`,
    /// `write-shared`, `write-simple` or `display` while it prints, each
    /// raise while it calls a handler, each call of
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

    /// The names the library `name` exports, each the name an import set
    /// that renames nothing binds it by, once an import has loaded it:
    /// `None` for a library not loaded.
    pub fn library_exports(&self, name: &[LibraryNamePart]) -> Option<impl Iterator<Item = &str>> {
        let library = self.top.libraries.loaded(name)?;
        Some(
            library
                .exports()
                .map(|(symbol, _)| self.heap.symbol_name(symbol)),
        )
    }

    /// Keeps `value` alive across collections until the last clone of the
    /// returned holder drops. Panics if `value` is an object or a symbol of
    /// another interpreter, or an object a collection has swept.
    pub fn root(&self, value: Value) -> Rooted {
        self.heap.root(value)
    }

    /// The value `make` builds with the heap, kept alive across collections
    /// until the last clone of the returned holder drops, for an argument of
    /// a later [`Interpreter::call`]. No collection runs while `make` runs.
    /// Panics if the value is an object or a symbol of another interpreter.
    pub fn make_rooted(&mut self, make: impl FnOnce(&mut Heap) -> Value) -> Rooted {
        let value = make(&mut self.heap);
        self.heap.root(value)
    }

    /// The heap the interpreter's objects and symbols live in, which reads
    /// a value a [`Rooted`] holds.
    pub fn heap(&self) -> &Heap {
        &self.heap
    }
}

/// What an evaluation of an [`Interpreter`] ended with, a [`Value`] or a
/// [`Halt`], with a borrow of the interpreter that keeps every later
/// evaluation from starting while it lives. No collection runs in that
/// time, so the value, and the irritants of the halt's error, stay readable
/// through [`Fresh::heap`]. One kept past it is rooted with
/// [`Fresh::root`]. A [`Value`] is a plain copy, so one taken out of a
/// `Fresh` is not kept: once a later collection sweeps its object, reading
/// it through the heap panics, as a read through any handle to a swept
/// object does.
///
/// A result is read before the next evaluation starts:
///
/// ```
/// let mut interpreter = hume_scheme::Interpreter::new();
/// let first = interpreter.eval(&mut (), "first", "(list 1 2)");
/// assert!(first.is_ok());
/// drop(first);
/// let second = interpreter.eval(&mut (), "second", "(list 3 4)");
/// assert!(second.is_ok());
/// ```
///
/// and no evaluation starts while one lives:
///
/// ```compile_fail,E0499
/// let mut interpreter = hume_scheme::Interpreter::new();
/// let first = interpreter.eval(&mut (), "first", "(list 1 2)");
/// let second = interpreter.eval(&mut (), "second", "(list 3 4)");
/// drop(first);
/// ```
pub struct Fresh<'i, T> {
    heap: &'i Heap,
    item: T,
}

impl<T> Fresh<'_, T> {
    /// The value or the halt.
    pub fn get(&self) -> &T {
        &self.item
    }

    /// The heap the item's objects and symbols live in.
    pub fn heap(&self) -> &Heap {
        self.heap
    }

    /// Keeps `value` alive across later evaluations until the last clone of
    /// the returned holder drops. Panics as [`Interpreter::root`] does.
    pub fn root(&self, value: Value) -> Rooted {
        self.heap.root(value)
    }
}

impl<T: fmt::Debug> fmt::Debug for Fresh<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Fresh").field(&self.item).finish()
    }
}

impl<E: Embedding> Default for Interpreter<E> {
    /// An interpreter whose interaction environment binds every standard
    /// binding, with no host: its current ports are open and raise on any
    /// input or output, and `current-second`, `current-jiffy`,
    /// `command-line` and the environment procedures raise an error that
    /// names the missing capability.
    fn default() -> Self {
        Self::build(None)
    }
}

#[cfg(test)]
mod tests;
