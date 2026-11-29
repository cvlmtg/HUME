//! The equivalence predicates of §6.1: `eq?`, `eqv?` and `equal?`.

use rustc_hash::FxHashMap;

use crate::builtin::Builtin;
use crate::code::{Arity, BinaryOp, InlineOp};
use crate::error::Error;
use crate::heap::{Heap, HeapRef, PairHandle, VectorHandle};
use crate::symbol::SymbolTable;
use crate::value::{Value, eqv};

/// The comparisons `equal` makes with no memory before it tracks the
/// containers it has expanded.
const PRECHECK_STEPS: usize = 256;

/// The value pairs the precheck holds pending at most.
const PRECHECK_DEPTH: usize = 32;

/// Whether `a` and `b` are `equal?`: whether their unfoldings into possibly
/// infinite trees are equal, pairs and vectors compared element by element,
/// strings by text, bytevectors by bytes, and every other value by `eqv?`.
///
/// The value pairs still to compare wait on a stack, so a deep structure
/// costs no Rust stack. The first [`PRECHECK_STEPS`] comparisons keep that
/// stack in an array and remember nothing, so comparing small trees
/// allocates nothing. Past them, or once an expansion would overflow the
/// array, the comparison goes on from the same pending pairs and tracks the
/// containers it expands in a union-find (Adams and Dybvig, "Efficient
/// nondestructive equality checking for trees and graphs", 2008): expanding
/// two containers merges their classes, and two containers already in one
/// class are taken as equal. That is sound because the largest relation
/// under which the unfoldings agree is an equivalence, and any mismatch
/// beneath ends the comparison with `false`. In the union-find, every
/// expansion merges two classes, so those expansions are fewer than the
/// containers both arguments reach, circular or shared.
pub(crate) fn equal(heap: &Heap, a: Value, b: Value) -> bool {
    match compare(heap, a, b) {
        Comparison::Equal => true,
        Comparison::Unequal => false,
        Comparison::Expand(containers) => precheck(heap, containers),
    }
}

/// Goes on with the comparison `equal` started, from the containers it
/// compared first, remembering nothing for up to [`PRECHECK_STEPS`]
/// comparisons in all.
fn precheck(heap: &Heap, containers: Containers) -> bool {
    let mut pending = [(Value::EmptyList, Value::EmptyList); PRECHECK_DEPTH];
    let mut len = 0;
    let mut steps = 1;
    let mut expanding = Some(containers);
    loop {
        if let Some(containers) = expanding.take() {
            if len + containers.width(heap) > PRECHECK_DEPTH {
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
        }
    }
}

/// Goes on with the comparison `equal` started, from the value pairs
/// `pending` and the containers `held` it compared and did not expand.
fn memoized(heap: &Heap, mut pending: Vec<(Value, Value)>, held: Option<Containers>) -> bool {
    let mut classes = Classes::default();
    let mut expand = |containers: Containers, pending: &mut Vec<(Value, Value)>| {
        if classes.merge(containers.refs()) {
            containers.expand(heap, |elements| pending.push(elements));
        }
    };
    if let Some(containers) = held {
        expand(containers, &mut pending);
    }
    while let Some((a, b)) = pending.pop() {
        match compare(heap, a, b) {
            Comparison::Equal => {}
            Comparison::Unequal => return false,
            Comparison::Expand(containers) => expand(containers, &mut pending),
        }
    }
    true
}

/// What comparing two values alone tells.
enum Comparison {
    Equal,
    Unequal,
    /// The two are equal when their elements are.
    Expand(Containers),
}

/// Compares `a` and `b` without looking at their elements.
fn compare(heap: &Heap, a: Value, b: Value) -> Comparison {
    #[cfg(test)]
    heap.stats.equal_steps.set(heap.stats.equal_steps.get() + 1);
    if eqv(a, b) {
        return Comparison::Equal;
    }
    match (a, b) {
        (Value::Pair(x), Value::Pair(y)) => Comparison::Expand(Containers::Pairs(x, y)),
        (Value::Vector(x), Value::Vector(y)) if heap.vector(x).len() == heap.vector(y).len() => {
            Comparison::Expand(Containers::Vectors(x, y))
        }
        (Value::String(x), Value::String(y)) if heap.string(x) == heap.string(y) => {
            Comparison::Equal
        }
        (Value::Bytevector(x), Value::Bytevector(y))
            if heap.bytevector(x) == heap.bytevector(y) =>
        {
            Comparison::Equal
        }
        _ => Comparison::Unequal,
    }
}

/// Two pairs, or two vectors of one length, to compare element by element.
#[derive(Clone, Copy)]
enum Containers {
    Pairs(PairHandle, PairHandle),
    Vectors(VectorHandle, VectorHandle),
}

impl Containers {
    /// How many value pairs [`Containers::expand`] pushes.
    fn width(self, heap: &Heap) -> usize {
        match self {
            Self::Pairs(..) => 2,
            Self::Vectors(x, _) => heap.vector(x).len(),
        }
    }

    /// Pushes the value pairs of the two containers' elements, the first
    /// elements last so that they are compared first.
    fn expand(self, heap: &Heap, mut push: impl FnMut((Value, Value))) {
        match self {
            Self::Pairs(x, y) => {
                push((heap.cdr(x), heap.cdr(y)));
                push((heap.car(x), heap.car(y)));
            }
            Self::Vectors(x, y) => {
                let elements = heap.vector(x).iter().zip(heap.vector(y));
                elements.rev().for_each(|(&a, &b)| push((a, b)));
            }
        }
    }

    fn refs(self) -> (HeapRef, HeapRef) {
        match self {
            Self::Pairs(x, y) => (x.into(), y.into()),
            Self::Vectors(x, y) => (x.into(), y.into()),
        }
    }
}

/// A union-find over containers: each class is a tree of indices whose root
/// names it.
#[derive(Default)]
struct Classes {
    index: FxHashMap<HeapRef, usize>,
    /// The parent of each index, the index itself at a root.
    parents: Vec<usize>,
    /// The size of the class each root names.
    sizes: Vec<usize>,
}

impl Classes {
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

fn is_eqv(_: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(eqv(arguments[0], arguments[1])))
}

fn is_equal(heap: &mut Heap, _: &mut SymbolTable, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(equal(heap, arguments[0], arguments[1])))
}

/// The equivalence predicates, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::op("eq?", InlineOp::Binary(BinaryOp::Eq)),
    Builtin::native("eqv?", Arity::Exactly(2), is_eqv),
    Builtin::native("equal?", Arity::Exactly(2), is_equal),
];

#[cfg(test)]
mod tests;
