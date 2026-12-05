//! The label pass: which pairs, vectors, boxes, mappings and hashmaps print
//! with a datum label.
//!
//! R7RS §6.13.3 sets what `write` labels only by bounds: "at least the
//! objects that form part of the cycle must be represented using datum
//! labels", and "Datum labels must not be used if there are no cycles".
//! [`Rule::Cycles`] labels an object when the walk, inside that object,
//! reaches it again. Every later occurrence of a labelled object then prints
//! as its reference, anywhere in the value, so the walk that finds the
//! labels is finite. An object shared without a cycle through it prints once
//! per occurrence.
//!
//! For `write-shared` the report names the set: "shared structure must be
//! represented using datum labels for all pairs and vectors that appear more
//! than once in the output". [`Rule::Shared`] labels every pair, vector,
//! box, mapping and hashmap the walk reaches a second time.
//!
//! Both rules skip a labelled object wherever the walk meets it again, which
//! is where the print pass writes its `#n#`. Under `Cycles`, an object is
//! labelled only while the walk is inside its first entry, so a labelled
//! object is entered once under either rule. Strings and bytevectors are
//! leaves and are never labelled.
//!
//! The pass continues a list along a pair in its tail, as the print pass
//! does, so a long list keeps one frame. The walk is inside every pair of a
//! list until the list ends, so under `Cycles` the whole spine leaves at
//! once.
//!
//! Under `Cycles` a walk that remembers nothing goes first: one that visits
//! every container of the value's unfolding within [`PRECHECK_STEPS`]
//! containers has shown the unfolding finite, which a cycle would make
//! infinite, so no object is labelled. That walk holds each open container
//! once, however many elements it has, and allocates only the cursor of
//! each mapping, hashmap, set or bag it reads, one path buffer each.

use std::{hint, mem};

use rustc_hash::{FxHashMap, FxHashSet};

use super::walk::{Left, Step, Walk};
use crate::heap::{Heap, HeapRef};
use crate::lists::Trail;
use crate::maps::{Collection, Entries};
use crate::value::Value;

/// The containers the walk that remembers nothing visits at most. A cycle
/// stops that walk sooner, at [`PRECHECK_DEPTH`] or at its trails, so a
/// value pays the whole budget before its label pass only when its shared
/// structure unfolds past it.
const PRECHECK_STEPS: usize = 1 << 16;

/// The containers that walk visits before it keeps trails, which a value
/// that small does not pay for.
const UNTRAILED_STEPS: usize = 256;

/// The parts that walk holds pending at most, which grow with nesting only.
const PRECHECK_DEPTH: usize = 32;

/// Which objects a label marks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// Objects the walk reaches again from inside themselves.
    Cycles,
    /// Objects the walk reaches more than once.
    Shared,
}

/// The label pass of a value under a rule, which [`Labelling::walk`] runs
/// a bounded number of steps at a time: the containers of the value that
/// print with a label, each mapped to `None` for the print pass to set to
/// the number of its `#n=`.
pub(super) struct Labelling {
    rule: Rule,
    labelled: FxHashMap<HeapRef, Option<usize>>,
    /// Under `Cycles` the entered objects not yet left; under `Shared`
    /// every object entered.
    reached: FxHashSet<HeapRef>,
    /// The walk, `None` once it has ended.
    walk: Option<Walk>,
}

impl Labelling {
    /// The label pass of `root` under `rule`, or `None` when it labels no
    /// object: under `Cycles` it first runs the walk that remembers nothing,
    /// which ends within [`PRECHECK_STEPS`] containers and can show that.
    pub(super) fn new(heap: &Heap, root: Value, rule: Rule) -> Option<Self> {
        (rule == Rule::Shared || !finite(heap, root)).then(|| Self {
            rule,
            labelled: FxHashMap::default(),
            reached: FxHashSet::default(),
            walk: Some(Walk::new(root)),
        })
    }

    /// Walks at most `steps` steps of the pass, and returns whether it has
    /// ended.
    pub(super) fn walk(&mut self, heap: &Heap, steps: usize) -> bool {
        let Some(walk) = &mut self.walk else {
            return true;
        };
        for _ in 0..steps {
            let Some(step) = walk.next(heap) else {
                self.walk = None;
                return true;
            };
            match step {
                Step::Container(enter, _) => {
                    if enters(
                        &mut self.labelled,
                        &mut self.reached,
                        enter.container().into(),
                    ) {
                        enter.enter();
                    }
                }
                Step::Tail(tail) => {
                    if enters(&mut self.labelled, &mut self.reached, tail.pair().into()) {
                        tail.continue_list();
                    }
                }
                Step::Leaf(..) | Step::Entry => {}
                Step::Leave(left) => {
                    if self.rule == Rule::Cycles {
                        match left {
                            Left::List(spine) => {
                                for pair in spine.pairs(heap) {
                                    self.reached.remove(&HeapRef::from(pair));
                                }
                            }
                            Left::Vector(vector) => {
                                self.reached.remove(&HeapRef::from(vector));
                            }
                            Left::Box(handle) => {
                                self.reached.remove(&HeapRef::from(handle));
                            }
                            Left::Collection(collection) => {
                                self.reached.remove(&HeapRef::from(collection));
                            }
                            Left::Entry => {}
                        }
                    }
                }
            }
        }
        false
    }

    /// Takes the objects the pass labelled, every one when it has ended.
    pub(super) fn take_labelled(&mut self) -> FxHashMap<HeapRef, Option<usize>> {
        mem::take(&mut self.labelled)
    }
}

/// Whether the walk enters `object`, a container it has just reached: not
/// when `object` is labelled, and not when it is in `reached`, which labels
/// it. An object entered joins `reached`.
fn enters(
    labelled: &mut FxHashMap<HeapRef, Option<usize>>,
    reached: &mut FxHashSet<HeapRef>,
    object: HeapRef,
) -> bool {
    if labelled.contains_key(&object) {
        return false;
    }
    if !reached.insert(object) {
        labelled.insert(object, None);
        return false;
    }
    true
}

/// A part of a value the walk that remembers nothing has yet to visit.
#[derive(Clone, Copy)]
enum Pending<'h> {
    /// A pair's cdr, or the root.
    Value(Value),
    /// The elements of a vector not visited yet.
    Elements(&'h [Value]),
    /// The entries of the collection whose cursor is the last one held.
    Entries,
}

/// Whether a walk that remembers nothing visits every container of the
/// unfolding of `root` within [`PRECHECK_STEPS`] containers, holding at
/// most [`PRECHECK_DEPTH`] parts pending. `false` says only that it gave
/// up.
///
/// A container whose last part is a container, a pair's cdr or a vector's
/// last element, opens that one in its own place on the pending stack, so
/// a cycle through such parts alone never nests. The containers opened in
/// one place since a container nested there form a sequence in which each
/// determines the next, and the [`Trail`] of that place ends the walk when
/// the sequence comes back to a container. The trails start after
/// [`UNTRAILED_STEPS`], which a sequence may pass in the middle: it is
/// checked from there. Any other cycle nests deeper on each lap until
/// [`PRECHECK_DEPTH`] ends the walk.
fn finite(heap: &Heap, root: Value) -> bool {
    let mut pending = [Pending::Value(root); PRECHECK_DEPTH];
    let mut trails: Option<[Trail<HeapRef>; PRECHECK_DEPTH]> = None;
    let mut len = 1;
    // Each collection's cursor, with the value of the entry whose key was
    // visited last.
    let mut cursors: Vec<(Entries<'_>, Option<Value>)> = Vec::new();
    let mut steps = 0;
    while len > 0 {
        // Whether `value` was the last part pending in its place, which a
        // container it is then takes over.
        let mut last = true;
        let mut value = match &mut pending[len - 1] {
            Pending::Value(value) => {
                len -= 1;
                *value
            }
            Pending::Elements(elements) => match *elements {
                [] => {
                    len -= 1;
                    continue;
                }
                [element] => {
                    len -= 1;
                    *element
                }
                [first, rest @ ..] => {
                    *elements = rest;
                    last = false;
                    *first
                }
            },
            Pending::Entries => {
                let (entries, entry_value) =
                    cursors.last_mut().expect("pending entries hold a cursor");
                if let Some(value) = entry_value.take() {
                    last = false;
                    value
                } else if let Some((key, value, _)) = entries.next() {
                    *entry_value = Some(value);
                    last = false;
                    key
                } else {
                    cursors.pop();
                    len -= 1;
                    continue;
                }
            }
        };
        // A pair goes on to its car; a vector or collection gives its
        // elements from the pending part.
        loop {
            let (opened, object) = match value {
                Value::Pair(pair) => {
                    let (car, cdr) = heap.pair(pair);
                    value = car;
                    (Pending::Value(cdr), HeapRef::from(pair))
                }
                Value::Vector(vector) => (
                    Pending::Elements(heap.vector(vector)),
                    HeapRef::from(vector),
                ),
                // A box is a pair whose cdr is `()`: its value comes next.
                Value::Box(handle) => {
                    value = heap.box_value(handle);
                    (Pending::Value(Value::EmptyList), HeapRef::from(handle))
                }
                Value::Mapping(_) | Value::Hashmap(_) | Value::Set(_) | Value::Bag(_) => {
                    hint::cold_path();
                    let collection = Collection::of(value).expect("a mapping, hashmap, set or bag");
                    cursors.push((collection.entries(heap), None));
                    (Pending::Entries, HeapRef::from(collection))
                }
                _ => break,
            };
            steps += 1;
            if steps > PRECHECK_STEPS || len == PRECHECK_DEPTH {
                return false;
            }
            let continued = mem::take(&mut last);
            if steps > UNTRAILED_STEPS {
                let trail = &mut trails.get_or_insert([Trail::Start; PRECHECK_DEPTH])[len];
                if !continued {
                    *trail = Trail::Start;
                }
                if trail.meets(object) {
                    return false;
                }
            }
            pending[len] = opened;
            len += 1;
            if !matches!(opened, Pending::Value(_)) {
                break;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests;
