//! Operations: the builtins of the provided libraries that may call a
//! procedure back or deliver two values, which the VM carries out.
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

use std::mem;
use std::ops::Range;

use crate::code::Relation;
use crate::comparators::hash::{self, HashWalk};
use crate::comparators::walk::{self, PairWalk, Walk};
use crate::comparators::{self, Chained, Invoker, default};
use crate::error::Error;
use crate::heap::Heap;
use crate::lists::operation::{ListOperation, ListPending};
use crate::maps::catenate::{self, Checking};
use crate::maps::comparator::{self as mapping_comparator, Lexical};
use crate::maps::hashed::{self, Hashing};
use crate::maps::iterate::{self, Visit, Visiting};
use crate::maps::modify::{self, Modify, Modifying};
use crate::maps::relate::{self, Probing, Relate};
use crate::maps::search::{self, Continuation};
use crate::maps::sink::Sink;
use crate::maps::unfold::{self, Unfolding};
use crate::maps::update::{self, Locating, Lookup, Update};
use crate::maps::{self, Appending, End, Kind, Source};
use crate::sorting::operation::{SortOperation, SortPending};
use crate::strings::operation::{StringOperation, StringPending};
use crate::value::Value;

/// Whether a procedure is the pure one or the linear twin the SRFI names with
/// a `!`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Twin {
    Pure,
    Linear,
}

/// A builtin the VM carries out as an operation, with what tells its
/// variants apart.
#[derive(Clone, Copy)]
pub(crate) enum Operation {
    /// `comparator-test-type`, `comparator-check-type` or `comparator-hash`.
    Invoke(Invoker),
    /// `=?`, `<?`, `>?`, `<=?` or `>=?`: whether each object stands in the
    /// relation to the next.
    Compare(Relation),
    /// `mapping/ordered` or `alist->mapping/ordered`.
    Ordered(Source),
    /// `mapping-entries` or `hashmap-entries`: the keys and the values, as
    /// two values.
    Entries(Kind),
    /// A procedure that reads a collection by one key.
    Lookup(Lookup),
    /// `mapping`, `alist->mapping`, `hashmap`, `alist->hashmap`, or an
    /// updater of a mapping or a hashmap, pure or linear.
    Update(&'static Update),
    /// `mapping-min-entry` or `mapping-max-entry`: the key and the value,
    /// as two values.
    Extreme(End),
    /// `mapping-intern`, `mapping-update` or `mapping-update/default`, a
    /// hashmap twin, or a linear twin: a change at a key that calls a
    /// procedure back.
    Modify(Modify),
    /// `mapping-pop`, `hashmap-pop`, or a linear twin: the collection
    /// without its first entry, and that entry's key and value, as three
    /// values.
    Pop(Kind, Twin),
    /// `mapping-catenate` or `mapping-catenate!`.
    Catenate(Twin),
    /// A procedure that calls a procedure back on each entry of a mapping, a
    /// hashmap or a set.
    Iterate(Kind, Visit),
    /// `mapping-unfold`, `hashmap-unfold`, `set-unfold` or
    /// `mapping-unfold/ordered`, by how the pairs it makes are stored.
    Unfold(Sink),
    /// `mapping-search`, `hashmap-search`, `set-search!`, or a linear twin.
    Search(Kind, Twin),
    /// `mapping-disjoint?`, a relation between collections, or a selection
    /// of the entries of one that others have or lack.
    Relate(Kind, Relate),
    /// `default-hash`.
    DefaultHash,
    /// A continuation a search of a collection of the kind gave its
    /// `failure` or `success` procedure, which is called with the search's
    /// record bound as its first argument.
    Continue(Kind, Continuation),
    /// `car+cdr`, `split-at`, `unzip2`, ...: a procedure of SRFI 1 that
    /// returns several values.
    List(ListOperation),
    /// `list-sort`, `vector-sorted?`, ...: a procedure of SRFI 132, which
    /// calls an ordering back.
    Sort(SortOperation),
    /// `string-index`, `string-every`, `string-trim`, ...: a procedure of
    /// SRFI 152, which calls a predicate back.
    String(StringOperation),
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
            Self::Ordered(Source::Arguments) => "mapping/ordered",
            Self::Ordered(Source::Alist) => "alist->mapping/ordered",
            Self::Entries(kind) => maps::named!(kind, "-entries"),
            Self::Lookup(lookup) => lookup.name(),
            Self::Update(update) => update.name(),
            Self::Extreme(End::Min) => "mapping-min-entry",
            Self::Extreme(End::Max) => "mapping-max-entry",
            Self::Modify(modify) => modify.name(),
            Self::Pop(kind, Twin::Pure) => maps::named!(kind, "-pop"),
            Self::Pop(kind, Twin::Linear) => maps::named!(kind, "-pop!"),
            Self::Catenate(twin) => catenate::name(twin),
            Self::Iterate(kind, visit) => visit.name(kind),
            Self::Unfold(sink) => unfold::name(sink),
            Self::Search(kind, twin) => search::name(kind, twin),
            Self::Relate(kind, relate) => relate.name(kind),
            Self::Continue(kind, continuation) => continuation.name(kind),
            Self::DefaultHash => "default-hash",
            Self::List(operation) => operation.name(),
            Self::Sort(operation) => operation.name(),
            Self::String(operation) => operation.name(),
        }
    }

    /// Whether the operation takes a call of `argc` arguments: an invoker
    /// takes a comparator and an object, a comparison a comparator and two
    /// objects or more. SRFI 128: `(comparator-test-type comparator obj)`,
    /// `(=? comparator object1 object2 object3 ...)`. SRFI 146:
    /// `(mapping/ordered comparator arg ...)`,
    /// `(alist->mapping/ordered comparator alist)`, `(mapping-entries
    /// mapping)`, `(mapping-pop mapping [failure])`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Invoke(_) => argc == 2,
            Self::Compare(_) => argc >= 3,
            Self::Ordered(Source::Arguments) => argc >= 1,
            Self::Ordered(Source::Alist) => argc == 2,
            Self::Entries(_) | Self::Extreme(_) => argc == 1,
            Self::Lookup(lookup) => lookup.accepts(argc),
            Self::Update(update) => update.accepts(argc),
            Self::Modify(modify) => modify.accepts(argc),
            Self::Pop(..) => (1..=2).contains(&argc),
            Self::Catenate(twin) => catenate::accepts(twin, argc),
            Self::Iterate(_, visit) => visit.accepts(argc),
            Self::Unfold(_) => argc == unfold::ARITY,
            Self::Search(..) => argc == search::ARITY,
            Self::Relate(kind, relate) => relate.accepts(kind, argc),
            Self::Continue(..) => false,
            Self::DefaultHash => argc == 1,
            Self::List(operation) => operation.accepts(argc),
            Self::Sort(operation) => operation.accepts(argc),
            Self::String(operation) => operation.accepts(argc),
        }
    }

    /// Whether the operation takes a call of `argc` arguments once a value
    /// is bound as its first argument.
    pub(crate) fn accepts_bound(self, argc: usize) -> bool {
        match self {
            Self::Invoke(_) => argc == 1,
            Self::Compare(_) => argc == 2,
            Self::Ordered(_)
            | Self::Entries(_)
            | Self::Extreme(_)
            | Self::Lookup(_)
            | Self::Update(_)
            | Self::Modify(_)
            | Self::Pop(..)
            | Self::Catenate(_)
            | Self::Iterate(..)
            | Self::Unfold(_)
            | Self::Search(..)
            | Self::Relate(..)
            | Self::List(_)
            | Self::Sort(_)
            | Self::String(_)
            | Self::DefaultHash => false,
            Self::Continue(kind, continuation) => continuation.accepts_bound(kind, argc),
        }
    }

    /// Starts the operation on `machine`, whose slots are its arguments.
    pub(crate) fn start(self, machine: &mut Machine<'_>) -> Result<Next, Error> {
        match self {
            Self::Invoke(invoker) => comparators::invoke(machine, invoker),
            Self::Compare(relation) => comparators::compare(machine, relation),
            Self::Ordered(source) => maps::ordered(machine, source),
            Self::Entries(kind) => maps::entries_of(machine, kind),
            Self::Extreme(end) => maps::extreme(machine, end),
            Self::Lookup(lookup) => update::lookup(machine, lookup),
            Self::Update(operation) => update::start(machine, operation),
            Self::Modify(modify) => modify::start(machine, modify),
            Self::Pop(kind, twin) => modify::pop(machine, kind, twin),
            Self::Catenate(twin) => catenate::start(machine, twin),
            Self::Iterate(kind, visit) => iterate::start(machine, kind, visit),
            Self::Unfold(sink) => unfold::start(machine, sink),
            Self::Search(kind, twin) => search::start(machine, kind, twin),
            Self::Relate(kind, relate) => relate::start(machine, kind, relate),
            Self::Continue(_, continuation) => search::invoke(machine, continuation),
            Self::List(operation) => operation.start(machine),
            Self::Sort(operation) => operation.start(machine),
            Self::String(operation) => operation.start(machine),
            Self::DefaultHash => {
                machine.push_entry(Pending::Digest);
                let value = machine.slot(0);
                hash::default_hash(machine, value)
            }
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
    /// its type test's answer, and `mapping-disjoint?` awaits the answer of
    /// its walk.
    Verdict,
    /// `comparator-hash` of a comparator that is not a made one awaits its
    /// hash.
    Digest,
    /// A comparison, or a chain of relations between collections, awaits
    /// the answer about the pair in slots `right - 1` and `right`.
    Chain {
        chained: Chained,
        relation: Relation,
        right: usize,
    },
    /// A pair comparator's walk awaits the answer about a half of its pairs.
    Pair(PairWalk),
    /// A list or vector comparator's walk awaits its next answer.
    Walk(Walk),
    /// A `default-hash` walk awaits a registered comparator's answer.
    HashWalk(HashWalk),
    /// The default comparator's walk awaits an answer.
    Default(default::Entry),
    /// An ordered construction of a mapping awaits an answer about one of
    /// its keys.
    Ordered(Appending),
    /// A key's descent through a mapping awaits an answer.
    Locate(Locating),
    /// The search for a key in a hashmap awaits an answer.
    Hashed(Hashing),
    /// A change at a key awaits the value of a procedure it called.
    Modify(Modifying),
    /// The check of the new key of a catenation awaits an answer.
    Catenate(Checking),
    /// An iteration over a mapping awaits the value of a call it made, or
    /// the storing of the pair that call made.
    Visit(Box<Visiting>),
    /// An unfold awaits the value of a call it made, or the storing of a
    /// pair.
    Unfold(Unfolding),
    /// A walk of the entries of one mapping through another awaits the
    /// answer about the values of a key it found in both.
    Probe(Box<Probing>),
    /// An ordering of two mappings awaits the answer about the entry it is
    /// at.
    Lexical(Box<Lexical>),
    /// A search awaits the values its `failure` or `success` procedure
    /// returned.
    Search,
    /// A search's `update` continuation awaits the mapping its new key was
    /// stored in.
    Continuation,
    /// A fold, a count, an unfold or a tabulation awaits the value of a call
    /// it made.
    List(ListPending),
    /// A sort or a check of an order awaits the answer of an ordering it
    /// called.
    Sort(SortPending),
    /// A walk over a string awaits the answer of the predicate it called.
    String(StringPending),
}

const _: () = assert!(
    mem::size_of::<Pending>() <= 96,
    "an entry stays the size it has, whatever a family keeps in it"
);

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

/// How many values a call an operation made delivers to it.
#[derive(Clone, Copy)]
pub(crate) enum Awaits {
    /// Exactly this many: any other count raises `wrong number of values`.
    Count(usize),
    /// Any count, which the entry that resumes takes off the stack.
    Any,
}

impl Awaits {
    pub(crate) fn admits(self, count: usize) -> bool {
        match self {
            Self::Count(awaited) => awaited == count,
            Self::Any => true,
        }
    }
}

/// What starting an operation or resuming an entry comes to.
pub(crate) enum Next {
    Answer(Answer),
    /// A call whose procedure and `argc` arguments lie on top of the stack,
    /// which awaits the values `awaits` says.
    Call {
        argc: usize,
        awaits: Awaits,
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

    /// The heap and the slots, for a procedure that changes the objects its
    /// arguments name.
    pub(crate) fn heap_and_slots(&mut self) -> (&mut Heap, &[Value]) {
        (self.heap, &self.values[self.slots.clone()])
    }

    pub(crate) fn slot(&self, index: usize) -> Value {
        self.slots()[index]
    }

    /// The values above the slots.
    pub(crate) fn held(&self) -> &[Value] {
        &self.values[self.slots.end..]
    }

    /// The values above the slots, which the operation goes on to reorder.
    pub(crate) fn held_mut(&mut self) -> &mut [Value] {
        &mut self.values[self.slots.end..]
    }

    /// The heap, which may allocate, and the values above the slots.
    pub(crate) fn heap_and_held(&mut self) -> (&mut Heap, &[Value]) {
        (self.heap, &self.values[self.slots.end..])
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

    /// The heap and the `N` values from `index` above the slots, for a
    /// procedure that steps a state it keeps there.
    pub(crate) fn heap_and_held_window<const N: usize>(
        &mut self,
        index: usize,
    ) -> (&Heap, &mut [Value; N]) {
        let start = self.slots.end + index;
        let window = (&mut self.values[start..start + N])
            .try_into()
            .expect("a slice of N values");
        (&*self.heap, window)
    }

    /// Pushes a copy of the value `index` above the slots.
    pub(crate) fn push_held(&mut self, index: usize) {
        self.values.push(self.values[self.slots.end + index]);
    }

    /// Pushes the slots from index `from` on, in order.
    pub(crate) fn push_slots(&mut self, from: usize) {
        self.values
            .extend_from_within(self.slots.start + from..self.slots.end);
    }

    /// Takes the top value off, which lies above the slots.
    pub(crate) fn pop(&mut self) -> Value {
        debug_assert!(self.values.len() > self.slots.end, "slots stay");
        self.values
            .pop()
            .expect("an answer's values lie above the slots")
    }

    /// Takes off the one value of the call `answer` names.
    pub(crate) fn delivered(&mut self, answer: Answer) -> Value {
        let Answer::Values(1) = answer else {
            unreachable!("an operation's call delivers one value");
        };
        self.pop()
    }

    /// Answers with `value`, which it pushes.
    pub(crate) fn give(&mut self, value: Value) -> Next {
        self.push(value);
        Next::Answer(Answer::Values(1))
    }

    /// Answers with `values`, which it pushes.
    pub(crate) fn give_values(&mut self, values: &[Value]) -> Next {
        self.values.extend_from_slice(values);
        Next::Answer(Answer::Values(values.len()))
    }

    /// A call of `procedure` with `arguments`, pushed, that awaits one
    /// value, which lies on top of the stack when the next entry resumes.
    pub(crate) fn call(&mut self, procedure: Value, arguments: &[Value]) -> Next {
        self.call_awaiting(procedure, arguments, Awaits::Count(1))
    }

    /// A call of `procedure` with `arguments`, pushed, whose values `awaits`
    /// says. They lie on top of the stack when the next entry resumes, with
    /// their count as its answer.
    pub(crate) fn call_awaiting(
        &mut self,
        procedure: Value,
        arguments: &[Value],
        awaits: Awaits,
    ) -> Next {
        Next::Call {
            argc: self.push_call(procedure, arguments),
            awaits,
        }
    }

    /// A call of `procedure` with `arguments`, pushed, in place of the
    /// operation, whose entries are all resumed.
    pub(crate) fn tail_call(&mut self, procedure: Value, arguments: &[Value]) -> Next {
        Next::TailCall {
            argc: self.push_call(procedure, arguments),
        }
    }

    /// Pushes `procedure` and `arguments`, and returns how many arguments.
    fn push_call(&mut self, procedure: Value, arguments: &[Value]) -> usize {
        self.values.push(procedure);
        self.values.extend_from_slice(arguments);
        arguments.len()
    }

    /// Replaces slot `index`, an argument the operation goes on to change.
    pub(crate) fn set_slot(&mut self, index: usize, value: Value) {
        debug_assert!(index < self.slots.len(), "a slot is an argument");
        self.values[self.slots.start + index] = value;
    }

    /// Pushes the values `read` appends from the heap so that the first of
    /// them comes off first.
    pub(crate) fn push_in_order(&mut self, read: impl FnOnce(&Heap, &mut Vec<Value>)) {
        let from = self.values.len();
        read(self.heap, self.values);
        self.values[from..].reverse();
    }

    /// Pushes the values `read` appends from the heap, in the order it
    /// appends them, and returns what it returns.
    pub(crate) fn push_with<R>(&mut self, read: impl FnOnce(&Heap, &mut Vec<Value>) -> R) -> R {
        read(self.heap, self.values)
    }

    /// Takes the top `count` values off.
    pub(crate) fn discard(&mut self, count: usize) {
        debug_assert!(self.values.len() >= self.slots.end + count, "slots stay");
        self.values.truncate(self.values.len() - count);
    }

    /// Replaces the value `index` above the slots.
    pub(crate) fn set_held(&mut self, index: usize, value: Value) {
        self.values[self.slots.end + index] = value;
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
        // Every step of a key's descent resumes this entry. Matching it
        // before the copy of the entry keeps the other entries' payload loads
        // off the path of each mapping lookup.
        if let Some(&Pending::Locate(locating)) = self.entries.last() {
            // A descent's entry owns nothing, so forgetting it skips the
            // call that drops the kinds of entry that own a walk.
            mem::forget(self.entries.pop());
            return update::located(self, locating, answer);
        }
        // A list operation's entry owns nothing, so it too is matched in
        // place and forgotten.
        if let Some(&Pending::List(pending)) = self.entries.last() {
            mem::forget(self.entries.pop());
            return pending.resumed(self, answer);
        }
        // So is a string operation's.
        if let Some(&Pending::String(pending)) = self.entries.last() {
            mem::forget(self.entries.pop());
            return pending.resumed(self, answer);
        }
        self.resume_other(answer)
    }

    /// Resumes the top entry of a kind that owns something, or whose
    /// resumption is not on a hot path of its own.
    #[inline(never)]
    fn resume_other(&mut self, answer: Answer) -> Result<Next, Error> {
        let entry = self.entries.pop().expect("an answer resumes an entry");
        match entry {
            Pending::Truth => Ok(Next::Answer(comparators::truth(self, answer))),
            Pending::Hash => comparators::hashed(self, answer).map(Next::Answer),
            Pending::Check => comparators::checked(self, answer),
            Pending::Verdict => Ok(comparators::verdict(self, answer)),
            Pending::Digest => Ok(comparators::digest(self, answer)),
            Pending::Chain {
                chained,
                relation,
                right,
            } => comparators::chained(self, answer, chained, relation, right),
            Pending::Pair(walk) => walk::pair(self, walk, answer),
            Pending::Walk(walk) => walk::resume(self, walk, answer),
            Pending::HashWalk(walk) => hash::hash_walked(self, walk, answer),
            Pending::Default(entry) => default::resume(self, entry, answer),
            Pending::Ordered(appending) => maps::appended(self, appending, answer),
            Pending::Locate(_) => unreachable!("a descent is resumed before the match"),
            Pending::Hashed(hashing) => hashed::located(self, hashing, answer),
            Pending::Modify(modifying) => modify::resumed(self, modifying, answer),
            Pending::Catenate(checking) => catenate::checked(self, checking, answer),
            Pending::Visit(visiting) => iterate::visited(self, visiting, answer),
            Pending::Unfold(unfolding) => unfold::unfolded(self, unfolding, answer),
            Pending::Probe(probing) => relate::compared(self, probing, answer),
            Pending::Lexical(lexical) => mapping_comparator::ordered(self, lexical, answer),
            Pending::Search => search::searched(self, answer),
            Pending::Continuation => search::continued(self, answer),
            Pending::List(_) => unreachable!("a list entry is resumed before the match"),
            Pending::Sort(pending) => pending.resumed(self, answer),
            Pending::String(_) => unreachable!("a string entry is resumed before the match"),
        }
    }
}
