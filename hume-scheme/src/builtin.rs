//! The builtin procedures: the standard environment's variables, and what
//! each inline op computes.

use std::rc::Rc;

use crate::code::{
    Arithmetic, BinaryOp, Closed, Direct, EnvironmentFn, Exit, IndexedLoop, InlineOp, ListLoop,
    Loop, NumericOp, Protocol, Raise, Report, Sequence, TernaryOp, TwoValues, UnaryOp,
};
use crate::error::Error;
use crate::globals::GlobalSlot;
use crate::heap::{
    Carried, EnvironmentHandle, Heap, NativeCode, NativeHandle, StringHandle, VectorHandle,
};
use crate::host::Host;
use crate::lists::Path;
use crate::operation::Operation;
use crate::ports::{Direction, Streams};
use crate::sequence::Bounds;
use crate::symbol::Symbol;
use crate::value::{Value, eqv};
use crate::{
    booleans, bytevectors, chars, control, equivalence, features, host, library, lists, numbers,
    ports, sequence, strings, symbols, vectors,
};

/// The code of a builtin written as a native function of a slice of its
/// arguments: one that takes any count, or two or more compared in turn.
pub(crate) type VariadicFn = fn(&mut Heap, &[Value]) -> Result<Value, Error>;

/// The code of a builtin written as a native function of no arguments.
pub(crate) type NullaryFn = fn(&mut Heap) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its one argument.
pub(crate) type UnaryFn = fn(&mut Heap, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its two arguments.
pub(crate) type BinaryFn = fn(&mut Heap, Value, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its three
/// arguments.
pub(crate) type TernaryFn = fn(&mut Heap, Value, Value, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its one argument
/// and an optional second.
pub(crate) type UnaryOptionalFn = fn(&mut Heap, Value, Option<Value>) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its four
/// arguments.
pub(crate) type QuaternaryFn = fn(&mut Heap, Value, Value, Value, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its five
/// arguments.
pub(crate) type QuinaryFn =
    fn(&mut Heap, Value, Value, Value, Value, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of one, two or three
/// arguments and the range of elements the optional `start` and `end` after
/// them name.
pub(crate) type Ranged1Fn = fn(&mut Heap, Value, Bounds) -> Result<Value, Error>;
pub(crate) type Ranged2Fn = fn(&mut Heap, Value, Value, Bounds) -> Result<Value, Error>;
pub(crate) type Ranged3Fn = fn(&mut Heap, Value, Value, Value, Bounds) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its first argument
/// and the rest.
pub(crate) type LeadingFn = fn(&mut Heap, Value, &[Value]) -> Result<Value, Error>;

/// The code of a builtin that delivers two values, written as a function of
/// its one argument.
pub(crate) type UnaryTwoValuesFn = fn(Value) -> Result<[Value; 2], Error>;

/// The code of a builtin that delivers two values, written as a function of
/// its two arguments.
pub(crate) type BinaryTwoValuesFn = fn(Value, Value) -> Result<[Value; 2], Error>;

/// What a call of a builtin runs: a function, whose shape is the argument
/// counts it takes, or a protocol the VM carries out, which matches its
/// own.
#[derive(Clone, Copy)]
enum Body {
    Function(Direct),
    Protocol(Protocol),
}

/// A procedure every interpreter binds: its name and what a call of it
/// runs. The fields are private so that every row goes through a
/// constructor, which states the argument counts the builtin takes by the
/// signature of its function.
pub(crate) struct Builtin {
    name: &'static str,
    body: Body,
}

impl Builtin {
    /// The name the builtin is bound under.
    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    /// A new native procedure that is this builtin, with its name.
    pub(crate) fn alloc(&self, heap: &mut Heap) -> (Symbol, NativeHandle) {
        let name = heap.intern(self.name);
        let code = match self.body {
            Body::Function(function) => NativeCode::Function { name, function },
            Body::Protocol(protocol) => NativeCode::Carried(Carried::Protocol { name, protocol }),
        };
        (name, heap.alloc_native_slot(code))
    }

    const fn function(name: &'static str, function: Direct) -> Self {
        Self {
            name,
            body: Body::Function(function),
        }
    }

    pub(crate) const fn nullary(name: &'static str, f: NullaryFn) -> Self {
        Self::function(name, Direct::Nullary(f))
    }

    pub(crate) const fn unary(name: &'static str, f: UnaryFn) -> Self {
        Self::function(name, Direct::Unary(f))
    }

    pub(crate) const fn binary(name: &'static str, f: BinaryFn) -> Self {
        Self::function(name, Direct::Binary(f))
    }

    pub(crate) const fn ternary(name: &'static str, f: TernaryFn) -> Self {
        Self::function(name, Direct::Ternary(f))
    }

    pub(crate) const fn quaternary(name: &'static str, f: QuaternaryFn) -> Self {
        Self::function(name, Direct::Quaternary(f))
    }

    pub(crate) const fn quinary(name: &'static str, f: QuinaryFn) -> Self {
        Self::function(name, Direct::Quinary(f))
    }

    pub(crate) const fn unary_optional(name: &'static str, f: UnaryOptionalFn) -> Self {
        Self::function(name, Direct::UnaryOptional(f))
    }

    pub(crate) const fn ranged1(name: &'static str, f: Ranged1Fn) -> Self {
        Self::function(name, Direct::Ranged1(f))
    }

    pub(crate) const fn ranged2(name: &'static str, f: Ranged2Fn) -> Self {
        Self::function(name, Direct::Ranged2(f))
    }

    pub(crate) const fn ranged3(name: &'static str, f: Ranged3Fn) -> Self {
        Self::function(name, Direct::Ranged3(f))
    }

    pub(crate) const fn leading(name: &'static str, f: LeadingFn) -> Self {
        Self::function(name, Direct::Leading(f))
    }

    pub(crate) const fn chained(name: &'static str, f: VariadicFn) -> Self {
        Self::function(name, Direct::Chained(f))
    }

    pub(crate) const fn rest(name: &'static str, f: VariadicFn) -> Self {
        Self::function(name, Direct::Rest(f))
    }

    /// A builtin of `min` to `max` arguments, which `f` reads as a slice.
    pub(crate) const fn between(name: &'static str, min: u8, max: u8, f: VariadicFn) -> Self {
        assert!(min <= max, "a builtin takes some count of arguments");
        Self::function(
            name,
            Direct::Between {
                min,
                max,
                function: f,
            },
        )
    }

    /// The builtin of `op`. A call of it with the op's operand count
    /// compiles to the op itself.
    pub(crate) const fn op(name: &'static str, op: InlineOp) -> Self {
        Self::function(name, Direct::Op(op))
    }

    /// The builtin of the numeric op `op`, which is variadic.
    pub(crate) const fn inline(name: &'static str, op: NumericOp) -> Self {
        Self::op(name, InlineOp::Binary(BinaryOp::Numeric(op)))
    }

    /// The builtin the VM carries out as `operation`.
    pub(crate) const fn operation(name: &'static str, operation: Operation) -> Self {
        Self::protocol(name, Protocol::Operation(operation))
    }

    /// The builtin the VM carries out as `protocol`.
    pub(crate) const fn protocol(name: &'static str, protocol: Protocol) -> Self {
        Self {
            name,
            body: Body::Protocol(protocol),
        }
    }

    /// The composition of one argument that `name` spells.
    pub(crate) const fn composition(name: &'static str) -> Self {
        Self::function(name, Direct::Cxr(Path::spelled(name)))
    }
}

/// A value a provided library exports as a variable: its name and the
/// function that makes it.
pub(crate) struct Variable {
    name: &'static str,
    make: fn(&mut Heap) -> Value,
}

impl Variable {
    pub(crate) const fn new(name: &'static str, make: fn(&mut Heap) -> Value) -> Self {
        Self { name, make }
    }

    /// The name the variable is bound under.
    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    /// The variable's name, and a new value of it.
    pub(crate) fn alloc(&self, heap: &mut Heap) -> (Symbol, Value) {
        let name = heap.intern(self.name);
        (name, (self.make)(heap))
    }
}

impl UnaryOp {
    /// The value of the op's builtin called with `a`, or the error that call
    /// raises.
    #[inline]
    pub(crate) fn apply(self, heap: &mut Heap, a: Value) -> Result<Value, Error> {
        match self {
            Self::Car => lists::car(heap, a),
            Self::Cdr => lists::cdr(heap, a),
            Self::IsNull => Ok(Value::Bool(matches!(a, Value::EmptyList))),
            Self::IsPair => Ok(Value::Bool(matches!(a, Value::Pair(_)))),
            Self::Not => Ok(Value::Bool(!a.is_true())),
            Self::VectorLength => sequence::length::<VectorHandle>(heap, a),
            Self::StringLength => sequence::length::<StringHandle>(heap, a),
            Self::CharIs(class) => chars::is(class, a),
            Self::Sign(relation) => Ok(Value::Bool(relation.holds(a, Value::Fixnum(0))?)),
        }
    }
}

impl TernaryOp {
    /// The value of the op's builtin called with `a`, `b` and `c`, or the
    /// error that call raises.
    #[inline]
    pub(crate) fn apply(
        self,
        heap: &mut Heap,
        a: Value,
        b: Value,
        c: Value,
    ) -> Result<Value, Error> {
        match self {
            Self::VectorSet => sequence::set::<VectorHandle>(heap, a, b, c),
        }
    }
}

impl BinaryOp {
    /// The value of the op's builtin called with `a` and `b`, or the error
    /// that call raises.
    #[inline]
    pub(crate) fn apply(self, heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
        match self {
            Self::Numeric(op) => op.apply(a, b),
            Self::Eq => Ok(Value::Bool(eqv(a, b))),
            Self::Cons => Ok(Value::Pair(heap.cons(a, b))),
            Self::VectorRef => sequence::get::<VectorHandle>(heap, a, b),
            Self::StringRef => sequence::get::<StringHandle>(heap, a, b),
            Self::CompareChars(relation) => chars::holds(relation, a, b).map(Value::Bool),
        }
    }
}

impl Direct {
    /// Whether the code takes a call of `count` arguments, as
    /// [`Direct::call`] does: any other count raises the wrong-number error.
    pub(crate) fn accepts(self, count: usize) -> bool {
        match self {
            Self::Nullary(_) => count == 0,
            Self::Unary(_) | Self::Cxr(_) => count == 1,
            Self::Binary(_) => count == 2,
            Self::Ternary(_) => count == 3,
            Self::Quaternary(_) => count == 4,
            Self::Quinary(_) => count == 5,
            Self::UnaryOptional(_) => (1..=2).contains(&count),
            Self::Ranged1(_) => (1..=3).contains(&count),
            Self::Ranged2(_) => (2..=4).contains(&count),
            Self::Ranged3(_) => (3..=5).contains(&count),
            Self::Leading(_) => count >= 1,
            Self::Chained(_) => count >= 2,
            Self::Rest(_) => true,
            Self::Between { min, max, .. } => {
                (usize::from(min)..=usize::from(max)).contains(&count)
            }
            Self::Op(op) => op.accepts(count),
        }
    }

    /// The value of the call of this code, the code of the procedure
    /// `operator`, with `arguments`, or the error it raises: the
    /// wrong-number error when the code takes no call of that many.
    #[inline(always)]
    pub(crate) fn call(
        self,
        heap: &mut Heap,
        arguments: &[Value],
        operator: &Value,
    ) -> Result<Value, Error> {
        match self {
            Self::Nullary(f) => match arguments {
                [] => f(heap),
                _ => wrong_number(operator, arguments),
            },
            Self::Unary(f) => match *arguments {
                [a] => f(heap, a),
                _ => wrong_number(operator, arguments),
            },
            Self::Binary(f) => match *arguments {
                [a, b] => f(heap, a, b),
                _ => wrong_number(operator, arguments),
            },
            Self::Ternary(f) => match *arguments {
                [a, b, c] => f(heap, a, b, c),
                _ => wrong_number(operator, arguments),
            },
            Self::Quaternary(f) => match *arguments {
                [a, b, c, d] => f(heap, a, b, c, d),
                _ => wrong_number(operator, arguments),
            },
            Self::Quinary(f) => match *arguments {
                [a, b, c, d, e] => f(heap, a, b, c, d, e),
                _ => wrong_number(operator, arguments),
            },
            Self::UnaryOptional(f) => match *arguments {
                [a] => f(heap, a, None),
                [a, b] => f(heap, a, Some(b)),
                _ => wrong_number(operator, arguments),
            },
            Self::Ranged1(f) => match *arguments {
                [a, ref rest @ ..] if rest.len() <= 2 => f(heap, a, Bounds::trailing(rest)),
                _ => wrong_number(operator, arguments),
            },
            Self::Ranged2(f) => match *arguments {
                [a, b, ref rest @ ..] if rest.len() <= 2 => f(heap, a, b, Bounds::trailing(rest)),
                _ => wrong_number(operator, arguments),
            },
            Self::Ranged3(f) => match *arguments {
                [a, b, c, ref rest @ ..] if rest.len() <= 2 => {
                    f(heap, a, b, c, Bounds::trailing(rest))
                }
                _ => wrong_number(operator, arguments),
            },
            Self::Leading(f) => match *arguments {
                [first, ref rest @ ..] => f(heap, first, rest),
                [] => wrong_number(operator, arguments),
            },
            Self::Chained(f) => match arguments {
                [_, _, ..] => f(heap, arguments),
                _ => wrong_number(operator, arguments),
            },
            Self::Rest(f) => f(heap, arguments),
            Self::Between { min, max, function } => {
                if (usize::from(min)..=usize::from(max)).contains(&arguments.len()) {
                    function(heap, arguments)
                } else {
                    wrong_number(operator, arguments)
                }
            }
            Self::Op(op) => op.call(heap, arguments, operator),
            Self::Cxr(path) => match *arguments {
                [a] => path.follow(heap, a),
                _ => wrong_number(operator, arguments),
            },
        }
    }
}

impl TwoValues {
    /// Whether the code takes a call of `count` arguments, as
    /// [`TwoValues::call`] does.
    fn accepts(self, count: usize) -> bool {
        match self {
            Self::Unary(_) => count == 1,
            Self::Binary(_) => count == 2,
        }
    }

    /// The two values of the call of this code, the code of the procedure
    /// `operator`, with `arguments`, or the error it raises: the
    /// wrong-number error when the code takes no call of that many.
    pub(crate) fn call(self, arguments: &[Value], operator: &Value) -> Result<[Value; 2], Error> {
        match (self, arguments) {
            (Self::Unary(f), &[a]) => f(a),
            (Self::Binary(f), &[a, b]) => f(a, b),
            _ => wrong_number(operator, arguments),
        }
    }
}

impl InlineOp {
    /// Whether the op's builtin takes a call of `count` arguments, as
    /// [`InlineOp::call`] does.
    fn accepts(self, count: usize) -> bool {
        use Arithmetic::{Add, Multiply, Subtract};
        match self {
            Self::Unary(_) => count == 1,
            Self::Ternary(_) => count == 3,
            Self::Binary(BinaryOp::Numeric(NumericOp::Arithmetic(Add | Multiply))) => true,
            Self::Binary(BinaryOp::Numeric(NumericOp::Arithmetic(Subtract))) => count >= 1,
            Self::Binary(BinaryOp::Numeric(NumericOp::Compare(_)) | BinaryOp::CompareChars(_)) => {
                count >= 2
            }
            Self::Binary(
                BinaryOp::Cons | BinaryOp::Eq | BinaryOp::VectorRef | BinaryOp::StringRef,
            ) => count == 2,
        }
    }

    /// The value of the op's builtin called with `arguments`, or the error
    /// that call raises.
    fn call(self, heap: &mut Heap, arguments: &[Value], operator: &Value) -> Result<Value, Error> {
        use Arithmetic::{Add, Multiply, Subtract};
        match self {
            Self::Unary(op) => match *arguments {
                [a] => op.apply(heap, a),
                _ => wrong_number(operator, arguments),
            },
            Self::Ternary(op) => match *arguments {
                [a, b, c] => op.apply(heap, a, b, c),
                _ => wrong_number(operator, arguments),
            },
            Self::Binary(BinaryOp::Numeric(NumericOp::Arithmetic(Add))) => numbers::sum(arguments),
            Self::Binary(BinaryOp::Numeric(NumericOp::Arithmetic(Multiply))) => {
                numbers::product(arguments)
            }
            Self::Binary(BinaryOp::Numeric(NumericOp::Arithmetic(Subtract))) => match *arguments {
                [first, ref rest @ ..] => numbers::difference(first, rest),
                [] => wrong_number(operator, arguments),
            },
            Self::Binary(BinaryOp::Numeric(NumericOp::Compare(relation))) => match arguments {
                [_, _, ..] => numbers::chain(relation, arguments),
                _ => wrong_number(operator, arguments),
            },
            Self::Binary(BinaryOp::CompareChars(relation)) => match arguments {
                [_, _, ..] => chars::chain(relation, arguments),
                _ => wrong_number(operator, arguments),
            },
            Self::Binary(
                op @ (BinaryOp::Cons | BinaryOp::Eq | BinaryOp::VectorRef | BinaryOp::StringRef),
            ) => match *arguments {
                [a, b] => op.apply(heap, a, b),
                _ => wrong_number(operator, arguments),
            },
        }
    }
}

/// The wrong-number error of a call of `operator` with `arguments`, a count
/// its code takes no call of.
#[cold]
#[inline(never)]
fn wrong_number<T>(operator: &Value, arguments: &[Value]) -> Result<T, Error> {
    Err(Error::wrong_number_of_arguments(*operator, arguments.len()))
}

impl Closed {
    /// Whether the closure takes a call of `count` arguments, as
    /// [`call_closed`] does.
    pub(crate) fn accepts(&self, count: usize) -> bool {
        match self {
            Self::Nullary(_) | Self::Environment(EnvironmentFn::Interaction(_)) => count == 0,
            Self::Unary(_) | Self::Environment(EnvironmentFn::Report(..)) => count == 1,
        }
    }
}

/// The value of the call of `closed`, the code of the procedure `operator`,
/// with `arguments`, or the error it raises.
#[inline(always)]
pub(crate) fn call_closed(
    closed: &Closed,
    heap: &mut Heap,
    arguments: &[Value],
    operator: &Value,
) -> Result<Value, Error> {
    match (closed, arguments) {
        (Closed::Nullary(f), []) => f(heap),
        (Closed::Unary(f), &[a]) => f(heap, a),
        (Closed::Environment(EnvironmentFn::Interaction(environment)), []) => {
            Ok(Value::Environment(*environment))
        }
        (Closed::Environment(EnvironmentFn::Report(environment, report)), &[version]) => {
            match version {
                Value::Fixnum(REPORT_VERSION) => Ok(Value::Environment(report_environment(
                    heap,
                    *environment,
                    *report,
                ))),
                _ => Err(Error::unsupported_report_version(version)),
            }
        }
        _ => wrong_number(operator, arguments),
    }
}

/// The environment of `report`, `environment`, which its procedure
/// returns. The interpreter makes it open and empty, and the first call
/// fills it from the standard environment and seals it, so an interpreter
/// that never asks for it never builds it.
fn report_environment(
    heap: &mut Heap,
    environment: EnvironmentHandle,
    report: Report,
) -> EnvironmentHandle {
    if heap.environment(environment).is_sealed() {
        return environment;
    }
    let standard = heap.standard();
    let mut imports = library::r5rs_exports(heap, standard);
    if let Report::Null = report {
        imports.retain(|(_, export)| !export.is_variable());
    }
    heap.environment_mut(environment, |environment, _| {
        environment
            .import_all(standard, imports)
            .expect("the names of a library are distinct");
        environment.seal();
    });
    environment
}

/// `value` as a count or an index, for an argument whose template is k.
pub(crate) fn index(value: Value) -> Result<usize, Error> {
    value
        .index()
        .ok_or_else(|| Error::not_an_exact_nonnegative_integer(value))
}

/// `value` as an exact integer, for an argument whose template is an
/// integer that may be negative.
pub(crate) fn exact_integer(value: Value) -> Result<i64, Error> {
    match value {
        Value::Fixnum(n) => Ok(n),
        _ => Err(Error::not_an_exact_integer(value)),
    }
}

/// The argument count of a call of `member` or `assoc` without its optional
/// `compare` argument, which compares with `equal?` and calls nothing back.
const WITHOUT_COMPARE: usize = 2;

impl Protocol {
    /// Whether the VM takes a call of `count` arguments, as resolving the
    /// call of the protocol's native does; a loop's `member` or `assoc`
    /// takes its two arguments as [`Loop::native`].
    pub(crate) fn accepts(self, count: usize) -> bool {
        match self {
            Self::Apply | Self::Loop(Loop::List(ListLoop::Map | ListLoop::ForEach)) => count >= 2,
            Self::Loop(Loop::Indexed(..)) => count >= 2,
            Self::Loop(Loop::List(ListLoop::Member | ListLoop::Assoc)) => (2..=3).contains(&count),
            Self::Values | Self::Environment => true,
            Self::TwoValues(two) => two.accepts(count),
            Self::CallWithValues
            | Self::WithExceptionHandler
            | Self::Guard
            | Self::Eval
            | Self::CallWithPort
            | Self::CallWithFile(_) => count == 2,
            Self::Raise(_) | Self::CallWithCurrentContinuation | Self::Force => count == 1,
            Self::Error | Self::Parameterize => count >= 1,
            Self::DynamicWind => count == 3,
            Self::MakeParameter => (1..=2).contains(&count),
            Self::Exit(_) => count <= 1,
            Self::Operation(operation) => operation.accepts(count),
        }
    }
}

impl Loop {
    /// The native a call of `argc` arguments runs in place of a loop frame.
    pub(crate) fn native(self, argc: usize) -> Option<BinaryFn> {
        if argc != WITHOUT_COMPARE {
            return None;
        }
        match self {
            Self::List(ListLoop::Member) => Some(lists::member),
            Self::List(ListLoop::Assoc) => Some(lists::assoc),
            Self::List(ListLoop::Map | ListLoop::ForEach) | Self::Indexed(..) => None,
        }
    }
}

/// The builtins the VM carries out, each under its report name.
const PROTOCOLS: &[Builtin] = &[
    Builtin::protocol("apply", Protocol::Apply),
    Builtin::protocol("values", Protocol::Values),
    Builtin::protocol("call-with-values", Protocol::CallWithValues),
    Builtin::protocol("with-exception-handler", Protocol::WithExceptionHandler),
    Builtin::protocol("raise", Protocol::Raise(Raise::NonContinuable)),
    Builtin::protocol("raise-continuable", Protocol::Raise(Raise::Continuable)),
    Builtin::protocol("error", Protocol::Error),
    Builtin::protocol(
        "call-with-current-continuation",
        Protocol::CallWithCurrentContinuation,
    ),
    Builtin::protocol("dynamic-wind", Protocol::DynamicWind),
    Builtin::protocol("eval", Protocol::Eval),
    Builtin::protocol("environment", Protocol::Environment),
    Builtin::protocol("call-with-port", Protocol::CallWithPort),
    Builtin::protocol(
        "call-with-input-file",
        Protocol::CallWithFile(Direction::Input),
    ),
    Builtin::protocol(
        "call-with-output-file",
        Protocol::CallWithFile(Direction::Output),
    ),
    Builtin::protocol("exit", Protocol::Exit(Exit::Exit)),
    Builtin::protocol("emergency-exit", Protocol::Exit(Exit::Emergency)),
    Builtin::protocol("make-parameter", Protocol::MakeParameter),
    Builtin::protocol("map", Protocol::Loop(Loop::List(ListLoop::Map))),
    Builtin::protocol("for-each", Protocol::Loop(Loop::List(ListLoop::ForEach))),
    Builtin::protocol("member", Protocol::Loop(Loop::List(ListLoop::Member))),
    Builtin::protocol("assoc", Protocol::Loop(Loop::List(ListLoop::Assoc))),
    Builtin::protocol(
        "string-map",
        Protocol::Loop(Loop::Indexed(Sequence::String, IndexedLoop::Map)),
    ),
    Builtin::protocol(
        "string-for-each",
        Protocol::Loop(Loop::Indexed(Sequence::String, IndexedLoop::ForEach)),
    ),
    Builtin::protocol(
        "vector-map",
        Protocol::Loop(Loop::Indexed(Sequence::Vector, IndexedLoop::Map)),
    ),
    Builtin::protocol(
        "vector-for-each",
        Protocol::Loop(Loop::Indexed(Sequence::Vector, IndexedLoop::ForEach)),
    ),
];

/// Each alias with the builtin's report name it binds to the same
/// procedure. R7RS Appendix A, of `(scheme r5rs)`: "the exact and inexact
/// procedures appear under their R5RS names inexact->exact and
/// exact->inexact respectively."
const ALIASES: &[(&str, &str)] = &[
    ("call/cc", "call-with-current-continuation"),
    ("exact->inexact", "inexact"),
    ("inexact->exact", "exact"),
];

/// Every builtin, in one table per module that defines some.
const TABLES: &[&[Builtin]] = &[
    PROTOCOLS,
    control::PROCEDURES,
    numbers::PROCEDURES,
    lists::PROCEDURES,
    equivalence::PROCEDURES,
    booleans::PROCEDURES,
    symbols::PROCEDURES,
    chars::PROCEDURES,
    strings::PROCEDURES,
    vectors::PROCEDURES,
    bytevectors::PROCEDURES,
    features::PROCEDURES,
    ports::PROCEDURES,
    host::PROCEDURES,
];

/// The report name of every builtin in [`TABLES`].
#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    TABLES.iter().copied().flatten().map(|builtin| builtin.name)
}

/// The one version `scheme-report-environment` and `null-environment`
/// accept. R7RS §6.12: "If version is equal to 5, corresponding to R5RS".
const REPORT_VERSION: i64 = 5;

/// The environments whose handles the procedures that name them hold.
#[derive(Clone, Copy)]
pub(crate) struct Environments {
    /// What `interaction-environment` returns, and what `load` loads into
    /// when a call names no environment.
    pub(crate) interaction: EnvironmentHandle,
    /// What `scheme-report-environment` returns.
    pub(crate) report: EnvironmentHandle,
    /// What `null-environment` returns.
    pub(crate) null: EnvironmentHandle,
}

/// Allocates each builtin, each in a location of its own that holds it,
/// and a location for each alias that holds the procedure it aliases, and
/// the locations of the procedures that name one of `environments`. The
/// initial ports read and write the streams of `host`, and its other natives
/// answer from it. Returns each name with its location.
pub(crate) fn standard_variables(
    heap: &mut Heap,
    environments: Environments,
    mut host: Option<Box<dyn Host>>,
) -> Vec<(Symbol, GlobalSlot)> {
    let mut variables = Vec::new();
    for builtin in TABLES.iter().copied().flatten() {
        let (name, native) = builtin.alloc(heap);
        variables.push(located(heap, name, Value::Native(native)));
    }
    for &(alias, name) in ALIASES {
        let name = heap.intern(name);
        let &(_, named) = variables
            .iter()
            .find(|&&(builtin, _)| builtin == name)
            .expect("an alias names a builtin");
        let procedure = *heap
            .locations()
            .get(named)
            .expect("a builtin's location holds it");
        let alias = heap.intern(alias);
        variables.push(located(heap, alias, procedure));
    }
    let streams = host.as_mut().map(|host| Streams {
        input: host.input(),
        output: host.output(),
        error: host.error(),
    });
    let host: Option<Rc<dyn Host>> = host.map(Rc::from);
    let natives = ports::natives(heap, streams)
        .into_iter()
        .chain(host::natives(heap, host));
    for (name, native) in natives {
        variables.push(located(heap, name, Value::Native(native)));
    }
    for (name, procedure) in interaction_procedures(heap, environments.interaction) {
        variables.push(located(heap, name, Value::Native(procedure)));
    }
    for (name, function) in [
        (
            "scheme-report-environment",
            EnvironmentFn::Report(environments.report, Report::Full),
        ),
        (
            "null-environment",
            EnvironmentFn::Report(environments.null, Report::Null),
        ),
    ] {
        let name = heap.intern(name);
        let procedure = heap.alloc_closed(name, Closed::Environment(function));
        variables.push(located(heap, name, Value::Native(procedure)));
    }
    variables
}

/// The procedures that name the interaction environment `environment`:
/// `load`, which loads into it when a call names no environment, and
/// `interaction-environment`, which returns it.
pub(crate) fn interaction_procedures(
    heap: &mut Heap,
    environment: EnvironmentHandle,
) -> [(Symbol, NativeHandle); 2] {
    let load = heap.intern("load");
    let interaction = heap.intern("interaction-environment");
    let returning = Closed::Environment(EnvironmentFn::Interaction(environment));
    [
        (
            load,
            heap.alloc_native_slot(NativeCode::Carried(Carried::Load {
                name: load,
                environment,
            })),
        ),
        (interaction, heap.alloc_closed(interaction, returning)),
    ]
}

/// `name` with a new constant location that holds `value`.
pub(crate) fn located(heap: &mut Heap, name: Symbol, value: Value) -> (Symbol, GlobalSlot) {
    (name, heap.locations_mut().constant(name, value))
}
