//! SRFI 128 comparators: a type test, an equality, an ordering and a hash,
//! bundled in one object.
//!
//! A comparator of a pair, a list or a vector answers its four questions
//! by a walk over the object, which [`walk`] carries out as entries of the
//! operation that asked, and the default comparator by a walk of its own,
//! [`default`]. A comparator of mappings answers by the walks of
//! [`crate::maps::comparator`]. Every question any operation asks goes
//! through [`ask`].
//!
//! Nothing checks a made comparator's procedures. One with a side effect,
//! or whose ordering is no total order or disagrees with its equality,
//! leaves a collection answering by what they returned when it asked.

pub(crate) mod default;
pub(crate) mod hash;
pub(crate) mod walk;

use crate::builtin::Builtin;
use crate::code::{Protocol, Relation};
use crate::error::Error;
use crate::heap::{Carried, ComparatorHandle, Heap, HeapRef, NativeCode};
use crate::maps::relate;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};
use walk::Inquiry;

/// A comparator: how it answers its four questions, with whether the
/// ordering and the hash are ones its maker supplied. An unsupplied one is
/// a procedure that raises, or a walk that reaches one.
pub(crate) struct ComparatorSlot {
    pub(crate) kind: ComparatorKind,
    pub(crate) ordered: bool,
    pub(crate) hashable: bool,
    /// What `kind` and `hashable` make of the keys of a hashed collection.
    key_hash: KeyHash,
}

/// How a hashed collection hashes a key of a comparator. It is not the
/// comparator's hash function: `comparator-hash` of the eq comparator is
/// `default-hash`, as SRFI 128 says, and a collection keys on identity.
/// Both hashes agree with `eq?` and `eqv?`, so only the order of iteration
/// tells them apart.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyHash {
    /// It cannot: the comparator has no hash function, and no equality that
    /// implies one.
    None,
    Identity,
    /// As `string-hash`.
    String,
    /// As `string-ci-hash`.
    StringCi,
    /// By a `default-hash` walk of the key.
    Default,
    /// By the comparator's own hash: its maker's procedure, or its parts'.
    Own,
}

impl ComparatorSlot {
    /// A comparator of `kind`, `ordered` and `hashable` as its maker's
    /// procedures or its parts make it.
    pub(crate) fn new(heap: &Heap, kind: ComparatorKind, ordered: bool, hashable: bool) -> Self {
        let key_hash = match kind {
            ComparatorKind::Equivalence(Equivalence::Eq | Equivalence::Eqv) => KeyHash::Identity,
            ComparatorKind::Default
            | ComparatorKind::Equivalence(Equivalence::Equal)
            | ComparatorKind::Hashmap { .. }
            | ComparatorKind::Set
            | ComparatorKind::Bag => KeyHash::Default,
            ComparatorKind::Mapping { .. } => KeyHash::None,
            ComparatorKind::Pair { .. } | ComparatorKind::Sequence(_) if hashable => KeyHash::Own,
            ComparatorKind::Pair { .. } | ComparatorKind::Sequence(_) => KeyHash::None,
            // A hash function that is `default-hash` itself is the walk a
            // collection would make, with no call between.
            ComparatorKind::Made(Procedures {
                hash: Value::Native(native),
                ..
            }) if hashable
                && matches!(
                    heap.native(native),
                    NativeCode::Carried(Carried::Protocol {
                        protocol: Protocol::Operation(Operation::DefaultHash),
                        ..
                    })
                ) =>
            {
                KeyHash::Default
            }
            ComparatorKind::Made(_) if hashable => KeyHash::Own,
            ComparatorKind::Made(procedures) => {
                hash::implied(heap, procedures.equality).unwrap_or(KeyHash::None)
            }
        };
        Self {
            kind,
            ordered,
            hashable,
            key_hash,
        }
    }

    /// Whether a hashed collection can key on the comparator: its hash
    /// function is one its maker gave or one that hashes by what the
    /// comparator is, or an equality it names implies one.
    pub(crate) fn hashes(&self) -> bool {
        self.key_hash != KeyHash::None
    }
}

/// The four procedures a made comparator bundles.
#[derive(Clone, Copy)]
pub(crate) struct Procedures {
    pub(crate) type_test: Value,
    pub(crate) equality: Value,
    pub(crate) ordering: Value,
    pub(crate) hash: Value,
}

/// How a comparator answers its questions.
#[derive(Clone, Copy)]
pub(crate) enum ComparatorKind {
    /// By calls of the procedures its maker gave.
    Made(Procedures),
    /// A pair whose car and cdr pass the comparators'.
    Pair {
        car: ComparatorHandle,
        cdr: ComparatorHandle,
    },
    /// A sequence of elements a comparator compares, which procedures read.
    Sequence(Sequence),
    /// Everything is of its type, equal as the equivalence predicate says,
    /// unordered, and hashed by `default-hash`.
    Equivalence(Equivalence),
    /// Every value, ordered by its kind and compared by the rules of
    /// [`default`], and hashed by `default-hash`.
    Default,
    /// A mapping, equal and ordered as the entries of mappings of one key
    /// comparator are, whose values the comparator `values` compares.
    Mapping { values: ComparatorHandle },
    /// A hashmap, equal as hashmaps of one key comparator are, whose values
    /// the comparator `values` compares, unordered and hashed by
    /// `default-hash`.
    Hashmap { values: ComparatorHandle },
    /// A set, equal as sets of one element comparator are, unordered and
    /// hashed by `default-hash`.
    Set,
    /// A bag, equal as bags of one element comparator are, unordered and
    /// hashed by `default-hash`.
    Bag,
}

/// The equivalence predicate a comparator of everything uses for its
/// equality.
#[derive(Clone, Copy)]
pub(crate) enum Equivalence {
    Eq,
    Eqv,
    Equal,
}

impl Equivalence {
    /// How many there are.
    pub(crate) const COUNT: usize = 3;

    /// The place of the comparator for this equivalence among the heap's.
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Eq => 0,
            Self::Eqv => 1,
            Self::Equal => 2,
        }
    }
}

/// A comparator of sequences: the comparator of their elements, the type
/// test of the sequence itself, and how the elements are read.
#[derive(Clone, Copy)]
pub(crate) struct Sequence {
    pub(crate) element: ComparatorHandle,
    pub(crate) type_test: Value,
    pub(crate) shape: Shape,
}

/// The procedures that read a sequence's elements.
#[derive(Clone, Copy)]
pub(crate) enum Shape {
    /// `empty?`, `head` and `tail`, which walk a sequence from its start.
    List {
        empty: Value,
        head: Value,
        tail: Value,
    },
    /// `length` and `ref`, which read it by index.
    Vector { length: Value, at: Value },
}

impl ComparatorKind {
    /// Whether the type test holds of every value, so that it is answered
    /// with no call and no walk: that of the default comparator and of the
    /// comparators of an equivalence predicate.
    pub(crate) fn admits_every_value(self) -> bool {
        matches!(self, Self::Default | Self::Equivalence(_))
    }

    /// Queues every object the kind holds.
    pub(crate) fn trace(&self, pending: &mut Vec<HeapRef>) {
        match *self {
            Self::Made(Procedures {
                type_test,
                equality,
                ordering,
                hash,
            }) => HeapRef::queue(pending, [type_test, equality, ordering, hash]),
            Self::Pair { car, cdr } => pending.extend([HeapRef::from(car), HeapRef::from(cdr)]),
            Self::Equivalence(_) | Self::Default | Self::Set | Self::Bag => {}
            Self::Mapping { values } | Self::Hashmap { values } => pending.push(values.into()),
            Self::Sequence(Sequence {
                element,
                type_test,
                shape,
            }) => {
                pending.push(element.into());
                pending.extend(HeapRef::of(type_test));
                match shape {
                    Shape::List { empty, head, tail } => {
                        HeapRef::queue(pending, [empty, head, tail]);
                    }
                    Shape::Vector { length, at } => {
                        HeapRef::queue(pending, [length, at]);
                    }
                }
            }
        }
    }
}

/// `comparator?`, which `(srfi 128)`, `(srfi 146)` and `(srfi 146 hash)`
/// export as one binding.
pub(crate) static IS_COMPARATOR: &[Builtin] = &[Builtin::unary("comparator?", is_comparator)];

/// The comparator procedures only `(srfi 128)` exports.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::nullary("make-eq-comparator", |heap| {
        Ok(equivalence(heap, Equivalence::Eq))
    }),
    Builtin::nullary("make-eqv-comparator", |heap| {
        Ok(equivalence(heap, Equivalence::Eqv))
    }),
    Builtin::nullary("make-equal-comparator", |heap| {
        Ok(equivalence(heap, Equivalence::Equal))
    }),
    Builtin::nullary("make-default-comparator", |heap| {
        Ok(Value::Comparator(heap.default_comparator()))
    }),
    Builtin::unary("comparator-register-default!", register_default),
    Builtin::unary("comparator-ordered?", is_ordered),
    Builtin::unary("comparator-hashable?", is_hashable),
    Builtin::quaternary("make-comparator", make_comparator),
    Builtin::binary("make-pair-comparator", make_pair_comparator),
    Builtin::quinary("make-list-comparator", make_list_comparator),
    Builtin::quaternary("make-vector-comparator", make_vector_comparator),
    Builtin::unary("comparator-type-test-predicate", type_test_predicate),
    Builtin::unary("comparator-equality-predicate", equality_predicate),
    Builtin::unary("comparator-ordering-predicate", ordering_predicate),
    Builtin::unary("comparator-hash-function", hash_function),
    invoking(Invoker::TestType),
    invoking(Invoker::CheckType),
    invoking(Invoker::Hash),
    comparing(Relation::Equal),
    comparing(Relation::Less),
    comparing(Relation::Greater),
    comparing(Relation::LessOrEqual),
    comparing(Relation::GreaterOrEqual),
];

/// The procedure that carries out `invoker`.
pub(crate) const fn invoking(invoker: Invoker) -> Builtin {
    Builtin::operation(invoker.name(), Operation::Invoke(invoker))
}

/// The procedure that compares objects under a comparator by `relation`.
pub(crate) const fn comparing(relation: Relation) -> Builtin {
    Builtin::operation(comparison_name(relation), Operation::Compare(relation))
}

/// The name of the procedure that compares objects under a comparator by
/// `relation`.
const fn comparison_name(relation: Relation) -> &'static str {
    match relation {
        Relation::Equal => "=?",
        Relation::Less => "<?",
        Relation::Greater => ">?",
        Relation::LessOrEqual => "<=?",
        Relation::GreaterOrEqual => ">=?",
    }
}

/// The procedure stored where a comparator has no ordering.
const NO_ORDERING: Builtin = Builtin::binary("comparator-ordering", |_, _, _| {
    Err(Error::comparator_not_ordered())
});

/// The procedure stored where a comparator has no hash function.
const NO_HASH: Builtin = Builtin::unary("comparator-hash", |_, _| {
    Err(Error::comparator_not_hashable())
});

/// `value` as a comparator, for an argument whose template is comparator.
pub(crate) fn comparator(value: Value) -> Result<ComparatorHandle, Error> {
    match value {
        Value::Comparator(comparator) => Ok(comparator),
        _ => Err(Error::not_a_comparator(value)),
    }
}

/// `supplied` when it is a procedure, and `stored` in its place when it is
/// `#f`, with whether it was supplied.
fn supplied_or(heap: &mut Heap, supplied: Value, stored: &Builtin) -> Result<(Value, bool), Error> {
    match supplied {
        Value::Bool(false) => Ok((Value::Native(stored.alloc(heap).1), false)),
        _ => Ok((procedure(supplied)?, true)),
    }
}

fn is_comparator(_: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(matches!(a, Value::Comparator(_))))
}

fn is_ordered(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(heap.comparator(comparator(a)?).ordered))
}

fn is_hashable(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Bool(heap.comparator(comparator(a)?).hashable))
}

/// SRFI 128's `make-comparator`. An ordering or a hash function of `#f`
/// becomes a procedure that raises, and the comparator is not ordered or
/// not hashable.
fn make_comparator(
    heap: &mut Heap,
    type_test: Value,
    equality: Value,
    ordering: Value,
    hash: Value,
) -> Result<Value, Error> {
    let type_test = procedure(type_test)?;
    let equality = procedure(equality)?;
    let (ordering, ordered) = supplied_or(heap, ordering, &NO_ORDERING)?;
    let (hash, hashable) = supplied_or(heap, hash, &NO_HASH)?;
    let kind = ComparatorKind::Made(Procedures {
        type_test,
        equality,
        ordering,
        hash,
    });
    Ok(Value::Comparator(
        heap.alloc_comparator(kind, ordered, hashable),
    ))
}

/// The comparator `make-eq-comparator`, `make-eqv-comparator` and
/// `make-equal-comparator` return: one per interpreter, so two calls give
/// `eq?` comparators.
fn equivalence(heap: &mut Heap, equivalence: Equivalence) -> Value {
    Value::Comparator(heap.equivalence_comparator(equivalence))
}

/// SRFI 128's `comparator-register-default!`: the default comparator
/// compares the values `comparator` accepts by `comparator`. A comparator
/// whose type test accepts every value raises, as one that accepts a value
/// of a type the default comparator names is an error. Type tests that
/// overlap otherwise are not checked: the first registered comparator that
/// accepts a value takes it.
fn register_default(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let registered = comparator(a)?;
    if heap.comparator(registered).kind.admits_every_value() {
        return Err(Error::registered_comparator_admits_every_value(a));
    }
    heap.register_default(registered);
    Ok(Value::Unspecified)
}

/// SRFI 128's `make-pair-comparator`: ordered, and hashable, when both
/// parts are.
fn make_pair_comparator(heap: &mut Heap, car: Value, cdr: Value) -> Result<Value, Error> {
    let (car, cdr) = (comparator(car)?, comparator(cdr)?);
    let (first, second) = (heap.comparator(car), heap.comparator(cdr));
    let (ordered, hashable) = (
        first.ordered && second.ordered,
        first.hashable && second.hashable,
    );
    let kind = ComparatorKind::Pair { car, cdr };
    Ok(Value::Comparator(
        heap.alloc_comparator(kind, ordered, hashable),
    ))
}

/// SRFI 128's `make-list-comparator`.
fn make_list_comparator(
    heap: &mut Heap,
    element: Value,
    type_test: Value,
    empty: Value,
    head: Value,
    tail: Value,
) -> Result<Value, Error> {
    let shape = Shape::List {
        empty: procedure(empty)?,
        head: procedure(head)?,
        tail: procedure(tail)?,
    };
    make_sequence_comparator(heap, element, type_test, shape)
}

/// SRFI 128's `make-vector-comparator`.
fn make_vector_comparator(
    heap: &mut Heap,
    element: Value,
    type_test: Value,
    length: Value,
    at: Value,
) -> Result<Value, Error> {
    let shape = Shape::Vector {
        length: procedure(length)?,
        at: procedure(at)?,
    };
    make_sequence_comparator(heap, element, type_test, shape)
}

/// A comparator of sequences of `shape` whose elements `element` compares,
/// ordered and hashable when it is.
fn make_sequence_comparator(
    heap: &mut Heap,
    element: Value,
    type_test: Value,
    shape: Shape,
) -> Result<Value, Error> {
    let element = comparator(element)?;
    let type_test = procedure(type_test)?;
    let part = heap.comparator(element);
    let kind = ComparatorKind::Sequence(Sequence {
        element,
        type_test,
        shape,
    });
    let (ordered, hashable) = (part.ordered, part.hashable);
    Ok(Value::Comparator(
        heap.alloc_comparator(kind, ordered, hashable),
    ))
}

/// What an accessor of `comparator` returns: for a made comparator, its
/// own procedure `stored` names, and for any other kind the procedure
/// `name` that carries out `asking` with the comparator bound as its first
/// argument.
fn predicate(
    heap: &mut Heap,
    comparator: Value,
    stored: fn(&Procedures) -> Value,
    name: &'static str,
    asking: Operation,
) -> Result<Value, Error> {
    match heap.comparator(self::comparator(comparator)?).kind {
        ComparatorKind::Made(procedures) => Ok(stored(&procedures)),
        ComparatorKind::Pair { .. }
        | ComparatorKind::Sequence(_)
        | ComparatorKind::Equivalence(_)
        | ComparatorKind::Default
        | ComparatorKind::Mapping { .. }
        | ComparatorKind::Hashmap { .. }
        | ComparatorKind::Set
        | ComparatorKind::Bag => Ok(Value::Native(heap.alloc_bound(name, asking, comparator))),
    }
}

fn type_test_predicate(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let invoker = Invoker::TestType;
    let asking = Operation::Invoke(invoker);
    predicate(heap, a, |p| p.type_test, invoker.name(), asking)
}

fn equality_predicate(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let relation = Relation::Equal;
    let asking = Operation::Compare(relation);
    predicate(heap, a, |p| p.equality, comparison_name(relation), asking)
}

fn ordering_predicate(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let relation = Relation::Less;
    let asking = Operation::Compare(relation);
    predicate(heap, a, |p| p.ordering, comparison_name(relation), asking)
}

fn hash_function(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let invoker = Invoker::Hash;
    let asking = Operation::Invoke(invoker);
    predicate(heap, a, |p| p.hash, invoker.name(), asking)
}

/// An invoker: a procedure that calls one of a comparator's procedures on
/// one object.
#[derive(Clone, Copy)]
pub(crate) enum Invoker {
    /// `comparator-test-type`: what the type test returns.
    TestType,
    /// `comparator-check-type`: `#t` when the type test accepts the object,
    /// and an error otherwise.
    CheckType,
    /// `comparator-hash`: what the hash function returns.
    Hash,
}

impl Invoker {
    /// The name of the procedure that carries out the invoker.
    const fn name(self) -> &'static str {
        match self {
            Self::TestType => "comparator-test-type",
            Self::CheckType => "comparator-check-type",
            Self::Hash => "comparator-hash",
        }
    }
}

/// A question a comparator answers, with the objects it is about.
#[derive(Clone, Copy)]
pub(crate) enum Question {
    TypeTest(Value),
    Equality(Value, Value),
    Ordering(Value, Value),
    Hash(Value),
}

impl Question {
    fn inquiry(self) -> Inquiry {
        match self {
            Self::TypeTest(_) => Inquiry::TypeTest,
            Self::Equality(..) => Inquiry::Equality,
            Self::Ordering(..) => Inquiry::Ordering,
            Self::Hash(_) => Inquiry::Hash,
        }
    }

    /// Pushes the objects the question is about.
    fn push_objects(self, machine: &mut Machine<'_>) {
        match self {
            Self::TypeTest(a) | Self::Hash(a) => machine.push(a),
            Self::Equality(a, b) | Self::Ordering(a, b) => {
                machine.push(a);
                machine.push(b);
            }
        }
    }
}

/// The answer `comparator` gives `question` when it gives it with no call
/// and no walk: the default comparator's, about values with no parts. An
/// operation may take it in place of asking, and gets `None` where [`ask`]
/// finds the answer.
#[inline]
pub(crate) fn settled(
    heap: &Heap,
    comparator: ComparatorHandle,
    question: Question,
) -> Result<Option<Answer>, Error> {
    match heap.comparator(comparator).kind {
        ComparatorKind::Default => default::settled(heap, question),
        _ => Ok(None),
    }
}

/// Asks `comparator` `question`, the one way any operation asks a
/// comparator anything. The answer resumes the entry beneath: a truth
/// value, or a hash below 2^32.
///
/// A made comparator answers by a call of its procedure. Any other kind
/// starts a walk, which asks its parts in turn: this loops down the parts
/// that are walks themselves instead of recursing, so a comparator nested
/// in comparators costs no Rust stack.
pub(crate) fn ask(
    machine: &mut Machine<'_>,
    mut comparator: ComparatorHandle,
    mut question: Question,
) -> Result<Next, Error> {
    loop {
        if let ComparatorKind::Made(procedures) = machine.heap.comparator(comparator).kind {
            return Ok(ask_made(machine, procedures, question));
        }
        match walk::start(machine, comparator, question)? {
            walk::Started::Answered(next) => return Ok(next),
            walk::Started::Asks(part, asked) => (comparator, question) = (part, asked),
        }
    }
}

/// Asks a made comparator `question` by a call of its procedure.
fn ask_made(machine: &mut Machine<'_>, procedures: Procedures, question: Question) -> Next {
    let (entry, procedure, objects) = match question {
        Question::TypeTest(a) => (Pending::Truth, procedures.type_test, [a, a]),
        Question::Equality(a, b) => (Pending::Truth, procedures.equality, [a, b]),
        Question::Ordering(a, b) => (Pending::Truth, procedures.ordering, [a, b]),
        Question::Hash(a) => (Pending::Hash, procedures.hash, [a, a]),
    };
    machine.push_entry(entry);
    let count = question.inquiry().arity();
    machine.call(procedure, &objects[..count])
}

/// Asks `comparator` for the hash of `key` as a hashed collection of it
/// does, which its [`KeyHash`] says. The answer resumes the entry beneath.
pub(crate) fn ask_hash(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    key: Value,
) -> Result<Next, Error> {
    let hash = match machine.heap.comparator(comparator).key_hash {
        KeyHash::Identity => hash::identity_hash(machine.heap, key),
        KeyHash::String => hash::string_hash(machine.heap, key)?,
        KeyHash::StringCi => hash::string_ci_hash(machine.heap, key)?,
        KeyHash::Default => return hash::default_hash(machine, key),
        KeyHash::Own | KeyHash::None => return ask(machine, comparator, Question::Hash(key)),
    };
    Ok(Next::Answer(Answer::Hash(hash)))
}

/// A call of `procedure` with `arguments` whose value answers as a truth
/// value.
fn call_truth(machine: &mut Machine<'_>, procedure: Value, arguments: &[Value]) -> Next {
    machine.push_entry(Pending::Truth);
    machine.call(procedure, arguments)
}

/// The truth value the one value a comparator's procedure returned, which
/// `answer` names, gives: true unless it is `#f`.
pub(crate) fn truth(machine: &mut Machine<'_>, answer: Answer) -> Answer {
    Answer::Truth(machine.delivered(answer).is_true())
}

/// The hash the one value a comparator's hash function returned, which
/// `answer` names, gives: SRFI 128 requires "an exact non-negative
/// integer", which a hashed collection keeps modulo 2^32.
pub(crate) fn hashed(machine: &mut Machine<'_>, answer: Answer) -> Result<Answer, Error> {
    match machine.delivered(answer) {
        Value::Fixnum(n) if n >= 0 => Ok(Answer::Hash(n as u32)),
        other => Err(Error::comparator_bad_hash(other)),
    }
}

/// The truth value `answer` gives, which a [`Pending::Truth`] entry made.
pub(crate) fn holds(answer: Answer) -> bool {
    let Answer::Truth(holds) = answer else {
        unreachable!("a comparator's yes-or-no answer is a truth value");
    };
    holds
}

/// The hash `answer` gives, which a [`Pending::Hash`] entry or a walk made.
pub(crate) fn hash_of(answer: Answer) -> u32 {
    let Answer::Hash(hash) = answer else {
        unreachable!("a comparator's hash answer is a hash");
    };
    hash
}

/// Raises when `object` is a NaN and `comparator` is not one of the
/// comparators SRFI 128 says accept NaNs: "The comparator objects defined in
/// this SRFI are not applicable to circular structure or to NaNs", and
/// passing one "to any procedure defined here ... is an error", but the eq,
/// eqv and equal comparators "accept circular structure ... and NaNs".
///
/// Only the object itself is checked here. A NaN or a cycle inside it raises
/// where the default comparator's walk, or for a cycle a list comparator's,
/// meets it, and nothing checks one inside an object a made comparator's
/// procedures receive.
pub(crate) fn reject_nan(
    heap: &Heap,
    comparator: ComparatorHandle,
    object: Value,
) -> Result<(), Error> {
    match object {
        Value::Flonum(x)
            if x.is_nan()
                && !matches!(
                    heap.comparator(comparator).kind,
                    ComparatorKind::Equivalence(_)
                ) =>
        {
            Err(Error::comparator_given_nan(object))
        }
        _ => Ok(()),
    }
}

/// Asks `comparator` whether `key` passes its type test, with the entry
/// `entry` makes pushed for the answer to resume, or gives `None` when the
/// comparator admits every value, and the caller goes on as an answer of
/// yes would. It is inlined, and the entry made only when it is pushed, so
/// a comparator that admits every value costs neither in memory.
#[inline(always)]
pub(crate) fn ask_admission(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    key: Value,
    entry: impl FnOnce() -> Pending,
) -> Option<Result<Next, Error>> {
    if machine
        .heap
        .comparator(comparator)
        .kind
        .admits_every_value()
    {
        return None;
    }
    machine.push_entry(entry());
    Some(ask(machine, comparator, Question::TypeTest(key)))
}

/// Admits `key`, of which `answer` says whether it passes the type test of
/// `comparator`: raises when it does not, and on a NaN the comparator cannot
/// take.
#[inline]
pub(crate) fn admitted(
    heap: &Heap,
    comparator: ComparatorHandle,
    key: Value,
    answer: Answer,
) -> Result<(), Error> {
    if !holds(answer) {
        return Err(Error::comparator_type_check_failed(key));
    }
    reject_nan(heap, comparator, key)
}

/// The comparator in slot `index` of an operation that checked it as it
/// started.
pub(crate) fn held(machine: &Machine<'_>, index: usize) -> ComparatorHandle {
    comparator(machine.slot(index)).expect("the operation checked its comparator")
}

/// Starts `invoker`'s call, whose slots are a comparator and an object.
/// SRFI 128: `comparator-test-type` and `comparator-hash` invoke their
/// procedure "on obj and returns what it returns", which a tail call does
/// for a made comparator. Any other kind answers by a walk, whose answer
/// the entry beneath turns into the value.
pub(crate) fn invoke(machine: &mut Machine<'_>, invoker: Invoker) -> Result<Next, Error> {
    let comparator = comparator(machine.slot(0))?;
    let object = machine.slot(1);
    reject_nan(machine.heap, comparator, object)?;
    let kind = machine.heap.comparator(comparator).kind;
    let (entry, question) = match (invoker, kind) {
        (Invoker::TestType, ComparatorKind::Made(procedures)) => {
            return Ok(machine.tail_call(procedures.type_test, &[object]));
        }
        (Invoker::Hash, ComparatorKind::Made(procedures)) => {
            return Ok(machine.tail_call(procedures.hash, &[object]));
        }
        (Invoker::CheckType, _) => (Pending::Check, Question::TypeTest(object)),
        (Invoker::TestType, _) => (Pending::Verdict, Question::TypeTest(object)),
        (Invoker::Hash, _) => (Pending::Digest, Question::Hash(object)),
    };
    machine.push_entry(entry);
    ask(machine, comparator, question)
}

/// Resumes `comparator-check-type` with its type test's `answer`. SRFI
/// 128: it "returns true if it returns true, but signals an error
/// otherwise".
pub(crate) fn checked(machine: &mut Machine<'_>, answer: Answer) -> Result<Next, Error> {
    if holds(answer) {
        Ok(machine.give(Value::Bool(true)))
    } else {
        Err(Error::comparator_type_check_failed(machine.slot(1)))
    }
}

/// Resumes `comparator-test-type` of a comparator that is not a made one
/// with its type test's `answer`.
pub(crate) fn verdict(machine: &mut Machine<'_>, answer: Answer) -> Next {
    machine.give(Value::Bool(holds(answer)))
}

/// Resumes `comparator-hash` of a comparator that is not a made one with
/// its hash.
pub(crate) fn digest(machine: &mut Machine<'_>, answer: Answer) -> Next {
    machine.give(hash::hash_value(hash_of(answer)))
}

/// Starts a comparison of `relation`, whose slots are a comparator and
/// the objects, by comparing the first two. SRFI 128 gives `=?` and its
/// siblings no type test, so the comparator's predicates take the objects
/// unchecked.
pub(crate) fn compare(machine: &mut Machine<'_>, relation: Relation) -> Result<Next, Error> {
    let comparator = comparator(machine.slot(0))?;
    for &object in &machine.slots()[1..] {
        reject_nan(machine.heap, comparator, object)?;
    }
    compare_pair(machine, comparator, relation, 2)
}

/// Asks whether the objects in slots `right - 1` and `right` stand in
/// `relation`. `a <= b` holds when `b < a` does not, and `a >= b` when
/// `a < b` does not, so each pair costs one call of the ordering.
fn compare_pair(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    relation: Relation,
    right: usize,
) -> Result<Next, Error> {
    machine.push_entry(Pending::Chain {
        chained: Chained::Objects,
        relation,
        right,
    });
    let (a, b) = (machine.slot(right - 1), machine.slot(right));
    let question = match relation {
        Relation::Equal => Question::Equality(a, b),
        Relation::Less | Relation::GreaterOrEqual => Question::Ordering(a, b),
        Relation::Greater | Relation::LessOrEqual => Question::Ordering(b, a),
    };
    ask(machine, comparator, question)
}

/// What a chain of relations relates, pair by pair of adjacent slots.
#[derive(Clone, Copy)]
pub(crate) enum Chained {
    /// The objects of a comparison, under the comparator in slot 0.
    Objects,
    /// The collections of `mapping=?` and its siblings.
    Collections,
}

/// Resumes a chain of `chained` in `relation` with the `answer` about the
/// pair in slots `right - 1` and `right`: the next pair when they stand in
/// it and one is left, and the result otherwise. SRFI 128: "it suffices to
/// compare each object with its successor". Objects in `<=` or `>=` were
/// asked the converse ordering, which answers the negation.
pub(crate) fn chained(
    machine: &mut Machine<'_>,
    answer: Answer,
    chained: Chained,
    relation: Relation,
    right: usize,
) -> Result<Next, Error> {
    let answer = holds(answer);
    let holds = match (chained, relation) {
        (Chained::Objects, Relation::LessOrEqual | Relation::GreaterOrEqual) => !answer,
        _ => answer,
    };
    if !holds || right + 1 == machine.slots().len() {
        return Ok(machine.give(Value::Bool(holds)));
    }
    match chained {
        Chained::Objects => {
            let comparator = held(machine, 0);
            compare_pair(machine, comparator, relation, right + 1)
        }
        Chained::Collections => relate::chain(machine, relation, right + 1),
    }
}

#[cfg(test)]
mod tests;
