//! What an embedder lends the natives it gives Scheme: an [`Embedding`]
//! names the context each run lends them, and a [`Native`] is one of them,
//! which a library of natives exports.

use crate::builtin::admit_irritants;
use crate::code::Arity;
use crate::error::Error;
use crate::heap::Heap;
use crate::value::Value;

/// The context the natives of an [`Interpreter`](crate::Interpreter) are
/// given: each run of [`Interpreter::eval`](crate::Interpreter::eval),
/// [`Interpreter::run_program`](crate::Interpreter::run_program) or
/// [`Interpreter::call`](crate::Interpreter::call) lends one, which may
/// borrow the embedder's state for that run alone. `()` lends nothing.
pub trait Embedding: 'static {
    type Context<'c>;
}

impl Embedding for () {
    type Context<'c> = ();
}

/// The function of a native: given the context of the run and the heap,
/// its value for the arguments, or the error it raises at the call. It
/// reaches nothing that runs code or collects.
pub type NativeFn<E> =
    for<'c> fn(&mut <E as Embedding>::Context<'c>, &mut Heap, &[Value]) -> Result<Value, Error>;

/// A native a library of natives exports: its name, the argument counts
/// it accepts, and its function. A call with a count it accepts none of
/// raises the wrong-number error and runs nothing.
///
/// A function item coerces to [`NativeFn`] once the embedding is named, as
/// in `Native::<E>::new(name, arity, function)`.
pub struct Native<E: Embedding> {
    pub(crate) name: &'static str,
    pub(crate) arity: Arity,
    pub(crate) function: NativeFn<E>,
}

impl<E: Embedding> Native<E> {
    pub const fn new(name: &'static str, arity: Arity, function: NativeFn<E>) -> Self {
        Self {
            name,
            arity,
            function,
        }
    }
}

/// The natives of an interpreter with the context of the run in progress,
/// which the VM runs a native of a library of natives through, by its
/// index among them.
pub(crate) trait Natives {
    /// The value of the native `index` for `arguments`, or the error it
    /// raises. Panics, as [`Heap::admit`] does, if the value or an irritant
    /// is a symbol or an object of another heap.
    fn call(&mut self, index: usize, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error>;
}

/// The functions of the natives `functions` with the context `context`.
pub(crate) struct Calls<'n, 'c, E: Embedding> {
    pub(crate) functions: &'n [NativeFn<E>],
    pub(crate) context: &'n mut E::Context<'c>,
}

impl<E: Embedding> Natives for Calls<'_, '_, E> {
    fn call(&mut self, index: usize, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
        match (self.functions[index])(self.context, heap, arguments) {
            Ok(value) => {
                heap.admit(value);
                Ok(value)
            }
            Err(error) => {
                admit_irritants(heap, &error);
                Err(error)
            }
        }
    }
}
