//! What an embedder lends the natives it gives Scheme: an [`Embedding`]
//! names the context each run lends them, and a [`Native`] is one of them,
//! which a library of natives exports.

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
/// its value for the call's arguments, or the error it raises at the call.
/// It reaches nothing that runs code or collects.
pub type NativeFn<E> =
    for<'c> fn(&mut <E as Embedding>::Context<'c>, &mut Heap, &[Value]) -> Result<Value, Error>;

/// The parameters of a native that takes optional or named ones, as the
/// extended formals of a `lambda` has them: required positional parameters,
/// then optional ones, then the named ones, then rest arguments or none.
///
/// A call binds its arguments as it binds a closure's, and raises the
/// same errors. The native receives them as [`Bound`].
#[derive(Clone, Copy)]
pub struct Parameters {
    pub required: usize,
    pub optional: usize,
    pub named: &'static [NamedParameter],
    /// Whether a call may pass arguments past the named ones.
    pub rest: bool,
}

/// A named parameter of a native, which a call supplies after the keyword
/// object of its name.
#[derive(Clone, Copy)]
pub struct NamedParameter {
    /// The name of the keyword object, without its `#:`.
    pub name: &'static str,
    /// Whether a call must supply it.
    pub required: bool,
}

/// The arguments a call bound to the [`Parameters`] of a native: each
/// required one, each optional and each named one the call supplied, in
/// the order declared, and the rest arguments.
#[derive(Clone, Copy)]
pub struct Bound<'a> {
    pub(crate) required: &'a [Value],
    /// The value and the supplied flag of each optional parameter.
    pub(crate) optional: &'a [[Value; 2]],
    /// The value and the supplied flag of each named parameter.
    pub(crate) named: &'a [[Value; 2]],
    pub(crate) rest: &'a [Value],
}

impl<'a> Bound<'a> {
    /// The required arguments, in order.
    pub fn required(&self) -> &'a [Value] {
        self.required
    }

    /// The `index`th optional argument, `None` when the call left it out.
    pub fn optional(&self, index: usize) -> Option<Value> {
        supplied(self.optional[index])
    }

    /// The argument of the `index`th named parameter, in declaration
    /// order, `None` when the call left it out.
    pub fn named(&self, index: usize) -> Option<Value> {
        supplied(self.named[index])
    }

    /// The arguments past the named ones, for parameters that take them.
    pub fn rest(&self) -> &'a [Value] {
        self.rest
    }
}

fn supplied([value, flag]: [Value; 2]) -> Option<Value> {
    matches!(flag, Value::Bool(true)).then_some(value)
}

/// A native whose calls bind its parameters: it names them, and runs on
/// what a call binds. `Sync`, so a table of natives can be a `static`.
pub trait BoundNative<E: Embedding>: Sync {
    fn parameters(&self) -> Parameters;

    /// The value for `arguments`, as [`NativeFn`] gives one.
    fn call(
        &self,
        context: &mut E::Context<'_>,
        heap: &mut Heap,
        arguments: Bound<'_>,
    ) -> Result<Value, Error>;
}

/// The calls a native takes.
#[derive(Clone, Copy)]
pub(crate) enum Signature {
    /// Calls of these argument counts, passed as they are.
    Counts(Arity),
    /// Calls its parameters bind.
    Parameters(Parameters),
}

/// What a native is.
pub(crate) enum NativeKind<E: Embedding> {
    /// It takes calls of these argument counts, passed as they are.
    Counts(Arity, NativeFn<E>),
    /// It takes the calls its parameters bind.
    Parameters(&'static dyn BoundNative<E>),
}

/// A native a library of natives exports: its name and what it is. A call
/// it takes none of raises at the call and runs nothing.
///
/// A function item coerces to [`NativeFn`] once the embedding is named, as
/// in `Native::<E>::new(name, arity, function)`.
pub struct Native<E: Embedding> {
    pub(crate) name: &'static str,
    pub(crate) kind: NativeKind<E>,
}

impl<E: Embedding> Native<E> {
    /// A native that takes the argument counts `arity` accepts, where a
    /// keyword object is an argument like any other.
    pub const fn new(name: &'static str, arity: Arity, function: NativeFn<E>) -> Self {
        Self {
            name,
            kind: NativeKind::Counts(arity, function),
        }
    }

    /// A native whose calls bind the parameters `native` names.
    pub const fn with_parameters(name: &'static str, native: &'static dyn BoundNative<E>) -> Self {
        Self {
            name,
            kind: NativeKind::Parameters(native),
        }
    }

    /// The name the native is exported under.
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

// Derived `Clone` and `Copy` would require the embedding to be `Copy`.
impl<E: Embedding> Clone for Native<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E: Embedding> Copy for Native<E> {}

impl<E: Embedding> Clone for NativeKind<E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E: Embedding> Copy for NativeKind<E> {}

/// The natives of an interpreter with the context of the run in progress,
/// which the VM runs a native of a library of natives through, by its
/// index among them.
pub(crate) trait Natives {
    /// The value of the native `index` for `arguments`, or the error it
    /// raises. Panics, as [`Heap::admit`] does, if the value or an irritant
    /// is a symbol or an object of another heap.
    fn call(&mut self, index: usize, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error>;

    /// [`Natives::call`] for the native `index` among those that take
    /// parameters.
    fn call_bound(
        &mut self,
        index: usize,
        heap: &mut Heap,
        arguments: Bound<'_>,
    ) -> Result<Value, Error>;
}

/// The natives `functions` and `bound` with the context `context`.
pub(crate) struct Calls<'n, 'c, E: Embedding> {
    pub(crate) functions: &'n [NativeFn<E>],
    pub(crate) bound: &'n [&'static dyn BoundNative<E>],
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

    fn call_bound(
        &mut self,
        index: usize,
        heap: &mut Heap,
        arguments: Bound<'_>,
    ) -> Result<Value, Error> {
        match self.bound[index].call(self.context, heap, arguments) {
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

#[cold]
fn admit_irritants(heap: &Heap, error: &Error) {
    for &irritant in error.irritants() {
        heap.admit(irritant);
    }
}
