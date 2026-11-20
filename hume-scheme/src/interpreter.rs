//! The embedding API: an [`Interpreter`] owns a heap, a symbol table, the
//! global variables and a VM, and evaluates source text against them.

use std::rc::Rc;

use crate::code::Arity;
use crate::compiler::compile;
use crate::error::Error;
use crate::globals::Globals;
use crate::heap::{Heap, NativeFn, Rooted};
use crate::reader::Reader;
use crate::symbol::SymbolTable;
use crate::value::Value;
use crate::vm::{DEFAULT_LIMIT, Vm};

/// A Scheme interpreter.
///
/// The values [`Interpreter::eval`] returns and an error's irritants are
/// not rooted: one kept across a later evaluation must be rooted with
/// [`Interpreter::root`] first.
#[derive(Default)]
pub struct Interpreter {
    heap: Heap,
    symbols: SymbolTable,
    globals: Globals,
    vm: Vm,
}

impl Interpreter {
    /// How many frames can be active at once until
    /// [`Interpreter::set_recursion_limit`] sets another limit.
    pub const DEFAULT_RECURSION_LIMIT: usize = DEFAULT_LIMIT;

    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates the forms of `source` in order, reading, compiling and
    /// running one before reading the next, and returns the last one's
    /// value, or the unspecified value when there is none. The first error
    /// stops evaluation, and the effects of the forms before it stay.
    /// `source_name` is the source of every backtrace entry the evaluation
    /// makes.
    pub fn eval(&mut self, source_name: &str, source: &str) -> Result<Value, Error> {
        let source_name: Rc<str> = Rc::from(source_name);
        let mut reader = Reader::new(source);
        let mut value = Value::Unspecified;
        while let Some(datum) = reader
            .read(&mut self.heap, &mut self.symbols)
            .map_err(|error| Error::read(error, &source_name))?
        {
            let unit = compile(
                &self.heap,
                datum,
                reader.spans(),
                &source_name,
                &mut self.globals,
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
        let name = self.symbols.intern(name);
        let native = self.heap.alloc_native(name, arity, function);
        let slot = self.globals.slot(name);
        self.globals.assign(slot, Value::Native(native));
    }

    /// Sets how many frames can be active at once; the default is
    /// [`Interpreter::DEFAULT_RECURSION_LIMIT`].
    /// The form being evaluated takes one, and so does each call to a
    /// procedure written in Scheme until it returns. A call in a tail
    /// context takes its caller's frame, and a native takes none. A form or
    /// a call that would need a frame past the limit raises
    /// `recursion limit exceeded`.
    pub fn set_recursion_limit(&mut self, limit: usize) {
        self.vm.set_limit(limit);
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

#[cfg(test)]
mod tests;
