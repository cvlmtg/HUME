//! The error evaluation returns to the embedder.
//!
//! Every message the compiler and the VM raise is built by one constructor
//! here, so no message text or irritant shape is written twice.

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

    /// One entry per frame that was active, innermost first.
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

    /// `procedure` was called with `count` arguments it does not accept.
    pub(crate) fn wrong_number_of_arguments(procedure: Value, count: usize) -> Self {
        Self::new("wrong number of arguments", [procedure, fixnum(count)])
    }

    /// No clause of the `case-lambda` `procedure` accepts `count`
    /// arguments.
    pub(crate) fn no_matching_clause(procedure: Value, count: usize) -> Self {
        Self::new("no matching case-lambda clause", [procedure, fixnum(count)])
    }

    /// A call would make more than `limit` frames active.
    pub(crate) fn recursion_limit_exceeded(limit: usize) -> Self {
        Self::new("recursion limit exceeded", [fixnum(limit)])
    }

    /// This error, which has no backtrace yet, with `backtrace`.
    pub(crate) fn traced(mut self, backtrace: Vec<Location>) -> Self {
        debug_assert!(self.backtrace.is_empty(), "an error is traced once");
        self.backtrace = backtrace;
        self
    }
}

/// `count` as a Scheme integer.
fn fixnum(count: usize) -> Value {
    Value::Fixnum(i64::try_from(count).expect("a count fits an i64"))
}
