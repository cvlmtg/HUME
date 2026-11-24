//! Compiled code: what the compiler produces and the VM runs.

use std::cmp::Ordering;
use std::mem;
use std::rc::Rc;

use rustc_hash::FxHashSet;

use crate::error::Span;
use crate::globals::GlobalSlot;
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

    /// Whether computing the op allocates, so the heap may ask for a
    /// collection after it.
    pub(crate) const fn allocates(self) -> bool {
        match self {
            Self::Binary(BinaryOp::Cons) => true,
            Self::Unary(
                UnaryOp::Car | UnaryOp::Cdr | UnaryOp::IsNull | UnaryOp::IsPair | UnaryOp::Not,
            )
            | Self::Binary(BinaryOp::Numeric(_) | BinaryOp::Eq) => false,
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
/// native cannot run code and returns one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    TwoValues(TwoValued),
    /// `call-with-values`: a frame of its own calls the producer, then calls
    /// the consumer in its place with the values the producer delivers.
    CallWithValues,
    /// `with-exception-handler`: a frame of its own installs the handler
    /// for the call of the thunk, whose values are its own.
    WithExceptionHandler,
    /// A procedure that raises an object: a frame of its own calls the
    /// current exception handler with it.
    Raise(Raise),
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
    /// `load`: a frame of its own reads the file its first argument names,
    /// and compiles and runs each of its forms in turn in its second.
    Load,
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
    /// `error`: raises, as `raise` does, an error object made of its
    /// message and irritants.
    Error,
}

impl Raise {
    /// Whether a handler that returns delivers its values to the raise's
    /// continuation.
    pub(crate) fn is_continuable(self) -> bool {
        match self {
            Self::Continuable => true,
            Self::NonContinuable | Self::Error => false,
        }
    }
}

/// A procedure that delivers two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TwoValued {
    /// `floor/`: `floor-quotient` then `floor-remainder` of its operands.
    FloorDivide,
    /// `truncate/`: `truncate-quotient` then `truncate-remainder` of its
    /// operands.
    TruncateDivide,
    /// `exact-integer-sqrt`: the integer square root of k, then k minus its
    /// square.
    ExactIntegerSqrt,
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
    /// Every location an instruction of the codes names, once each, which
    /// the unit keeps alive while a closure of it is reachable.
    locations: Box<[GlobalSlot]>,
}

impl Unit {
    pub(crate) fn new(source: Rc<str>, constants: Vec<Value>, codes: Vec<Code>) -> Self {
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
    /// Takes the values delivered to it as the formals it names take them:
    /// one when it runs, any count when a call's values reach it, directly
    /// or past jumps.
    Receive(Receive),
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
    /// Computes the op on the op's operand count of values on top of the
    /// stack, and replaces them with its value. No operator is pushed: the
    /// call's operator is a location nothing assigns.
    InlineUnchecked(InlineOp),
    /// As [`Instr::InlineUnchecked`], in place of the running frame: the
    /// op's value is the frame's value.
    TailInlineUnchecked(InlineOp),
    /// Ends the frame with the value on top of the stack.
    Return,
}

impl Instr {
    /// The location the instruction names, if it names one.
    fn location(self) -> Option<GlobalSlot> {
        match self {
            Self::Global(slot) | Self::SetGlobal(slot) | Self::DefineGlobal(slot) => Some(slot),
            Self::Constant(_)
            | Self::Unspecified
            | Self::Unassigned
            | Self::Local(_)
            | Self::CheckedLocal(..)
            | Self::SetLocal(_)
            | Self::CheckedSetLocal(..)
            | Self::BoxLocal(_)
            | Self::InitLocal(_)
            | Self::ClearLocal(_)
            | Self::Capture(_)
            | Self::CheckedCapture(..)
            | Self::SetCapture(_)
            | Self::CheckedSetCapture(..)
            | Self::Receive(_)
            | Self::Pop
            | Self::Jump(_)
            | Self::JumpIfFalse(_)
            | Self::MakeClosure(_)
            | Self::Call(_)
            | Self::TailCall(_)
            | Self::Inline(_)
            | Self::TailInline(_)
            | Self::InlineUnchecked(_)
            | Self::TailInlineUnchecked(_)
            | Self::Return => None,
        }
    }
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
    /// How many values the formals take.
    pub(crate) fn arity(self) -> Arity {
        if self.rest {
            Arity::AtLeast(self.required)
        } else {
            Arity::Exactly(self.required)
        }
    }
}

/// Formals that values delivered to a [`Instr::Receive`] are matched to,
/// as a lambda's formals are matched to its arguments: it leaves one value
/// per formal, a rest formal's list last, or raises `wrong number of
/// arguments` with the formals and the count when they do not take that
/// count.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Receive {
    /// How many formals take one value each.
    required: u32,
    /// Whether a last formal takes a list of the other values.
    rest: bool,
    /// The index of the unit's constant that holds the formals as a datum.
    pub(crate) formals: u32,
}

impl Receive {
    /// Formals of `shape`, held as a datum by the unit's constant at index
    /// `formals`.
    pub(crate) fn new(shape: FormalsShape, formals: u32) -> Self {
        Self {
            required: u32::try_from(shape.required).expect("formals count in a u32"),
            rest: shape.rest,
            formals,
        }
    }

    /// How many values the formals take.
    pub(crate) fn arity(self) -> Arity {
        FormalsShape {
            required: self.required as usize,
            rest: self.rest,
        }
        .arity()
    }
}

const _: () = assert!(
    mem::size_of::<Instr>() == 12,
    "an instruction keeps its size, so what one carries fits in two u32s and a byte"
);
