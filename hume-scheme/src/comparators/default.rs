//! The default comparator's questions about two values.
//!
//! Every value has a kind, and kinds rank: the empty list, pairs, booleans,
//! characters, strings, symbols, numbers, vectors, bytevectors, keyword
//! objects, then every other value. Two values of different kinds compare by
//! rank. Two of one kind compare by that kind's rule: pairs and vectors
//! compare their parts by the default comparator again, strings and symbols
//! compare by their text, and bytevectors by length and then bytes. Of the
//! other values, those a registered comparator's type test accepts rank by
//! registration order and compare by that comparator, and the rest rank
//! last, are equal when `equal?` says so, and are ordered by what kind of
//! object they are, then by identity.
//!
//! The walk finds how two values stand, an [`Ordering`], and the question
//! asked takes what it needs of it: an equality only whether it is `Equal`,
//! so a walk that is asked whether two values are equal returns any other
//! ordering for values that differ. The walk of two containers is a stack
//! of [`Frame`] entries of the operation that asked, the two values being
//! compared lying on the value stack beneath each, so it costs no Rust
//! stack and a collection finds every value. A walk down a list stays in one
//! frame. The first [`FREE_STEPS`] containers a comparison enters cost
//! nothing to track; after them each container's identity goes in a set,
//! which is how a comparison that meets again the two objects it is inside
//! of raises `circular structure` instead of never ending.

use std::cmp::Ordering;

use rustc_hash::FxHashSet;

use super::hash::default_hash;
use super::walk::Inquiry;
use super::{Question, ask, holds};
use crate::equivalence::equal;
use crate::error::Error;
use crate::heap::{Heap, HeapRef};
use crate::maps::Collection;
use crate::numbers;
use crate::operation::{Answer, Machine, Next, Pending};
use crate::value::{EqvKey, Value};

/// How many containers a comparison enters before it tracks any.
const FREE_STEPS: u32 = 256;

/// The two objects a frame is at.
type Identity = (EqvKey, EqvKey);

/// An entry of a comparison under the default comparator.
pub(crate) enum Entry {
    /// The first entry of a comparison that is not settled at once: it turns
    /// the walk's ordering into the answer of the question, and remembers
    /// the containers the comparison is inside of.
    Anchor(Anchor),
    Frame(Frame),
    /// A comparison of two values no named kind covers awaits a registered
    /// comparator's type test.
    Typing(Typing),
    /// A comparison by a registered comparator awaits its procedures.
    Registered(Registered),
}

/// What the comparison's first entry holds.
pub(crate) struct Anchor {
    inquiry: Inquiry,
    steps: u32,
    seen: Option<Box<Seen>>,
}

/// The identities of the containers the comparison is inside of, with the
/// order they were entered in, so a frame that ends can take its own out.
/// They are never read through.
#[derive(Default)]
struct Seen {
    set: FxHashSet<Identity>,
    log: Vec<Identity>,
}

impl Anchor {
    fn new(inquiry: Inquiry) -> Self {
        Self {
            inquiry,
            steps: 0,
            seen: None,
        }
    }

    /// Records that the comparison enters the containers `first` and
    /// `second`, and raises when it is inside of them already.
    fn enter(&mut self, first: Value, second: Value) -> Result<(), Error> {
        if self.steps < FREE_STEPS {
            self.steps += 1;
            return Ok(());
        }
        #[cfg(test)]
        crate::probes::count(crate::probes::Probe::Cycle, 1);
        let here = (EqvKey::of(first), EqvKey::of(second));
        let seen = self.seen.get_or_insert_default();
        if !seen.set.insert(here) {
            return Err(Error::circular_structure(first));
        }
        seen.log.push(here);
        Ok(())
    }

    /// How many containers are recorded.
    fn mark(&self) -> usize {
        self.seen.as_ref().map_or(0, |seen| seen.log.len())
    }

    /// Forgets the containers recorded after the first `mark`.
    fn release(&mut self, mark: usize) {
        let Some(seen) = &mut self.seen else {
            return;
        };
        while seen.log.len() > mark {
            let here = seen.log.pop().expect("the log is longer than the mark");
            seen.set.remove(&here);
        }
    }
}

/// A comparison of two pairs or two vectors, whose current objects are the
/// two values on top of the stack when the frame resumes.
pub(crate) struct Frame {
    inquiry: Inquiry,
    step: Step,
    /// The index of the comparison's [`Entry::Anchor`].
    anchor: usize,
    /// How much of the anchor's record is the frames below this one's.
    mark: usize,
}

#[derive(Clone, Copy)]
enum Step {
    /// The answer says how the cars, or the elements at the index, stand:
    /// the objects stand so when it is not `Equal`, and are compared further
    /// when it is.
    Parts(usize),
    /// The answer is the frame's own.
    Last,
}

/// A comparison of two values no named kind covers, with the values on top
/// of the stack, asks each registered comparator in turn whether it
/// accepts the one it is typing.
pub(crate) struct Typing {
    inquiry: Inquiry,
    subject: Subject,
    /// The registered comparators left to ask, from the one being asked.
    candidates: Candidates,
    /// The registered comparator that accepted the first value, if any.
    first: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Subject {
    First,
    Second,
}

/// A comparison by a registered comparator, with the two values on top of
/// the stack: whether they are equal, then, for an ordering of values that
/// are not, whether the first precedes.
pub(crate) struct Registered {
    inquiry: Inquiry,
    asked: Asked,
    /// The registered comparator.
    index: usize,
}

#[derive(Clone, Copy)]
enum Asked {
    Equality,
    Ordering,
}

/// The kinds, ranked: a lower one precedes. [`UNNAMED`] is every other
/// value.
const EMPTY: u8 = 0;
const PAIR: u8 = 1;
const BOOLEAN: u8 = 2;
const CHARACTER: u8 = 3;
const STRING: u8 = 4;
const SYMBOL: u8 = 5;
const NUMBER: u8 = 6;
const VECTOR: u8 = 7;
const BYTEVECTOR: u8 = 8;
const KEYWORD: u8 = 9;
const UNNAMED: u8 = 10;

/// The rank of the kind of `value`. A NaN raises: no comparator SRFI 128
/// makes but the equivalences accepts one.
fn rank(value: Value) -> Result<u8, Error> {
    match value {
        Value::Flonum(x) if x.is_nan() => Err(Error::comparator_given_nan(value)),
        _ => Ok(kind(value)),
    }
}

/// The rank of the kind of `value`, a NaN's included.
fn kind(value: Value) -> u8 {
    match value {
        Value::EmptyList => EMPTY,
        Value::Pair(_) => PAIR,
        Value::Bool(_) => BOOLEAN,
        Value::Char(_) => CHARACTER,
        Value::String(_) => STRING,
        Value::Symbol(_) => SYMBOL,
        Value::Fixnum(_) | Value::Flonum(_) => NUMBER,
        Value::Vector(_) => VECTOR,
        Value::Bytevector(_) => BYTEVECTOR,
        Value::Keyword(_) => KEYWORD,
        Value::Unspecified
        | Value::Eof
        | Value::Native(_)
        | Value::Closure(_)
        | Value::Record(_)
        | Value::RecordType(_)
        | Value::Opaque(_)
        | Value::ErrorObject(_)
        | Value::Promise(_)
        | Value::Comparator(_)
        | Value::Mapping(_)
        | Value::Hashmap(_)
        | Value::Set(_)
        | Value::Bag(_)
        | Value::Environment(_)
        | Value::Port(_)
        | Value::Box(_) => UNNAMED,
    }
}

/// Whether the registered comparators are asked about `value`.
pub(super) fn asks_registered(heap: &Heap, value: Value) -> bool {
    asked_at(heap, kind(value))
}

/// Whether the registered comparators are asked about a value whose kind
/// ranks `rank`: one of no named kind, while a comparator is registered.
fn asked_at(heap: &Heap, rank: u8) -> bool {
    rank == UNNAMED && heap.registered(0).is_some()
}

/// The registered comparators not yet asked whether they accept one value,
/// in registration order: the first that accepts it compares and hashes it.
#[derive(Clone, Copy)]
pub(super) struct Candidates(usize);

impl Candidates {
    pub(super) const ALL: Self = Self(0);

    /// Asks the next one's type test of `object`, after pushing the entry
    /// `awaiting` makes to take its answer. `None` when none is left.
    pub(super) fn ask(
        self,
        machine: &mut Machine<'_>,
        object: Value,
        awaiting: impl FnOnce(Self) -> Pending,
    ) -> Option<Result<Next, Error>> {
        let registered = machine.heap.registered(self.0)?;
        machine.push_entry(awaiting(self));
        Some(ask(machine, registered, Question::TypeTest(object)))
    }

    /// The index of the one asked when it accepts, and otherwise the
    /// candidates after it.
    pub(super) fn answered(self, accepts: bool) -> Result<usize, Self> {
        if accepts {
            Ok(self.0)
        } else {
            Err(Self(self.0 + 1))
        }
    }
}

/// What the kinds of two values leave to do.
enum Class {
    /// How they stand, which no value's parts or procedure bear on.
    Settled(Ordering),
    Pairs,
    Vectors,
    /// Both values are of no named kind, and a comparator is registered.
    Unnamed,
}

/// Compares the kinds of `x` and `y`, and the values themselves when they
/// have no parts.
fn classify(heap: &Heap, inquiry: Inquiry, x: Value, y: Value) -> Result<Class, Error> {
    let (rank_x, rank_y) = (rank(x)?, rank(y)?);
    if rank_x != rank_y {
        return Ok(Class::Settled(rank_x.cmp(&rank_y)));
    }
    Ok(match (x, y) {
        (Value::Pair(_), _) => Class::Pairs,
        (Value::Vector(a), Value::Vector(b)) => {
            let (a, b) = (heap.vector(a).len(), heap.vector(b).len());
            if a == b && a > 0 {
                Class::Vectors
            } else {
                Class::Settled(a.cmp(&b))
            }
        }
        _ if asked_at(heap, rank_x) => Class::Unnamed,
        _ => Class::Settled(of_one_kind(heap, inquiry, x, y)?),
    })
}

/// How `a` stands to `b`, which an equality takes as `Equal` or not.
fn three_way<T: Ord>(inquiry: Inquiry, a: T, b: T) -> Ordering {
    match inquiry {
        Inquiry::Ordering => a.cmp(&b),
        _ if a == b => Ordering::Equal,
        _ => Ordering::Less,
    }
}

/// How `x` stands to `y`, which are of one kind with no parts, or of no
/// named kind and no registered comparator. They are no NaN.
fn of_one_kind(heap: &Heap, inquiry: Inquiry, x: Value, y: Value) -> Result<Ordering, Error> {
    Ok(match (x, y) {
        (Value::Bool(a), Value::Bool(b)) => three_way(inquiry, a, b),
        (Value::Char(a), Value::Char(b)) => three_way(inquiry, a, b),
        (Value::String(a), Value::String(b)) => three_way(inquiry, heap.string(a), heap.string(b)),
        // One name is one symbol, so only an ordering reads the names.
        (Value::Symbol(a), Value::Symbol(b)) | (Value::Keyword(a), Value::Keyword(b)) => {
            match inquiry {
                Inquiry::Ordering => heap.symbol_name(a).cmp(heap.symbol_name(b)),
                _ if a == b => Ordering::Equal,
                _ => Ordering::Less,
            }
        }
        (Value::Fixnum(_) | Value::Flonum(_), _) => {
            numbers::compare(x, y)?.expect("a NaN raises before it is compared")
        }
        (Value::Bytevector(a), Value::Bytevector(b)) => {
            let (a, b) = (heap.bytevector(a), heap.bytevector(b));
            three_way(inquiry, (a.len(), a), (b.len(), b))
        }
        (Value::EmptyList, _) => Ordering::Equal,
        _ => unnamed(heap, inquiry, x, y)?,
    })
}

/// How the values `x` and `y`, no registered comparator accepts and no
/// named kind covers, stand: equal when `equal?` says so, and ordered by
/// what kind of object each is, then by identity. Two mappings, two
/// hashmaps, two sets, two bags or two opaque values have no order.
fn unnamed(heap: &Heap, inquiry: Inquiry, x: Value, y: Value) -> Result<Ordering, Error> {
    if inquiry != Inquiry::Ordering {
        return Ok(if equal(heap, x, y) {
            Ordering::Equal
        } else {
            Ordering::Less
        });
    }
    if let (Some(a), Some(b)) = (Collection::of(x), Collection::of(y))
        && a.kind() == b.kind()
    {
        return Err(Error::not_orderable(x, y));
    }
    if let (Value::Opaque(_), Value::Opaque(_)) = (x, y) {
        return Err(Error::not_orderable(x, y));
    }
    let key = |value: Value| {
        let kind = match value {
            Value::Unspecified => 0,
            Value::Eof => 1,
            Value::Native(_) => 2,
            Value::Closure(_) => 3,
            Value::Record(_) => 4,
            Value::RecordType(_) => 5,
            Value::ErrorObject(_) => 6,
            Value::Promise(_) => 7,
            Value::Comparator(_) => 8,
            Value::Mapping(_) => 9,
            Value::Hashmap(_) => 10,
            Value::Set(_) => 11,
            Value::Bag(_) => 12,
            Value::Environment(_) => 13,
            Value::Port(_) => 14,
            Value::Opaque(_) => 15,
            Value::Box(_) => 16,
            Value::EmptyList
            | Value::Pair(_)
            | Value::Bool(_)
            | Value::Char(_)
            | Value::String(_)
            | Value::Symbol(_)
            | Value::Fixnum(_)
            | Value::Flonum(_)
            | Value::Vector(_)
            | Value::Bytevector(_)
            | Value::Keyword(_) => unreachable!("a value of a named kind orders by that kind"),
        };
        (kind, HeapRef::of(value).map_or(0, HeapRef::identity))
    };
    Ok(key(x).cmp(&key(y)))
}

fn order(ordering: Ordering) -> Next {
    Next::Answer(Answer::Order(ordering))
}

/// The answer of `inquiry` when the walk finds the values stand `ordering`.
fn verdict(inquiry: Inquiry, ordering: Ordering) -> Answer {
    Answer::Truth(match inquiry {
        Inquiry::Ordering => ordering.is_lt(),
        _ => ordering.is_eq(),
    })
}

/// The answer to the default comparator's `question` when it is an
/// equality or an ordering that neither a part of its values nor a
/// registered comparator bears on, and `None` when a walk finds it.
#[inline]
pub(super) fn settled(heap: &Heap, question: Question) -> Result<Option<Answer>, Error> {
    let (inquiry, x, y) = match question {
        Question::Equality(a, b) => (Inquiry::Equality, a, b),
        Question::Ordering(a, b) => (Inquiry::Ordering, a, b),
        Question::TypeTest(_) | Question::Hash(_) => return Ok(None),
    };
    Ok(match classify(heap, inquiry, x, y)? {
        Class::Settled(ordering) => Some(verdict(inquiry, ordering)),
        Class::Pairs | Class::Vectors | Class::Unnamed => None,
    })
}

/// Starts the default comparator's `question`, which is no type test: the
/// default comparator admits every value.
pub(super) fn start(machine: &mut Machine<'_>, question: Question) -> Result<Next, Error> {
    let (inquiry, x, y) = match question {
        Question::TypeTest(_) => unreachable!("the default comparator admits every value"),
        Question::Hash(a) => return default_hash(machine, a),
        Question::Equality(a, b) => (Inquiry::Equality, a, b),
        Question::Ordering(a, b) => (Inquiry::Ordering, a, b),
    };
    let anchor = machine.entry_count();
    Ok(match descend(machine, anchor, inquiry, x, y)? {
        Next::Answer(Answer::Order(ordering)) if machine.entry_count() == anchor => {
            Next::Answer(verdict(inquiry, ordering))
        }
        next => next,
    })
}

/// Pushes the comparison's anchor unless its first entry is there already.
fn anchored(machine: &mut Machine<'_>, anchor: usize, inquiry: Inquiry) {
    if machine.entry_count() == anchor {
        machine.push_entry(Pending::Default(Entry::Anchor(Anchor::new(inquiry))));
    }
}

/// Compares `x` and `y` within the comparison whose anchor is the entry
/// `anchor`, which is pushed when the comparison first needs it. Entering a
/// container pushes its frame and goes on to its first part, so a container
/// within a container within a container costs no Rust stack.
fn descend(
    machine: &mut Machine<'_>,
    anchor: usize,
    inquiry: Inquiry,
    mut x: Value,
    mut y: Value,
) -> Result<Next, Error> {
    loop {
        match classify(machine.heap, inquiry, x, y)? {
            Class::Settled(ordering) => return Ok(order(ordering)),
            Class::Unnamed => {
                anchored(machine, anchor, inquiry);
                return type_values(machine, inquiry, x, y);
            }
            Class::Pairs | Class::Vectors => {
                enter(machine, anchor, inquiry, x, y)?;
                (x, y) = parts(machine.heap, x, y, 0);
            }
        }
    }
}

/// Enters the containers `x` and `y`: records them, puts them on the stack
/// and pushes a frame at their first parts.
fn enter(
    machine: &mut Machine<'_>,
    anchor: usize,
    inquiry: Inquiry,
    x: Value,
    y: Value,
) -> Result<(), Error> {
    anchored(machine, anchor, inquiry);
    let record = anchor_of(machine, anchor);
    let mark = record.mark();
    record.enter(x, y)?;
    machine.push(x);
    machine.push(y);
    machine.push_entry(Pending::Default(Entry::Frame(Frame {
        inquiry,
        step: Step::Parts(0),
        anchor,
        mark,
    })));
    Ok(())
}

fn anchor_of<'m>(machine: &'m mut Machine<'_>, anchor: usize) -> &'m mut Anchor {
    match machine.entry_mut(anchor) {
        Pending::Default(Entry::Anchor(anchor)) => anchor,
        _ => unreachable!("a frame's anchor is the entry it names"),
    }
}

/// The parts of the containers `x` and `y` that a frame at `index` compares:
/// the cars of two pairs, the elements at `index` of two vectors.
fn parts(heap: &Heap, x: Value, y: Value, index: usize) -> (Value, Value) {
    match (x, y) {
        (Value::Pair(a), Value::Pair(b)) => (heap.pair(a).0, heap.pair(b).0),
        (Value::Vector(a), Value::Vector(b)) => (heap.vector(a)[index], heap.vector(b)[index]),
        _ => unreachable!("a frame's objects are two pairs or two vectors"),
    }
}

/// Resumes a comparison's entry with `answer`.
pub(crate) fn resume(
    machine: &mut Machine<'_>,
    entry: Entry,
    answer: Answer,
) -> Result<Next, Error> {
    match (entry, answer) {
        (Entry::Anchor(anchor), Answer::Order(ordering)) => {
            Ok(Next::Answer(verdict(anchor.inquiry, ordering)))
        }
        (Entry::Frame(frame), Answer::Order(ordering)) => resume_frame(machine, frame, ordering),
        (Entry::Typing(typing), answer) => resume_typing(machine, typing, holds(answer)),
        (Entry::Registered(registered), answer) => resume_registered(machine, registered, answer),
        (Entry::Anchor(_) | Entry::Frame(_), _) => {
            unreachable!("a walk's answer to a container or the question is an ordering")
        }
    }
}

/// Ends `frame` with `ordering`: takes its objects off the stack and
/// forgets the containers it entered.
fn finish(machine: &mut Machine<'_>, frame: &Frame, ordering: Ordering) -> Next {
    anchor_of(machine, frame.anchor).release(frame.mark);
    machine.discard(2);
    order(ordering)
}

/// What a frame goes on to once its parts so far stand equal.
enum Advance {
    Done(Ordering),
    /// The frame, now at its next step, compares these two values.
    Compare(Value, Value),
}

/// Moves `frame` on from the parts that stood `ordering`.
fn advance(
    machine: &mut Machine<'_>,
    frame: &mut Frame,
    ordering: Ordering,
) -> Result<Advance, Error> {
    let index = match frame.step {
        Step::Parts(index) if ordering.is_eq() => index,
        Step::Parts(_) | Step::Last => return Ok(Advance::Done(ordering)),
    };
    let (x, y) = (machine.peek(1), machine.peek(0));
    match (x, y) {
        (Value::Vector(a), Value::Vector(_)) => {
            let next = index + 1;
            if next == machine.heap.vector(a).len() {
                return Ok(Advance::Done(Ordering::Equal));
            }
            frame.step = Step::Parts(next);
            let (a, b) = parts(machine.heap, x, y, next);
            Ok(Advance::Compare(a, b))
        }
        (Value::Pair(a), Value::Pair(b)) => {
            let (rest_x, rest_y) = (machine.heap.pair(a).1, machine.heap.pair(b).1);
            let (Value::Pair(_), Value::Pair(_)) = (rest_x, rest_y) else {
                frame.step = Step::Last;
                return Ok(Advance::Compare(rest_x, rest_y));
            };
            machine.discard(2);
            machine.push(rest_x);
            machine.push(rest_y);
            anchor_of(machine, frame.anchor).enter(rest_x, rest_y)?;
            frame.step = Step::Parts(0);
            let (a, b) = parts(machine.heap, rest_x, rest_y, 0);
            Ok(Advance::Compare(a, b))
        }
        _ => unreachable!("a frame's objects are two pairs or two vectors"),
    }
}

/// Resumes `frame` with how the parts it asked about stand. A part that
/// stands at once, as a part with no parts of its own does, goes on to the
/// next without returning to the machine.
fn resume_frame(
    machine: &mut Machine<'_>,
    mut frame: Frame,
    mut ordering: Ordering,
) -> Result<Next, Error> {
    loop {
        let (x, y) = match advance(machine, &mut frame, ordering)? {
            Advance::Done(ordering) => return Ok(finish(machine, &frame, ordering)),
            Advance::Compare(x, y) => (x, y),
        };
        let (anchor, inquiry, at) = (frame.anchor, frame.inquiry, machine.entry_count());
        machine.push_entry(Pending::Default(Entry::Frame(frame)));
        match descend(machine, anchor, inquiry, x, y)? {
            Next::Answer(Answer::Order(settled)) if machine.entry_count() == at + 1 => {
                let Pending::Default(Entry::Frame(back)) = machine.pop_entry() else {
                    unreachable!("the frame pushed above is on top");
                };
                (frame, ordering) = (back, settled);
            }
            next => return Ok(next),
        }
    }
}

/// Starts typing `x` and `y`, which are no named kind, by pushing them and
/// asking the first registered comparator's type test of the first.
fn type_values(
    machine: &mut Machine<'_>,
    inquiry: Inquiry,
    x: Value,
    y: Value,
) -> Result<Next, Error> {
    machine.push(x);
    machine.push(y);
    type_next(
        machine,
        Typing {
            inquiry,
            subject: Subject::First,
            candidates: Candidates::ALL,
            first: None,
        },
    )
}

/// Asks the next of `typing`'s candidates whether it accepts the value
/// `typing` types, or goes on when there is none left.
fn type_next(machine: &mut Machine<'_>, typing: Typing) -> Result<Next, Error> {
    let object = match typing.subject {
        Subject::First => machine.peek(1),
        Subject::Second => machine.peek(0),
    };
    let awaiting = |candidates| {
        Pending::Default(Entry::Typing(Typing {
            candidates,
            ..typing
        }))
    };
    match typing.candidates.ask(machine, object, awaiting) {
        Some(next) => next,
        None => typed(machine, typing, None),
    }
}

/// Resumes `typing` with whether the registered comparator it asked accepts
/// the value.
fn resume_typing(machine: &mut Machine<'_>, typing: Typing, accepts: bool) -> Result<Next, Error> {
    match typing.candidates.answered(accepts) {
        Ok(found) => typed(machine, typing, Some(found)),
        Err(candidates) => type_next(
            machine,
            Typing {
                candidates,
                ..typing
            },
        ),
    }
}

/// Goes on with the value `typing` types accepted by the registered
/// comparator `found`, or by none: to the second value, or to the answer.
fn typed(machine: &mut Machine<'_>, typing: Typing, found: Option<usize>) -> Result<Next, Error> {
    if typing.subject == Subject::First {
        return type_next(
            machine,
            Typing {
                subject: Subject::Second,
                candidates: Candidates::ALL,
                first: found,
                ..typing
            },
        );
    }
    let ordering = match (typing.first, found) {
        (Some(i), Some(j)) if i == j => {
            let registered = Registered {
                inquiry: typing.inquiry,
                asked: Asked::Equality,
                index: i,
            };
            return ask_registered(machine, registered);
        }
        (Some(i), Some(j)) => i.cmp(&j),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => {
            let (x, y) = (machine.peek(1), machine.peek(0));
            unnamed(machine.heap, typing.inquiry, x, y)?
        }
    };
    machine.discard(2);
    Ok(order(ordering))
}

/// Asks the registered comparator `registered` names its equality, or its
/// ordering, of the two values on top of the stack.
fn ask_registered(machine: &mut Machine<'_>, registered: Registered) -> Result<Next, Error> {
    let comparator = machine
        .heap
        .registered(registered.index)
        .expect("a comparator that accepted a value is registered");
    let (x, y) = (machine.peek(1), machine.peek(0));
    let question = match registered.asked {
        Asked::Equality => Question::Equality(x, y),
        Asked::Ordering => Question::Ordering(x, y),
    };
    machine.push_entry(Pending::Default(Entry::Registered(registered)));
    ask(machine, comparator, question)
}

/// Resumes a comparison by a registered comparator with `answer`. The
/// values are equal when its equality holds. An ordering of values that are
/// not asks its ordering, and "not equal and not less" is greater.
fn resume_registered(
    machine: &mut Machine<'_>,
    registered: Registered,
    answer: Answer,
) -> Result<Next, Error> {
    let ordering = match (registered.asked, registered.inquiry, holds(answer)) {
        (Asked::Equality, _, true) => Ordering::Equal,
        (Asked::Equality, Inquiry::Ordering, false) => {
            let registered = Registered {
                asked: Asked::Ordering,
                ..registered
            };
            return ask_registered(machine, registered);
        }
        (Asked::Equality, _, false) | (Asked::Ordering, _, true) => Ordering::Less,
        (Asked::Ordering, _, false) => Ordering::Greater,
    };
    machine.discard(2);
    Ok(order(ordering))
}

#[cfg(test)]
mod tests;
