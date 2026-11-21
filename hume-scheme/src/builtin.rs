//! The builtin procedures: what every interpreter binds before it evaluates
//! anything, and what each inline op computes.

use crate::code::{Arity, BinaryOp, InlineOp, Loop, NumericOp, Protocol, UnaryOp};
use crate::error::Error;
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::value::{Value, eqv};
use crate::{booleans, equivalence, lists, numbers, symbols};

/// The code of a builtin written as a native function.
pub(crate) type BuiltinFn = fn(&mut Heap, &mut SymbolTable, &[Value]) -> Result<Value, Error>;

/// What a call of a builtin runs.
#[derive(Clone, Copy)]
pub(crate) enum Body {
    Native(BuiltinFn),
    /// [`InlineOp::call`]. A call of the builtin with the op's operand count
    /// compiles to the op itself.
    Inline(InlineOp),
    /// The composition of `car` and `cdr` steps the builtin's name spells,
    /// [`lists::compose`].
    Cxr,
    Protocol(Protocol),
}

/// A procedure every interpreter binds: its name, the argument counts it
/// accepts, and what a call of it runs. The fields are private so that every
/// row goes through a constructor, which keeps an inline op's arity to the
/// op's operand count.
pub(crate) struct Builtin {
    name: &'static str,
    arity: Arity,
    body: Body,
}

impl Builtin {
    /// The builtin's name, arity and body.
    pub(crate) const fn parts(&self) -> (&'static str, Arity, Body) {
        (self.name, self.arity, self.body)
    }

    pub(crate) const fn native(name: &'static str, arity: Arity, function: BuiltinFn) -> Self {
        Self {
            name,
            arity,
            body: Body::Native(function),
        }
    }

    /// The variadic builtin of a numeric op.
    pub(crate) const fn inline(name: &'static str, arity: Arity, op: NumericOp) -> Self {
        Self {
            name,
            arity,
            body: Body::Inline(InlineOp::Binary(BinaryOp::Numeric(op))),
        }
    }

    /// The builtin of `op`, which accepts the op's operand count alone.
    pub(crate) const fn op(name: &'static str, op: InlineOp) -> Self {
        Self {
            name,
            arity: Arity::Exactly(op.operands() as usize),
            body: Body::Inline(op),
        }
    }

    /// The builtin the VM carries out as `protocol`.
    pub(crate) const fn protocol(name: &'static str, arity: Arity, protocol: Protocol) -> Self {
        Self {
            name,
            arity,
            body: Body::Protocol(protocol),
        }
    }

    /// The composition of one argument that `name` spells.
    pub(crate) const fn composition(name: &'static str) -> Self {
        Self {
            name,
            arity: Arity::Exactly(1),
            body: Body::Cxr,
        }
    }
}

impl UnaryOp {
    /// The value of the op's builtin called with `a`, or the error that call
    /// raises.
    pub(crate) fn apply(self, heap: &Heap, a: Value) -> Result<Value, Error> {
        match self {
            Self::Car => lists::car(heap, a),
            Self::Cdr => lists::cdr(heap, a),
            Self::IsNull => Ok(Value::Bool(matches!(a, Value::EmptyList))),
            Self::IsPair => Ok(Value::Bool(matches!(a, Value::Pair(_)))),
            Self::Not => Ok(Value::Bool(!a.is_true())),
        }
    }
}

impl BinaryOp {
    /// The value of the op's builtin called with `a` and `b`, or the error
    /// that call raises.
    pub(crate) fn apply(self, heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
        match self {
            Self::Numeric(op) => op.apply(a, b),
            Self::Cons => Ok(Value::Pair(heap.alloc_pair(a, b))),
            Self::Eq => Ok(Value::Bool(eqv(a, b))),
        }
    }
}

impl InlineOp {
    /// The value of the op's builtin called with `arguments`, or the error
    /// that call raises. A numeric op's builtin is variadic; any other op's
    /// accepts the op's operand count alone.
    pub(crate) fn call(self, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
        match (self, arguments) {
            (Self::Binary(BinaryOp::Numeric(op)), _) => op.call(arguments),
            (Self::Unary(op), &[a]) => op.apply(heap, a),
            (Self::Binary(op), &[a, b]) => op.apply(heap, a, b),
            _ => unreachable!("the builtin's arity admits the op's operand count alone"),
        }
    }
}

/// Whether every argument, narrowed by `narrow`, equals the first. Every
/// argument is narrowed before the answer is known, so one outside the
/// template raises even where an earlier argument decides the result.
pub(crate) fn all_equal<T: PartialEq>(
    arguments: &[Value],
    narrow: impl Fn(Value) -> Result<T, Error>,
) -> Result<Value, Error> {
    let first = narrow(arguments[0])?;
    let mut same = true;
    for &argument in &arguments[1..] {
        same &= narrow(argument)? == first;
    }
    Ok(Value::Bool(same))
}

impl Loop {
    /// The native a call of `argc` arguments runs in place of a loop frame:
    /// `member` and `assoc` without a `compare` argument call nothing back.
    pub(crate) fn native(self, argc: usize) -> Option<BuiltinFn> {
        match (self, argc) {
            (Self::Member, 2) => Some(lists::member),
            (Self::Assoc, 2) => Some(lists::assoc),
            _ => None,
        }
    }
}

/// The builtins the VM carries out, each under its report name.
const PROTOCOLS: &[Builtin] = &[
    Builtin::protocol("apply", Arity::AtLeast(2), Protocol::Apply),
    Builtin::protocol("map", Arity::AtLeast(2), Protocol::Loop(Loop::Map)),
    Builtin::protocol("for-each", Arity::AtLeast(2), Protocol::Loop(Loop::ForEach)),
    Builtin::protocol(
        "member",
        Arity::Between { min: 2, max: 3 },
        Protocol::Loop(Loop::Member),
    ),
    Builtin::protocol(
        "assoc",
        Arity::Between { min: 2, max: 3 },
        Protocol::Loop(Loop::Assoc),
    ),
];

/// Every builtin, in one table per module that defines some.
pub(crate) const TABLES: &[&[Builtin]] = &[
    PROTOCOLS,
    numbers::PROCEDURES,
    lists::PROCEDURES,
    equivalence::PROCEDURES,
    booleans::PROCEDURES,
    symbols::PROCEDURES,
];
