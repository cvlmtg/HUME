//! Compiled code: what the compiler produces and the VM runs.

use std::cmp::Ordering;
use std::rc::Rc;

use crate::error::Span;
use crate::globals::GlobalSlot;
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

/// A relation between two ordered values that a comparison tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relation {
    Equal,
    Less,
    Greater,
    LessOrEqual,
    GreaterOrEqual,
}

impl Relation {
    /// Whether two values that compare as `ordering` stand in this relation.
    pub(crate) fn admits(self, ordering: Ordering) -> bool {
        match self {
            Self::Equal => ordering.is_eq(),
            Self::Less => ordering.is_lt(),
            Self::Greater => ordering.is_gt(),
            Self::LessOrEqual => ordering.is_le(),
            Self::GreaterOrEqual => ordering.is_ge(),
        }
    }
}

/// An operation a call of its builtin with the op's operand count compiles
/// to in place of the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InlineOp {
    Unary(UnaryOp),
    Binary(BinaryOp),
}

impl InlineOp {
    /// How many operands the op takes.
    pub(crate) const fn operands(self) -> u32 {
        match self {
            Self::Unary(_) => 1,
            Self::Binary(_) => 2,
        }
    }
}

/// An op of one operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Car,
    Cdr,
    IsNull,
    IsPair,
    Not,
}

/// An op of two operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinaryOp {
    Numeric(NumericOp),
    Cons,
    Eq,
}

/// A numeric op, whose builtin is variadic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NumericOp {
    Add,
    Subtract,
    Multiply,
    Compare(Relation),
}

/// A builtin the VM carries out itself where it resolves a call, since a
/// native cannot run code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Protocol {
    /// `apply`: its last argument's elements take the place of that argument
    /// on the stack, and the call of its first argument takes the place of
    /// its own.
    Apply,
    /// A procedure that calls back for each element of its lists, strings or
    /// vectors, which runs in a frame of its own.
    Loop(Loop),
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

/// The compiled output of one top-level form. Nothing in a unit refers to
/// another unit.
pub(crate) struct Unit {
    /// The source name of the evaluation the form was read in.
    pub(crate) source: Rc<str>,
    /// The values [`Instr::Constant`] pushes.
    pub(crate) constants: Vec<Value>,
    /// `codes[0]` is the form's own body.
    pub(crate) codes: Vec<Code>,
}

/// One code of a unit.
#[derive(Clone)]
pub(crate) struct CodeRef {
    pub(crate) unit: Rc<Unit>,
    /// The index of the code in `unit.codes`.
    pub(crate) index: u32,
}

impl CodeRef {
    pub(crate) fn compiled(&self) -> &Code {
        &self.unit.codes[self.index as usize]
    }
}

/// The code of one `lambda` or `case-lambda`, or of a top-level form.
pub(crate) struct Code {
    pub(crate) clauses: Clauses,
    /// How the frame that makes a closure of this code fills each of its
    /// captures, in capture order.
    pub(crate) captures: Vec<CaptureSource>,
    /// The variable a `define` bound the procedure to, if any.
    pub(crate) name: Option<Symbol>,
    pub(crate) instructions: Vec<Instr>,
    /// The source range of each instruction that can raise and has one, by
    /// ascending pc.
    pub(crate) spans: Vec<(u32, Span)>,
}

impl Code {
    /// The source range of the instruction at `pc`, if it recorded one.
    pub(crate) fn span(&self, pc: usize) -> Option<&Span> {
        let index = self
            .spans
            .binary_search_by_key(&pc, |&(at, _)| at as usize)
            .ok()?;
        Some(&self.spans[index].1)
    }
}

/// The entry points of a code. A top-level form's code is one clause that
/// takes no arguments.
pub(crate) enum Clauses {
    Lambda(Clause),
    /// Tried in order; a call runs the first that accepts its argument
    /// count.
    CaseLambda(Vec<Clause>),
}

/// One entry point. Its frame's slots are one per required parameter, then
/// one for the rest list when it takes more, then one per variable its body
/// defines.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clause {
    pub(crate) arity: Arity,
    /// The pc the clause starts at.
    pub(crate) entry: u32,
}

/// Where a new closure's capture comes from, in the frame that evaluates
/// the `lambda`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureSource {
    /// That frame's slot.
    Local(u32),
    /// A capture of that frame's own closure.
    Capture(u32),
}

/// One VM instruction. Each works on the value stack of the frame running
/// it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Instr {
    /// Pushes the unit's constant at this index.
    Constant(u32),
    /// Pushes the unspecified value.
    Unspecified,
    /// Pushes [`Variable::Unassigned`](crate::heap::Variable::Unassigned):
    /// a slot of the clause's frame past its parameters.
    Unassigned,
    /// Pushes the value of the frame's slot.
    Local(u32),
    /// Pushes the value of the frame's slot, which holds a variable a body
    /// defines. Raises `unassigned variable` with the unit's constant at
    /// the second index, the variable's name, while it is unassigned.
    CheckedLocal(u32, u32),
    /// Assigns the popped value to the frame's slot and pushes the
    /// unspecified value.
    SetLocal(u32),
    /// As [`Instr::SetLocal`], raising as [`Instr::CheckedLocal`] does.
    CheckedSetLocal(u32, u32),
    /// Moves the value of the frame's slot into a fresh box that the slot
    /// then holds. The box of an unassigned slot is unassigned.
    BoxLocal(u32),
    /// Pops a value into the frame's slot in place of what the slot held,
    /// so a box an earlier variable of the slot left stays as it was.
    InitLocal(u32),
    /// Makes the frame's slot unassigned in place of what it held, as
    /// [`Instr::InitLocal`] replaces it.
    ClearLocal(u32),
    /// Pushes the value of the running closure's capture.
    Capture(u32),
    /// As [`Instr::Capture`], raising as [`Instr::CheckedLocal`] does.
    CheckedCapture(u32, u32),
    /// Assigns the popped value to the running closure's capture, which is
    /// boxed, and pushes the unspecified value.
    SetCapture(u32),
    /// As [`Instr::SetCapture`], raising as [`Instr::CheckedLocal`] does.
    CheckedSetCapture(u32, u32),
    /// Pushes the global's value. Raises `unbound variable` if it is
    /// unbound.
    Global(GlobalSlot),
    /// Assigns the popped value to the global and pushes the unspecified
    /// value. Raises `unbound variable` if it is unbound.
    SetGlobal(GlobalSlot),
    /// Binds the global to the popped value and pushes the unspecified
    /// value.
    DefineGlobal(GlobalSlot),
    Pop,
    /// Continues at this pc.
    Jump(u32),
    /// Pops a value and continues at this pc if it is `#f`.
    JumpIfFalse(u32),
    /// Pushes a new closure of the unit's code at this index.
    MakeClosure(u32),
    /// Calls the value below this many arguments with them.
    Call(u32),
    /// Calls as [`Instr::Call`] does, in place of the running frame: the
    /// value of the call is the frame's value.
    TailCall(u32),
    /// As [`Instr::Call`] with the op's operand count of arguments,
    /// computing the op in place of the call when the operator is the op's
    /// builtin.
    Inline(InlineOp),
    /// As [`Instr::TailCall`] with the op's operand count of arguments,
    /// computing the op in place of the call when the operator is the op's
    /// builtin.
    TailInline(InlineOp),
    /// Ends the frame with the value on top of the stack.
    Return,
}
