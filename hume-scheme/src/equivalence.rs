//! The equivalence predicates of §6.1: `eq?`, `eqv?` and `equal?`.

use std::collections::hash_map;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::builtin::Builtin;
use crate::code::{BinaryOp, InlineOp};
use crate::error::Error;
use crate::heap::{
    BytevectorHandle, Entry, Heap, HeapRef, MappingHandle, OpaqueHandle, PairHandle, StringHandle,
    StringText, VectorHandle,
};
use crate::maps::tree::Direction;
use crate::maps::{Collection, Trie, tree, trie};
use crate::value::{EqvKey, Value};

/// The comparisons `equal` makes with no memory before it tracks the
/// containers it has expanded.
const PRECHECK_STEPS: usize = 256;

/// The value pairs the precheck holds pending at most.
const PRECHECK_DEPTH: usize = 32;

/// The merges in a row, none of them meeting two containers already in one
/// class, after which the comparison stops remembering for a stretch.
const MERGE_STRETCH: usize = 20;

/// The value pairs a stretch that remembers nothing queues at most.
const PLAIN_STRETCH: usize = 800;

/// Whether `a` and `b` are `equal?`: whether their unfoldings into possibly
/// infinite trees are equal, pairs and vectors compared element by element,
/// strings by text, bytevectors by bytes, mappings by their comparator and
/// their entries in key order, hashmaps, sets and bags by their comparator
/// and their entries in hash order, opaque values of one type by that
/// type's equality, and every other value by `eqv?`.
///
/// SRFI 113 and 146 leave `equal?` on their collections unspecified. Two
/// collections of one kind are equal when they are one object, or when they
/// have the same comparator object, one size, and entries that agree in
/// that order, keys, values and a bag's counts compared by `equal?`. The
/// entries of one hash are matched as a run, each taking the first entry of
/// the other run whose key is `equal?` to its own. No comparator is called:
/// sets built under two comparators `make-comparator` made are never
/// equal, and the stored hashes decide which keys pair up. Under a
/// case-insensitive comparator the sets of `"a"` and of `"A"` are not
/// `equal?` though `set=?` calls them equal.
///
/// The value pairs still to compare wait on a stack, so a deep structure
/// costs no Rust stack. The first [`PRECHECK_STEPS`] comparisons keep that
/// stack in an array and remember nothing, so comparing small trees
/// allocates nothing. Past them, once an expansion would overflow the array,
/// or when two collections of one kind meet, the comparison goes on from
/// the same pending pairs and tracks the containers it expands in a
/// union-find (Adams and Dybvig, "Efficient nondestructive equality checking
/// for trees and graphs", 2008): expanding two containers merges their
/// classes, and two containers already in one class are taken as equal. That
/// is sound because the largest relation under which the unfoldings agree is
/// an equivalence, and any mismatch beneath ends the comparison with
/// `false`. As in that paper, the comparison goes back to remembering
/// nothing for a stretch after a run of merges that met no class twice,
/// which is what trees give. Every merge joins two classes, so merges are
/// fewer than the containers both arguments reach, circular or shared, and
/// the stretches are fewer than the merges over [`MERGE_STRETCH`], plus one.
pub(crate) fn equal(heap: &Heap, a: Value, b: Value) -> bool {
    Prepared::of(heap, a).equal(heap, b)
}

/// A value `equal?` compares with others, read from the heap once, for a
/// search that compares it with many: what [`compare`] needs of it.
#[derive(Clone, Copy)]
pub(crate) enum Prepared<'h> {
    /// A value that `equal?` compares as `eqv?` does: no pair, vector,
    /// string, bytevector, mapping, hashmap, set, bag or opaque value.
    Key(EqvKey),
    Pair(PairHandle),
    /// A vector and its elements.
    Vector(VectorHandle, &'h [Value]),
    String(StringHandle, StringText<'h>),
    Bytevector(BytevectorHandle, &'h [u8]),
    /// A mapping, a hashmap, a set or a bag.
    Collection(Collection),
    Opaque(OpaqueHandle),
}

impl<'h> Prepared<'h> {
    /// What `equal?` reads of `a`. A value of a kind this does not name
    /// compares as `eqv?` does.
    #[inline(always)]
    pub(crate) fn of(heap: &'h Heap, a: Value) -> Self {
        match a {
            Value::Pair(pair) => Self::Pair(pair),
            Value::Vector(vector) => Self::Vector(vector, heap.vector(vector)),
            Value::String(string) => Self::String(string, heap.string(string)),
            Value::Bytevector(bytevector) => {
                Self::Bytevector(bytevector, heap.bytevector(bytevector))
            }
            Value::Opaque(opaque) => Self::Opaque(opaque),
            other => {
                Collection::of(other).map_or_else(|| Self::Key(EqvKey::of(other)), Self::Collection)
            }
        }
    }

    /// Whether the value is `equal?` to `b`.
    #[inline]
    pub(crate) fn equal(self, heap: &'h Heap, b: Value) -> bool {
        match self.compare(heap, b) {
            Comparison::Equal => true,
            Comparison::Unequal => false,
            undecided => decide(heap, undecided),
        }
    }

    /// Compares the value with `b` without looking at their elements: as
    /// `eqv?` does, then two pairs, two vectors of one length, two strings
    /// or two bytevectors by their contents, and two collections of one
    /// kind, one comparator and one size.
    #[inline(always)]
    fn compare(self, heap: &'h Heap, b: Value) -> Comparison<'h> {
        #[cfg(test)]
        heap.stats.equal_steps.set(heap.stats.equal_steps.get() + 1);
        let equal_if = |holds: bool| {
            if holds {
                Comparison::Equal
            } else {
                Comparison::Unequal
            }
        };
        match (self, b) {
            (Self::Key(key), b) => equal_if(key == EqvKey::of(b)),
            (Self::Pair(x), Value::Pair(y)) if x == y => Comparison::Equal,
            (Self::Pair(x), Value::Pair(y)) => Comparison::Expand(Containers::Pairs(x, y)),
            (Self::Vector(x, _), Value::Vector(y)) if x == y => Comparison::Equal,
            (Self::Vector(x, xs), Value::Vector(y)) => {
                let ys = heap.vector(y);
                if ys.len() == xs.len() {
                    Comparison::Expand(Containers::Vectors(x, y, xs, ys))
                } else {
                    Comparison::Unequal
                }
            }
            (Self::String(x, text), Value::String(y)) => equal_if(x == y || text == heap.string(y)),
            (Self::Bytevector(x, bytes), Value::Bytevector(y)) => {
                equal_if(x == y || bytes == heap.bytevector(y))
            }
            (Self::Collection(x), y) => same_shape(heap, x, y),
            (Self::Opaque(x), y) => same_opaque(heap, x, y),
            (Self::Pair(_) | Self::Vector(..) | Self::String(..) | Self::Bytevector(..), _) => {
                Comparison::Unequal
            }
        }
    }
}

/// Compares the opaque value `x` with `y`, which it is equal to when `y` is
/// itself, or of its type and equal by that type.
#[inline(never)]
fn same_opaque<'h>(heap: &Heap, x: OpaqueHandle, y: Value) -> Comparison<'h> {
    match y {
        Value::Opaque(y) if x == y || heap.opaque_slot(x).equal(heap.opaque_slot(y)) => {
            Comparison::Equal
        }
        _ => Comparison::Unequal,
    }
}

/// Compares the collection `x` with `y` without looking at their entries:
/// a collection is equal to itself, and two of one kind are equal only
/// under one comparator and with one size.
#[inline(never)]
fn same_shape<'h>(heap: &Heap, x: Collection, y: Value) -> Comparison<'h> {
    let collections = match (x, Collection::of(y)) {
        (x, Some(y)) if x == y => return Comparison::Equal,
        (Collection::Ordered(x), Some(Collection::Ordered(y))) => Collections::Mappings(x, y),
        (Collection::Trie(x), Some(Collection::Trie(y))) if x.kind() == y.kind() => {
            Collections::Tries(x, y)
        }
        _ => return Comparison::Unequal,
    };
    let (x, y) = collections.collections();
    if x.comparator(heap) == y.comparator(heap) && x.len(heap) == y.len(heap) {
        Comparison::Collections(collections)
    } else {
        Comparison::Unequal
    }
}

/// Two mappings, or two hashmaps, two sets or two bags, that are distinct,
/// of one comparator and of one size.
#[derive(Clone, Copy)]
enum Collections {
    Mappings(MappingHandle, MappingHandle),
    Tries(Trie, Trie),
}

impl Collections {
    fn collections(self) -> (Collection, Collection) {
        match self {
            Self::Mappings(x, y) => (Collection::Ordered(x), Collection::Ordered(y)),
            Self::Tries(x, y) => (Collection::Trie(x), Collection::Trie(y)),
        }
    }

    fn refs(self) -> (HeapRef, HeapRef) {
        let (x, y) = self.collections();
        (x.into(), y.into())
    }
}

/// The walk of the entries of two collections a comparison is comparing:
/// a cursor of each, and the value pairs that were pending when it started,
/// which wait until its own are compared.
struct Pairing {
    collections: Collections,
    cursors: Cursors,
    set_aside: Vec<(Value, Value)>,
}

/// The cursors of a [`Pairing`]: entry by entry for mappings, run by run
/// for hashed collections.
enum Cursors {
    Mappings(tree::Cursor, tree::Cursor),
    Tries(trie::Cursor, trie::Cursor),
}

impl Cursors {
    /// Cursors at the first entries of `collections`, or `None` when their
    /// stored hashes in hash order differ, or the runs of one hash differ in
    /// length: one pass of the two cursors that compares no key or value,
    /// after which they are put back at their first entries.
    fn of(heap: &Heap, collections: Collections) -> Option<Self> {
        match collections {
            Collections::Mappings(x, y) => Some(Self::Mappings(
                tree::Cursor::new(heap, heap.mapping(x).root, Direction::Forward),
                tree::Cursor::new(heap, heap.mapping(y).root, Direction::Forward),
            )),
            Collections::Tries(x, y) => {
                let mut xs = trie::Cursor::new(heap, x.slot(heap).root);
                let mut ys = trie::Cursor::new(heap, y.slot(heap).root);
                while let (Some((x_hash, x_run)), Some((y_hash, y_run))) =
                    (xs.run(heap), ys.run(heap))
                {
                    if x_hash != y_hash || x_run.len() != y_run.len() {
                        return None;
                    }
                    xs.next_run(heap);
                    ys.next_run(heap);
                }
                xs.reset(heap);
                ys.reset(heap);
                Some(Self::Tries(xs, ys))
            }
        }
    }

    /// Queues on `pending` the value pairs of the next entry of the two
    /// collections, or of the next run of a hash with one entry, so that the
    /// first pair is popped first, or hands over the next run of several
    /// entries of `collections`, the two the cursors walk, to match. `None`
    /// says no entry is left.
    fn next_entries(
        &mut self,
        heap: &Heap,
        pending: &mut Vec<(Value, Value)>,
        collections: Collections,
    ) -> Option<Entries> {
        match self {
            Self::Mappings(xs, ys) => {
                let ((x_key, x_value), (y_key, y_value)) = (xs.entry(heap)?, ys.entry(heap)?);
                xs.step(heap);
                ys.step(heap);
                pending.extend([(x_value, y_value), (x_key, y_key)]);
                Some(Entries::Queued)
            }
            Self::Tries(xs, ys) => {
                let ((_, x_run), (_, y_run)) = (xs.run(heap)?, ys.run(heap)?);
                let entries = match (x_run.len(), x_run.get(0), y_run.get(0)) {
                    (1, Some(x_entry), Some(y_entry)) => {
                        pending
                            .extend([(x_entry.value, y_entry.value), (x_entry.key, y_entry.key)]);
                        Entries::Queued
                    }
                    _ => Entries::Run(RunMatch::new(collections, x_run, y_run)),
                };
                xs.next_run(heap);
                ys.next_run(heap);
                Some(entries)
            }
        }
    }
}

/// What the next entries of two collections ask of the comparison.
enum Entries {
    /// Their value pairs are queued.
    Queued,
    /// A run of several entries of one hash, which comparisons of their own
    /// match.
    Run(RunMatch),
}

/// The matching of two runs of one hash as multisets: each entry of `xs`
/// takes the first entry of the other run left whose key is `equal?` to its
/// own, by a comparison of its own, which [`remembering`] runs above the
/// comparison that met the runs.
///
/// A key comparison runs outside the classes of the comparison that met the
/// runs, and takes as equal two collections whose runs it or an enclosing
/// one is matching, so a cycle through a key ends.
///
/// Matching a run of `k` entries takes up to `k * k` key comparisons, so two
/// collections whose entries all share one hash cost the square of their size.
struct RunMatch {
    /// The two collections whose runs it matches.
    collections: Collections,
    xs: Vec<Entry>,
    /// The entries of the other run that no entry of `xs` has taken.
    left: Vec<Entry>,
    /// The values of the entries of `xs` matched so far, in order, each with
    /// the value of the entry it took.
    matched: Vec<(Value, Value)>,
    /// The entry of `left` whose key the next entry of `xs` is compared with.
    candidate: usize,
}

/// What a run match does next.
enum Matching {
    /// Compares the key of the next entry of `xs` with that of a candidate.
    Keys(Value, Value),
    /// Every entry took one: the values of the matched entries.
    Matched(Vec<(Value, Value)>),
    /// An entry took none.
    Unmatched,
}

impl RunMatch {
    fn new(collections: Collections, x_run: trie::Run<'_>, y_run: trie::Run<'_>) -> Self {
        Self {
            collections,
            xs: x_run.iter().collect(),
            left: y_run.iter().collect(),
            matched: Vec::with_capacity(x_run.len()),
            candidate: 0,
        }
    }

    fn next(&mut self) -> Matching {
        let Some(x_entry) = self.xs.get(self.matched.len()) else {
            return Matching::Matched(std::mem::take(&mut self.matched));
        };
        match self.left.get(self.candidate) {
            Some(y_entry) => Matching::Keys(x_entry.key, y_entry.key),
            None => Matching::Unmatched,
        }
    }

    /// Goes on from whether the keys [`RunMatch::next`] gave are `equal?`.
    fn answer(&mut self, equal: bool) -> Matching {
        if equal {
            let x_value = self.xs[self.matched.len()].value;
            let taken = self.left.remove(self.candidate);
            self.matched.push((x_value, taken.value));
            self.candidate = 0;
        } else {
            self.candidate += 1;
        }
        self.next()
    }
}

/// Whether the two values `compare` told about are `equal?`. `equal` takes
/// the two cases that need no more work inline, which keeps its inlined body
/// small where it sits in a search.
#[inline(never)]
fn decide<'h>(heap: &'h Heap, undecided: Comparison<'h>) -> bool {
    match undecided {
        Comparison::Equal => true,
        Comparison::Unequal => false,
        Comparison::Expand(containers) => precheck(heap, containers),
        Comparison::Collections(collections) => memoize_collections(heap, Vec::new(), collections),
    }
}

/// Goes on with the comparison `equal` started, from the value pairs
/// `pending` and the collections it compared and did not expand.
#[inline(never)]
fn memoize_collections(
    heap: &Heap,
    mut pending: Vec<(Value, Value)>,
    collections: Collections,
) -> bool {
    let (x, y) = collections.collections();
    pending.push((x.value(), y.value()));
    memoized(heap, pending, None)
}

/// Goes on with the comparison `equal` started, from the containers it
/// compared first, remembering nothing for up to [`PRECHECK_STEPS`]
/// comparisons in all.
fn precheck<'h>(heap: &'h Heap, containers: Containers<'h>) -> bool {
    let mut pending = [(Value::EmptyList, Value::EmptyList); PRECHECK_DEPTH];
    let mut len = 0;
    let mut steps = 1;
    let mut expanding = Some(containers);
    loop {
        if let Some(containers) = expanding.take() {
            if len + containers.width() > PRECHECK_DEPTH {
                return memoized(heap, pending[..len].to_vec(), Some(containers));
            }
            containers.expand(heap, |elements| {
                pending[len] = elements;
                len += 1;
            });
        }
        if len == 0 {
            return true;
        }
        if steps == PRECHECK_STEPS {
            return memoized(heap, pending[..len].to_vec(), None);
        }
        steps += 1;
        len -= 1;
        let (a, b) = pending[len];
        match compare(heap, a, b) {
            Comparison::Equal => {}
            Comparison::Unequal => return false,
            Comparison::Expand(containers) => expanding = Some(containers),
            Comparison::Collections(collections) => {
                return memoize_collections(heap, pending[..len].to_vec(), collections);
            }
        }
    }
}

/// Goes on with the comparison `equal` started, from the value pairs
/// `pending` and the containers `held` it compared and did not expand.
fn memoized<'h>(
    heap: &'h Heap,
    pending: Vec<(Value, Value)>,
    held: Option<Containers<'h>>,
) -> bool {
    let classes = &mut *heap.equal_classes().borrow_mut();
    let equal = remembering(heap, classes, Comparing::new(pending, held));
    classes.release();
    equal
}

/// Runs the comparison `outer` to its decision. The key comparisons of the
/// run matches it meets run above it on a stack of frames, a run match
/// beneath the key comparison it waits for, so matches nested to any depth
/// take no Rust stack, and a comparison that meets none allocates no frame.
/// `outer` tracks its containers in `classes`, and each key comparison in a
/// table of its own. `matching` holds the collections of the run matches on
/// the stack, which the comparison on top takes as equal.
fn remembering<'h>(heap: &'h Heap, classes: &mut Classes, mut outer: Comparing<'h>) -> bool {
    let mut frames: Vec<Frame<'h>> = Vec::new();
    let mut matching = Matched::default();
    loop {
        let (comparing, table) = match frames.last_mut() {
            None => (&mut outer, &mut *classes),
            Some(Frame::Comparing(comparing, table)) => (comparing, table),
            Some(Frame::Matching(_)) => unreachable!("a comparison runs on top"),
        };
        let mut equal = match comparing.run(heap, table, &matching) {
            Stop::Decided(equal) => equal,
            Stop::Run(mut run) => {
                let Matching::Keys(x, y) = run.next() else {
                    unreachable!("a run match starts with two keys of runs of several entries");
                };
                matching.insert(run.collections.refs());
                frames.push(Frame::Matching(run));
                frames.push(Frame::keys(x, y));
                continue;
            }
        };
        loop {
            match frames.pop() {
                None => return equal,
                Some(Frame::Comparing(..)) => {}
                Some(Frame::Matching(_)) => unreachable!("a decided comparison is on top"),
            }
            let Some(Frame::Matching(run)) = frames.last_mut() else {
                unreachable!("a key comparison runs above its run match");
            };
            match run.answer(equal) {
                Matching::Keys(x, y) => {
                    frames.push(Frame::keys(x, y));
                    break;
                }
                Matching::Matched(values) => {
                    end_run(&mut frames, &mut matching);
                    let asking = match frames.last_mut() {
                        None => &mut outer,
                        Some(Frame::Comparing(asking, _)) => asking,
                        Some(Frame::Matching(_)) => unreachable!("a comparison met the run match"),
                    };
                    asking.pending.extend(values.into_iter().rev());
                    break;
                }
                Matching::Unmatched => {
                    end_run(&mut frames, &mut matching);
                    equal = false;
                }
            }
        }
    }
}

/// The collections of the run matches on a stack of frames, by their
/// objects.
type Matched = FxHashSet<(HeapRef, HeapRef)>;

/// Takes the run match on top of `frames` off, and its collections out of
/// `matching`.
fn end_run(frames: &mut Vec<Frame<'_>>, matching: &mut Matched) {
    let Some(Frame::Matching(run)) = frames.pop() else {
        unreachable!("a run match is on top");
    };
    matching.remove(&run.collections.refs());
}

/// A frame of the stack [`remembering`] runs: a key comparison with its
/// table, or a run match.
enum Frame<'h> {
    Comparing(Comparing<'h>, Classes),
    Matching(RunMatch),
}

impl Frame<'_> {
    /// The comparison of the keys `x` and `y` of a run match.
    fn keys(x: Value, y: Value) -> Self {
        Self::Comparing(Comparing::new(vec![(x, y)], None), Classes::default())
    }
}

/// A comparison past the precheck: the value pairs it has yet to compare,
/// how it expands containers, the containers it expands next, and the walks
/// of the collections it is comparing, as a stack. A walk's entry pairs are
/// compared before the pairs that were pending when it started, which wait
/// in the walk; it queues its next entry's pairs only where no pair is
/// pending.
struct Comparing<'h> {
    pending: Vec<(Value, Value)>,
    pairings: Vec<Pairing>,
    walk: Walk,
    expanding: Option<Containers<'h>>,
}

/// Where a comparison stops.
enum Stop {
    Decided(bool),
    /// At a run match, which goes on above it.
    Run(RunMatch),
}

impl<'h> Comparing<'h> {
    fn new(pending: Vec<(Value, Value)>, held: Option<Containers<'h>>) -> Self {
        Self {
            pending,
            pairings: Vec::new(),
            walk: Walk::Remembering { merges: 0 },
            expanding: held,
        }
    }

    /// Compares until it decides or meets a run match, tracking containers
    /// in `classes` and taking as equal the collections `matching` holds:
    /// those of the run matches it is inside. It stays out of line, so the
    /// loop is compiled apart from the frames around it.
    #[inline(never)]
    fn run(&mut self, heap: &'h Heap, classes: &mut Classes, matching: &Matched) -> Stop {
        loop {
            if let Some(containers) = self.expanding.take() {
                self.walk
                    .expand(heap, classes, containers, &mut self.pending);
            }
            let Some((a, b)) = self.pending.pop() else {
                match self.next_entries(heap) {
                    Some(Entries::Queued) => continue,
                    Some(Entries::Run(run)) => return Stop::Run(run),
                    None => return Stop::Decided(true),
                }
            };
            match compare(heap, a, b) {
                Comparison::Equal => {}
                Comparison::Unequal => return Stop::Decided(false),
                Comparison::Expand(containers) => self.expanding = Some(containers),
                Comparison::Collections(collections) => {
                    if !self.start_pairing(heap, classes, collections, matching) {
                        return Stop::Decided(false);
                    }
                }
            }
        }
    }

    /// Starts the walk of the entries of two collections, unless the
    /// comparison has already taken them as equal: their classes are one, or
    /// they are collections whose runs a run match it is inside is matching.
    /// The pairs pending wait in the walk. Returns false when their entries
    /// cannot pair off.
    #[inline(never)]
    fn start_pairing(
        &mut self,
        heap: &Heap,
        classes: &mut Classes,
        collections: Collections,
        matching: &Matched,
    ) -> bool {
        let refs = collections.refs();
        if matching.contains(&refs) || !classes.merge(refs) {
            return true;
        }
        let Some(cursors) = Cursors::of(heap, collections) else {
            return false;
        };
        self.pairings.push(Pairing {
            collections,
            cursors,
            set_aside: std::mem::take(&mut self.pending),
        });
        true
    }

    /// The next entries of the innermost walk, or, when it has none left,
    /// ends it and gives back the pairs it set aside, which may be none.
    /// `None` says no walk is left.
    #[inline(never)]
    fn next_entries(&mut self, heap: &Heap) -> Option<Entries> {
        let pairing = self.pairings.last_mut()?;
        let entries = pairing
            .cursors
            .next_entries(heap, &mut self.pending, pairing.collections);
        if entries.is_some() {
            return entries;
        }
        let pairing = self.pairings.pop().expect("the walk is on the stack");
        self.pending = pairing.set_aside;
        Some(Entries::Queued)
    }
}

/// How the comparison past the precheck expands containers. It alternates
/// between remembering, which costs two table probes per expansion and
/// pays off where the arguments share or cycle, and a stretch that
/// remembers nothing, which costs none and pays off on trees. Each stretch
/// queues at most [`PLAIN_STRETCH`] value pairs, and starts only after
/// [`MERGE_STRETCH`] merges in a row, so the stretches are fewer than the
/// merges over that count, plus one.
enum Walk {
    /// Merging classes, the last `merges` of them in a row.
    Remembering { merges: usize },
    /// Remembering nothing, having queued `queued` value pairs.
    Plain { queued: usize },
}

impl Walk {
    fn expand(
        &mut self,
        heap: &Heap,
        classes: &mut Classes,
        containers: Containers<'_>,
        pending: &mut Vec<(Value, Value)>,
    ) {
        let merges = match self {
            Self::Plain { queued } => {
                let width = containers.width();
                if *queued + width <= PLAIN_STRETCH {
                    *queued += width;
                    containers.expand(heap, |elements| pending.push(elements));
                    return;
                }
                0
            }
            Self::Remembering { merges } => *merges,
        };
        if !classes.merge(containers.refs()) {
            *self = Self::Remembering { merges: 0 };
            return;
        }
        #[cfg(test)]
        heap.stats
            .equal_merges
            .set(heap.stats.equal_merges.get() + 1);
        containers.expand(heap, |elements| pending.push(elements));
        *self = if merges + 1 == MERGE_STRETCH {
            Self::Plain { queued: 0 }
        } else {
            Self::Remembering { merges: merges + 1 }
        };
    }
}

/// What comparing two values alone tells.
enum Comparison<'h> {
    Equal,
    Unequal,
    /// The two are equal when their elements are.
    Expand(Containers<'h>),
    /// The two collections are equal when their entries are. A collection's
    /// entries are not a slice, so only the comparison that remembers
    /// expands them: the precheck and [`Prepared::equal`] hand the
    /// collections over to it.
    Collections(Collections),
}

/// Compares `a` and `b` without looking at their elements. It and the two
/// [`Prepared`] methods it calls are always inlined: out of line, the calls
/// in the comparison loops cost more than most comparisons.
#[inline(always)]
fn compare(heap: &Heap, a: Value, b: Value) -> Comparison<'_> {
    Prepared::of(heap, a).compare(heap, b)
}

/// Two pairs, or two vectors of one length with their elements, read when
/// they were compared, to compare element by element.
#[derive(Clone, Copy)]
enum Containers<'h> {
    Pairs(PairHandle, PairHandle),
    Vectors(VectorHandle, VectorHandle, &'h [Value], &'h [Value]),
}

impl Containers<'_> {
    /// How many value pairs [`Containers::expand`] pushes.
    fn width(self) -> usize {
        match self {
            Self::Pairs(..) => 2,
            Self::Vectors(_, _, xs, _) => xs.len(),
        }
    }

    /// Pushes the value pairs of the two containers' elements, the first
    /// elements last so that they are compared first. Reads each pair once.
    fn expand(self, heap: &Heap, mut push: impl FnMut((Value, Value))) {
        match self {
            Self::Pairs(x, y) => {
                let ((x_car, x_cdr), (y_car, y_cdr)) = (heap.pair(x), heap.pair(y));
                push((x_cdr, y_cdr));
                push((x_car, y_car));
            }
            Self::Vectors(_, _, xs, ys) => {
                xs.iter().zip(ys).rev().for_each(|(&a, &b)| push((a, b)));
            }
        }
    }

    fn refs(self) -> (HeapRef, HeapRef) {
        match self {
            Self::Pairs(x, y) => (x.into(), y.into()),
            Self::Vectors(x, y, ..) => (x.into(), y.into()),
        }
    }
}

/// The most objects the table [`Heap::equal_classes`] keeps its storage
/// for between comparisons, a few hundred kilobytes.
const CLASSES_KEPT: usize = 1 << 12;

/// A union-find over containers: each class is a tree of indices whose root
/// names it.
#[derive(Default)]
pub(crate) struct Classes {
    index: FxHashMap<HeapRef, usize>,
    /// The parent of each index, the index itself at a root.
    parents: Vec<usize>,
    /// The size of the class each root names.
    sizes: Vec<usize>,
}

impl Classes {
    /// Empties the table after a comparison, and gives back its storage
    /// when it tracked more than [`CLASSES_KEPT`] objects, so one large
    /// comparison does not keep its table for the heap's life.
    fn release(&mut self) {
        if self.parents.len() > CLASSES_KEPT {
            *self = Self::default();
        } else {
            self.index.clear();
            self.parents.clear();
            self.sizes.clear();
        }
    }

    /// How many objects the table has room for without growing.
    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.index.capacity()
    }

    /// Merges the classes of `a` and `b`. Returns whether they were two.
    fn merge(&mut self, (a, b): (HeapRef, HeapRef)) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        if a == b {
            return false;
        }
        let (small, large) = if self.sizes[a] < self.sizes[b] {
            (a, b)
        } else {
            (b, a)
        };
        self.parents[small] = large;
        self.sizes[large] += self.sizes[small];
        true
    }

    /// The root of `object`'s class, a class of its own the first time.
    /// Halves the path it walks.
    fn root(&mut self, object: HeapRef) -> usize {
        let fresh = self.parents.len();
        let mut at = match self.index.entry(object) {
            hash_map::Entry::Occupied(known) => *known.get(),
            hash_map::Entry::Vacant(unknown) => {
                unknown.insert(fresh);
                self.parents.push(fresh);
                self.sizes.push(1);
                return fresh;
            }
        };
        while self.parents[at] != at {
            self.parents[at] = self.parents[self.parents[at]];
            at = self.parents[at];
        }
        at
    }
}

fn is_equal(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    Ok(Value::Bool(equal(heap, a, b)))
}

/// `eq?`.
pub(crate) const EQ: Builtin = Builtin::op("eq?", InlineOp::Binary(BinaryOp::Eq));

/// `eqv?`, which is the op `eq?` is: this `eq?` tells numbers and
/// characters apart as `eqv?` does.
pub(crate) const EQV: Builtin = Builtin::op("eqv?", InlineOp::Binary(BinaryOp::Eq));

/// `equal?`.
pub(crate) const EQUAL: Builtin = Builtin::binary("equal?", is_equal);

/// The equivalence predicates, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[EQ, EQV, EQUAL];

#[cfg(test)]
mod tests;
