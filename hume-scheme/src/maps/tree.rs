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

use super::End;
use super::path::Path;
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
/// at each root so the tree stands as low as it can.
pub(crate) fn build(heap: &mut Heap, entries: &[(Value, Value)]) -> Root {
    let (before, rest) = entries.split_at(entries.len() / 2);
    let (&(key, value), after) = rest.split_first()?;
    let left = build(heap, before);
    let right = build(heap, after);
    Some(node(heap, key, value, left, right))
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

/// The key and value of the least entry, or the greatest, as `end` says,
/// `None` for the tree of no entries.
pub(crate) fn extreme(heap: &Heap, root: Root, end: End) -> Option<(Value, Value)> {
    let rank = match end {
        End::Min => 0,
        End::Max => len(heap, root).checked_sub(1)?,
    };
    entry_at(heap, root, rank)
}

/// The tree of the entries of `root` whose ranks lie in `ranks`, which
/// stay in key order: two splits, which share every subtree they do not
/// cross, and the whole of `root` when `ranks` covers it.
pub(crate) fn slice(heap: &mut Heap, root: Root, ranks: Range<usize>) -> Root {
    let (_, from) = split(heap, root, ranks.start);
    split(heap, from, ranks.len()).0
}

/// The trees of the entries of `root` below `rank` and of the rest. Each
/// shares every subtree of `root` the split does not cross, and a side that
/// keeps every entry is `root` itself.
fn split(heap: &mut Heap, root: Root, rank: usize) -> (Root, Root) {
    let Some(at) = root else {
        return (None, None);
    };
    if rank == 0 {
        return (None, root);
    }
    let here = *heap.tree_node(at);
    if rank >= here.size {
        return (root, None);
    }
    let before = len(heap, here.left);
    if rank <= before {
        let (below, rest) = split(heap, here.left, rank);
        (
            below,
            Some(join(heap, rest, here.key, here.value, here.right)),
        )
    } else {
        let (below, rest) = split(heap, here.right, rank - before - 1);
        (
            Some(join(heap, here.left, here.key, here.value, below)),
            rest,
        )
    }
}

/// The tree of the entries of `left`, then `key` and `value`, then the
/// entries of `right`, whose keys ascend in that order, whatever the counts
/// of the two trees. The new entry goes through the store funnel; every
/// subtree the join does not cross is shared.
pub(crate) fn join(
    heap: &mut Heap,
    left: Root,
    key: Value,
    value: Value,
    right: Root,
) -> TreeNodeHandle {
    let (before, after) = (len(heap, left), len(heap, right));
    match (left, right) {
        (None, _) => insert(heap, right, 0, key, value),
        (_, None) => insert(heap, left, before, key, value),
        (Some(_), Some(heavy)) if DELTA * before < after => {
            let here = *heap.tree_node(heavy);
            let inner = join(heap, left, key, value, here.left);
            balanced(heap, here.key, here.value, Some(inner), here.right)
        }
        (Some(heavy), Some(_)) if DELTA * after < before => {
            let here = *heap.tree_node(heavy);
            let inner = join(heap, here.right, key, value, right);
            balanced(heap, here.key, here.value, here.left, Some(inner))
        }
        _ => node(heap, key, value, left, right),
    }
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
        return node(heap, key, value, None, None);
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
        node(heap, key, value, here.left, here.right)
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
        glue(heap, here.left, here.right)
    } else {
        let right = remove(heap, here.right, rank - before - 1);
        Some(balanced(heap, here.key, here.value, here.left, right))
    }
}

/// The tree of the entries of `left` followed by those of `right`, whose
/// counts are as one removal leaves them.
fn glue(heap: &mut Heap, left: Root, right: Root) -> Root {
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

/// The entries of the tree under `root`, in key order.
pub(crate) fn entries(heap: &Heap, root: Root) -> Entries<'_> {
    Entries {
        heap,
        cursor: Cursor::new(heap, root, Direction::Forward),
    }
}

/// Which way a cursor walks the keys.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Forward,
    Reverse,
}

/// A place in a walk of a tree: the path of nodes from the root to the entry
/// it is at, which is the last. It holds handles, not borrows, so a walk
/// keeps it across calls; it stays valid while its tree is held, as nodes
/// are never written.
pub(crate) struct Cursor {
    root: Root,
    direction: Direction,
    path: Path<TreeNodeHandle>,
}

impl Cursor {
    /// A cursor at the first entry of the tree under `root` in `direction`.
    pub(crate) fn new(heap: &Heap, root: Root, direction: Direction) -> Self {
        let mut cursor = Self {
            root,
            direction,
            path: Path::new(height_bound(len(heap, root))),
        };
        cursor.descend(heap, root);
        cursor
    }

    /// Puts the cursor back at its first entry.
    pub(crate) fn reset(&mut self, heap: &Heap) {
        self.path.clear();
        self.descend(heap, self.root);
    }

    /// The key and value of the entry the cursor is at, or `None` past the
    /// last.
    pub(crate) fn entry(&self, heap: &Heap) -> Option<(Value, Value)> {
        let node = heap.tree_node(*self.path.last()?);
        Some((node.key, node.value))
    }

    /// Steps to the next entry.
    pub(crate) fn step(&mut self, heap: &Heap) {
        let Some(node) = self.path.pop() else {
            return;
        };
        let node = heap.tree_node(node);
        let after = match self.direction {
            Direction::Forward => node.right,
            Direction::Reverse => node.left,
        };
        self.descend(heap, after);
    }

    /// Extends the path down the near side of the tree under `node`.
    fn descend(&mut self, heap: &Heap, mut node: Root) {
        while let Some(handle) = node {
            self.path.push(handle);
            let here = heap.tree_node(handle);
            node = match self.direction {
                Direction::Forward => here.left,
                Direction::Reverse => here.right,
            };
        }
    }
}

/// The most nodes a path from the root of a tree of `count` entries holds,
/// its height. Each child of a node holds at most `DELTA / (DELTA + 1)` of
/// the node's entries, as the balance keeps one child's count at most
/// `DELTA` times the other's, so a path of `h` nodes needs at least
/// `(4 / 3)^(h - 1)` entries: `h <= log2(count) / log2(4 / 3) + 1`, below
/// `5 / 2 * log2(count) + 1`. A count's bit length bounds its `log2`.
fn height_bound(count: usize) -> usize {
    (usize::BITS - count.leading_zeros()) as usize * 5 / 2 + 1
}

/// A cursor read with the heap it walks: the borrowing traversal.
pub(crate) struct Entries<'h> {
    heap: &'h Heap,
    cursor: Cursor,
}

impl Iterator for Entries<'_> {
    type Item = (Value, Value);

    fn next(&mut self) -> Option<Self::Item> {
        let entry = self.cursor.entry(self.heap)?;
        self.cursor.step(self.heap);
        Some(entry)
    }
}

#[cfg(test)]
mod tests;
