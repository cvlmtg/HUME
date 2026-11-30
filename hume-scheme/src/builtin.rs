//! The builtin procedures: the standard environment's variables, and what
//! each inline op computes.

use std::rc::Rc;

use crate::code::{
    Arity, BinaryOp, Direct, Exit, IndexedLoop, InlineOp, ListLoop, Loop, NumericOp, Protocol,
    Raise, Sequence, UnaryOp,
};
use crate::error::Error;
use crate::globals::GlobalSlot;
use crate::heap::{Carried, EnvironmentHandle, Heap, NativeCode, NativeFn, NativeHandle};
use crate::host::Host;
use crate::lists::Path;
use crate::ports::{Direction, Streams};
use crate::symbol::{Symbol, SymbolTable};
use crate::value::{Value, eqv};
use crate::{
    booleans, bytevectors, chars, control, equivalence, features, host, lists, numbers, ports,
    strings, symbols, vectors,
};

/// The code of a builtin written as a native function of a slice of its
/// arguments: a variadic builtin, or one with optional arguments.
pub(crate) type VariadicFn = fn(&mut Heap, &mut SymbolTable, &[Value]) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its one argument.
pub(crate) type UnaryFn = fn(&mut Heap, &mut SymbolTable, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its two arguments.
pub(crate) type BinaryFn = fn(&mut Heap, &mut SymbolTable, Value, Value) -> Result<Value, Error>;

/// The code of a builtin written as a native function of its three
/// arguments.
pub(crate) type TernaryFn =
    fn(&mut Heap, &mut SymbolTable, Value, Value, Value) -> Result<Value, Error>;

/// What a call of a builtin runs. A body whose argument count its code
/// fixes carries no arity of its own.
#[derive(Clone, Copy)]
enum Body {
    Unary(UnaryFn),
    Binary(BinaryFn),
    Ternary(TernaryFn),
    /// A function of the arguments of a call whose count `arity` accepts.
    Variadic {
        arity: Arity,
        f: VariadicFn,
    },
    /// [`InlineOp::call`]. A call of the builtin with the op's operand count
    /// compiles to the op itself.
    Inline {
        arity: Arity,
        op: InlineOp,
    },
    /// The composition of `car` and `cdr` steps the builtin's name spells.
    Cxr(Path),
    Protocol {
        arity: Arity,
        protocol: Protocol,
    },
}

impl Body {
    /// The argument counts a call of the builtin may pass.
    const fn arity(self) -> Arity {
        match self {
            Self::Unary(_) | Self::Cxr(_) => Arity::Exactly(1),
            Self::Binary(_) => Arity::Exactly(2),
            Self::Ternary(_) => Arity::Exactly(3),
            Self::Variadic { arity, .. }
            | Self::Inline { arity, .. }
            | Self::Protocol { arity, .. } => arity,
        }
    }
}

/// A procedure every interpreter binds: its name and what a call of it
/// runs. The fields are private so that every row goes through a
/// constructor: [`Builtin::op`] gives an op the arity of its operand count
/// alone, and [`Builtin::inline`] gives a numeric op the arity of its
/// variadic procedure.
pub(crate) struct Builtin {
    name: &'static str,
    body: Body,
}

impl Builtin {
    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    /// A new native procedure that is this builtin.
    pub(crate) fn alloc(&self, heap: &mut Heap, symbols: &mut SymbolTable) -> NativeHandle {
        let name = symbols.intern(self.name);
        let function = |function| NativeCode::Function { name, function };
        let code = match self.body {
            Body::Unary(f) => function(Direct::Unary(f)),
            Body::Binary(f) => function(Direct::Binary(f)),
            Body::Ternary(f) => function(Direct::Ternary(f)),
            Body::Variadic { f, .. } => function(Direct::Variadic(f)),
            Body::Inline { op, .. } => function(Direct::Op(op)),
            Body::Cxr(path) => function(Direct::Cxr(path)),
            Body::Protocol { protocol, .. } => {
                NativeCode::Carried(Carried::Protocol { name, protocol })
            }
        };
        heap.alloc_native_slot(self.body.arity(), code)
    }

    pub(crate) const fn unary(name: &'static str, f: UnaryFn) -> Self {
        Self {
            name,
            body: Body::Unary(f),
        }
    }

    pub(crate) const fn binary(name: &'static str, f: BinaryFn) -> Self {
        Self {
            name,
            body: Body::Binary(f),
        }
    }

    pub(crate) const fn ternary(name: &'static str, f: TernaryFn) -> Self {
        Self {
            name,
            body: Body::Ternary(f),
        }
    }

    /// The builtin that runs `f` on a call whose argument count `arity`
    /// accepts.
    pub(crate) const fn variadic(name: &'static str, arity: Arity, f: VariadicFn) -> Self {
        Self {
            name,
            body: Body::Variadic { arity, f },
        }
    }

    /// The variadic builtin of a numeric op, which accepts the counts
    /// `arity` admits. A call of it with two arguments compiles to the op,
    /// so `arity` admits two.
    pub(crate) const fn inline(name: &'static str, arity: Arity, op: NumericOp) -> Self {
        Self {
            name,
            body: Body::Inline {
                arity,
                op: InlineOp::Binary(BinaryOp::Numeric(op)),
            },
        }
    }

    /// The builtin of `op`, which accepts the op's operand count alone.
    pub(crate) const fn op(name: &'static str, op: InlineOp) -> Self {
        Self {
            name,
            body: Body::Inline {
                arity: Arity::Exactly(op.operands() as usize),
                op,
            },
        }
    }

    /// The builtin the VM carries out as `protocol`.
    pub(crate) const fn protocol(name: &'static str, arity: Arity, protocol: Protocol) -> Self {
        Self {
            name,
            body: Body::Protocol { arity, protocol },
        }
    }

    /// The composition of one argument that `name` spells.
    pub(crate) const fn composition(name: &'static str) -> Self {
        Self {
            name,
            body: Body::Cxr(Path::spelled(name)),
        }
    }
}

impl UnaryOp {
    /// The value of the op's builtin called with `a`, or the error that call
    /// raises.
    #[inline]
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
    #[inline]
    pub(crate) fn apply(self, heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
        match self {
            Self::Numeric(op) => op.apply(a, b),
            Self::Eq => Ok(Value::Bool(eqv(a, b))),
            Self::Cons => Ok(Value::Pair(heap.cons(a, b))),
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

impl Direct {
    /// The value of the call of this code with `arguments`, or the error it
    /// raises.
    #[inline(always)]
    pub(crate) fn call(
        &self,
        heap: &mut Heap,
        symbols: &mut SymbolTable,
        arguments: &[Value],
    ) -> Result<Value, Error> {
        match (self, arguments) {
            (Self::Unary(f), &[a]) => f(heap, symbols, a),
            (Self::Binary(f), &[a, b]) => f(heap, symbols, a, b),
            (Self::Ternary(f), &[a, b, c]) => f(heap, symbols, a, b, c),
            (Self::Variadic(f), _) => f(heap, symbols, arguments),
            (Self::Op(op), _) => op.call(heap, arguments),
            (Self::Cxr(path), &[a]) => path.follow(heap, a),
            (Self::Registered(f), _) => registered(f.as_ref(), heap, symbols, arguments),
            (Self::Unary(_) | Self::Binary(_) | Self::Ternary(_) | Self::Cxr(_), _) => {
                unreachable!("the native's arity admits its function's argument count alone")
            }
        }
    }
}

/// The value of the call of the embedder's native `f` with `arguments`, or
/// the error it raises. Panics, as [`Heap::admit`] does, if the value or an
/// irritant of the error is a symbol another symbol table interned.
#[inline]
fn registered(
    f: &dyn NativeFn,
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    match f(heap, symbols, arguments) {
        Ok(value) => {
            heap.admit(value);
            Ok(value)
        }
        Err(error) => {
            admit_irritants(heap, &error);
            Err(error)
        }
    }
}

#[cold]
fn admit_irritants(heap: &Heap, error: &Error) {
    for &irritant in error.irritants() {
        heap.admit(irritant);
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

/// The argument count of a call of `member` or `assoc` without its optional
/// `compare` argument, which compares with `equal?` and calls nothing back.
const WITHOUT_COMPARE: usize = 2;

impl Loop {
    /// The native a call of `argc` arguments runs in place of a loop frame.
    pub(crate) fn native(self, argc: usize) -> Option<VariadicFn> {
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
    Builtin::protocol("apply", Arity::AtLeast(2), Protocol::Apply),
    Builtin::protocol("values", Arity::AtLeast(0), Protocol::Values),
    Builtin::protocol(
        "call-with-values",
        Arity::Exactly(2),
        Protocol::CallWithValues,
    ),
    Builtin::protocol(
        "with-exception-handler",
        Arity::Exactly(2),
        Protocol::WithExceptionHandler,
    ),
    Builtin::protocol(
        "raise",
        Arity::Exactly(1),
        Protocol::Raise(Raise::NonContinuable),
    ),
    Builtin::protocol(
        "raise-continuable",
        Arity::Exactly(1),
        Protocol::Raise(Raise::Continuable),
    ),
    Builtin::protocol("error", Arity::AtLeast(1), Protocol::Raise(Raise::Error)),
    Builtin::protocol(
        "call-with-current-continuation",
        Arity::Exactly(1),
        Protocol::CallWithCurrentContinuation,
    ),
    Builtin::protocol("dynamic-wind", Arity::Exactly(3), Protocol::DynamicWind),
    Builtin::protocol("eval", Arity::Exactly(2), Protocol::Eval),
    Builtin::protocol("environment", Arity::AtLeast(0), Protocol::Environment),
    Builtin::protocol("load", Arity::Between { min: 1, max: 2 }, Protocol::Load),
    Builtin::protocol("call-with-port", Arity::Exactly(2), Protocol::CallWithPort),
    Builtin::protocol(
        "call-with-input-file",
        Arity::Exactly(2),
        Protocol::CallWithFile(Direction::Input),
    ),
    Builtin::protocol(
        "call-with-output-file",
        Arity::Exactly(2),
        Protocol::CallWithFile(Direction::Output),
    ),
    Builtin::protocol(
        "exit",
        Arity::Between { min: 0, max: 1 },
        Protocol::Exit(Exit::Exit),
    ),
    Builtin::protocol(
        "emergency-exit",
        Arity::Between { min: 0, max: 1 },
        Protocol::Exit(Exit::Emergency),
    ),
    Builtin::protocol(
        "make-parameter",
        Arity::Between { min: 1, max: 2 },
        Protocol::MakeParameter,
    ),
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
        Arity::Between {
            min: WITHOUT_COMPARE,
            max: WITHOUT_COMPARE + 1,
        },
        Protocol::Loop(Loop::List(ListLoop::Member)),
    ),
    Builtin::protocol(
        "assoc",
        Arity::Between {
            min: WITHOUT_COMPARE,
            max: WITHOUT_COMPARE + 1,
        },
        Protocol::Loop(Loop::List(ListLoop::Assoc)),
    ),
    Builtin::protocol(
        "string-map",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::Indexed(Sequence::String, IndexedLoop::Map)),
    ),
    Builtin::protocol(
        "string-for-each",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::Indexed(Sequence::String, IndexedLoop::ForEach)),
    ),
    Builtin::protocol(
        "vector-map",
        Arity::AtLeast(2),
        Protocol::Loop(Loop::Indexed(Sequence::Vector, IndexedLoop::Map)),
    ),
    Builtin::protocol(
        "vector-for-each",
        Arity::AtLeast(2),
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
    TABLES.iter().copied().flatten().map(Builtin::name)
}

/// The one version `scheme-report-environment` and `null-environment`
/// accept. R7RS §6.12: "If version is equal to 5, corresponding to R5RS".
const REPORT_VERSION: i64 = 5;

/// The environments whose handles the procedures that return them hold.
#[derive(Clone, Copy)]
pub(crate) struct Environments {
    /// What `interaction-environment` returns.
    pub(crate) interaction: EnvironmentHandle,
    /// What `scheme-report-environment` returns.
    pub(crate) report: EnvironmentHandle,
    /// What `null-environment` returns.
    pub(crate) null: EnvironmentHandle,
}

/// Allocates each builtin, each in a location of its own that holds it,
/// and a location for each alias that holds the procedure it aliases, and
/// the locations of the procedures that return one of `environments`. The
/// initial ports read and write the streams of `host`, and its other natives
/// answer from it. Returns each name with its location.
pub(crate) fn standard_variables(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    environments: Environments,
    mut host: Option<Box<dyn Host>>,
) -> Vec<(Symbol, GlobalSlot)> {
    let mut variables = Vec::new();
    for builtin in TABLES.iter().copied().flatten() {
        let native = builtin.alloc(heap, symbols);
        let name = builtin.name();
        variables.push(located(heap, symbols.intern(name), Value::Native(native)));
    }
    for &(alias, name) in ALIASES {
        let name = symbols.intern(name);
        let &(_, named) = variables
            .iter()
            .find(|&&(builtin, _)| builtin == name)
            .expect("an alias names a builtin");
        let procedure = heap
            .locations()
            .get(named)
            .expect("a builtin's location holds it");
        variables.push(located(heap, symbols.intern(alias), procedure));
    }
    let streams = host.as_mut().map(|host| Streams {
        input: host.input(),
        output: host.output(),
        error: host.error(),
    });
    let host: Option<Rc<dyn Host>> = host.map(Rc::from);
    let natives = ports::natives(heap, symbols, streams)
        .into_iter()
        .chain(host::natives(heap, symbols, host));
    for (name, native) in natives {
        variables.push(located(heap, name, Value::Native(native)));
    }
    let name = symbols.intern("interaction-environment");
    let procedure = heap.alloc_native(name, Arity::Exactly(0), move |_, _, _| {
        Ok(Value::Environment(environments.interaction))
    });
    variables.push(located(heap, name, Value::Native(procedure)));
    for (name, environment) in [
        ("scheme-report-environment", environments.report),
        ("null-environment", environments.null),
    ] {
        let name = symbols.intern(name);
        let procedure =
            heap.alloc_native(
                name,
                Arity::Exactly(1),
                move |_, _, arguments| match arguments[0] {
                    Value::Fixnum(REPORT_VERSION) => Ok(Value::Environment(environment)),
                    version => Err(Error::unsupported_report_version(version)),
                },
            );
        variables.push(located(heap, name, Value::Native(procedure)));
    }
    variables
}

/// `name` with a new location that holds `value`.
fn located(heap: &mut Heap, name: Symbol, value: Value) -> (Symbol, GlobalSlot) {
    (name, heap.locations_mut().bound(name, value))
}
