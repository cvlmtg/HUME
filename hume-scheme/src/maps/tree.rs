//! The tree a mapping holds: a balanced binary search tree of heap nodes,
//! each with the count of entries under it, so an entry is addressed by its
//! rank, 0 for the least key.
//!
//! The code here is pure Rust over the heap. It never calls a procedure, so
//! it never compares keys: it builds a tree from entries already in key
//! order, reads one back by rank and in order, and edits it at a rank the
//! caller found by comparing. An edit returns a new root that shares every
//! node it does not copy, which is the nodes of one path and the rotations
//! on it. A node is never written after it is allocated, so a tree stays
//! valid while any mapping holds it.
//!
//! The tree is weight-balanced: after an edit, the count under one child
//! is at most [`DELTA`] times the count under the other, unless the two
//! total at most one.

use std::ops::Range;

use crate::heap::{Heap, TreeNode, TreeNodeHandle};
use crate::value::Value;

/// The root of a tree, `None` for the tree of no entries.
pub(crate) type Root = Option<TreeNodeHandle>;

/// How many times more entries one child may hold than the other.
const DELTA: usize = 3;

/// A child whose inner grandchild holds less than this times the entries of
/// its outer one rotates once when it is too heavy; otherwise twice.
const GAMMA: usize = 2;

/// The tree of `entries`, which ascend in key order, with the middle entry
/// at each root so the tree stands as low as it can. Each key it stores is
/// frozen, so mutating one raises `immutable object`; a value is not.
pub(crate) fn build(heap: &mut Heap, entries: &[(Value, Value)]) -> Root {
    let (before, rest) = entries.split_at(entries.len() / 2);
    let (&(key, value), after) = rest.split_first()?;
    let left = build(heap, before);
    let right = build(heap, after);
    Some(fresh(heap, key, value, left, right))
}

/// A node for an entry that enters the tree, the one place a key is
/// frozen: the node of a copied entry holds a key that already is.
fn fresh(heap: &mut Heap, key: Value, value: Value, left: Root, right: Root) -> TreeNodeHandle {
    heap.freeze(key);
    node(heap, key, value, left, right)
}

/// A node of `key`, `value` and the subtrees, with its count.
fn node(heap: &mut Heap, key: Value, value: Value, left: Root, right: Root) -> TreeNodeHandle {
    let size = len(heap, left) + len(heap, right) + 1;
    heap.alloc_tree_node(TreeNode {
        key,
        value,
        left,
        right,
        size,
    })
}

/// How many entries the tree under `root` holds.
pub(crate) fn len(heap: &Heap, root: Root) -> usize {
    root.map_or(0, |node| heap.tree_node(node).size)
}

/// The key and value of the entry of rank `rank`, `None` past the last.
pub(crate) fn entry_at(heap: &Heap, root: Root, mut rank: usize) -> Option<(Value, Value)> {
    let mut node = root?;
    loop {
        let TreeNode {
            key,
            value,
            left,
            right,
            ..
        } = *heap.tree_node(node);
        let before = len(heap, left);
        if rank < before {
            node = left?;
        } else if rank == before {
            return Some((key, value));
        } else {
            rank -= before + 1;
            node = right?;
        }
    }
}

/// The tree of the entries of `root` whose ranks lie in `ranks`, which
/// stay in key order. It shares the whole of `root` when `ranks` covers it.
pub(crate) fn slice(heap: &mut Heap, root: Root, ranks: Range<usize>) -> Root {
    if ranks == (0..len(heap, root)) {
        return root;
    }
    let kept: Vec<(Value, Value)> = entries(heap, root)
        .skip(ranks.start)
        .take(ranks.len())
        .collect();
    build(heap, &kept)
}

/// The tree of `root` with the entry `key` and `value` inserted at `rank`,
/// so it is the entry of that rank and the entries from there on move up
/// one. `rank` is at most the tree's length.
pub(crate) fn insert(
    heap: &mut Heap,
    root: Root,
    rank: usize,
    key: Value,
    value: Value,
) -> TreeNodeHandle {
    let Some(at) = root else {
        debug_assert_eq!(rank, 0, "an insertion rank is within the tree");
        return fresh(heap, key, value, None, None);
    };
    let here = *heap.tree_node(at);
    let before = len(heap, here.left);
    if rank <= before {
        let left = insert(heap, here.left, rank, key, value);
        balanced(heap, here.key, here.value, Some(left), here.right)
    } else {
        let right = insert(heap, here.right, rank - before - 1, key, value);
        balanced(heap, here.key, here.value, here.left, Some(right))
    }
}

/// The tree of `root` with the key and value of the entry at `rank` replaced.
/// The tree's shape stays.
pub(crate) fn replace(
    heap: &mut Heap,
    root: Root,
    rank: usize,
    key: Value,
    value: Value,
) -> TreeNodeHandle {
    let at = root.expect("a replaced rank is within the tree");
    let here = *heap.tree_node(at);
    let before = len(heap, here.left);
    if rank < before {
        let left = replace(heap, here.left, rank, key, value);
        node(heap, here.key, here.value, Some(left), here.right)
    } else if rank == before {
        fresh(heap, key, value, here.left, here.right)
    } else {
        let right = replace(heap, here.right, rank - before - 1, key, value);
        node(heap, here.key, here.value, here.left, Some(right))
    }
}

/// The tree of `root` without the entry at `rank`.
pub(crate) fn remove(heap: &mut Heap, root: Root, rank: usize) -> Root {
    let at = root.expect("a removed rank is within the tree");
    let here = *heap.tree_node(at);
    let before = len(heap, here.left);
    if rank < before {
        let left = remove(heap, here.left, rank);
        Some(balanced(heap, here.key, here.value, left, here.right))
    } else if rank == before {
        join(heap, here.left, here.right)
    } else {
        let right = remove(heap, here.right, rank - before - 1);
        Some(balanced(heap, here.key, here.value, here.left, right))
    }
}

/// The tree of the entries of `left` followed by those of `right`, whose
/// counts are as one removal leaves them.
fn join(heap: &mut Heap, left: Root, right: Root) -> Root {
    match (left, right) {
        (None, tree) | (tree, None) => tree,
        (Some(left), Some(right)) => {
            if len(heap, Some(left)) > len(heap, Some(right)) {
                let last = len(heap, Some(left)) - 1;
                let (key, value) = entry_at(heap, Some(left), last).expect("the last rank is read");
                let rest = remove(heap, Some(left), last);
                Some(balanced(heap, key, value, rest, Some(right)))
            } else {
                let (key, value) = entry_at(heap, Some(right), 0).expect("the first rank is read");
                let rest = remove(heap, Some(right), 0);
                Some(balanced(heap, key, value, Some(left), rest))
            }
        }
    }
}

/// A node of `key`, `value` and the subtrees, rotated as far as one edit
/// of either subtree needs to restore the balance.
fn balanced(heap: &mut Heap, key: Value, value: Value, left: Root, right: Root) -> TreeNodeHandle {
    let (before, after) = (len(heap, left), len(heap, right));
    if before + after <= 1 || (before <= DELTA * after && after <= DELTA * before) {
        return node(heap, key, value, left, right);
    }
    if after > before {
        let heavy = *heap.tree_node(right.expect("the heavier side holds entries"));
        let (inner, outer) = (len(heap, heavy.left), len(heap, heavy.right));
        if inner < GAMMA * outer {
            let new_left = node(heap, key, value, left, heavy.left);
            node(heap, heavy.key, heavy.value, Some(new_left), heavy.right)
        } else {
            let middle = *heap.tree_node(heavy.left.expect("the inner side holds entries"));
            let new_left = node(heap, key, value, left, middle.left);
            let new_right = node(heap, heavy.key, heavy.value, middle.right, heavy.right);
            node(
                heap,
                middle.key,
                middle.value,
                Some(new_left),
                Some(new_right),
            )
        }
    } else {
        let heavy = *heap.tree_node(left.expect("the heavier side holds entries"));
        let (inner, outer) = (len(heap, heavy.right), len(heap, heavy.left));
        if inner < GAMMA * outer {
            let new_right = node(heap, key, value, heavy.right, right);
            node(heap, heavy.key, heavy.value, heavy.left, Some(new_right))
        } else {
            let middle = *heap.tree_node(heavy.right.expect("the inner side holds entries"));
            let new_left = node(heap, heavy.key, heavy.value, heavy.left, middle.left);
            let new_right = node(heap, key, value, middle.right, right);
            node(
                heap,
                middle.key,
                middle.value,
                Some(new_left),
                Some(new_right),
            )
        }
    }
}

/// The entries of the tree under `root`, in key order from the front and in
/// reverse from the back.
pub(crate) fn entries(heap: &Heap, root: Root) -> Entries<'_> {
    let mut entries = Entries {
        heap,
        front: Vec::new(),
        back: Vec::new(),
        remaining: len(heap, root),
    };
    entries.descend_left(root);
    entries.descend_right(root);
    entries
}

/// A traversal of a tree from both ends. Each end keeps the path from the
/// root to the entry it yields next, and the count of entries left stops
/// the two where they meet.
pub(crate) struct Entries<'h> {
    heap: &'h Heap,
    front: Vec<TreeNodeHandle>,
    back: Vec<TreeNodeHandle>,
    remaining: usize,
}

impl Entries<'_> {
    /// Extends the front path down the left side of the tree under `node`.
    fn descend_left(&mut self, mut node: Root) {
        while let Some(handle) = node {
            self.front.push(handle);
            node = self.heap.tree_node(handle).left;
        }
    }

    /// Extends the back path down the right side of the tree under `node`.
    fn descend_right(&mut self, mut node: Root) {
        while let Some(handle) = node {
            self.back.push(handle);
            node = self.heap.tree_node(handle).right;
        }
    }
}

impl Iterator for Entries<'_> {
    type Item = (Value, Value);

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let node = self.front.pop()?;
        let TreeNode {
            key, value, right, ..
        } = *self.heap.tree_node(node);
        self.descend_left(right);
        Some((key, value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl DoubleEndedIterator for Entries<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let node = self.back.pop()?;
        let TreeNode {
            key, value, left, ..
        } = *self.heap.tree_node(node);
        self.descend_right(left);
        Some((key, value))
    }
}

impl ExactSizeIterator for Entries<'_> {}

#[cfg(test)]
mod tests;
