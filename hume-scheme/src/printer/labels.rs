//! The label pass: which pairs, vectors, mappings and hashmaps print with a
//! datum label.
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
//! mapping and hashmap the walk reaches a second time.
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
//! infinite, so no object is labelled and the pass allocates nothing.

use std::hint;

use rustc_hash::{FxHashMap, FxHashSet};

use super::walk::{Left, Step, Walk};
use crate::heap::{Heap, HeapRef};
use crate::value::Value;

/// The containers the walk that remembers nothing visits at most.
const PRECHECK_STEPS: usize = 256;

/// The values that walk holds pending at most.
const PRECHECK_DEPTH: usize = 32;

/// Which objects a label marks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// Objects the walk reaches again from inside themselves.
    Cycles,
    /// Objects the walk reaches more than once.
    Shared,
}

/// The containers of `root` that print with a label under `rule`, each
/// mapped to `None` for the print pass to set to the number of its `#n=`.
pub(super) fn labels(heap: &Heap, root: Value, rule: Rule) -> FxHashMap<HeapRef, Option<usize>> {
    let mut labelled = FxHashMap::default();
    if rule == Rule::Cycles && finite(heap, root) {
        return labelled;
    }
    // Under `Cycles` the entered objects not yet left; under `Shared` every
    // object entered.
    let mut reached = FxHashSet::default();
    let mut walk = Walk::new(root);
    while let Some(step) = walk.next(heap) {
        match step {
            Step::Container(enter, _) => {
                if enters(&mut labelled, &mut reached, enter.container().into()) {
                    enter.enter();
                }
            }
            Step::Tail(tail) => {
                if enters(&mut labelled, &mut reached, tail.pair().into()) {
                    tail.continue_list();
                }
            }
            Step::Leaf(..) | Step::Entry => {}
            Step::Leave(left) => {
                if rule == Rule::Cycles {
                    match left {
                        Left::List(spine) => {
                            for pair in spine.pairs(heap) {
                                reached.remove(&HeapRef::from(pair));
                            }
                        }
                        Left::Vector(vector) => {
                            reached.remove(&HeapRef::from(vector));
                        }
                        Left::Collection(collection) => {
                            reached.remove(&HeapRef::from(collection));
                        }
                        Left::Entry => {}
                    }
                }
            }
        }
    }
    labelled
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

/// Whether a walk that remembers nothing visits every container of the
/// unfolding of `root` within [`PRECHECK_STEPS`] containers, holding at
/// most [`PRECHECK_DEPTH`] values pending. `false` says only that it gave
/// up, as it does at a mapping, a hashmap, a set or a bag, whose entries it
/// does not read.
fn finite(heap: &Heap, root: Value) -> bool {
    let mut pending = [Value::EmptyList; PRECHECK_DEPTH];
    pending[0] = root;
    let mut len = 1;
    let mut steps = 0;
    while len > 0 {
        len -= 1;
        let elements: &[Value] = match pending[len] {
            Value::Pair(pair) => &[heap.cdr(pair), heap.car(pair)],
            Value::Vector(vector) => heap.vector(vector),
            Value::Mapping(_) | Value::Hashmap(_) | Value::Set(_) | Value::Bag(_) => {
                hint::cold_path();
                return false;
            }
            _ => continue,
        };
        steps += 1;
        if steps > PRECHECK_STEPS || len + elements.len() > PRECHECK_DEPTH {
            return false;
        }
        pending[len..len + elements.len()].copy_from_slice(elements);
        len += elements.len();
    }
    true
}
