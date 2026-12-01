//! Operations: the builtins of the provided libraries that may call a
//! procedure back, which the VM carries out.
//!
//! Operation code runs on a [`Machine`]: the heap, the operation's slots,
//! which hold its arguments, and a stack of [`Pending`] entries, each saying
//! what to do with the next [`Answer`]. Starting an operation, or resuming
//! its top entry with an answer, returns a [`Next`]: another answer, or a
//! call whose procedure and arguments it pushed. The VM runs the call and
//! resumes the operation with what it delivered, so operation code never
//! runs code, never collects, and keeps every Scheme value it holds on the
//! value stack, where a collection finds it. An entry and an answer hold no
//! value.

use std::ops::Range;

use crate::code::Relation;
use crate::comparators::walk::{self, PairWalk, Walk};
use crate::comparators::{self, Invoker, default};
use crate::error::Error;
use crate::heap::Heap;
use crate::value::Value;

/// A builtin the VM carries out as an operation, with what tells its
/// variants apart.
#[derive(Clone, Copy)]
pub(crate) enum Operation {
    /// `comparator-test-type`, `comparator-check-type` or `comparator-hash`.
    Invoke(Invoker),
    /// `=?`, `<?`, `>?`, `<=?` or `>=?`: whether each object stands in the
    /// relation to the next.
    Compare(Relation),
}

impl Operation {
    /// The name of the procedure that carries out the operation.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Invoke(Invoker::TestType) => "comparator-test-type",
            Self::Invoke(Invoker::CheckType) => "comparator-check-type",
            Self::Invoke(Invoker::Hash) => "comparator-hash",
            Self::Compare(Relation::Equal) => "=?",
            Self::Compare(Relation::Less) => "<?",
            Self::Compare(Relation::Greater) => ">?",
            Self::Compare(Relation::LessOrEqual) => "<=?",
            Self::Compare(Relation::GreaterOrEqual) => ">=?",
        }
    }

    /// Whether the operation takes a call of `argc` arguments: an invoker
    /// takes a comparator and an object, a comparison a comparator and two
    /// objects or more. SRFI 128: `(comparator-test-type comparator obj)`,
    /// `(=? comparator object1 object2 object3 ...)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Invoke(_) => argc == 2,
            Self::Compare(_) => argc >= 3,
        }
    }

    /// Whether the operation takes a call of `argc` arguments once a value
    /// is bound as its first argument.
    pub(crate) fn accepts_bound(self, argc: usize) -> bool {
        match self {
            Self::Invoke(_) => argc == 1,
            Self::Compare(_) => argc == 2,
        }
    }

    /// Starts the operation on `machine`, whose slots are its arguments.
    pub(crate) fn start(self, machine: &mut Machine<'_>) -> Result<Next, Error> {
        match self {
            Self::Invoke(invoker) => comparators::invoke(machine, invoker),
            Self::Compare(relation) => comparators::compare(machine, relation),
        }
    }
}

/// One entry of an operation's pending stack: what the next answer is for.
pub(crate) enum Pending {
    /// A comparator's procedure was asked a yes-or-no question: the value
    /// its call returns answers it, true unless it is `#f`.
    Truth,
    /// A comparator's hash function was asked: the value its call returns
    /// answers it, which must be an exact non-negative integer.
    Hash,
    /// `comparator-check-type` awaits its type test's answer.
    Check,
    /// `comparator-test-type` of a comparator that is not a made one awaits
    /// its type test's answer.
    Verdict,
    /// `comparator-hash` of a comparator that is not a made one awaits its
    /// hash.
    Digest,
    /// A comparison awaits the answer about the objects in slots
    /// `right - 1` and `right`.
    Chain { relation: Relation, right: usize },
    /// A pair comparator's walk awaits the answer about a half of its pairs.
    Pair(PairWalk),
    /// A list or vector comparator's walk awaits its next answer.
    Walk(Walk),
    /// The default comparator's walk awaits an answer.
    Default(default::Entry),
}

/// What resumes an operation's top entry.
#[derive(Clone, Copy)]
pub(crate) enum Answer {
    Truth(bool),
    /// A hash below 2^32.
    Hash(u32),
    /// How the default comparator's walk finds two values stand, which only
    /// its own entries are given.
    Order(std::cmp::Ordering),
    /// The count of values lying on top of the stack.
    Values(usize),
}

/// What starting an operation or resuming an entry comes to.
pub(crate) enum Next {
    Answer(Answer),
    /// A call whose procedure and `argc` arguments lie on top of the stack,
    /// which awaits one value.
    Call {
        argc: usize,
    },
    /// A call whose procedure and `argc` arguments lie on top of the stack,
    /// in place of the operation, whose entries are all resumed.
    TailCall {
        argc: usize,
    },
}

/// What operation code is given: the heap, the operation's slots, the
/// values above them, and its pending entries.
pub(crate) struct Machine<'a> {
    pub(crate) heap: &'a mut Heap,
    values: &'a mut Vec<Value>,
    slots: Range<usize>,
    entries: &'a mut Vec<Pending>,
    /// The index of the operation's first entry.
    floor: usize,
}

impl<'a> Machine<'a> {
    /// The machine of an operation whose slots are `slots` of `values` and
    /// whose entries are those of `entries` from `floor` on.
    pub(crate) fn new(
        heap: &'a mut Heap,
        values: &'a mut Vec<Value>,
        slots: Range<usize>,
        entries: &'a mut Vec<Pending>,
        floor: usize,
    ) -> Self {
        debug_assert!(slots.end <= values.len() && floor <= entries.len());
        Self {
            heap,
            values,
            slots,
            entries,
            floor,
        }
    }

    /// The slots: the operation's arguments.
    pub(crate) fn slots(&self) -> &[Value] {
        &self.values[self.slots.clone()]
    }

    pub(crate) fn slot(&self, index: usize) -> Value {
        self.slots()[index]
    }

    /// The value `depth` below the top: 0 is the top.
    pub(crate) fn peek(&self, depth: usize) -> Value {
        let index = self.values.len() - 1 - depth;
        debug_assert!(index >= self.slots.end, "slots stay");
        self.values[index]
    }

    pub(crate) fn push(&mut self, value: Value) {
        self.values.push(value);
    }

    /// Takes the top value off, which lies above the slots.
    pub(crate) fn pop(&mut self) -> Value {
        debug_assert!(self.values.len() > self.slots.end, "slots stay");
        self.values
            .pop()
            .expect("an answer's values lie above the slots")
    }

    /// Answers with `value`, which it pushes.
    pub(crate) fn give(&mut self, value: Value) -> Next {
        self.push(value);
        Next::Answer(Answer::Values(1))
    }

    pub(crate) fn push_entry(&mut self, entry: Pending) {
        self.entries.push(entry);
    }

    /// Takes the top entry off.
    pub(crate) fn pop_entry(&mut self) -> Pending {
        debug_assert!(self.entries.len() > self.floor, "an operation pops its own");
        self.entries.pop().expect("an operation pops its own")
    }

    /// How many entries the stack holds, the ones below the operation's
    /// first included: the index the next entry takes.
    pub(crate) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// The entry at `index`, which a walk of the operation pushed.
    pub(crate) fn entry_mut(&mut self, index: usize) -> &mut Pending {
        debug_assert!(index >= self.floor, "an operation reaches only its entries");
        &mut self.entries[index]
    }

    /// Resumes the operation's top entry with `answer`, which pops it.
    pub(crate) fn resume(&mut self, answer: Answer) -> Result<Next, Error> {
        debug_assert!(
            self.entries.len() > self.floor,
            "an answer resumes an entry"
        );
        let entry = self.entries.pop().expect("an answer resumes an entry");
        match entry {
            Pending::Truth => Ok(Next::Answer(comparators::truth(self, answer))),
            Pending::Hash => comparators::hashed(self, answer).map(Next::Answer),
            Pending::Check => comparators::checked(self, answer),
            Pending::Verdict => Ok(comparators::verdict(self, answer)),
            Pending::Digest => Ok(comparators::digest(self, answer)),
            Pending::Chain { relation, right } => {
                comparators::chained(self, answer, relation, right)
            }
            Pending::Pair(walk) => walk::pair(self, walk, answer),
            Pending::Walk(walk) => walk::resume(self, walk, answer),
            Pending::Default(entry) => default::resume(self, entry, answer),
        }
    }
}
