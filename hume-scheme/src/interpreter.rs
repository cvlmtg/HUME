//! The embedding API: an [`Interpreter`] owns a heap, which holds its
//! objects and symbols, its environments and a VM, and evaluates source text in its interaction
//! environment or as a program. What an evaluation ends with comes back as a
//! [`Fresh`].

use std::fmt;

use crate::code::Arity;
use crate::compiler::{Environment, Imports, Stage};
use crate::error::Halt;
use crate::heap::{Heap, NativeFn, Rooted};
use crate::host::Host;
use crate::library::LibraryNamePart;
use crate::toplevel::TopLevel;
use crate::value::Value;
use crate::vm::{DEFAULT_LIMIT, OVERFLOW_HEADROOM, Text, Vm};

/// A Scheme interpreter.
///
/// [`Interpreter::eval`], [`Interpreter::run_program`] and
/// [`Interpreter::call`] return their value or [`Halt`] as a [`Fresh`],
/// which borrows the interpreter, so no later evaluation runs while it
/// lives. A value kept past it, the value itself or one an error is about,
/// is rooted with [`Fresh::root`] first.
pub struct Interpreter {
    heap: Heap,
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
        let mut heap = Heap::default();
        let top = TopLevel::new(&mut heap, host);
        Self {
            heap,
            top,
            vm: Vm::default(),
        }
    }

    /// Evaluates the forms of `source` in the interaction environment, in
    /// order, reading, compiling and running one before reading the next,
    /// and returns the last one's value, or the unspecified value when there
    /// is none or the last one is an import declaration. While the
    /// interaction environment binds no `import`, a form headed by the
    /// symbol `import` is an import declaration, `(import ⟨import set⟩
    /// ...)`, which binds each name its import sets yield in the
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
    pub fn eval(
        &mut self,
        source_name: &str,
        source: &str,
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let environment = self.top.interaction();
        let text = Text::forms(environment, source_name, source, Imports::Anywhere);
        let outcome = self.vm.run_text(&mut self.heap, &mut self.top, text);
        self.fresh(outcome)
    }

    /// Evaluates `source` as a program, R7RS §5.1: one or more import
    /// declarations, then commands and definitions, in a new environment
    /// that binds nothing but what the imports bind. Its forms are
    /// evaluated as [`Interpreter::eval`] evaluates its, and the value is
    /// the last form's, or the unspecified value when the program has
    /// imports alone. A program with no import declaration, or with one
    /// after a command or a definition, is an error; a form headed by
    /// `import` is a declaration only while the program binds no `import`,
    /// and a call of what it binds otherwise. A `set!` or a
    /// definition of a name bound to an import is an error too, and so is
    /// importing one name with two different bindings. A program's
    /// definitions are not visible to the interaction environment or to
    /// another program. A call of `exit` or `emergency-exit` ends it as it
    /// ends [`Interpreter::eval`].
    pub fn run_program(
        &mut self,
        source_name: &str,
        source: &str,
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let environment = self.heap.alloc_environment(Environment::open());
        let imports = Imports::Leading(Stage::Expecting);
        let text = Text::forms(environment, source_name, source, imports);
        let outcome = self.vm.run_text(&mut self.heap, &mut self.top, text);
        self.fresh(outcome)
    }

    /// Calls the procedure `procedure` holds with the values `arguments`
    /// hold, in order, and returns its value. An error, or a call of `exit`
    /// or `emergency-exit`, ends it as it ends [`Interpreter::eval`].
    ///
    /// Panics if another interpreter made one of the holders, unless it
    /// holds a value no interpreter owns, such as a number. Every holder is
    /// read before the call starts, so the interpreter evaluates normally
    /// after such a panic.
    pub fn call(
        &mut self,
        procedure: &Rooted,
        arguments: &[&Rooted],
    ) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        let outcome = self
            .vm
            .run(&mut self.heap, &mut self.top, procedure, arguments);
        self.fresh(outcome)
    }

    /// `outcome`'s value or halt, each with a borrow of the interpreter.
    fn fresh(&self, outcome: Result<Value, Halt>) -> Result<Fresh<'_, Value>, Fresh<'_, Halt>> {
        match outcome {
            Ok(value) => Ok(Fresh {
                interpreter: self,
                item: value,
            }),
            Err(halt) => Err(Fresh {
                interpreter: self,
                item: halt,
            }),
        }
    }

    /// Binds `name` in the interaction environment to a native procedure
    /// that accepts `arity` argument counts and runs `function`, as a
    /// definition of `name` there would: code already compiled there that
    /// names the variable `name` calls the native from then on, unless an
    /// import binds `name`, whose binding that code keeps.
    ///
    /// A native reaches the heap and nothing that runs code or collects. An
    /// `Err` it returns is raised at the call. A call panics if the native
    /// returns or raises with a symbol or an object of another interpreter,
    /// and so does a heap write that stores one.
    pub fn define_native(&mut self, name: &str, arity: Arity, function: impl NativeFn) {
        let name = self.heap.intern(name);
        let native = self.heap.alloc_native(name, arity, function);
        self.top.bind(&mut self.heap, name, Value::Native(native));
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

    /// Collects with the roots a run's safe point has.
    #[cfg(test)]
    pub(crate) fn collect(&mut self) {
        self.vm
            .collect(&mut self.heap, &self.top, crate::heap::Collection::Full);
    }

    /// As [`Interpreter::collect`], a young collection.
    #[cfg(test)]
    pub(crate) fn collect_young(&mut self) {
        self.vm
            .collect(&mut self.heap, &self.top, crate::heap::Collection::Young);
    }

    /// Sets how many frames can be active at once; the default is
    /// [`Interpreter::DEFAULT_RECURSION_LIMIT`].
    /// The source [`Interpreter::eval`] or [`Interpreter::run_program`]
    /// evaluates takes one, and so does the form of it being evaluated, each
    /// call to a procedure written in Scheme, or to a builtin that calls
    /// procedures back, such as `map`, `call-with-values` or
    /// `with-exception-handler`, until it returns, each raise while it calls a handler, each call of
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
    /// returned holder drops. Panics if `value` is an object or a symbol of
    /// another interpreter, or an object a collection has swept.
    pub fn root(&self, value: Value) -> Rooted {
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
/// let first = interpreter.eval("first", "(list 1 2)");
/// assert!(first.is_ok());
/// drop(first);
/// let second = interpreter.eval("second", "(list 3 4)");
/// assert!(second.is_ok());
/// ```
///
/// and no evaluation starts while one lives:
///
/// ```compile_fail,E0499
/// let mut interpreter = hume_scheme::Interpreter::new();
/// let first = interpreter.eval("first", "(list 1 2)");
/// let second = interpreter.eval("second", "(list 3 4)");
/// drop(first);
/// ```
pub struct Fresh<'i, T> {
    interpreter: &'i Interpreter,
    item: T,
}

impl<T> Fresh<'_, T> {
    /// The value or the halt.
    pub fn get(&self) -> &T {
        &self.item
    }

    /// The heap the item's objects and symbols live in.
    pub fn heap(&self) -> &Heap {
        &self.interpreter.heap
    }

    /// Keeps `value` alive across later evaluations until the last clone of
    /// the returned holder drops. Panics as [`Interpreter::root`] does.
    pub fn root(&self, value: Value) -> Rooted {
        self.interpreter.heap.root(value)
    }

    /// The item, apart from the borrow that keeps its objects live.
    #[cfg(test)]
    pub(crate) fn into_inner(self) -> T {
        self.item
    }
}

impl<T: fmt::Debug> fmt::Debug for Fresh<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Fresh").field(&self.item).finish()
    }
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
