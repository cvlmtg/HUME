//! The builtin procedures: the standard environment's variables, and what
//! each inline op computes.

use std::cmp::Ordering;
use std::ops::Range;
use std::rc::Rc;

use crate::code::{
    Arity, BinaryOp, Direct, Exit, IndexedLoop, InlineOp, ListLoop, Loop, NumericOp, Protocol,
    Raise, Relation, Sequence, UnaryOp,
};
use crate::error::Error;
use crate::globals::GlobalSlot;
use crate::heap::{
    Carried, EnvironmentHandle, Freezable, Heap, NativeCode, NativeHandle, OutOfMemory, Writable,
    concatenated,
};
use crate::host::Host;
use crate::lists::Path;
use crate::ports::{Direction, Streams};
use crate::symbol::{Symbol, SymbolTable};
use crate::value::{Value, eqv};
use crate::{
    booleans, bytevectors, chars, control, equivalence, features, host, lists, numbers, ports,
    strings, symbols, vectors,
};

/// The code of a builtin written as a native function.
pub(crate) type BuiltinFn = fn(&mut Heap, &mut SymbolTable, &[Value]) -> Result<Value, Error>;

/// What a call of a builtin runs.
#[derive(Clone, Copy)]
pub(crate) enum Body {
    Native(BuiltinFn),
    /// [`InlineOp::call`]. A call of the builtin with the op's operand count
    /// compiles to the op itself.
    Inline(InlineOp),
    /// The composition of `car` and `cdr` steps the builtin's name spells.
    Cxr(Path),
    Protocol(Protocol),
}

/// A procedure every interpreter binds: its name, the argument counts it
/// accepts, and what a call of it runs. The fields are private so that every
/// row goes through a constructor: [`Builtin::op`] gives an op the arity of
/// its operand count alone, and [`Builtin::inline`] gives a numeric op the
/// arity of its variadic procedure.
pub(crate) struct Builtin {
    name: &'static str,
    arity: Arity,
    body: Body,
}

impl Builtin {
    pub(crate) const fn name(&self) -> &'static str {
        self.name
    }

    /// A new native procedure that is this builtin.
    pub(crate) fn alloc(&self, heap: &mut Heap, symbols: &mut SymbolTable) -> NativeHandle {
        let name = symbols.intern(self.name);
        let code = match self.body {
            Body::Native(function) => NativeCode::Function {
                name,
                function: Direct::Builtin(function),
            },
            Body::Inline(op) => NativeCode::Function {
                name,
                function: Direct::Op(op),
            },
            Body::Cxr(path) => NativeCode::Function {
                name,
                function: Direct::Cxr(path),
            },
            Body::Protocol(protocol) => NativeCode::Carried(Carried::Protocol { name, protocol }),
        };
        heap.alloc_native_slot(self.arity, code)
    }

    pub(crate) const fn native(name: &'static str, arity: Arity, function: BuiltinFn) -> Self {
        Self {
            name,
            arity,
            body: Body::Native(function),
        }
    }

    /// The variadic builtin of a numeric op, which accepts the counts
    /// `arity` admits. A call of it with two arguments compiles to the op,
    /// so `arity` admits two.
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
            Self::Cons => Ok(Value::Pair(heap.alloc_pair(a, b))),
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
        match self {
            Self::Builtin(function) => function(heap, symbols, arguments),
            Self::Op(op) => op.call(heap, arguments),
            Self::Cxr(path) => path.follow(heap, arguments[0]),
            Self::Registered(function) => function(heap, symbols, arguments),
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

/// A string, vector or bytevector: an object whose elements the indices
/// below its length name.
pub(crate) trait Indexed: Freezable {
    /// `value` as this kind of object, for an argument whose template names
    /// the kind.
    fn narrow(value: Value) -> Result<Self, Error>;

    /// The number of elements.
    fn length(self, heap: &Heap) -> usize;

    /// Element `k`, or `None` when `k` is not below the length.
    fn get(self, heap: &Heap, k: usize) -> Option<Value>;

    /// Copies the elements `range` of `from` to those of `to` from `at`, as
    /// they were before the copy when the two are one object. Panics when
    /// either range runs past its object's end.
    fn copy(heap: &mut Heap, to: Writable<Self>, at: usize, from: Self, range: Range<usize>);
}

/// A vector or a bytevector: an [`Indexed`] object that stores its elements
/// as a slice.
pub(crate) trait Sliced: Indexed {
    type Element: Copy;

    fn elements(self, heap: &Heap) -> &[Self::Element];

    /// A new object of `elements`, as a value.
    fn alloc(heap: &mut Heap, elements: Vec<Self::Element>) -> Value;
}

/// `string-copy!`, `vector-copy!` and `bytevector-copy!`. "It is an error if
/// at is less than zero or greater than the length of to. It is also an
/// error if (- (vector-length to) at) is less than (- end start)." An
/// overlapping copy within one object takes place "as if the source is first
/// copied into a temporary vector and then into the destination", which
/// [`Indexed::copy`] does without one.
pub(crate) fn copy_into<S: Indexed>(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let to = S::narrow(arguments[0])?;
    let out_of_range = || Error::index_out_of_range(arguments[1], arguments[0]);
    // `at` may be the length itself. It is narrowed before the source
    // arguments, so an `at` past the end is reported before them.
    let at = index(arguments[1])?;
    let room = to.length(heap).checked_sub(at).ok_or_else(out_of_range)?;
    let (from, source) = range_of::<S>(heap, arguments[2], &arguments[3..])?;
    if room < source.len() {
        return Err(out_of_range());
    }
    let to = heap.writable(to)?;
    S::copy(heap, to, at, from, source);
    Ok(Value::Unspecified)
}

/// `vector-copy` and `bytevector-copy`: the elements of the range, in a new
/// object.
pub(crate) fn copy<S: Sliced>(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (object, range) = range_of::<S>(heap, arguments[0], &arguments[1..])?;
    let elements = object.elements(heap)[range].to_vec();
    Ok(S::alloc(heap, elements))
}

/// `vector-append` and `bytevector-append`: the elements of every argument in
/// order, in a new object.
pub(crate) fn append<S: Sliced>(
    heap: &mut Heap,
    _: &mut SymbolTable,
    arguments: &[Value],
) -> Result<Value, Error> {
    let objects = arguments
        .iter()
        .map(|&argument| S::narrow(argument))
        .collect::<Result<Vec<S>, _>>()?;
    let elements = concatenated(objects.iter().map(|&object| object.elements(heap)))
        .map_err(|OutOfMemory| Error::out_of_memory(None))?;
    Ok(S::alloc(heap, elements))
}

/// The elements of `object` that `arguments`, the trailing arguments of a
/// procedure, name (§1.3.3): the optional `start` then `end`, which default
/// to 0 and to the length. Each is narrowed in that order, then `end` is
/// checked against the length and `start` against `end`.
pub(crate) fn index_range(
    heap: &Heap,
    object: impl Indexed,
    arguments: &[Value],
) -> Result<Range<usize>, Error> {
    let length = object.length(heap);
    let narrow = |argument: Option<&Value>, default| match argument {
        Some(&value) => Ok((value, index(value)?)),
        None => Ok(default),
    };
    let (start_value, start) = narrow(arguments.first(), (Value::Fixnum(0), 0))?;
    let (end_value, end) = narrow(arguments.get(1), (Value::count(length), length))?;
    let out_of_range = |value| Error::index_out_of_range(value, object.value());
    if end > length {
        return Err(out_of_range(end_value));
    }
    if start > end {
        return Err(out_of_range(start_value));
    }
    Ok(start..end)
}

/// The object `argument` is, as an `S`, with the elements of it that
/// `arguments`, the trailing arguments of a procedure, name by
/// [`index_range`].
pub(crate) fn range_of<S: Indexed>(
    heap: &Heap,
    argument: Value,
    arguments: &[Value],
) -> Result<(S, Range<usize>), Error> {
    let object = S::narrow(argument)?;
    Ok((object, index_range(heap, object, arguments)?))
}

/// The index of the element of `object` that `k`, an argument whose template
/// is k, names.
pub(crate) fn element_index(heap: &Heap, object: impl Indexed, k: Value) -> Result<usize, Error> {
    let at = index(k)?;
    if at >= object.length(heap) {
        return Err(Error::index_out_of_range(k, object.value()));
    }
    Ok(at)
}

/// The element of `object` that `k`, an argument whose template is k, names.
pub(crate) fn element(heap: &Heap, object: impl Indexed, k: Value) -> Result<Value, Error> {
    object
        .get(heap, index(k)?)
        .ok_or_else(|| Error::index_out_of_range(k, object.value()))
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
pub(crate) const TABLES: &[&[Builtin]] = &[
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
