//! Compiled code: what the compiler produces and the VM runs.

use std::cmp::Ordering;
use std::mem;
use std::rc::Rc;

use rustc_hash::FxHashSet;

use crate::builtin::{
    BinaryFn, BinaryTwoValuesFn, LeadingFn, NullaryFn, QuaternaryFn, QuinaryFn, Ranged1Fn,
    Ranged2Fn, Ranged3Fn, TernaryFn, UnaryFn, UnaryOptionalFn, UnaryTwoValuesFn, VariadicFn,
};
use crate::embedding::Bound;
use crate::error::{Error, Source, Span};
use crate::globals::GlobalSlot;
use crate::heap::{EnvironmentHandle, Heap};
use crate::lists::Path;
use crate::operation::Operation;
use crate::ports::Direction;
use crate::symbol::Symbol;
use crate::value::Value;

/// How many arguments a procedure accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arity {
    /// Exactly this many.
    Exactly(usize),
    /// This many or more.
    AtLeast(usize),
    /// From `min` to `max`, both included.
    Between { min: usize, max: usize },
}

impl Arity {
    /// Whether a call with `count` arguments is allowed.
    pub fn accepts(self, count: usize) -> bool {
        match self {
            Self::Exactly(required) => count == required,
            Self::AtLeast(required) => count >= required,
            Self::Between { min, max } => (min..=max).contains(&count),
        }
    }
}

/// A relation between two ordered values that a comparison tests. Each is
/// the set of orderings it admits, a bit for each of less, equal and
/// greater from the lowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Relation {
    Equal = 0b010,
    Less = 0b001,
    Greater = 0b100,
    LessOrEqual = 0b011,
    GreaterOrEqual = 0b110,
}

impl Relation {
    /// The relation `b` stands in to `a` when `a` stands in this one to
    /// `b`.
    pub(crate) fn mirrored(self) -> Self {
        match self {
            Self::Equal => Self::Equal,
            Self::Less => Self::Greater,
            Self::Greater => Self::Less,
            Self::LessOrEqual => Self::GreaterOrEqual,
            Self::GreaterOrEqual => Self::LessOrEqual,
        }
    }

    /// Whether two values that compare as `ordering` stand in this relation.
    pub(crate) fn admits(self, ordering: Ordering) -> bool {
        self as u8 & (1 << (ordering as i8 + 1)) != 0
    }
}

/// An operation a call of its builtin with the op's operand count compiles
/// to in place of the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InlineOp {
    Unary(UnaryOp),
    Binary(BinaryOp),
    Ternary(TernaryOp),
}

/// An op of one operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Car,
    Cdr,
    IsNull,
    IsPair,
    Not,
    VectorLength,
    StringLength,
    /// Whether a character is of the class.
    CharIs(CharClass),
    /// Whether a number stands in the relation to zero.
    Sign(Relation),
}

/// A class of characters a builtin tests for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharClass {
    Alphabetic,
    Numeric,
    Whitespace,
}

/// An op of two operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryOp {
    Numeric(NumericOp),
    Cons,
    Eq,
    VectorRef,
    StringRef,
    /// A comparison of two characters, whose builtin is variadic.
    CompareChars(Relation),
}

/// An op of three operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TernaryOp {
    VectorSet,
}

/// A numeric op, whose builtin is variadic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NumericOp {
    Arithmetic(Arithmetic),
    Compare(Relation),
}

/// An arithmetic op on two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arithmetic {
    Add,
    Subtract,
    Multiply,
}

/// A builtin the VM carries out itself where it resolves a call, since a
/// native cannot run code and returns one value.
#[derive(Clone, Copy)]
pub(crate) enum Protocol {
    /// `apply`: its last argument's elements take the place of that argument
    /// on the stack, and the call of its first argument takes the place of
    /// its own.
    Apply,
    /// A procedure that calls back for each element of its lists, strings or
    /// vectors, which runs in a frame of its own.
    Loop(Loop),
    /// `values`: its arguments take the place of its call, as the values
    /// the call delivers.
    Values,
    /// A procedure that delivers two values it computes from its arguments.
    TwoValues(TwoValues),
    /// `call-with-values`: a frame of its own calls the producer, then calls
    /// the consumer in its place with the values the producer delivers.
    CallWithValues,
    /// `with-exception-handler`: a frame of its own installs the handler
    /// for the call of the thunk, whose values are its own.
    WithExceptionHandler,
    /// A procedure that raises an object: a frame of its own calls the
    /// current exception handler with it.
    Raise(Raise),
    /// `error`: raises, as `raise` does, an error object made of its
    /// message and irritants.
    Error,
    /// `call-with-current-continuation`: a frame of its own makes an escape
    /// procedure to itself and calls its argument with it.
    CallWithCurrentContinuation,
    /// `dynamic-wind`: a frame of its own calls the before thunk, links
    /// itself as the innermost wind for the call of the thunk, then calls
    /// the after thunk and delivers the thunk's values.
    DynamicWind,
    /// `make-parameter`: with a converter, a frame of its own calls it on the
    /// initial value and makes the parameter object with what it returns.
    MakeParameter,
    /// The procedure a `parameterize` form calls: a frame of its own
    /// converts the values, links itself as the innermost bindings and
    /// calls the thunk, whose values are its own.
    Parameterize,
    /// The procedure a `guard` form calls with the selector of its clauses
    /// and its body thunk: a frame of its own installs the selector as the
    /// handler for the call of the body, whose values are its own. A raise
    /// that reaches it calls the selector, and the thunk the selector
    /// returns, if any, in that frame's place.
    Guard,
    /// `force`: a promise that is not yet forced runs in a frame of its own,
    /// which calls its thunk, and the thunk of each promise a `delay-force`
    /// chain leads to, in the same frame.
    Force,
    /// `eval`: a frame of its own compiles its first argument in its second
    /// and runs it in its place.
    Eval,
    /// `environment`: a frame of its own imports each of its arguments, an
    /// import set, into a new environment, and delivers it.
    Environment,
    /// `call-with-port`: a frame of its own calls the procedure with the
    /// port, then closes the port and delivers the procedure's values.
    CallWithPort,
    /// `call-with-input-file` or `call-with-output-file`: as
    /// `call-with-port` on the port that opening the file a name gives, in
    /// that direction, makes.
    CallWithFile(Direction),
    /// `exit` or `emergency-exit`: a frame of its own, which leaves the
    /// winds `exit` leaves, flushes the output ports and ends the run.
    Exit(Exit),
    /// A builtin of a provided library that may call a procedure back: it
    /// runs without a frame while its calls run without the VM, and in an
    /// operation frame from its first call that needs the VM.
    Operation(Operation),
}

/// A procedure that ends the evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    /// `exit`: calls the after thunk of every wind first.
    Exit,
    /// `emergency-exit`: calls none.
    Emergency,
}

/// A procedure that raises an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Raise {
    /// `raise`: a handler that returns raises a secondary exception.
    NonContinuable,
    /// `raise-continuable`: the values a handler returns are the call's.
    Continuable,
}

impl Raise {
    /// Whether a handler that returns delivers its values to the raise's
    /// continuation.
    pub(crate) fn is_continuable(self) -> bool {
        match self {
            Self::Continuable => true,
            Self::NonContinuable => false,
        }
    }
}

/// The function of a builtin that delivers two values, by its shape, which
/// says the argument count it takes.
#[derive(Clone, Copy)]
pub(crate) enum TwoValues {
    Unary(UnaryTwoValuesFn),
    Binary(BinaryTwoValuesFn),
}

/// A builtin that walks its lists, strings or vectors and calls a procedure
/// for each element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Loop {
    List(ListLoop),
    Indexed(Sequence, IndexedLoop),
}

/// A loop over lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ListLoop {
    /// `map`: the list of what each call returns, in order.
    Map,
    /// `for-each`: the calls in order, for their effects.
    ForEach,
    /// `member` with a `compare` argument: the first sublist whose car
    /// `compare` accepts.
    Member,
    /// `assoc` with a `compare` argument: the first entry whose car
    /// `compare` accepts.
    Assoc,
}

/// What an indexed loop walks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sequence {
    String,
    Vector,
}

/// A loop over strings or vectors, whose elements are read by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IndexedLoop {
    /// `string-map` and `vector-map`: the string or vector of what each call
    /// returns, in order.
    Map,
    /// `string-for-each` and `vector-for-each`: the calls in order, for their
    /// effects.
    ForEach,
}

/// The function of a builtin that a call runs without the VM, by its shape,
/// which says the argument counts it takes: it reads its arguments where
/// they lie and returns one value.
#[derive(Clone, Copy)]
pub(crate) enum Direct {
    Nullary(NullaryFn),
    Unary(UnaryFn),
    Binary(BinaryFn),
    Ternary(TernaryFn),
    Quaternary(QuaternaryFn),
    Quinary(QuinaryFn),
    /// One argument and an optional second.
    UnaryOptional(UnaryOptionalFn),
    /// One, two or three arguments, then the optional `start` and `end` of
    /// a range of the elements of one of them.
    Ranged1(Ranged1Fn),
    Ranged2(Ranged2Fn),
    Ranged3(Ranged3Fn),
    /// One or more arguments: the first, and the rest.
    Leading(LeadingFn),
    /// Two or more arguments, which the function compares in turn.
    Chained(VariadicFn),
    /// Any number of arguments.
    Rest(VariadicFn),
    /// From `min` to `max` arguments, inclusive.
    Between {
        min: u8,
        max: u8,
        function: VariadicFn,
    },
    /// The builtin of an op: of a numeric op, any count the op admits, and
    /// of any other op its operand count.
    Op(InlineOp),
    /// A composition of `car` and `cdr` steps.
    Cxr(Path),
}

const _: () = assert!(
    mem::size_of::<Direct>() == 16,
    "a builtin's function is a function pointer or a small op"
);

/// A closure a native runs, which keeps what it answers from, by the
/// arguments it takes.
pub(crate) enum Closed {
    /// A builtin of no arguments.
    Nullary(NullaryClosure),
    /// A builtin of one argument.
    Unary(UnaryClosure),
    /// A builtin that returns an environment the interpreter made, which
    /// the collector marks with the native.
    Environment(EnvironmentFn),
}

/// The closure of a builtin of no arguments.
pub(crate) type NullaryClosure = Box<dyn Fn(&mut Heap) -> Result<Value, Error>>;

/// The closure of a builtin of one argument.
pub(crate) type UnaryClosure = Box<dyn Fn(&mut Heap, Value) -> Result<Value, Error>>;

/// A builtin that returns an environment.
#[derive(Clone, Copy)]
pub(crate) enum EnvironmentFn {
    /// `interaction-environment`, of no arguments.
    Interaction(EnvironmentHandle),
    /// `scheme-report-environment` or `null-environment`, of the version of
    /// the report, which must be the one it supports.
    Report(EnvironmentHandle, Report),
}

impl EnvironmentFn {
    pub(crate) fn environment(self) -> EnvironmentHandle {
        match self {
            Self::Interaction(environment) | Self::Report(environment, _) => environment,
        }
    }
}

/// What a report environment binds.
#[derive(Clone, Copy)]
pub(crate) enum Report {
    /// Every name `(scheme r5rs)` exports: `scheme-report-environment`'s.
    Full,
    /// The syntax of those names alone: `null-environment`'s.
    Null,
}

/// A call [`Instr::CallDirect`] makes: what it runs, with how many
/// arguments.
pub(crate) struct DirectCall {
    pub(crate) function: Direct,
    pub(crate) argc: u32,
    /// The procedure whose code `function` is, which a wrong-number error
    /// names. The collector marks it with the unit's constants.
    pub(crate) operator: Value,
}

/// The compiled output of one top-level form. Nothing in a unit refers to
/// another unit.
pub(crate) struct Unit {
    /// The source name of the evaluation the form was read in.
    pub(crate) source: Rc<Source>,
    /// The values [`Instr::Constant`] sets registers to.
    pub(crate) constants: Vec<Value>,
    /// The calls [`Instr::CallDirect`] makes.
    pub(crate) directs: Vec<DirectCall>,
    /// `codes[0]` is the form's own body.
    pub(crate) codes: Vec<Code>,
    /// Every location an instruction of the codes names, once each, which
    /// the unit keeps alive while a closure of it is reachable.
    locations: Box<[GlobalSlot]>,
}

impl Unit {
    pub(crate) fn new(
        source: Rc<Source>,
        constants: Vec<Value>,
        directs: Vec<DirectCall>,
        codes: Vec<Code>,
    ) -> Self {
        let mut seen = FxHashSet::default();
        let locations = codes
            .iter()
            .flat_map(|code| &code.instructions)
            .filter_map(|instruction| instruction.location())
            .filter(|&slot| seen.insert(slot))
            .collect();
        Self {
            source,
            constants,
            directs,
            codes,
            locations,
        }
    }

    pub(crate) fn locations(&self) -> &[GlobalSlot] {
        &self.locations
    }
}

/// One code of a unit.
#[derive(Clone)]
pub(crate) struct CodeRef {
    pub(crate) unit: Rc<Unit>,
    pub(crate) index: CodeIndex,
}

impl CodeRef {
    pub(crate) fn compiled(&self) -> &Code {
        &self.unit.codes[self.index.index()]
    }
}

/// The code of one `lambda` or `case-lambda`, or of a top-level form.
pub(crate) struct Code {
    pub(crate) clauses: Clauses,
    /// How the frame that makes a closure of this code fills each of its
    /// captures, in capture order: `None` leaves one unassigned, for a
    /// variable defined after the closure is made, which an
    /// [`Instr::PatchCapture`] fills once it is.
    pub(crate) captures: Vec<Option<CaptureSource>>,
    /// The variable a `define` bound the procedure to, if any.
    pub(crate) name: Option<Symbol>,
    pub(crate) instructions: Vec<Instr>,
    /// How many registers a frame running it takes, the most any of its
    /// clauses uses.
    pub(crate) registers: u32,
    /// The source range of each instruction that can raise and has one, by
    /// ascending pc.
    pub(crate) spans: Vec<(u32, Span)>,
}

impl Code {
    /// The source range of the instruction at `pc`, if it recorded one.
    pub(crate) fn span(&self, pc: usize) -> Option<&Span> {
        span_at(&self.spans, pc)
    }
}

/// The source range `spans`, which is by ascending pc, records for the
/// instruction at `pc`, if any.
pub(crate) fn span_at(spans: &[(u32, Span)], pc: usize) -> Option<&Span> {
    let index = spans
        .binary_search_by_key(&pc, |&(at, _)| at as usize)
        .ok()?;
    Some(&spans[index].1)
}

/// The entry points of a code. A top-level form's code is one clause that
/// takes no arguments.
pub(crate) enum Clauses {
    Lambda(Clause),
    /// Tried in order; a call runs the first that accepts its argument
    /// count.
    CaseLambda(Vec<Clause>),
    /// A `lambda` with extended formals, whose call binds its arguments
    /// into the clause's parameters as the formals say.
    Extended(Box<ExtendedClause>),
}

impl Clauses {
    /// Whether a call of `count` arguments, none of them a keyword object,
    /// binds a clause.
    pub(crate) fn accepts(&self, count: usize) -> bool {
        match self {
            Self::Lambda(clause) => clause.shape.accepts(count),
            Self::CaseLambda(clauses) => clauses.iter().any(|clause| clause.shape.accepts(count)),
            Self::Extended(extended) => extended.formals.accepts_plain(count),
        }
    }
}

/// One entry point. Its frame's registers are one per required parameter,
/// then one for the rest list when it takes more, then those its code
/// uses. A variable that is boxed, or that a body defines and code can
/// reach before its definition has run, lives in a cell of the frame
/// instead, which starts unassigned.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clause {
    /// The formals of the clause, which say the argument counts it accepts.
    pub(crate) shape: FormalsShape,
    /// The pc the clause starts at.
    pub(crate) entry: u32,
    /// How many cells its frame takes.
    pub(crate) cells: u32,
}

/// The one entry point of a `lambda` with extended formals. Its
/// parameters are the slots of [`ExtendedFormals`].
pub(crate) struct ExtendedClause {
    pub(crate) formals: ExtendedFormals,
    /// The clause a call runs once its arguments are bound: it takes one
    /// value per slot.
    pub(crate) clause: Clause,
}

/// Where a new closure's capture comes from, in the frame that evaluates
/// the `lambda`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureSource {
    /// That frame's register.
    Local(Reg),
    /// That frame's cell.
    Cell(CellIndex),
    /// A capture of that frame's own closure.
    Capture(CaptureIndex),
}

/// A register of a frame: the value its slot of that index holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Reg(u32);

impl Reg {
    pub(crate) const fn new(index: u32) -> Self {
        Self(index)
    }

    pub(crate) const fn index(self) -> usize {
        self.0 as usize
    }

    /// The register `count` past this one.
    pub(crate) const fn plus(self, count: u32) -> Self {
        Self(self.0 + count)
    }
}

/// An index into one table of a unit or of a frame, as a type of its own,
/// so an index of one table is never read as another's.
macro_rules! table_index {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) struct $name(u32);

        impl $name {
            pub(crate) const fn new(index: u32) -> Self {
                Self(index)
            }

            pub(crate) const fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

table_index!(
    /// A constant of a unit, in `Unit::constants`.
    ConstantIndex
);
table_index!(
    /// A cell of a frame.
    CellIndex
);
table_index!(
    /// A capture of a closure.
    CaptureIndex
);
table_index!(
    /// A code of a unit, in `Unit::codes`.
    CodeIndex
);
table_index!(
    /// A direct call of a unit, in `Unit::directs`.
    DirectIndex
);

/// What the continuation of a call takes of the values the call delivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    /// One value, which lands in the call's base register.
    One,
    /// Any count, which it drops: the call runs for its effects.
    Any,
}

/// One VM instruction. It reads and writes the registers of the frame
/// running it, its cells and its closure's captures.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Instr {
    Move {
        dst: Reg,
        src: Reg,
    },
    /// Sets `dst` to the unit's constant at the index `constant`.
    Constant {
        dst: Reg,
        constant: ConstantIndex,
    },
    Unspecified {
        dst: Reg,
    },
    /// Raises `unbound variable` when the global is unbound.
    Global {
        dst: Reg,
        slot: GlobalSlot,
    },
    /// Raises `unbound variable` when the global is unbound.
    SetGlobal {
        slot: GlobalSlot,
        src: Reg,
    },
    DefineGlobal {
        slot: GlobalSlot,
        src: Reg,
    },
    /// Leaves the global unbound, before the expression of its definition
    /// is evaluated.
    UnbindGlobal {
        slot: GlobalSlot,
    },
    /// Sets `dst` to the value of the frame's cell, which is assigned.
    Cell {
        dst: Reg,
        cell: CellIndex,
    },
    /// As [`Instr::Cell`] for a variable a body defines that code can reach
    /// before its definition has run. Raises
    /// `unassigned variable` with the unit's constant at the index `name`,
    /// the variable's name, while it is unassigned.
    CheckedCell {
        dst: Reg,
        cell: CellIndex,
        name: ConstantIndex,
    },
    /// Assigns the frame's cell, through its box when it holds one.
    SetCell {
        cell: CellIndex,
        src: Reg,
    },
    /// As [`Instr::SetCell`], raising as [`Instr::CheckedCell`] does.
    CheckedSetCell {
        cell: CellIndex,
        src: Reg,
        name: ConstantIndex,
    },
    /// Puts a fresh box holding the value of `src` in the frame's cell.
    InitBox {
        cell: CellIndex,
        src: Reg,
    },
    /// Moves the value of the frame's cell into a fresh box that the cell
    /// then holds. The box of an unassigned cell is unassigned.
    BoxCell {
        cell: CellIndex,
    },
    /// Makes the frame's cell unassigned, as it is when the frame starts.
    ClearCell {
        cell: CellIndex,
    },
    /// Sets `dst` to the value of the running closure's capture.
    Capture {
        dst: Reg,
        capture: CaptureIndex,
    },
    /// As [`Instr::Capture`], raising as [`Instr::CheckedCell`] does.
    CheckedCapture {
        dst: Reg,
        capture: CaptureIndex,
        name: ConstantIndex,
    },
    /// Assigns the running closure's capture, which is boxed.
    SetCapture {
        capture: CaptureIndex,
        src: Reg,
    },
    /// As [`Instr::SetCapture`], raising as [`Instr::CheckedCell`] does.
    CheckedSetCapture {
        capture: CaptureIndex,
        src: Reg,
        name: ConstantIndex,
    },
    /// Fills the pending capture `capture` of the closure in `closure` with
    /// the value of `src`.
    PatchCapture {
        closure: Reg,
        capture: CaptureIndex,
        src: Reg,
    },
    /// Sets `dst` to a new closure of the unit's code at the index `code`.
    MakeClosure {
        dst: Reg,
        code: CodeIndex,
    },
    Add {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// As [`Instr::Add`] with the fixnum `b`.
    AddI {
        dst: Reg,
        a: Reg,
        b: i32,
    },
    Subtract {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// As [`Instr::Subtract`] with the fixnum `b`.
    SubtractI {
        dst: Reg,
        a: Reg,
        b: i32,
    },
    Multiply {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Compare {
        relation: Relation,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// As [`Instr::Compare`] with the fixnum `b`.
    CompareI {
        relation: Relation,
        dst: Reg,
        a: Reg,
        b: i32,
    },
    Eq {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Cons {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Car {
        dst: Reg,
        a: Reg,
    },
    Cdr {
        dst: Reg,
        a: Reg,
    },
    IsNull {
        dst: Reg,
        a: Reg,
    },
    IsPair {
        dst: Reg,
        a: Reg,
    },
    Not {
        dst: Reg,
        a: Reg,
    },
    VectorLength {
        dst: Reg,
        a: Reg,
    },
    StringLength {
        dst: Reg,
        a: Reg,
    },
    CharIs {
        class: CharClass,
        dst: Reg,
        a: Reg,
    },
    CompareChars {
        relation: Relation,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    VectorRef {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    StringRef {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// Stores `c` at the index `b` of the vector `a`. It has no `dst`: what
    /// takes its value takes the unspecified value from the next
    /// instruction.
    VectorSet {
        a: Reg,
        b: Reg,
        c: Reg,
    },
    /// Continues at this pc, which follows the jump.
    Jump {
        target: u32,
    },
    /// Continues at this pc, the head of a loop at or before the jump,
    /// after the dispatch loop gives way to an interrupt. With the back
    /// tests below it is every jump that goes back, so every loop meets the
    /// check.
    JumpBack {
        target: u32,
    },
    /// Continues at `target` when `src` is `#f`.
    JumpIfFalse {
        src: Reg,
        target: u32,
    },
    /// Continues at `target` unless `a` and `b` stand in `relation`, raising
    /// as [`Instr::Compare`] does.
    JumpUnless {
        relation: Relation,
        a: Reg,
        b: Reg,
        target: u32,
    },
    /// As [`Instr::JumpUnless`] with the fixnum `b`.
    JumpUnlessI {
        relation: Relation,
        a: Reg,
        b: i32,
        target: u32,
    },
    /// Continues at `target` unless the characters `a` and `b` stand in
    /// `relation`, raising as [`Instr::CompareChars`] does.
    JumpUnlessChars {
        relation: Relation,
        a: Reg,
        b: Reg,
        target: u32,
    },
    /// As [`Instr::JumpUnlessChars`] with the character `b`.
    JumpUnlessCharsI {
        relation: Relation,
        a: Reg,
        b: char,
        target: u32,
    },
    /// Continues at `target` unless `a` is the empty list.
    JumpUnlessNull {
        a: Reg,
        target: u32,
    },
    /// Continues at `target` unless `a` is a pair.
    JumpUnlessPair {
        a: Reg,
        target: u32,
    },
    /// Continues at `target` unless `a` and `b` are `eq?`.
    JumpUnlessEq {
        a: Reg,
        b: Reg,
        target: u32,
    },
    /// The tests below are the conditional jumps above, as a loop's test
    /// that jumps back to the loop's body: one that jumps gives way to an
    /// interrupt first.
    JumpIfFalseBack {
        src: Reg,
        target: u32,
    },
    JumpUnlessBack {
        relation: Relation,
        a: Reg,
        b: Reg,
        target: u32,
    },
    JumpUnlessIBack {
        relation: Relation,
        a: Reg,
        b: i32,
        target: u32,
    },
    JumpUnlessCharsBack {
        relation: Relation,
        a: Reg,
        b: Reg,
        target: u32,
    },
    JumpUnlessCharsIBack {
        relation: Relation,
        a: Reg,
        b: char,
        target: u32,
    },
    JumpUnlessNullBack {
        a: Reg,
        target: u32,
    },
    JumpUnlessPairBack {
        a: Reg,
        target: u32,
    },
    JumpUnlessEqBack {
        a: Reg,
        b: Reg,
        target: u32,
    },
    JumpUnlessDirectBack {
        first: Reg,
        call: DirectIndex,
        target: u32,
    },
    /// Sets `dst` to the value of the unit's direct call at the index
    /// `call`, whose arguments are the registers from `first` on, or raises
    /// what that call raises.
    CallDirect {
        dst: Reg,
        first: Reg,
        call: DirectIndex,
    },
    /// Makes the unit's direct call at the index `call`, as
    /// [`Instr::CallDirect`] does, and continues at `target` when its value
    /// is `#f`.
    JumpUnlessDirect {
        first: Reg,
        call: DirectIndex,
        target: u32,
    },
    /// Calls the value of `base` with the `argc` registers after it, and
    /// takes the values the call delivers as `takes` says. The registers
    /// past `base` are unassigned after it.
    Call {
        base: Reg,
        argc: u32,
        takes: Takes,
    },
    /// Calls as [`Instr::Call`] does, for the [`Instr::Receive`] at the pc
    /// `receive`, which takes any count of values. Past jumps and the
    /// [`Instr::Move`] of a single value from `base` to the receive's base,
    /// the code after the call reaches that receive.
    CallForValues {
        base: Reg,
        argc: u32,
        receive: u32,
    },
    /// Calls as [`Instr::Call`] does, in place of the running frame: the
    /// values of the call are the frame's.
    TailCall {
        base: Reg,
        argc: u32,
    },
    /// Ends the frame with the value of `src`.
    Return {
        src: Reg,
    },
    /// Takes the values delivered to it as formals of `required` variables,
    /// then a list of the others when `rest`, take them: in the registers
    /// from `base` on, one when it runs and any count when a call's values
    /// reach it. Raises `wrong number of arguments` with the unit's constant
    /// at the index `formals`, the formals as a datum, and the count when
    /// the formals do not take that count.
    Receive {
        base: Reg,
        required: u32,
        rest: bool,
        formals: ConstantIndex,
    },
}

impl Instr {
    /// The pc a jump goes to, to set, `None` for an instruction that is
    /// no jump.
    pub(crate) fn target_mut(&mut self) -> Option<&mut u32> {
        match self {
            Self::Jump { target }
            | Self::JumpBack { target }
            | Self::JumpIfFalse { target, .. }
            | Self::JumpUnless { target, .. }
            | Self::JumpUnlessI { target, .. }
            | Self::JumpUnlessNull { target, .. }
            | Self::JumpUnlessPair { target, .. }
            | Self::JumpUnlessEq { target, .. }
            | Self::JumpUnlessChars { target, .. }
            | Self::JumpUnlessCharsI { target, .. }
            | Self::JumpUnlessDirect { target, .. }
            | Self::JumpIfFalseBack { target, .. }
            | Self::JumpUnlessBack { target, .. }
            | Self::JumpUnlessIBack { target, .. }
            | Self::JumpUnlessCharsBack { target, .. }
            | Self::JumpUnlessCharsIBack { target, .. }
            | Self::JumpUnlessNullBack { target, .. }
            | Self::JumpUnlessPairBack { target, .. }
            | Self::JumpUnlessEqBack { target, .. }
            | Self::JumpUnlessDirectBack { target, .. } => Some(target),
            _ => None,
        }
    }

    /// The pc a jump goes to, `None` for an instruction that is no jump.
    pub(crate) fn target(mut self) -> Option<u32> {
        self.target_mut().copied()
    }

    /// The location the instruction names, if it names one.
    fn location(self) -> Option<GlobalSlot> {
        match self {
            Self::Global { slot, .. }
            | Self::SetGlobal { slot, .. }
            | Self::DefineGlobal { slot, .. }
            | Self::UnbindGlobal { slot } => Some(slot),
            Self::Move { .. }
            | Self::Constant { .. }
            | Self::Unspecified { .. }
            | Self::Cell { .. }
            | Self::CheckedCell { .. }
            | Self::SetCell { .. }
            | Self::CheckedSetCell { .. }
            | Self::InitBox { .. }
            | Self::BoxCell { .. }
            | Self::ClearCell { .. }
            | Self::Capture { .. }
            | Self::CheckedCapture { .. }
            | Self::SetCapture { .. }
            | Self::CheckedSetCapture { .. }
            | Self::PatchCapture { .. }
            | Self::MakeClosure { .. }
            | Self::Add { .. }
            | Self::AddI { .. }
            | Self::Subtract { .. }
            | Self::SubtractI { .. }
            | Self::Multiply { .. }
            | Self::Compare { .. }
            | Self::CompareI { .. }
            | Self::Eq { .. }
            | Self::Cons { .. }
            | Self::Car { .. }
            | Self::Cdr { .. }
            | Self::IsNull { .. }
            | Self::IsPair { .. }
            | Self::Not { .. }
            | Self::VectorLength { .. }
            | Self::StringLength { .. }
            | Self::VectorRef { .. }
            | Self::StringRef { .. }
            | Self::VectorSet { .. }
            | Self::CharIs { .. }
            | Self::CompareChars { .. }
            | Self::JumpUnlessChars { .. }
            | Self::JumpUnlessCharsI { .. }
            | Self::Jump { .. }
            | Self::JumpBack { .. }
            | Self::JumpIfFalseBack { .. }
            | Self::JumpUnlessBack { .. }
            | Self::JumpUnlessIBack { .. }
            | Self::JumpUnlessCharsBack { .. }
            | Self::JumpUnlessCharsIBack { .. }
            | Self::JumpUnlessNullBack { .. }
            | Self::JumpUnlessPairBack { .. }
            | Self::JumpUnlessEqBack { .. }
            | Self::JumpUnlessDirectBack { .. }
            | Self::JumpIfFalse { .. }
            | Self::JumpUnless { .. }
            | Self::JumpUnlessI { .. }
            | Self::JumpUnlessNull { .. }
            | Self::JumpUnlessPair { .. }
            | Self::JumpUnlessEq { .. }
            | Self::CallDirect { .. }
            | Self::JumpUnlessDirect { .. }
            | Self::Call { .. }
            | Self::CallForValues { .. }
            | Self::TailCall { .. }
            | Self::Return { .. }
            | Self::Receive { .. } => None,
        }
    }
}

/// Pairs each conditional jump with its back test, which carries the same
/// fields, into [`Instr::back`] and [`Instr::forward`].
macro_rules! back_tests {
    ($($test:ident => $back:ident { $($field:ident),* }),* $(,)?) => {
        impl Instr {
            /// The back test of the conditional jump that is a test, `None`
            /// for any other instruction.
            pub(crate) fn back(self) -> Option<Self> {
                match self {
                    $(Self::$test { $($field),* } => Some(Self::$back { $($field),* }),)*
                    _ => None,
                }
            }

            /// The conditional jump a back test tests as, `None` for any
            /// other instruction.
            pub(crate) fn forward(self) -> Option<Self> {
                match self {
                    $(Self::$back { $($field),* } => Some(Self::$test { $($field),* }),)*
                    _ => None,
                }
            }
        }
    };
}

back_tests! {
    JumpIfFalse => JumpIfFalseBack { src, target },
    JumpUnless => JumpUnlessBack { relation, a, b, target },
    JumpUnlessI => JumpUnlessIBack { relation, a, b, target },
    JumpUnlessChars => JumpUnlessCharsBack { relation, a, b, target },
    JumpUnlessCharsI => JumpUnlessCharsIBack { relation, a, b, target },
    JumpUnlessNull => JumpUnlessNullBack { a, target },
    JumpUnlessPair => JumpUnlessPairBack { a, target },
    JumpUnlessEq => JumpUnlessEqBack { a, b, target },
    JumpUnlessDirect => JumpUnlessDirectBack { first, call, target },
}

/// The shape of a lambda's or a `define-values`'s formals: how many
/// variables take one value each, and whether a last one takes a list of
/// the other values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FormalsShape {
    pub(crate) required: usize,
    pub(crate) rest: bool,
}

impl FormalsShape {
    /// Formals that take no value.
    pub(crate) const NONE: Self = Self {
        required: 0,
        rest: false,
    };

    /// Whether the formals take `count` values.
    pub(crate) fn accepts(self, count: usize) -> bool {
        if self.rest {
            count >= self.required
        } else {
            count == self.required
        }
    }
}

/// The formals of a `lambda` that takes optional or named parameters, as
/// SRFI 89 has them: a positional section of required, then optional,
/// parameters and a named section, in either order, then a rest parameter
/// or none.
///
/// A call binds them into slots, in formals order: one per required
/// positional, a value and a supplied flag per optional positional and per
/// named formal, and the rest list last. The methods below are the one
/// answer to where each one is.
#[derive(Clone)]
pub(crate) struct ExtendedFormals {
    pub(crate) required: usize,
    pub(crate) optional: usize,
    /// In declaration order.
    pub(crate) named: Vec<NamedFormal>,
    /// How many of `named` are required.
    required_named: usize,
    /// Whether the named section comes before the positional one.
    pub(crate) named_first: bool,
    pub(crate) rest: bool,
}

/// A formal of the named section.
#[derive(Clone, Copy)]
pub(crate) struct NamedFormal {
    /// The name of the keyword object that supplies it.
    pub(crate) name: Symbol,
    /// Whether a call must supply it, as it has no default.
    pub(crate) required: bool,
}

/// The slots of a parameter a call may leave out: its value's, which the
/// body reads only when the call supplied it, and the one of the boolean
/// that says whether it did.
#[derive(Clone, Copy)]
pub(crate) struct FlaggedSlots {
    pub(crate) value: usize,
    pub(crate) supplied: usize,
}

impl ExtendedFormals {
    pub(crate) fn new(
        required: usize,
        optional: usize,
        named: Vec<NamedFormal>,
        named_first: bool,
        rest: bool,
    ) -> Self {
        Self {
            required,
            optional,
            required_named: named.iter().filter(|formal| formal.required).count(),
            named,
            named_first,
            rest,
        }
    }

    /// How many of the named formals a call must supply.
    pub(crate) fn required_named(&self) -> usize {
        self.required_named
    }

    /// Whether a call of `count` arguments, none of them a keyword object,
    /// binds: the named section takes none of them, so the positional
    /// section and the rest parameter take them all.
    pub(crate) fn accepts_plain(&self, count: usize) -> bool {
        self.required_named == 0
            && count >= self.required
            && (self.rest || count <= self.required + self.optional)
    }

    /// The slot of the `index`th required positional.
    pub(crate) fn required_slot(&self, index: usize) -> usize {
        debug_assert!(index < self.required);
        self.positional_start() + index
    }

    /// The slots of the `index`th optional positional.
    pub(crate) fn optional_slots(&self, index: usize) -> FlaggedSlots {
        debug_assert!(index < self.optional);
        Self::flagged(self.positional_start() + self.required + 2 * index)
    }

    /// The slots of the `index`th named formal.
    pub(crate) fn named_slots(&self, index: usize) -> FlaggedSlots {
        debug_assert!(index < self.named.len());
        let start = if self.named_first {
            0
        } else {
            self.positional_slots()
        };
        Self::flagged(start + 2 * index)
    }

    /// The slot of the rest list, `None` without a rest parameter.
    pub(crate) fn rest_slot(&self) -> Option<usize> {
        self.rest.then(|| self.bound_slots())
    }

    /// How many slots the formals take.
    pub(crate) fn slots(&self) -> usize {
        self.bound_slots() + usize::from(self.rest)
    }

    /// How many slots come before the rest list: those a call binds an
    /// argument or a supplied flag into.
    pub(crate) fn bound_slots(&self) -> usize {
        self.positional_slots() + self.named_slots_count()
    }

    /// The shape of the clause whose parameters are the slots, which a call
    /// fills once its arguments are bound.
    pub(crate) fn shape(&self) -> FormalsShape {
        FormalsShape {
            required: self.slots(),
            rest: false,
        }
    }

    /// The arguments of a native's call, from `slots`: the slots a call
    /// bound, then its rest arguments. A native's named section follows
    /// its positional one.
    pub(crate) fn bound<'a>(&self, slots: &'a [Value]) -> Bound<'a> {
        debug_assert!(!self.named_first, "a native's named section comes last");
        let (required, slots) = slots.split_at(self.required);
        let (optional, slots) = slots.split_at(2 * self.optional);
        let (named, rest) = slots.split_at(self.named_slots_count());
        Bound {
            required,
            optional: optional.as_chunks().0,
            named: named.as_chunks().0,
            rest,
        }
    }

    fn positional_start(&self) -> usize {
        if self.named_first {
            self.named_slots_count()
        } else {
            0
        }
    }

    fn positional_slots(&self) -> usize {
        self.required + 2 * self.optional
    }

    fn named_slots_count(&self) -> usize {
        2 * self.named.len()
    }

    fn flagged(value: usize) -> FlaggedSlots {
        FlaggedSlots {
            value,
            supplied: value + 1,
        }
    }
}

const _: () = assert!(
    mem::size_of::<Instr>() == 16,
    "an instruction keeps its size, so what one carries fits in three u32s and two bytes"
);

#[cfg(test)]
mod tests;
