//! The equivalence predicates of §6.1: `eq?`, `eqv?` and `equal?`.

use rustc_hash::FxHashMap;

use crate::builtin::Builtin;
use crate::code::{BinaryOp, InlineOp};
use crate::error::Error;
use crate::heap::{
    BytevectorHandle, Entry, HashmapHandle, Heap, HeapRef, MappingHandle, PairHandle, StringHandle,
    StringText, VectorHandle,
};
use crate::maps::{Collection, tree, trie};
use crate::value::{EqvKey, Value, eqv};

/// The comparisons `equal` makes with no memory before it tracks the
/// containers it has expanded.
const PRECHECK_STEPS: usize = 256;

/// The value pairs the precheck holds pending at most.
const PRECHECK_DEPTH: usize = 32;

/// The merges in a row, none of them meeting two containers already in one
/// class, after which the comparison stops remembering for a stretch.
const MERGE_STRETCH: usize = 40;

/// Whether `a` and `b` are `equal?`: whether their unfoldings into possibly
/// infinite trees are equal, pairs and vectors compared element by element,
/// strings by text, bytevectors by bytes, mappings by their comparator and
/// their entries in key order, hashmaps by their comparator and their
/// entries in hash order, and every other value by `eqv?`.
///
/// The value pairs still to compare wait on a stack, so a deep structure
/// costs no Rust stack. The first [`PRECHECK_STEPS`] comparisons keep that
/// stack in an array and remember nothing, so comparing small trees
/// allocates nothing. Past them, once an expansion would overflow the array,
/// or when two mappings or two hashmaps meet, the comparison goes on from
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
    /// string, bytevector, mapping or hashmap.
    Key(EqvKey),
    Pair(PairHandle),
    /// A vector and its elements.
    Vector(VectorHandle, &'h [Value]),
    String(StringHandle, StringText<'h>),
    Bytevector(BytevectorHandle, &'h [u8]),
    /// A mapping or a hashmap.
    Collection(Collection),
}

impl<'h> Prepared<'h> {
    pub(crate) fn of(heap: &'h Heap, a: Value) -> Self {
        match a {
            Value::Pair(pair) => Self::Pair(pair),
            Value::Vector(vector) => Self::Vector(vector, heap.vector(vector)),
            Value::String(string) => Self::String(string, heap.string(string)),
            Value::Bytevector(bytevector) => {
                Self::Bytevector(bytevector, heap.bytevector(bytevector))
            }
            Value::Mapping(mapping) => Self::Collection(Collection::Ordered(mapping)),
            Value::Hashmap(hashmap) => Self::Collection(Collection::Hashed(hashmap)),
            other => Self::Key(EqvKey::of(other)),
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
    /// or two bytevectors by their contents, and two mappings or two
    /// hashmaps of one comparator and one size.
    #[inline]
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
            (Self::Pair(_) | Self::Vector(..) | Self::String(..) | Self::Bytevector(..), _) => {
                Comparison::Unequal
            }
        }
    }
}

/// Compares the collection `x` with `y` without looking at their entries:
/// a collection is equal to itself, and two of one kind are equal only
/// under one comparator and with one size.
#[inline(never)]
fn same_shape<'h>(heap: &Heap, x: Collection, y: Value) -> Comparison<'h> {
    let (collections, same) = match (x, y) {
        (Collection::Ordered(x), Value::Mapping(y)) if x == y => return Comparison::Equal,
        (Collection::Hashed(x), Value::Hashmap(y)) if x == y => return Comparison::Equal,
        (Collection::Ordered(x), Value::Mapping(y)) => {
            let (xs, ys) = (heap.mapping(x), heap.mapping(y));
            (
                Collections::Mappings(x, y),
                xs.comparator == ys.comparator
                    && tree::len(heap, xs.root) == tree::len(heap, ys.root),
            )
        }
        (Collection::Hashed(x), Value::Hashmap(y)) => {
            let (xs, ys) = (heap.hashmap(x), heap.hashmap(y));
            (
                Collections::Hashmaps(x, y),
                xs.comparator == ys.comparator
                    && trie::len(heap, xs.root) == trie::len(heap, ys.root),
            )
        }
        _ => return Comparison::Unequal,
    };
    if same {
        Comparison::Collections(collections)
    } else {
        Comparison::Unequal
    }
}

/// Two mappings, or two hashmaps, that are distinct, of one comparator and
/// of one size.
#[derive(Clone, Copy)]
enum Collections {
    Mappings(MappingHandle, MappingHandle),
    Hashmaps(HashmapHandle, HashmapHandle),
}

impl Collections {
    fn refs(self) -> (HeapRef, HeapRef) {
        match self {
            Self::Mappings(x, y) => (x.into(), y.into()),
            Self::Hashmaps(x, y) => (x.into(), y.into()),
        }
    }

    /// The value pairs the two are equal when their values are, the last
    /// first, so that a stack pops the first first, or `None` when their
    /// entries do not pair off. `matching` holds the hashmaps whose runs the
    /// comparisons this one is inside are matching.
    fn pairs(
        self,
        heap: &Heap,
        matching: &[(HashmapHandle, HashmapHandle)],
    ) -> Option<Vec<(Value, Value)>> {
        match self {
            Self::Mappings(x, y) => Some(mapping_pairs(heap, x, y)),
            Self::Hashmaps(x, y) => hashmap_pairs(heap, x, y, matching),
        }
    }
}

/// The value pairs of the entries of the mappings `x` and `y`, the last
/// entries first, so that a stack pops the first entries first.
#[inline(never)]
fn mapping_pairs(heap: &Heap, x: MappingHandle, y: MappingHandle) -> Vec<(Value, Value)> {
    let (xs, ys) = (heap.mapping(x).root, heap.mapping(y).root);
    tree::entries(heap, xs)
        .zip(tree::entries(heap, ys))
        .rev()
        .flat_map(|((x_key, x_value), (y_key, y_value))| [(x_value, y_value), (x_key, y_key)])
        .collect()
}

/// The value pairs of the entries of the hashmaps `x` and `y`, the last
/// entries first, or `None` when their hashes in hash order differ or two
/// runs of one hash hold keys that do not match.
///
/// The entries of a hash pair off in hash order when it has one entry in
/// each. A run of two entries or more is matched as a multiset: each entry
/// of `x` takes the first entry of `y` left whose key is `equal?` to its own,
/// and only their values join the pairs. That comparison of two keys is one
/// of its own, outside the classes of the comparison that called it, and
/// takes as equal two hashmaps whose runs it or an enclosing one is
/// matching, so that a cycle through a key ends.
fn hashmap_pairs(
    heap: &Heap,
    x: HashmapHandle,
    y: HashmapHandle,
    matching: &[(HashmapHandle, HashmapHandle)],
) -> Option<Vec<(Value, Value)>> {
    let (xs, ys) = (heap.hashmap(x).root, heap.hashmap(y).root);
    let mut pairs = Vec::new();
    let mut enclosing = Vec::new();
    for ((x_hash, x_run), (y_hash, y_run)) in trie::runs(heap, xs).zip(trie::runs(heap, ys)) {
        if x_hash != y_hash || x_run.len() != y_run.len() {
            return None;
        }
        if let (1, Some(x_entry), Some(y_entry)) = (x_run.len(), x_run.get(0), y_run.get(0)) {
            pairs.extend([(x_entry.key, y_entry.key), (x_entry.value, y_entry.value)]);
            continue;
        }
        if enclosing.is_empty() {
            enclosing.extend(matching.iter().copied().chain([(x, y)]));
        }
        let mut left: Vec<Entry> = y_run.iter().collect();
        for x_entry in x_run.iter() {
            let at = left.iter().position(|y_entry| {
                let mut classes = Classes::default();
                let pending = vec![(x_entry.key, y_entry.key)];
                remembering(heap, &mut classes, pending, None, &enclosing)
            })?;
            pairs.push((x_entry.value, left.remove(at).value));
        }
    }
    pairs.reverse();
    Some(pairs)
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
    pending.push(match collections {
        Collections::Mappings(x, y) => (Value::Mapping(x), Value::Mapping(y)),
        Collections::Hashmaps(x, y) => (Value::Hashmap(x), Value::Hashmap(y)),
    });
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
    let equal = remembering(heap, classes, pending, held, &[]);
    classes.release();
    equal
}

/// As [`memoized`], with `classes` to track containers in, inside the
/// matching of the runs of the hashmaps `matching` pairs, which it takes as
/// equal.
fn remembering<'h>(
    heap: &'h Heap,
    classes: &mut Classes,
    mut pending: Vec<(Value, Value)>,
    held: Option<Containers<'h>>,
    matching: &[(HashmapHandle, HashmapHandle)],
) -> bool {
    let mut walk = Walk::Remembering { merges: 0 };
    let mut expanding = held;
    loop {
        if let Some(containers) = expanding.take() {
            walk.expand(heap, classes, containers, &mut pending);
        }
        let Some((a, b)) = pending.pop() else {
            return true;
        };
        match compare(heap, a, b) {
            Comparison::Equal => {}
            Comparison::Unequal => return false,
            Comparison::Expand(containers) => expanding = Some(containers),
            Comparison::Collections(collections) => {
                if !expand_collections(heap, classes, collections, matching, &mut pending) {
                    return false;
                }
            }
        }
    }
}

/// Queues on `pending` the value pairs the two collections are equal when
/// their values are, unless the comparison has already taken them as equal:
/// their classes are one, or they are hashmaps whose runs a comparison this
/// one is inside is matching. Returns false when their entries do not pair
/// off.
#[inline(never)]
fn expand_collections(
    heap: &Heap,
    classes: &mut Classes,
    collections: Collections,
    matching: &[(HashmapHandle, HashmapHandle)],
    pending: &mut Vec<(Value, Value)>,
) -> bool {
    if let Collections::Hashmaps(x, y) = collections
        && matching.contains(&(x, y))
    {
        return true;
    }
    if !classes.merge(collections.refs()) {
        return true;
    }
    match collections.pairs(heap, matching) {
        Some(pairs) => {
            pending.extend(pairs);
            true
        }
        None => false,
    }
}

/// How the comparison past the precheck expands containers. It alternates
/// between remembering, which costs two table probes per expansion and
/// pays off where the arguments share or cycle, and a stretch that
/// remembers nothing, which costs none and pays off on trees. Each stretch
/// queues at most [`PRECHECK_STEPS`] value pairs, and starts only after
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
                if *queued + width <= PRECHECK_STEPS {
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

/// Compares `a` and `b` without looking at their elements.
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
        let mut at = *self.index.entry(object).or_insert(fresh);
        if at == fresh {
            self.parents.push(fresh);
            self.sizes.push(1);
        }
        while self.parents[at] != at {
            self.parents[at] = self.parents[self.parents[at]];
            at = self.parents[at];
        }
        at
    }
}

fn is_eqv(_: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    Ok(Value::Bool(eqv(a, b)))
}

fn is_equal(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    Ok(Value::Bool(equal(heap, a, b)))
}

/// The equivalence predicates, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::op("eq?", InlineOp::Binary(BinaryOp::Eq)),
    Builtin::binary("eqv?", is_eqv),
    Builtin::binary("equal?", is_equal),
];

#[cfg(test)]
mod tests;
