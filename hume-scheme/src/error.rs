//! The error evaluation returns to the embedder.
//!
//! Every message the compiler, the VM and the builtin procedures raise is
//! built by one constructor here, so no message text or irritant shape is
//! written twice.

use std::ops::Range;
use std::rc::Rc;

use crate::reader::ReadError;
use crate::symbol::Symbol;
use crate::value::Value;

/// An error that stopped evaluation: a message, the values it is about, and
/// where it was raised.
///
/// The irritants are not rooted. An embedder that keeps one across a later
/// evaluation roots it first. The type has no text form of its own, since
/// printing an irritant needs the heap it lives in.
#[derive(Debug)]
pub struct Error {
    message: String,
    irritants: Vec<Value>,
    backtrace: Vec<Location>,
}

/// One entry of a backtrace: the source name an evaluation was given, and
/// the byte range of that source the frame was running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub source: Rc<str>,
    /// `None` for a top-level form that is an atom, which the reader gives
    /// no span.
    pub span: Option<Range<usize>>,
}

/// A byte range of the source named `source`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) source: Rc<str>,
    pub(crate) range: Range<usize>,
}

impl Location {
    /// The location of `span`, or of no span in the source named `source`
    /// when there is none.
    pub(crate) fn within(source: &Rc<str>, span: Option<&Span>) -> Self {
        match span {
            Some(span) => Self {
                source: Rc::clone(&span.source),
                span: Some(span.range.clone()),
            },
            None => Self {
                source: Rc::clone(source),
                span: None,
            },
        }
    }
}

impl Error {
    /// An error with no backtrace yet, which the VM fills when the error
    /// leaves it.
    pub fn new(message: impl Into<String>, irritants: impl Into<Vec<Value>>) -> Self {
        Self {
            message: message.into(),
            irritants: irritants.into(),
            backtrace: Vec::new(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn irritants(&self) -> &[Value] {
        &self.irritants
    }

    /// One entry per frame that was active when the raise of the error
    /// found no handler and that has a location, innermost first. A frame
    /// of a procedure written in Scheme is at its expression in progress. A
    /// call of a builtin that calls procedures back, such as `map`,
    /// `call-with-values` or `raise`, has a frame of its own. When the call
    /// took its caller's frame, being in a tail context or the last call of
    /// such a builtin, its frame is where the caller's was: at the call
    /// itself when the caller is a procedure written in Scheme. Otherwise the
    /// builtin's frame has none: the call is its caller's expression in
    /// progress, or no expression made it.
    pub fn backtrace(&self) -> &[Location] {
        &self.backtrace
    }

    /// `error` read from the source named `source`, located at its offset.
    pub(crate) fn read(error: ReadError, source: &Rc<str>) -> Self {
        Self::new(error.kind.to_string(), []).traced(vec![Location {
            source: Rc::clone(source),
            span: Some(error.offset..error.offset),
        }])
    }

    /// `form`, at `location`, is not a well-formed use of `keyword`.
    pub(crate) fn malformed(keyword: &str, form: Value, location: Location) -> Self {
        Self::new(format!("malformed {keyword}"), [form]).traced(vec![location])
    }

    /// The definition `form`, at `location`, is not at the top level.
    pub(crate) fn definition_not_allowed(form: Value, location: Location) -> Self {
        Self::new("definition not allowed here", [form]).traced(vec![location])
    }

    /// `variable` is bound twice by `form`, at `location`.
    pub(crate) fn duplicate_variable(variable: Symbol, form: Value, location: Location) -> Self {
        Self::new("duplicate variable", [Value::Symbol(variable), form]).traced(vec![location])
    }

    /// `keyword`, at `location`, stands where a variable is expected.
    pub(crate) fn keyword_as_variable(keyword: Symbol, location: Location) -> Self {
        Self::new("keyword used as a variable", [Value::Symbol(keyword)]).traced(vec![location])
    }

    /// The definition `form`, at `location`, rebinds `keyword` while its own
    /// meaning depends on `keyword`.
    pub(crate) fn keyword_defined_in_use(keyword: Symbol, form: Value, location: Location) -> Self {
        Self::new(
            "keyword defined where it is in use",
            [Value::Symbol(keyword), form],
        )
        .traced(vec![location])
    }

    /// A `syntax-error` form, at `location`, was expanded with `message`
    /// and the data `irritants`.
    pub(crate) fn syntax_error(message: &str, irritants: Vec<Value>, location: Location) -> Self {
        Self::new(message, irritants).traced(vec![location])
    }

    /// No clause of the `cond-expand` `form`, at `location`, holds.
    pub(crate) fn no_cond_expand_clause(form: Value, location: Location) -> Self {
        Self::new("no matching cond-expand clause", [form]).traced(vec![location])
    }

    /// The file `filename`, which the `include` at `location` names, could
    /// not be supplied, for the `reason` the include resolver gave.
    pub(crate) fn include_failed(filename: Value, reason: Value, location: Location) -> Self {
        Self::new("cannot include", [filename, reason]).traced(vec![location])
    }

    /// The variable `name`, which a body defines, is referenced or assigned
    /// before its definition has run.
    pub(crate) fn unassigned_variable(name: Symbol) -> Self {
        Self::new("unassigned variable", [Value::Symbol(name)])
    }

    pub(crate) fn unbound_variable(name: Symbol) -> Self {
        Self::new("unbound variable", [Value::Symbol(name)])
    }

    pub(crate) fn not_a_procedure(value: Value) -> Self {
        Self::new("not a procedure", [value])
    }

    pub(crate) fn not_a_pair(value: Value) -> Self {
        Self::new("not a pair", [value])
    }

    /// A walk of `list` that needs its end reached a tail that is neither a
    /// pair nor the empty list.
    pub(crate) fn not_a_list(list: Value) -> Self {
        Self::new("not a list", [list])
    }

    /// A walk of `list` that needs its end found `list` circular.
    pub(crate) fn circular_list(list: Value) -> Self {
        Self::new("circular list", [list])
    }

    /// A walk of `alist` reached its element `entry`, which is no pair.
    pub(crate) fn not_an_alist(alist: Value, entry: Value) -> Self {
        Self::new("not an association list", [alist, entry])
    }

    /// `object` has no element or tail at `index`.
    pub(crate) fn index_out_of_range(index: Value, object: Value) -> Self {
        Self::new("index out of range", [index, object])
    }

    /// `value` is a literal constant, which a program must not change.
    pub(crate) fn immutable_object(value: Value) -> Self {
        Self::new("immutable object", [value])
    }

    pub(crate) fn not_an_exact_nonnegative_integer(value: Value) -> Self {
        Self::new("not an exact non-negative integer", [value])
    }

    pub(crate) fn not_a_number(value: Value) -> Self {
        Self::new("not a number", [value])
    }

    pub(crate) fn not_an_integer(value: Value) -> Self {
        Self::new("not an integer", [value])
    }

    /// `value` is a number but no rational: an infinity or a NaN.
    pub(crate) fn not_a_rational(value: Value) -> Self {
        Self::new("not a rational number", [value])
    }

    pub(crate) fn not_a_character(value: Value) -> Self {
        Self::new("not a character", [value])
    }

    /// `value` was given where a Unicode scalar value is due: an exact
    /// integer in 0..=#xD7FF or #xE000..=#x10FFFF.
    pub(crate) fn not_a_scalar_value(value: Value) -> Self {
        Self::new("not a Unicode scalar value", [value])
    }

    pub(crate) fn not_a_string(value: Value) -> Self {
        Self::new("not a string", [value])
    }

    pub(crate) fn not_a_vector(value: Value) -> Self {
        Self::new("not a vector", [value])
    }

    pub(crate) fn not_a_bytevector(value: Value) -> Self {
        Self::new("not a bytevector", [value])
    }

    /// `value` was given where a byte is due: an exact integer in 0..=255.
    pub(crate) fn not_a_byte(value: Value) -> Self {
        Self::new("not a byte", [value])
    }

    /// The bytes of `bytevector` that were to be decoded are no UTF-8.
    pub(crate) fn invalid_utf8(bytevector: Value) -> Self {
        Self::new("invalid UTF-8", [bytevector])
    }

    /// The storage a procedure asked for cannot be had. `size` is the
    /// argument that set the request's size, when one argument did.
    pub(crate) fn out_of_memory(size: Option<Value>) -> Self {
        Self::new("out of memory", Vec::from_iter(size))
    }

    /// `value` was given where a record of `record_type` is due.
    pub(crate) fn not_a_record_of(value: Value, record_type: Value) -> Self {
        Self::new("not a record of the type", [value, record_type])
    }

    pub(crate) fn not_a_symbol(value: Value) -> Self {
        Self::new("not a symbol", [value])
    }

    pub(crate) fn not_a_boolean(value: Value) -> Self {
        Self::new("not a boolean", [value])
    }

    /// `value` was given as a radix, which is an exact 2, 8, 10 or 16.
    pub(crate) fn invalid_radix(value: Value) -> Self {
        Self::new("invalid radix", [value])
    }

    /// The zero `base` was raised to `exponent`, which is neither zero nor
    /// positive.
    pub(crate) fn undefined_power(base: Value, exponent: Value) -> Self {
        Self::new("undefined power of zero", [base, exponent])
    }

    /// An exact operation on `operands` has an integer result that does not
    /// fit a fixnum.
    pub(crate) fn exact_overflow(operands: &[Value]) -> Self {
        Self::new("exact integer overflow", operands)
    }

    /// `dividend` was divided by the zero `divisor`.
    pub(crate) fn division_by_zero(dividend: Value, divisor: Value) -> Self {
        Self::new("division by zero", [dividend, divisor])
    }

    /// The denominator of the flonum `value` is a power of two past the
    /// largest flonum.
    pub(crate) fn no_finite_denominator(value: Value) -> Self {
        Self::new("denominator not representable", [value])
    }

    /// The inexact `value` has no exact number equal to it.
    pub(crate) fn no_exact_representation(value: Value) -> Self {
        Self::new("no exact representation", [value])
    }

    /// `count` arguments or values were matched against `matched`, which
    /// does not take that many: a procedure called with them, or the
    /// ⟨formals⟩ of a `define-values`, `let-values` or `let*-values` they
    /// were delivered to, as a datum.
    pub(crate) fn wrong_number_of_arguments(matched: Value, count: usize) -> Self {
        Self::new("wrong number of arguments", [matched, Value::count(count)])
    }

    /// No clause of the `case-lambda` `procedure` accepts `count`
    /// arguments.
    pub(crate) fn no_matching_clause(procedure: Value, count: usize) -> Self {
        Self::new(
            "no matching case-lambda clause",
            [procedure, Value::count(count)],
        )
    }

    /// `count` values, which is not one, were delivered to a continuation
    /// that takes one value.
    pub(crate) fn wrong_number_of_values(count: usize) -> Self {
        Self::new("wrong number of values", [Value::count(count)])
    }

    /// An exception handler returned from a `raise` of `object`, which
    /// the handler was called with.
    pub(crate) fn handler_returned(object: Value) -> Self {
        Self::new("exception handler returned", [object])
    }

    /// The escape procedure `procedure` was called while its continuation is
    /// inactive: the `call-with-current-continuation` that made it returned,
    /// or lies in an extent that an escape, a raise on its way to a guard or
    /// a raise no handler took is leaving.
    pub(crate) fn inactive_continuation(procedure: Value) -> Self {
        Self::new("inactive continuation", [procedure])
    }

    /// No handler took the raise of `object`, which is no error object.
    pub(crate) fn uncaught(object: Value) -> Self {
        Self::new("uncaught exception", [object])
    }

    pub(crate) fn not_an_error_object(value: Value) -> Self {
        Self::new("not an error object", [value])
    }

    /// A `delay-force` expression's value, `value`, is no promise.
    pub(crate) fn not_a_promise(value: Value) -> Self {
        Self::new("not a promise", [value])
    }

    /// A `parameterize` binds `value`, which is no parameter object.
    pub(crate) fn not_a_parameter(value: Value) -> Self {
        Self::new("not a parameter", [value])
    }

    /// A call would make more than `limit` frames active.
    pub(crate) fn recursion_limit_exceeded(limit: usize) -> Self {
        Self::new("recursion limit exceeded", [Value::count(limit)])
    }

    /// This error, which has no backtrace yet, with `backtrace`.
    pub(crate) fn traced(mut self, backtrace: Vec<Location>) -> Self {
        debug_assert!(self.backtrace.is_empty(), "an error is traced once");
        self.backtrace = backtrace;
        self
    }
}
