//! The error evaluation returns to the embedder.
//!
//! Every message the compiler, the VM and the builtin procedures raise is
//! built by one constructor here, so no message text or irritant shape is
//! written twice.

use std::mem;
use std::ops::Range;
use std::rc::Rc;

use crate::heap::OutOfMemory;
use crate::host::Capability;
use crate::reader::{ReadError, ReadErrorKind};
use crate::symbol::Symbol;
use crate::value::Value;

/// An error that stopped evaluation: a message, the values it is about, and
/// where it was raised.
///
/// The irritants are not rooted. An embedder that keeps one across a later
/// evaluation roots it first, with [`Fresh::root`](crate::Fresh::root). The type has no text form of its own, since
/// printing an irritant needs the heap it lives in.
#[derive(Debug)]
pub struct Error(Box<Details>);

/// What an [`Error`] holds. It is boxed so that the `Result` every builtin
/// and op returns is no larger than the value it carries.
#[derive(Debug)]
struct Details {
    kind: ErrorKind,
    message: String,
    irritants: Vec<Value>,
    backtrace: Vec<Location>,
}

const _: () = assert!(
    mem::size_of::<Result<Value, Error>>() == mem::size_of::<Value>(),
    "a result keeps the size of its value"
);

/// What made an [`Error`], which tells the errors apart without their
/// message. An error object a handler receives for the error keeps its
/// kind, which `read-error?` and `file-error?` test, and an error object
/// no handler takes ends the run with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Every error that is neither of the others: a call of `error`, a
    /// wrong argument, an unbound variable, a malformed form, an unknown
    /// library, and so on.
    Other,
    /// Text that was read is malformed in the way the kind tells: source
    /// being evaluated, a file `load`, `include` or a library import reads,
    /// or the input of a call of `read`.
    Read(ReadErrorKind),
    /// A file could not be opened or deleted, the include resolver could
    /// not supply the file a `load` or an `include` names, or an embedder's
    /// native raised an [`Error::file`].
    File,
}

/// How a run of [`Interpreter::eval`](crate::Interpreter::eval),
/// [`Interpreter::run_program`](crate::Interpreter::run_program) or
/// [`Interpreter::call`](crate::Interpreter::call) ended without a value.
#[derive(Debug)]
pub enum Halt {
    /// A call of `exit` or `emergency-exit` ended it with this status.
    Exit(ExitStatus),
    /// An error stopped it.
    Error(Error),
    /// An [`Interrupter`](crate::Interrupter) stopped it.
    Interrupted,
}

/// Storage of a size no single argument sets cannot be had.
impl From<OutOfMemory> for Error {
    fn from(OutOfMemory: OutOfMemory) -> Self {
        Self::out_of_memory(None)
    }
}

impl From<Error> for Halt {
    fn from(error: Error) -> Self {
        Self::Error(error)
    }
}

/// How the program that called `exit` or `emergency-exit` asked its
/// embedder to end the process. The crate never ends the process itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    /// The call had no argument or `#t`.
    Success,
    /// The argument was `#f`, or an object that is neither a boolean nor an
    /// exact integer.
    Failure,
    /// The argument was an exact integer.
    Code(i64),
}

/// A text an evaluation read code from: the name it was given, which
/// backtraces give, and the text itself.
#[derive(Debug)]
pub(crate) struct Source {
    name: Box<str>,
    text: Box<str>,
}

impl Source {
    pub(crate) fn new(name: impl Into<Box<str>>, text: impl Into<Box<str>>) -> Rc<Self> {
        Rc::new(Self {
            name: name.into(),
            text: text.into(),
        })
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

/// One entry of a backtrace: the source an evaluation read the code from,
/// and the byte range of it the frame was running. Two locations are equal
/// when they name one source name and one range.
#[derive(Debug, Clone)]
pub struct Location {
    source: Rc<Source>,
    /// `None` for a top-level form that is an atom, which the reader gives
    /// no span, and for a datum handed to `eval`, which has no text.
    span: Option<Range<usize>>,
}

/// Where a location's range starts in its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position<'a> {
    /// The line, from 1. A line ends at a ⟨line ending⟩ of R7RS §7.1.1: a
    /// line feed, a carriage return and a line feed, or a lone carriage
    /// return.
    pub line: usize,
    /// The column, from 1, in characters.
    pub column: usize,
    /// The text of the line, without its line ending.
    pub line_text: &'a str,
}

impl PartialEq for Location {
    fn eq(&self, other: &Self) -> bool {
        self.source.name == other.source.name && self.span == other.span
    }
}

impl Eq for Location {}

/// A byte range of the source `source`.
#[derive(Debug, Clone)]
pub(crate) struct Span {
    pub(crate) source: Rc<Source>,
    pub(crate) range: Range<usize>,
}

impl Location {
    pub(crate) fn new(source: Rc<Source>, span: Option<Range<usize>>) -> Self {
        Self { source, span }
    }

    /// The location of `span`, or of no span in `source` when there is
    /// none.
    pub(crate) fn within(source: &Rc<Source>, span: Option<&Span>) -> Self {
        match span {
            Some(span) => Self::new(Rc::clone(&span.source), Some(span.range.clone())),
            None => Self::new(Rc::clone(source), None),
        }
    }

    /// The name the source was given: the one an evaluation was given, or
    /// the one the include, load or library resolver gave the file.
    pub fn source_name(&self) -> &str {
        self.source.name()
    }

    /// The byte range of the source, if the location has one.
    pub fn span(&self) -> Option<Range<usize>> {
        self.span.clone()
    }

    /// Where the range starts in the source, if the location has one.
    pub fn position(&self) -> Option<Position<'_>> {
        let start = self.span.as_ref()?.start;
        let text = self.source.text();
        let before = &text[..start];
        let is_break = |c: char| c == '\n' || c == '\r';
        let line_start = before.rfind(is_break).map_or(0, |at| at + 1);
        let line_end = text[start..]
            .find(is_break)
            .map_or(text.len(), |at| start + at);
        let breaks = before.matches(is_break).count() - before.matches("\r\n").count();
        Some(Position {
            line: 1 + breaks,
            column: 1 + text[line_start..start].chars().count(),
            line_text: &text[line_start..line_end],
        })
    }
}

impl Error {
    /// An error with no backtrace yet, which the VM fills when the error
    /// leaves it.
    pub fn new(message: impl Into<String>, irritants: impl Into<Vec<Value>>) -> Self {
        Self(Box::new(Details {
            kind: ErrorKind::Other,
            message: message.into(),
            irritants: irritants.into(),
            backtrace: Vec::new(),
        }))
    }

    /// An error of [`ErrorKind::File`], which `file-error?` holds for: what
    /// a native raises when a file or a directory fails it.
    pub fn file(message: impl Into<String>, irritants: impl Into<Vec<Value>>) -> Self {
        Self::new(message, irritants).of_kind(ErrorKind::File)
    }

    /// This error, made by `kind`.
    pub(crate) fn of_kind(mut self, kind: ErrorKind) -> Self {
        self.0.kind = kind;
        self
    }

    pub fn kind(&self) -> ErrorKind {
        self.0.kind
    }

    pub fn message(&self) -> &str {
        &self.0.message
    }

    pub fn irritants(&self) -> &[Value] {
        &self.0.irritants
    }

    /// The kind, the message and the irritants, for the error object that
    /// takes the error's place.
    pub(crate) fn into_parts(self) -> (ErrorKind, String, Vec<Value>) {
        let Details {
            kind,
            message,
            irritants,
            ..
        } = *self.0;
        (kind, message, irritants)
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
    /// progress, or no expression made it. An import declaration has an
    /// entry at the import set it was importing, or at the declaration when
    /// the declaration is not well formed or the reader gave the set no
    /// span, and a library being loaded at its declaration or body form in
    /// progress. An error in reading or compiling source that `eval`,
    /// `load` or a library import reads or compiles has the entries of its
    /// own first, at its offset in the text or at its form, ahead of the
    /// frames'. The error [`Heap::error_of`](crate::Heap::error_of) reads
    /// from an error object a handler took has the entries of the frames
    /// above that handler's frame alone, and an error object raised again
    /// with no handler has those entries ahead of the frames'.
    pub fn backtrace(&self) -> &[Location] {
        &self.0.backtrace
    }

    /// `error` as the reader reports it, with no backtrace yet: the error of
    /// a read that a procedure raises.
    pub(crate) fn read_error(error: ReadError) -> Self {
        Self::new(error.kind.to_string(), []).of_kind(ErrorKind::Read(error.kind))
    }

    /// `error` read from the source named `source`, located at its offset.
    pub(crate) fn read(error: ReadError, source: &Rc<Source>) -> Self {
        let location = Location::new(Rc::clone(source), Some(error.offset..error.offset));
        Self::read_error(error).at(location)
    }

    /// `form`, at `location`, is not a well-formed use of `keyword`.
    pub(crate) fn malformed(keyword: &str, form: Value, location: Location) -> Self {
        Self::malformed_use(keyword, form).at(location)
    }

    /// `form` is not a well-formed use of `keyword`.
    fn malformed_use(keyword: &str, form: Value) -> Self {
        Self::new(format!("malformed {keyword}"), [form])
    }

    /// The definition `form`, at `location`, is not at the top level.
    pub(crate) fn definition_not_allowed(form: Value, location: Location) -> Self {
        Self::new("definition not allowed here", [form]).at(location)
    }

    /// `variable` is bound twice by `form`, at `location`.
    pub(crate) fn duplicate_variable(variable: Symbol, form: Value, location: Location) -> Self {
        Self::new("duplicate variable", [Value::Symbol(variable), form]).at(location)
    }

    /// `keyword`, at `location`, stands where a variable is expected.
    pub(crate) fn keyword_as_variable(keyword: Symbol, location: Location) -> Self {
        Self::new("keyword used as a variable", [Value::Symbol(keyword)]).at(location)
    }

    /// The `set!` or the definition at `location` of `identifier`, which is
    /// bound to an import.
    pub(crate) fn immutable_binding(identifier: Symbol, location: Location) -> Self {
        Self::new("immutable binding", [Value::Symbol(identifier)]).at(location)
    }

    /// The definition at `location` of `identifier`, which is bound to an
    /// import that procedures compiled before it read where a definition
    /// cannot reach.
    pub(crate) fn import_defined_after_use(identifier: Symbol, location: Location) -> Self {
        Self::new(
            "imported binding defined after its use",
            [Value::Symbol(identifier)],
        )
        .at(location)
    }

    /// The definition at `location` of `identifier`, in an environment that
    /// accepts none.
    pub(crate) fn immutable_environment(identifier: Symbol, location: Location) -> Self {
        Self::new("immutable environment", [Value::Symbol(identifier)]).at(location)
    }

    /// `value` is passed where an environment is expected.
    pub(crate) fn not_an_environment(value: Value) -> Self {
        Self::new("not an environment", [value])
    }

    /// `form`, an import declaration or an import set, is not well formed.
    pub(crate) fn malformed_import(form: Value) -> Self {
        Self::malformed_use("import", form)
    }

    /// `identifier`, which an `only`, `except` or `rename` lists, is not a
    /// name of `set`, the import set it modifies.
    pub(crate) fn identifier_not_in_import_set(identifier: Symbol, set: Value) -> Self {
        Self::new(
            "identifier not in import set",
            [Value::Symbol(identifier), set],
        )
    }

    /// An import binds `name` to two different bindings.
    pub(crate) fn identifier_imported_twice(name: Symbol) -> Self {
        Self::new("identifier imported twice", [Value::Symbol(name)])
    }

    /// An import binds `name`, which a definition or a reference of the
    /// environment bound before it.
    pub(crate) fn identifier_used_before_import(name: Symbol) -> Self {
        Self::new("identifier used before its import", [Value::Symbol(name)])
    }

    /// The import declaration `form`, at `location`, follows a form of its
    /// program that is none.
    pub(crate) fn import_declaration_after_start(form: Value, location: Location) -> Self {
        Self::new("import declaration after the start of a program", [form]).at(location)
    }

    /// The form at `location`, the first that is no import declaration, is
    /// in a program that has none before it.
    pub(crate) fn program_has_no_import_declaration(location: Location) -> Self {
        Self::new("program has no import declaration", []).at(location)
    }

    /// No library is named `name`, for `reason` when the library resolver
    /// gave one.
    pub(crate) fn unknown_library(name: Value, reason: Option<Value>) -> Self {
        let mut irritants = vec![name];
        irritants.extend(reason);
        Self::new("unknown library", irritants)
    }

    /// The source the library resolver supplied for the library `name` is
    /// not one `define-library` of that name.
    pub(crate) fn library_source_does_not_define(name: Value) -> Self {
        Self::new("library source does not define it", [name])
    }

    /// The library `name` is imported while it loads.
    pub(crate) fn library_imports_itself(name: Value) -> Self {
        Self::new("library imports itself", [name])
    }

    /// `form`, a `define-library` form or one of its declarations, is not
    /// well formed.
    pub(crate) fn malformed_define_library(form: Value) -> Self {
        Self::malformed_use("define-library", form)
    }

    /// The library `library` exports `identifier`, which it neither defines
    /// nor imports.
    pub(crate) fn exported_identifier_not_defined(identifier: Symbol, library: Value) -> Self {
        Self::new(
            "exported identifier not defined",
            [Value::Symbol(identifier), library],
        )
    }

    /// A library exports two different bindings under the name `name`.
    pub(crate) fn identifier_exported_twice(name: Symbol) -> Self {
        Self::new("identifier exported twice", [Value::Symbol(name)])
    }

    /// The definition `form`, at `location`, rebinds `keyword` while its own
    /// meaning depends on `keyword`.
    pub(crate) fn keyword_defined_in_use(keyword: Symbol, form: Value, location: Location) -> Self {
        Self::new(
            "keyword defined where it is in use",
            [Value::Symbol(keyword), form],
        )
        .at(location)
    }

    /// A `syntax-error` form, at `location`, was expanded with `message`
    /// and the data `irritants`.
    pub(crate) fn syntax_error(message: &str, irritants: Vec<Value>, location: Location) -> Self {
        Self::new(message, irritants).at(location)
    }

    /// An interaction environment was asked of a heap no interpreter
    /// built, which holds no standard environment to import.
    pub(crate) fn heap_without_interpreter() -> Self {
        Self::new("the heap belongs to no interpreter", [])
    }

    /// No clause of the `cond-expand` `form` holds.
    pub(crate) fn no_cond_expand_clause(form: Value) -> Self {
        Self::new("no matching cond-expand clause", [form])
    }

    /// The file `filename`, which an `include` names, could not be
    /// supplied, for the `reason` the include resolver gave. An `include`
    /// reads its files "as if by repeated applications of read" (R7RS
    /// §4.1.7), and `file-error?` holds for an object raised "by the
    /// inability to open an input or output port on a file" (§6.11).
    pub(crate) fn include_failed(filename: Value, reason: Value) -> Self {
        Self::new("cannot include", [filename, reason]).of_kind(ErrorKind::File)
    }

    /// The file `filename`, which an `include` names, is one the include is
    /// already reading, as `reason` says. That file opens, so this is no
    /// file error.
    pub(crate) fn include_of_itself(filename: Value, reason: Value) -> Self {
        Self::new("cannot include", [filename, reason])
    }

    /// The file `filename`, which `load` was given, could not be supplied,
    /// for the `reason` the include resolver gave.
    pub(crate) fn load_failed(filename: Value, reason: Value) -> Self {
        Self::new("cannot load", [filename, reason]).of_kind(ErrorKind::File)
    }

    /// `version` is passed to `scheme-report-environment` or
    /// `null-environment`, which accept only 5.
    pub(crate) fn unsupported_report_version(version: Value) -> Self {
        Self::new("unsupported report version", [version])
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

    /// `map!` reached the end of `shorter`, a list after `first`, while
    /// `first` still had a pair.
    pub(crate) fn list_shorter_than_first(shorter: Value, first: Value) -> Self {
        Self::new("list shorter than the first list", [shorter, first])
    }

    /// A walk of `alist` reached its element `entry`, which is no pair.
    pub(crate) fn not_an_alist(alist: Value, entry: Value) -> Self {
        Self::new("not an association list", [alist, entry])
    }

    /// `object` has no element or tail at `index`.
    pub(crate) fn index_out_of_range(index: Value, object: Value) -> Self {
        Self::new("index out of range", [index, object])
    }

    /// `value` names no grammar of `string-join` and `string-split`.
    pub(crate) fn invalid_grammar(value: Value) -> Self {
        Self::new("invalid grammar", [value])
    }

    /// `string-join` or `string-split` under the strict-infix grammar was
    /// given no element, or an empty string `empty`.
    pub(crate) fn empty_strict_infix(empty: Value) -> Self {
        Self::new("empty input under the strict-infix grammar", [empty])
    }

    /// `value` is no limit of `string-split`.
    pub(crate) fn invalid_limit(value: Value) -> Self {
        Self::new("invalid limit", [value])
    }

    /// `string-segment` was given the segment length `length`, which is zero.
    pub(crate) fn zero_segment_length(length: Value) -> Self {
        Self::new("zero segment length", [length])
    }

    /// `string-replicate` was given a `from` greater than its `to`.
    pub(crate) fn replication_reversed(from: Value, to: Value) -> Self {
        Self::new("replication range reversed", [from, to])
    }

    /// `string-replicate` was asked for characters of the empty substring
    /// of `string`.
    pub(crate) fn replication_of_empty(string: Value, from: Value, to: Value) -> Self {
        Self::new("replication of an empty substring", [string, from, to])
    }

    /// `vector-merge!` was asked to write the range of `target` that
    /// overlaps a range of `source`, a vector it reads.
    pub(crate) fn target_overlaps_source(target: Value, source: Value) -> Self {
        Self::new("target range overlaps a source range", [target, source])
    }

    /// `value` is an object `Heap::freeze` marked, such as a literal
    /// constant, which a program must not change.
    pub(crate) fn immutable_object(value: Value) -> Self {
        Self::new("immutable object", [value])
    }

    pub(crate) fn not_an_exact_nonnegative_integer(value: Value) -> Self {
        Self::new("not an exact non-negative integer", [value])
    }

    /// `value` was given where an exact integer is due.
    pub(crate) fn not_an_exact_integer(value: Value) -> Self {
        Self::new("not an exact integer", [value])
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

    /// A string procedure's callback returned `value`, which is neither a
    /// character nor a string.
    pub(crate) fn not_a_character_or_string(value: Value) -> Self {
        Self::new("not a character or string", [value])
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

    /// `value` was given where a SRFI 111 box is due.
    pub(crate) fn not_a_box(value: Value) -> Self {
        Self::new("not a box", [value])
    }

    pub(crate) fn not_a_bytevector(value: Value) -> Self {
        Self::new("not a bytevector", [value])
    }

    /// `value` was given where a byte is due: an exact integer in 0..=255.
    pub(crate) fn not_a_byte(value: Value) -> Self {
        Self::new("not a byte", [value])
    }

    /// The bytes of `value` that were to be decoded are no UTF-8: a
    /// bytevector, or a port whose stream delivered them.
    pub(crate) fn invalid_utf8(value: Value) -> Self {
        Self::new("invalid UTF-8", [value])
    }

    /// `value` was given where `what` is due: a port, or a port of one
    /// direction, content and kind.
    pub(crate) fn not_port(what: &'static str, value: Value) -> Self {
        Self::new(format!("not {what}"), [value])
    }

    /// `port` is closed, and the call needs it open.
    pub(crate) fn port_closed(port: Value) -> Self {
        Self::new("port closed", [port])
    }

    /// The interpreter has no host `capability` to answer a call that needs
    /// one: a stream, the clock, the command line or the environment.
    pub(crate) fn no_host(capability: Capability) -> Self {
        Self::new(format!("no host {capability}"), [])
    }

    /// The stream behind `port` failed with `reason`, a string of the I/O
    /// error's text.
    pub(crate) fn stream_failed(port: Value, reason: Value) -> Self {
        Self::new("stream failed", [port, reason])
    }

    /// The file `filename` could not be opened, for `reason`, a string of the
    /// I/O error's text.
    pub(crate) fn open_failed(filename: Value, reason: Value) -> Self {
        Self::new("cannot open file", [filename, reason]).of_kind(ErrorKind::File)
    }

    /// The file `filename` could not be deleted, for `reason`, as
    /// [`Error::open_failed`].
    pub(crate) fn delete_failed(filename: Value, reason: Value) -> Self {
        Self::new("cannot delete file", [filename, reason]).of_kind(ErrorKind::File)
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

    pub(crate) fn not_a_keyword(value: Value) -> Self {
        Self::new("not a keyword object", [value])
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

    /// A call of `procedure` gave the keyword object `keyword` as its last
    /// argument, where a named formal takes the argument after it.
    pub(crate) fn keyword_argument_without_value(procedure: Value, keyword: Value) -> Self {
        Self::new("keyword argument without a value", [procedure, keyword])
    }

    /// A call of `procedure` gave the keyword object `keyword`, which names
    /// none of its named formals.
    pub(crate) fn unknown_keyword_argument(procedure: Value, keyword: Value) -> Self {
        Self::new("unknown keyword argument", [procedure, keyword])
    }

    /// A call of `procedure` gave the keyword object `keyword` twice.
    pub(crate) fn keyword_argument_given_twice(procedure: Value, keyword: Value) -> Self {
        Self::new("keyword argument given twice", [procedure, keyword])
    }

    /// A call of `procedure` left out the keyword object `keyword` of a
    /// named formal with no default.
    pub(crate) fn missing_keyword_argument(procedure: Value, keyword: Value) -> Self {
        Self::new("missing keyword argument", [procedure, keyword])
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

    /// `value` was given where a comparator is due.
    pub(crate) fn not_a_comparator(value: Value) -> Self {
        Self::new("not a comparator", [value])
    }

    /// A NaN, `object`, was given where a comparator compares objects.
    pub(crate) fn comparator_given_nan(object: Value) -> Self {
        Self::new("comparator given a NaN", [object])
    }

    /// The type test of the comparator `comparator-check-type` was given
    /// rejects `object`.
    pub(crate) fn comparator_type_check_failed(object: Value) -> Self {
        Self::new("comparator type check failed", [object])
    }

    /// The ordering procedure of a comparator its maker gave none was called.
    pub(crate) fn comparator_not_ordered() -> Self {
        Self::new("comparator has no ordering procedure", [])
    }

    /// `comparator-register-default!` was given `comparator`, whose type
    /// test accepts every value, the booleans, numbers and other values the
    /// default comparator compares itself included.
    pub(crate) fn registered_comparator_admits_every_value(comparator: Value) -> Self {
        Self::new("comparator accepts every value", [comparator])
    }

    /// The hash function of a comparator its maker gave none was called.
    pub(crate) fn comparator_not_hashable() -> Self {
        Self::new("comparator has no hash function", [])
    }

    /// A comparator's hash function returned `value`, which is no exact
    /// non-negative integer.
    pub(crate) fn comparator_bad_hash(value: Value) -> Self {
        Self::new(
            "comparator hash is not an exact non-negative integer",
            [value],
        )
    }

    /// The length procedure of a vector comparator returned `value`, which
    /// is no exact non-negative integer.
    pub(crate) fn comparator_bad_length(value: Value) -> Self {
        Self::new(
            "comparator length is not an exact non-negative integer",
            [value],
        )
    }

    /// `x` and `y` are of a kind with no ordering.
    pub(crate) fn not_orderable(x: Value, y: Value) -> Self {
        Self::new("values have no ordering", [x, y])
    }

    /// The comparator `comparator`, which a mapping needs to order its
    /// keys, has no ordering.
    pub(crate) fn comparator_unordered(comparator: Value) -> Self {
        Self::new("comparator is not ordered", [comparator])
    }

    /// The comparator `comparator`, which a hashmap needs to hash its keys,
    /// has no hash function and an equality that implies none.
    pub(crate) fn comparator_unhashed(comparator: Value) -> Self {
        Self::new("comparator cannot hash the keys of a hashmap", [comparator])
    }

    /// The comparator `comparator`, which a set needs to hash its elements,
    /// has no hash function and an equality that implies none.
    pub(crate) fn set_comparator_unhashed(comparator: Value) -> Self {
        Self::new("comparator cannot hash the elements of a set", [comparator])
    }

    /// The comparator `comparator`, which a bag needs to hash its elements,
    /// has no hash function and an equality that implies none.
    pub(crate) fn bag_comparator_unhashed(comparator: Value) -> Self {
        Self::new("comparator cannot hash the elements of a bag", [comparator])
    }

    /// `value` was given where a mapping is due.
    pub(crate) fn not_a_mapping(value: Value) -> Self {
        Self::new("not a mapping", [value])
    }

    /// `value` was given where a hashmap is due.
    pub(crate) fn not_a_hashmap(value: Value) -> Self {
        Self::new("not a hashmap", [value])
    }

    /// `value` was given where a set is due.
    pub(crate) fn not_a_set(value: Value) -> Self {
        Self::new("not a set", [value])
    }

    /// `value` was given where a bag is due.
    pub(crate) fn not_a_bag(value: Value) -> Self {
        Self::new("not a bag", [value])
    }

    /// `mapping` was taken by a linear update, so no procedure may read it.
    pub(crate) fn mapping_spent(mapping: Value) -> Self {
        Self::new("mapping used after a linear update", [mapping])
    }

    /// `hashmap` was taken by a linear update, so no procedure may read it.
    pub(crate) fn hashmap_spent(hashmap: Value) -> Self {
        Self::new("hashmap used after a linear update", [hashmap])
    }

    /// `hashmap`, which `hashmap-pop` was given with no failure procedure,
    /// has no entry.
    pub(crate) fn hashmap_empty(hashmap: Value) -> Self {
        Self::new("hashmap is empty", [hashmap])
    }

    /// A hashmap holds no association for `key`, and the call has no
    /// failure procedure to call.
    pub(crate) fn hashmap_key_missing(key: Value) -> Self {
        Self::new("key not in hashmap", [key])
    }

    /// `mapping`, which a read of its least or greatest entry was given,
    /// has none.
    pub(crate) fn mapping_empty(mapping: Value) -> Self {
        Self::new("mapping is empty", [mapping])
    }

    /// A mapping holds no association for `key`, and the call has no
    /// failure procedure to call.
    pub(crate) fn mapping_key_missing(key: Value) -> Self {
        Self::new("key not in mapping", [key])
    }

    /// A procedure that takes two mappings was given ones of the distinct
    /// comparators `first` and `second`.
    pub(crate) fn mapping_comparators_distinct(first: Value, second: Value) -> Self {
        Self::new("mappings have distinct comparators", [first, second])
    }

    /// A procedure that takes two hashmaps was given ones of the distinct
    /// comparators `first` and `second`.
    pub(crate) fn hashmap_comparators_distinct(first: Value, second: Value) -> Self {
        Self::new("hashmaps have distinct comparators", [first, second])
    }

    /// A procedure that takes two sets was given ones of the distinct
    /// comparators `first` and `second`.
    pub(crate) fn set_comparators_distinct(first: Value, second: Value) -> Self {
        Self::new("sets have distinct comparators", [first, second])
    }

    /// A procedure that takes two bags was given ones of the distinct
    /// comparators `first` and `second`.
    pub(crate) fn bag_comparators_distinct(first: Value, second: Value) -> Self {
        Self::new("bags have distinct comparators", [first, second])
    }

    /// The arguments that alternate keys and values end with `key`, which
    /// has no value.
    pub(crate) fn key_without_value(key: Value) -> Self {
        Self::new("key without a value", [key])
    }

    /// `key` does not come after `previous` in the order of the keys of a
    /// mapping being built from keys given in order.
    pub(crate) fn keys_out_of_order(previous: Value, key: Value) -> Self {
        Self::new("keys out of order", [previous, key])
    }

    /// The `failure` or `success` procedure of a search returned other
    /// values than the ones its continuation computed: it invoked none, or
    /// invoked one outside tail position.
    pub(crate) fn search_unfinished() -> Self {
        Self::new(
            "search procedure did not return a continuation's values",
            [],
        )
    }

    /// A second continuation of one search was invoked.
    pub(crate) fn search_continuation_reused() -> Self {
        Self::new("search continuation already invoked", [])
    }

    /// A comparator's walk met `object` again inside itself.
    pub(crate) fn circular_structure(object: Value) -> Self {
        Self::new("circular structure", [object])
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

    /// The error's locations, which it keeps no more.
    pub(crate) fn take_backtrace(&mut self) -> Vec<Location> {
        mem::take(&mut self.0.backtrace)
    }

    /// This error with `location` as its outermost entry, past those it has.
    pub(crate) fn at(mut self, location: Location) -> Self {
        self.0.backtrace.push(location);
        self
    }
}
