//! The builtin procedures: what every interpreter binds before it evaluates
//! anything, and what each inline op computes.

use std::cmp::Ordering;

use crate::code::{
    Arity, BinaryOp, InlineOp, ListLoop, Loop, NumericOp, Protocol, Relation, StringLoop, UnaryOp,
};
use crate::error::Error;
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::value::{Value, eqv};
use crate::{booleans, chars, equivalence, lists, numbers, strings, symbols};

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

/// `value` as a count or an index, for an argument whose template is k.
pub(crate) fn index(value: Value) -> Result<usize, Error> {
    let k = match value {
        Value::Fixnum(k) => usize::try_from(k).ok(),
        _ => None,
    };
    k.ok_or_else(|| Error::not_an_exact_nonnegative_integer(value))
}

/// Whether `holds` is true of the keys of each two adjacent arguments, which
/// `narrow` takes to the template's type and `key` to what `holds` compares.
/// Every argument is narrowed before the answer is known, so one outside the
/// template raises even where an earlier pair decides the result. A key is
/// computed once, and none after the first pair that fails.
pub(crate) fn pairwise<T, K>(
    arguments: &[Value],
    narrow: impl Fn(Value) -> Result<T, Error>,
    key: impl Fn(T) -> K,
    holds: impl Fn(&K, &K) -> bool,
) -> Result<Value, Error> {
    let mut previous = None;
    let mut all_hold = true;
    for &argument in arguments {
        let argument = narrow(argument)?;
        if !all_hold {
            continue;
        }
        let current = key(argument);
        all_hold = previous
            .as_ref()
            .is_none_or(|previous| holds(previous, &current));
        previous = Some(current);
    }
    Ok(Value::Bool(all_hold))
}

impl Relation {
    /// Whether the keys of each two adjacent arguments stand in this
    /// relation, as `order` orders them, by [`pairwise`]. Keys that `order`
    /// leaves unordered stand in no relation.
    pub(crate) fn chain<T, K>(
        self,
        arguments: &[Value],
        narrow: impl Fn(Value) -> Result<T, Error>,
        key: impl Fn(T) -> K,
        order: impl Fn(&K, &K) -> Option<Ordering>,
    ) -> Result<Value, Error> {
        pairwise(arguments, narrow, key, |a, b| {
            order(a, b).is_some_and(|ordering| self.admits(ordering))
        })
    }
}

impl Loop {
    /// The native a call of `argc` arguments runs in place of a loop frame:
    /// `member` and `assoc` without a `compare` argument call nothing back.
    pub(crate) fn native(self, argc: usize) -> Option<BuiltinFn> {
        match (self, argc) {
            (Self::List(ListLoop::Member), 2) => Some(lists::member),
            (Self::List(ListLoop::Assoc), 2) => Some(lists::assoc),
            _ => None,
        }
    }
}

/// The builtins the VM carries out, each under its report name.
const PROTOCOLS: &[Builtin] = &[
    Builtin::protocol("apply", Arity::AtLeast(2), Protocol::Apply),
    Builtin::protocol(
        "map",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::List(ListLoop::Map)),
    ),
    Builtin::protocol(
        "for-each",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::List(ListLoop::ForEach)),
    ),
    Builtin::protocol(
        "member",
        Arity::Between { min: 2, max: 3 },
        Protocol::Loop(Loop::List(ListLoop::Member)),
    ),
    Builtin::protocol(
        "assoc",
        Arity::Between { min: 2, max: 3 },
        Protocol::Loop(Loop::List(ListLoop::Assoc)),
    ),
    Builtin::protocol(
        "string-map",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::String(StringLoop::Map)),
    ),
    Builtin::protocol(
        "string-for-each",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::String(StringLoop::ForEach)),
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
    chars::PROCEDURES,
    strings::PROCEDURES,
];
