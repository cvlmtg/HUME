//! Reading and compiling one datum, and what the compiler makes of it.

use std::ops::Range;
use std::rc::Rc;

use super::SOURCE_NAME;
use crate::code::{
    Arithmetic, BinaryOp, Clause, Clauses, Code, FormalsShape, InlineOp, Instr, NumericOp,
    TernaryOp, UnaryOp, Unit,
};
use crate::compiler::{Origin, compile};
use crate::error::{Error, Location, Source, Span};
use crate::heap::{ClosureHandle, EnvironmentHandle, Heap};
use crate::library::{Found, Library, LibraryName};
use crate::reader::{Reader, SpanTable};
use crate::toplevel::TopLevel;
use crate::value::Value;

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap`, and returns the datum with its spans.
pub(crate) fn read_sole(source: &str, heap: &mut Heap) -> (Value, SpanTable) {
    let mut reader = Reader::new(source);
    let read = reader
        .read(heap)
        .unwrap_or_else(|error| panic!("{source:?} does not read: {error:?}"))
        .unwrap_or_else(|| panic!("{source:?} holds no datum"));
    assert!(
        matches!(reader.read(heap), Ok(None)),
        "{source:?} holds more than one datum"
    );
    read
}

/// A fresh heap, with the top-level state built in it.
pub(crate) fn top_level() -> (Heap, TopLevel) {
    let mut heap = Heap::default();
    let top = TopLevel::new(&mut heap, None);
    (heap, top)
}

/// The standard library `source` names, found in `top`.
pub(crate) fn library<'t>(heap: &mut Heap, top: &'t mut TopLevel, source: &str) -> &'t Library {
    let (datum, _) = read_sole(source, heap);
    let name = LibraryName::parse(heap, datum).expect("a library name");
    match top.find_library(heap, &name) {
        Ok(Found::Library(library)) => library,
        Ok(Found::Source { .. }) => panic!("{source} is no standard library"),
        Err(error) => panic!("{source}: {error:?}"),
    }
}

/// The outcome of compiling the one datum of a source.
pub(crate) struct Compilation {
    pub(crate) datum: Value,
    pub(crate) result: Result<ClosureHandle, Error>,
    /// The span lookups compiling made.
    pub(crate) lookups: usize,
}

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap`, and compiles the datum under [`SOURCE_NAME`] in
/// `top`'s interaction environment.
pub(crate) fn compile_source(source: &str, heap: &mut Heap, top: &mut TopLevel) -> Compilation {
    let environment = top.interaction();
    compile_source_in(source, heap, top, environment)
}

/// As [`compile_source`], in `environment`.
pub(crate) fn compile_source_in(
    source: &str,
    heap: &mut Heap,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
) -> Compilation {
    let (datum, spans) = read_sole(source, heap);
    let result = compile(
        heap,
        datum,
        Origin::Text {
            spans: &spans,
            source: &Source::new(SOURCE_NAME, source),
        },
        top,
        environment,
    );
    Compilation {
        datum,
        result,
        lookups: spans.stats.lookups.get(),
    }
}

/// The procedure `source`'s one datum compiles to, as [`compile_source`]
/// compiles it. Panics when it does not compile.
pub(crate) fn compile_form(source: &str, heap: &mut Heap, top: &mut TopLevel) -> ClosureHandle {
    compile_source(source, heap, top)
        .result
        .unwrap_or_else(|error| panic!("{source:?} does not compile: {error:?}"))
}

/// The unit the form `form` compiled from runs.
pub(crate) fn unit_of(heap: &Heap, form: ClosureHandle) -> Rc<Unit> {
    Rc::clone(&heap.closure(form).code.unit)
}

/// A top-level form's unit: one code that takes no arguments and runs
/// `instructions` in a frame of `registers` registers.
pub(crate) fn form_unit(
    constants: Vec<Value>,
    instructions: Vec<Instr>,
    registers: u32,
    spans: Vec<(u32, Span)>,
) -> Rc<Unit> {
    Rc::new(Unit::new(
        Source::new(SOURCE_NAME, ""),
        constants,
        Vec::new(),
        vec![Code {
            clauses: Clauses::Lambda(Clause {
                shape: FormalsShape::NONE,
                entry: 0,
                cells: 0,
            }),
            captures: Vec::new(),
            name: None,
            instructions,
            registers,
            spans,
        }],
    ))
}

/// The op `instr` computes, when it computes one: in a register, or to
/// choose where a jump goes.
pub(crate) fn computed_op(instr: Instr) -> Option<InlineOp> {
    let numeric = |op| InlineOp::Binary(BinaryOp::Numeric(op));
    Some(match instr {
        Instr::Add { .. } | Instr::AddI { .. } => numeric(NumericOp::Arithmetic(Arithmetic::Add)),
        Instr::Subtract { .. } | Instr::SubtractI { .. } => {
            numeric(NumericOp::Arithmetic(Arithmetic::Subtract))
        }
        Instr::Multiply { .. } => numeric(NumericOp::Arithmetic(Arithmetic::Multiply)),
        Instr::Compare { relation, .. }
        | Instr::CompareI { relation, .. }
        | Instr::JumpUnless { relation, .. }
        | Instr::JumpUnlessI { relation, .. } => numeric(NumericOp::Compare(relation)),
        Instr::Eq { .. } | Instr::JumpUnlessEq { .. } => InlineOp::Binary(BinaryOp::Eq),
        Instr::Cons { .. } => InlineOp::Binary(BinaryOp::Cons),
        Instr::Car { .. } => InlineOp::Unary(UnaryOp::Car),
        Instr::Cdr { .. } => InlineOp::Unary(UnaryOp::Cdr),
        Instr::IsNull { .. } | Instr::JumpUnlessNull { .. } => InlineOp::Unary(UnaryOp::IsNull),
        Instr::IsPair { .. } | Instr::JumpUnlessPair { .. } => InlineOp::Unary(UnaryOp::IsPair),
        Instr::Not { .. } => InlineOp::Unary(UnaryOp::Not),
        Instr::VectorLength { .. } => InlineOp::Unary(UnaryOp::VectorLength),
        Instr::StringLength { .. } => InlineOp::Unary(UnaryOp::StringLength),
        Instr::VectorRef { .. } => InlineOp::Binary(BinaryOp::VectorRef),
        Instr::StringRef { .. } => InlineOp::Binary(BinaryOp::StringRef),
        Instr::VectorSet { .. } => InlineOp::Ternary(TernaryOp::VectorSet),
        Instr::CharIs { class, .. } => InlineOp::Unary(UnaryOp::CharIs(class)),
        Instr::CompareChars { relation, .. }
        | Instr::JumpUnlessChars { relation, .. }
        | Instr::JumpUnlessCharsI { relation, .. } => {
            InlineOp::Binary(BinaryOp::CompareChars(relation))
        }
        _ => return None,
    })
}

/// The backtrace entry at `span` of [`SOURCE_NAME`].
pub(crate) fn at(span: Option<Range<usize>>) -> Location {
    Location::new(Source::new(SOURCE_NAME, ""), span)
}

/// The byte range of `part`, which occurs once in `source`.
pub(crate) fn span_of(source: &str, part: &str) -> Range<usize> {
    let start = source.find(part).expect("the part is in the source");
    assert_eq!(source.rfind(part), Some(start), "{part:?} occurs once");
    start..start + part.len()
}
