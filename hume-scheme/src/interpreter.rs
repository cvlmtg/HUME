//! The embedding API: an [`Interpreter`] owns a heap, a symbol table, the
//! global variables and a VM, and evaluates source text against them.

use std::rc::Rc;

use crate::builtin::{Body, TABLES};
use crate::code::{Arity, InlineOp};
use crate::compiler::{IncludeResolver, compile};
use crate::error::Error;
use crate::globals::Globals;
use crate::heap::{Heap, NativeFn, Rooted};
use crate::lists;
use crate::reader::Reader;
use crate::symbol::{Symbol, SymbolTable};
use crate::value::Value;
use crate::vm::{DEFAULT_LIMIT, Vm};

/// A Scheme interpreter.
///
/// The values [`Interpreter::eval`] returns and an error's irritants are
/// not rooted: one kept across a later evaluation must be rooted with
/// [`Interpreter::root`] first.
pub struct Interpreter {
    heap: Heap,
    symbols: SymbolTable,
    globals: Globals,
    vm: Vm,
    include_resolver: Option<Box<IncludeResolver>>,
}

impl Interpreter {
    /// How many frames can be active at once until
    /// [`Interpreter::set_recursion_limit`] sets another limit.
    pub const DEFAULT_RECURSION_LIMIT: usize = DEFAULT_LIMIT;

    /// An interpreter whose global environment binds the builtin
    /// procedures.
    pub fn new() -> Self {
        let mut interpreter = Self {
            heap: Heap::default(),
            symbols: SymbolTable::default(),
            globals: Globals::default(),
            vm: Vm::default(),
            include_resolver: None,
        };
        for builtin in TABLES.iter().copied().flatten() {
            let (name, arity, body) = builtin.parts();
            match body {
                Body::Native(function) => interpreter.bind_native(name, arity, None, function),
                Body::Inline(op) => {
                    interpreter.bind_native(name, arity, Some(op), move |heap, _, arguments| {
                        op.call(heap, arguments)
                    })
                }
                Body::Cxr => {
                    interpreter.bind_native(name, arity, None, move |heap, _, arguments| {
                        lists::compose(heap, name, arguments[0])
                    })
                }
                Body::Protocol(protocol) => {
                    let name = interpreter.symbols.intern(name);
                    let native = interpreter.heap.alloc_protocol(name, arity, protocol);
                    interpreter.bind(name, Value::Native(native));
                }
            }
        }
        interpreter
    }

    /// Evaluates the forms of `source` in order, reading, compiling and
    /// running one before reading the next, and returns the last one's
    /// value, or the unspecified value when there is none. The first error
    /// stops evaluation, and the effects of the forms before it stay.
    /// A backtrace entry the evaluation makes names `source_name`, or, for a
    /// form read from an included file, the name the include resolver
    /// returned for it.
    pub fn eval(&mut self, source_name: &str, source: &str) -> Result<Value, Error> {
        let source_name: Rc<str> = Rc::from(source_name);
        let mut reader = Reader::new(source);
        let mut value = Value::Unspecified;
        while let Some(datum) = reader
            .read(&mut self.heap, &mut self.symbols)
            .map_err(|error| Error::read(error, &source_name))?
        {
            let unit = compile(
                &mut self.heap,
                datum,
                reader.spans(),
                &source_name,
                &mut self.globals,
                &mut self.symbols,
                self.include_resolver.as_deref(),
            )?;
            value = self
                .vm
                .run_form(&mut self.heap, &mut self.symbols, &mut self.globals, unit)?;
        }
        Ok(value)
    }

    /// Calls `procedure` with `arguments` and returns its value.
    pub fn call(&mut self, procedure: Value, arguments: &[Value]) -> Result<Value, Error> {
        self.vm.run(
            &mut self.heap,
            &mut self.symbols,
            &mut self.globals,
            procedure,
            arguments,
        )
    }

    /// Binds the global `name` to a native procedure that accepts `arity`
    /// argument counts and runs `function`.
    ///
    /// A native reaches the heap and the symbol table and nothing that runs
    /// code or collects. An `Err` it returns is raised at the call.
    pub fn define_native(&mut self, name: &str, arity: Arity, function: impl NativeFn) {
        self.bind_native(name, arity, None, function);
    }

    /// Binds the global `name` to a native procedure that accepts `arity`
    /// argument counts and runs `function`, the builtin of `inline_op` when
    /// that is set.
    fn bind_native(
        &mut self,
        name: &str,
        arity: Arity,
        inline_op: Option<InlineOp>,
        function: impl NativeFn,
    ) {
        let name = self.symbols.intern(name);
        let native = self.heap.alloc_native(name, arity, inline_op, function);
        self.bind(name, Value::Native(native));
    }

    /// Binds the global `name` to `value`.
    fn bind(&mut self, name: Symbol, value: Value) {
        let slot = self.globals.slot(name);
        self.globals.define(slot, value);
    }

    /// Sets how many frames can be active at once; the default is
    /// [`Interpreter::DEFAULT_RECURSION_LIMIT`].
    /// The form being evaluated takes one, and so does each call to a
    /// procedure written in Scheme, or to a builtin that calls a procedure
    /// for each element of a list, such as `map`, until it returns. A call
    /// in a tail context takes its caller's frame, and a native takes none.
    /// A form or a call that would need a frame past the limit raises
    /// `recursion limit exceeded`.
    pub fn set_recursion_limit(&mut self, limit: usize) {
        self.vm.set_limit(limit);
    }

    /// Sets how `include` and `include-ci` find a file: `resolver` takes the
    /// file's name as the form wrote it and the name of the source that
    /// includes it, and returns the name that identifies the file, such as
    /// its path, with its text, or the reason it cannot supply it. The
    /// source name is `source_name` for a form of [`Interpreter::eval`]'s
    /// own source and the name the resolver returned for a form read from an
    /// included file, which also names that file in backtraces. Until a
    /// resolver is set, every include is an error. So is an include of a
    /// file the resolver names as the including source, or as a source that
    /// source was included from, directly or not.
    pub fn set_include_resolver(
        &mut self,
        resolver: impl Fn(&str, &str) -> Result<(String, String), String> + 'static,
    ) {
        self.include_resolver = Some(Box::new(resolver));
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
