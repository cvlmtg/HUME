//! The walks that answer a pair, list or vector comparator's questions.
//!
//! A walk is one entry of the operation that asked, [`Pending::Pair`] or
//! [`Pending::Walk`], which says what its next answer is for. The objects it
//! compares lie on the value stack, with the elements it has read and not yet
//! asked about on top of them, so a collection finds each. An entry holds
//! numbers, flags and the handle of the comparator the walk belongs to, and
//! never a value. A walk calls a procedure by returning the call to the
//! operation and asks a comparator through [`ask`], so it never recurses on
//! the Rust stack.

use super::default;
use super::hash::{SEED as HASH_SEED, combine, default_hash, identity_hash};
use super::{
    ComparatorKind, Equivalence, Question, Sequence, Shape, ask, call_truth, hash_of, holds,
};
use crate::equivalence::equal;
use crate::error::Error;
use crate::heap::{ComparatorHandle, Heap};
use crate::lists;
use crate::maps::{self, Kind};
use crate::operation::{Answer, Machine, Next, Pending};
use crate::value::{EqvKey, Value, eqv};

/// What a comparator is asked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inquiry {
    TypeTest,
    Equality,
    Ordering,
    Hash,
}

impl Inquiry {
    /// How many objects the question is about.
    pub(super) fn arity(self) -> usize {
        match self {
            Self::TypeTest | Self::Hash => 1,
            Self::Equality | Self::Ordering => 2,
        }
    }

    /// The question about `first`, and `second` where it takes two.
    fn about(self, first: Value, second: Value) -> Question {
        match self {
            Self::TypeTest => Question::TypeTest(first),
            Self::Equality => Question::Equality(first, second),
            Self::Ordering => Question::Ordering(first, second),
            Self::Hash => Question::Hash(first),
        }
    }
}

/// What starting a walk comes to.
pub(super) enum Started {
    /// The walk's first step: an answer, or a call.
    Answered(Next),
    /// The walk's first step is a question to a part of the comparator.
    Asks(ComparatorHandle, Question),
}

/// Starts the walk of `comparator`, which is no made comparator, answering
/// `question`, whose objects it pushes.
pub(super) fn start(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    question: Question,
) -> Result<Started, Error> {
    let slot = machine.heap.comparator(comparator);
    let (kind, ordered, hashable) = (slot.kind, slot.ordered, slot.hashable);
    let inquiry = question.inquiry();
    if inquiry == Inquiry::Ordering && !ordered {
        return Err(Error::comparator_not_ordered());
    }
    if inquiry == Inquiry::Hash && !hashable {
        return Err(Error::comparator_not_hashable());
    }
    if let Question::TypeTest(_) = question
        && kind.admits_every_value()
    {
        return Ok(Started::Answered(Next::Answer(Answer::Truth(true))));
    }
    match kind {
        ComparatorKind::Made(_) => unreachable!("a made comparator is asked by a call"),
        ComparatorKind::Equivalence(equivalence) => Ok(Started::Answered(Next::Answer(
            answer_equivalence(machine.heap, equivalence, question),
        ))),
        ComparatorKind::Default => default::start(machine, question).map(Started::Answered),
        ComparatorKind::Mapping { values } => {
            maps::comparator::start(machine, Kind::Ordered, Some(values), question)
                .map(Started::Answered)
        }
        ComparatorKind::Hashmap { values } => {
            maps::comparator::start(machine, Kind::Hashmap, Some(values), question)
                .map(Started::Answered)
        }
        ComparatorKind::Set => {
            maps::comparator::start(machine, Kind::Set, None, question).map(Started::Answered)
        }
        ComparatorKind::Bag => {
            maps::comparator::start(machine, Kind::Bag, None, question).map(Started::Answered)
        }
        ComparatorKind::Pair { car, .. } => start_pair(machine, comparator, car, question),
        ComparatorKind::Sequence(sequence) => {
            start_sequence(machine, comparator, sequence, question).map(Started::Answered)
        }
    }
}

/// The answer of the comparator for `equivalence` to `question`. It has no
/// ordering, which [`start`] has refused, and [`start`] answers its type
/// test.
fn answer_equivalence(heap: &Heap, equivalence: Equivalence, question: Question) -> Answer {
    match (question, equivalence) {
        (Question::TypeTest(_), _) => unreachable!("an equivalence admits every value"),
        (Question::Equality(a, b), Equivalence::Eq | Equivalence::Eqv) => Answer::Truth(eqv(a, b)),
        (Question::Equality(a, b), Equivalence::Equal) => Answer::Truth(equal(heap, a, b)),
        (Question::Hash(a), Equivalence::Eq | Equivalence::Eqv) => {
            Answer::Hash(identity_hash(heap, a))
        }
        (Question::Hash(a), Equivalence::Equal) => Answer::Hash(default_hash(heap, a)),
        (Question::Ordering(..), _) => unreachable!("an equivalence comparator is unordered"),
    }
}

/// The two halves of `object`, which must be a pair.
fn halves(machine: &Machine<'_>, object: Value) -> Result<(Value, Value), Error> {
    Ok((
        lists::car(machine.heap, object)?,
        lists::cdr(machine.heap, object)?,
    ))
}

/// A pair comparator's walk: compares the cars, then the cdrs.
pub(crate) struct PairWalk {
    comparator: ComparatorHandle,
    inquiry: Inquiry,
    step: PairStep,
    /// The hash of the car, once asked.
    hash: u32,
}

#[derive(Clone, Copy)]
enum PairStep {
    /// The car's answer is awaited: for an ordering, whether the cars are
    /// equal.
    Car,
    /// The cdr's answer is awaited: for an ordering, whether the cdrs are
    /// equal, and for a hash, the hash.
    Cdr,
}

fn start_pair(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    car: ComparatorHandle,
    question: Question,
) -> Result<Started, Error> {
    let inquiry = question.inquiry();
    let (first, second) = match question {
        Question::TypeTest(a) | Question::Hash(a) => (a, a),
        Question::Equality(a, b) | Question::Ordering(a, b) => (a, b),
    };
    if inquiry == Inquiry::TypeTest && !matches!(first, Value::Pair(_)) {
        return Ok(Started::Answered(Next::Answer(Answer::Truth(false))));
    }
    let (car_first, _) = halves(machine, first)?;
    let (car_second, _) = halves(machine, second)?;
    question.push_objects(machine);
    machine.push_entry(Pending::Pair(PairWalk {
        comparator,
        inquiry,
        step: PairStep::Car,
        hash: 0,
    }));
    let asked = match inquiry {
        Inquiry::Ordering => Inquiry::Equality,
        other => other,
    };
    Ok(Started::Asks(car, asked.about(car_first, car_second)))
}

/// Resumes a pair comparator's walk with `answer`.
pub(crate) fn pair(
    machine: &mut Machine<'_>,
    walk: PairWalk,
    answer: Answer,
) -> Result<Next, Error> {
    let ComparatorKind::Pair { car, cdr } = machine.heap.comparator(walk.comparator).kind else {
        unreachable!("a pair walk's comparator is a pair comparator");
    };
    match (walk.inquiry, walk.step) {
        (Inquiry::TypeTest, PairStep::Car) => {
            let object = machine.pop();
            if !holds(answer) {
                return Ok(Next::Answer(Answer::Truth(false)));
            }
            ask(machine, cdr, Question::TypeTest(halves(machine, object)?.1))
        }
        (Inquiry::Equality, PairStep::Car) => {
            let (b, a) = (machine.pop(), machine.pop());
            if !holds(answer) {
                return Ok(Next::Answer(Answer::Truth(false)));
            }
            let (a, b) = (halves(machine, a)?.1, halves(machine, b)?.1);
            ask(machine, cdr, Question::Equality(a, b))
        }
        (Inquiry::Ordering, PairStep::Car) => {
            let (b, a) = (machine.peek(0), machine.peek(1));
            if holds(answer) {
                let (a, b) = (halves(machine, a)?.1, halves(machine, b)?.1);
                machine.push_entry(Pending::Pair(PairWalk {
                    step: PairStep::Cdr,
                    ..walk
                }));
                return ask(machine, cdr, Question::Equality(a, b));
            }
            let (a, b) = (halves(machine, a)?.0, halves(machine, b)?.0);
            machine.pop();
            machine.pop();
            ask(machine, car, Question::Ordering(a, b))
        }
        (Inquiry::Ordering, PairStep::Cdr) => {
            let (b, a) = (machine.pop(), machine.pop());
            if holds(answer) {
                return Ok(Next::Answer(Answer::Truth(false)));
            }
            let (a, b) = (halves(machine, a)?.1, halves(machine, b)?.1);
            ask(machine, cdr, Question::Ordering(a, b))
        }
        (Inquiry::Hash, PairStep::Car) => {
            let object = machine.peek(0);
            machine.push_entry(Pending::Pair(PairWalk {
                step: PairStep::Cdr,
                hash: hash_of(answer),
                ..walk
            }));
            ask(machine, cdr, Question::Hash(halves(machine, object)?.1))
        }
        (Inquiry::Hash, PairStep::Cdr) => {
            machine.pop();
            Ok(Next::Answer(Answer::Hash(combine(
                walk.hash,
                hash_of(answer),
            ))))
        }
        (Inquiry::TypeTest | Inquiry::Equality, PairStep::Cdr) => {
            unreachable!("the cdr's answer is the walk's own")
        }
    }
}

/// The identity of the objects a sequence walk is at: one, or two.
type Identity = (EqvKey, Option<EqvKey>);

/// What a sequence walk keeps to check that it never meets the same objects
/// twice: the identity at a checkpoint that moves out, doubling its
/// distance each time, so the walk meets a checkpoint again within a few
/// laps of a cycle. It holds no heap allocation.
#[derive(Default)]
struct Visited {
    /// How many sets of objects the walk has met, up to [`Visited::FREE`].
    steps: u32,
    /// The identities the walk was at when it last moved the checkpoint.
    checkpoint: Option<Identity>,
    /// How many steps the walk takes before it moves the checkpoint.
    left: usize,
    /// How many steps the checkpoint stays for, which doubles.
    span: usize,
}

impl Visited {
    /// How many sets of objects a walk meets before it compares any, so a
    /// walk over a short sequence does no comparison.
    const FREE: u32 = 256;

    /// Records that the walk is at `first` and `second`, and raises when it
    /// is where the checkpoint is. The procedures that step a walk are
    /// pure, so a walk that meets the same objects again never ends.
    fn visit(&mut self, first: Value, second: Option<Value>) -> Result<(), Error> {
        if self.steps < Self::FREE {
            self.steps += 1;
            return Ok(());
        }
        #[cfg(test)]
        probes::count();
        let here: Identity = (EqvKey::of(first), second.map(EqvKey::of));
        if self.checkpoint == Some(here) {
            return Err(Error::circular_structure(first));
        }
        if self.left == 0 {
            self.checkpoint = Some(here);
            self.span = self.span.saturating_mul(2).max(1);
            self.left = self.span;
        }
        self.left -= 1;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod probes {
    use std::cell::Cell;

    thread_local! {
        static PROBES: Cell<usize> = const { Cell::new(0) };
    }

    pub(in crate::comparators) fn count() {
        PROBES.set(PROBES.get() + 1);
    }

    /// How many times a walk on this thread has compared its identities
    /// with the checkpoint.
    pub(crate) fn taken() -> usize {
        PROBES.get()
    }
}

/// A list or vector comparator's walk: tests, compares or hashes the
/// elements one by one.
pub(crate) struct Walk {
    comparator: ComparatorHandle,
    inquiry: Inquiry,
    step: Step,
    /// A list: bit `i` is set when the walk found object `i` empty.
    empties: u8,
    /// A vector: the length of the objects.
    length: usize,
    /// A vector: the index of the element walked.
    index: usize,
    /// The hash of the elements walked.
    hash: u32,
    visited: Visited,
}

/// What a sequence walk's next answer is for, with the index of the object
/// it is about.
#[derive(Clone, Copy)]
enum Step {
    /// The type test of the sequence.
    Tested,
    /// A vector's length, which lies on top of the stack.
    Length(u8),
    /// Whether a list is empty.
    Ended(u8),
    /// An element, which lies on top of the stack and stays there.
    Fetched(u8),
    /// What the element comparator said about the elements: for a hash, the
    /// hash.
    Element,
    /// Whether the elements of an ordering are equal: they lie on top of
    /// the stack.
    Equal,
    /// A list's tail, which lies on top of the stack and stays there.
    Advanced(u8),
}

impl Walk {
    fn new(comparator: ComparatorHandle, inquiry: Inquiry) -> Self {
        Self {
            comparator,
            inquiry,
            step: Step::Tested,
            empties: 0,
            length: 0,
            index: 0,
            hash: HASH_SEED,
            visited: Visited::default(),
        }
    }

    /// The object `which`, with `above` values on top of the objects.
    fn object(&self, machine: &Machine<'_>, which: u8, above: usize) -> Value {
        machine.peek(above + self.inquiry.arity() - 1 - usize::from(which))
    }

    /// Whether the walk is about two objects, and `which` is the first.
    fn then_second(&self, which: u8) -> bool {
        self.inquiry.arity() == 2 && which == 0
    }

    /// Records that the walk is at the objects on top of the stack.
    fn visit(&mut self, machine: &Machine<'_>) -> Result<(), Error> {
        let second = (self.inquiry.arity() == 2).then(|| machine.peek(0));
        let first = machine.peek(self.inquiry.arity() - 1);
        self.visited.visit(first, second)
    }
}

fn start_sequence(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    sequence: Sequence,
    question: Question,
) -> Result<Next, Error> {
    let mut walk = Walk::new(comparator, question.inquiry());
    question.push_objects(machine);
    if let Shape::List { .. } = sequence.shape {
        walk.visit(machine)?;
    }
    if walk.inquiry == Inquiry::TypeTest {
        let object = walk.object(machine, 0, 0);
        return Ok(wait(machine, walk, Step::Tested, |machine| {
            call_truth(machine, sequence.type_test, &[object])
        }));
    }
    open(machine, walk, sequence)
}

/// Makes the walk wait for the answer of the call `call` makes, which is
/// what `step` says.
fn wait(
    machine: &mut Machine<'_>,
    mut walk: Walk,
    step: Step,
    call: impl FnOnce(&mut Machine<'_>) -> Next,
) -> Next {
    walk.step = step;
    machine.push_entry(Pending::Walk(walk));
    call(machine)
}

/// Takes the objects of `walk` off the stack.
fn drop_objects(machine: &mut Machine<'_>, walk: &Walk) {
    for _ in 0..walk.inquiry.arity() {
        machine.pop();
    }
}

/// Ends the walk with `answer`, which takes its objects off the stack.
fn done(machine: &mut Machine<'_>, walk: &Walk, answer: Answer) -> Next {
    drop_objects(machine, walk);
    Next::Answer(answer)
}

/// Ends the walk when every element passed: the answer a walk that found
/// nothing to tell the objects apart gives.
fn completed(machine: &mut Machine<'_>, walk: &Walk) -> Next {
    let answer = match walk.inquiry {
        Inquiry::TypeTest | Inquiry::Equality => Answer::Truth(true),
        Inquiry::Ordering => Answer::Truth(false),
        Inquiry::Hash => Answer::Hash(walk.hash),
    };
    done(machine, walk, answer)
}

/// Starts on the elements of a sequence that passed its type test, or
/// needs none.
fn open(machine: &mut Machine<'_>, walk: Walk, sequence: Sequence) -> Result<Next, Error> {
    match sequence.shape {
        Shape::List { .. } => end_check(machine, walk, sequence, 0),
        Shape::Vector { .. } => request_length(machine, walk, sequence, 0),
    }
}

/// Goes on to the element at the walk's position, or ends the walk where a
/// vector has none left.
fn proceed(machine: &mut Machine<'_>, walk: Walk, sequence: Sequence) -> Result<Next, Error> {
    match sequence.shape {
        Shape::List { .. } => end_check(machine, walk, sequence, 0),
        Shape::Vector { .. } if walk.index == walk.length => Ok(completed(machine, &walk)),
        Shape::Vector { .. } => fetch(machine, walk, sequence, 0, 0),
    }
}

/// Asks whether list object `which` is empty.
fn end_check(
    machine: &mut Machine<'_>,
    walk: Walk,
    sequence: Sequence,
    which: u8,
) -> Result<Next, Error> {
    let Shape::List { empty, .. } = sequence.shape else {
        unreachable!("only a list is empty");
    };
    let object = walk.object(machine, which, 0);
    Ok(wait(machine, walk, Step::Ended(which), |machine| {
        call_truth(machine, empty, &[object])
    }))
}

/// Asks the length of vector object `which`.
fn request_length(
    machine: &mut Machine<'_>,
    walk: Walk,
    sequence: Sequence,
    which: u8,
) -> Result<Next, Error> {
    let Shape::Vector { length, .. } = sequence.shape else {
        unreachable!("only a vector has a length");
    };
    let object = walk.object(machine, which, 0);
    Ok(wait(machine, walk, Step::Length(which), |machine| {
        machine.call(length, &[object])
    }))
}

/// Reads the element of object `which` at the walk's position, with
/// `above` elements read already on top of the objects.
fn fetch(
    machine: &mut Machine<'_>,
    walk: Walk,
    sequence: Sequence,
    which: u8,
    above: usize,
) -> Result<Next, Error> {
    let object = walk.object(machine, which, above);
    let index = walk.index;
    Ok(wait(
        machine,
        walk,
        Step::Fetched(which),
        |machine| match sequence.shape {
            Shape::List { head, .. } => machine.call(head, &[object]),
            Shape::Vector { at, .. } => {
                let index = i64::try_from(index).expect("an index is below a fixnum length");
                machine.call(at, &[object, Value::Fixnum(index)])
            }
        },
    ))
}

/// Reads the tail of list object `which`, with `above` tails read already
/// on top of the objects.
fn step_tail(
    machine: &mut Machine<'_>,
    walk: Walk,
    sequence: Sequence,
    which: u8,
    above: usize,
) -> Result<Next, Error> {
    let Shape::List { tail, .. } = sequence.shape else {
        unreachable!("only a list has a tail");
    };
    let object = walk.object(machine, which, above);
    Ok(wait(machine, walk, Step::Advanced(which), |machine| {
        machine.call(tail, &[object])
    }))
}

/// Goes on to the next element.
fn advance(machine: &mut Machine<'_>, mut walk: Walk, sequence: Sequence) -> Result<Next, Error> {
    match sequence.shape {
        Shape::List { .. } => {
            walk.empties = 0;
            step_tail(machine, walk, sequence, 0, 0)
        }
        Shape::Vector { .. } => {
            walk.index += 1;
            proceed(machine, walk, sequence)
        }
    }
}

/// Asks the element comparator about the elements read, which lie on top
/// of the stack: an ordering asks whether they are equal first.
fn consult(machine: &mut Machine<'_>, mut walk: Walk, sequence: Sequence) -> Result<Next, Error> {
    let arity = walk.inquiry.arity();
    let (first, second) = (machine.peek(arity - 1), machine.peek(0));
    let element = sequence.element;
    if walk.inquiry == Inquiry::Ordering {
        walk.step = Step::Equal;
        machine.push_entry(Pending::Walk(walk));
        return ask(machine, element, Question::Equality(first, second));
    }
    for _ in 0..arity {
        machine.pop();
    }
    walk.step = Step::Element;
    let question = walk.inquiry.about(first, second);
    machine.push_entry(Pending::Walk(walk));
    ask(machine, element, question)
}

/// The length `value`, a sequence comparator's `length` procedure returned.
fn length(value: Value) -> Result<usize, Error> {
    match value {
        Value::Fixnum(n) => usize::try_from(n).map_err(|_| Error::comparator_bad_length(value)),
        _ => Err(Error::comparator_bad_length(value)),
    }
}

/// Resumes a list or vector comparator's walk with `answer`.
pub(crate) fn resume(
    machine: &mut Machine<'_>,
    mut walk: Walk,
    answer: Answer,
) -> Result<Next, Error> {
    let ComparatorKind::Sequence(sequence) = machine.heap.comparator(walk.comparator).kind else {
        unreachable!("a sequence walk's comparator is a sequence comparator");
    };
    match walk.step {
        Step::Tested if holds(answer) => open(machine, walk, sequence),
        Step::Tested => Ok(done(machine, &walk, Answer::Truth(false))),
        Step::Length(which) => {
            let found = length(machine.pop())?;
            if walk.then_second(which) {
                walk.length = found;
                return request_length(machine, walk, sequence, 1);
            }
            if walk.inquiry.arity() == 1 {
                walk.length = found;
                return proceed(machine, walk, sequence);
            }
            let first = walk.length;
            match (walk.inquiry, first.cmp(&found)) {
                (_, std::cmp::Ordering::Equal) => proceed(machine, walk, sequence),
                (Inquiry::Ordering, order) => {
                    Ok(done(machine, &walk, Answer::Truth(order.is_lt())))
                }
                _ => Ok(done(machine, &walk, Answer::Truth(false))),
            }
        }
        Step::Ended(which) => {
            if holds(answer) {
                walk.empties |= 1 << which;
            }
            if walk.then_second(which) {
                return end_check(machine, walk, sequence, 1);
            }
            let (first, second) = (walk.empties & 1 != 0, walk.empties & 2 != 0);
            match walk.inquiry {
                Inquiry::TypeTest | Inquiry::Hash if first => Ok(completed(machine, &walk)),
                Inquiry::Equality if first || second => {
                    Ok(done(machine, &walk, Answer::Truth(first && second)))
                }
                Inquiry::Ordering if first => Ok(done(machine, &walk, Answer::Truth(!second))),
                Inquiry::Ordering if second => Ok(done(machine, &walk, Answer::Truth(false))),
                _ => fetch(machine, walk, sequence, 0, 0),
            }
        }
        Step::Fetched(which) if walk.then_second(which) => fetch(machine, walk, sequence, 1, 1),
        Step::Fetched(_) => consult(machine, walk, sequence),
        Step::Element => match walk.inquiry {
            Inquiry::Hash => {
                walk.hash = combine(walk.hash, hash_of(answer));
                advance(machine, walk, sequence)
            }
            _ if holds(answer) => advance(machine, walk, sequence),
            _ => Ok(done(machine, &walk, Answer::Truth(false))),
        },
        Step::Equal => {
            let (second, first) = (machine.pop(), machine.pop());
            if holds(answer) {
                return advance(machine, walk, sequence);
            }
            drop_objects(machine, &walk);
            ask(machine, sequence.element, Question::Ordering(first, second))
        }
        Step::Advanced(which) if walk.then_second(which) => {
            step_tail(machine, walk, sequence, 1, 1)
        }
        Step::Advanced(_) => {
            let arity = walk.inquiry.arity();
            let mut tails = [Value::Unspecified; 2];
            for tail in tails[..arity].iter_mut().rev() {
                *tail = machine.pop();
            }
            for _ in 0..arity {
                machine.pop();
            }
            for &tail in &tails[..arity] {
                machine.push(tail);
            }
            walk.visit(machine)?;
            proceed(machine, walk, sequence)
        }
    }
}
