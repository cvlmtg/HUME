//! The files an include chain has open, as a persistent AVL set: adding a
//! file builds a new set that shares all but O(log n) nodes with the set
//! it extends, which is left unchanged, so every read keeps its own set at
//! the cost of a path.

use std::cmp::Ordering;
use std::iter;
use std::rc::Rc;

/// A file name, by the order it was first seen in.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct FileId(u32);

impl FileId {
    /// The id of the `index`th file name seen.
    pub(super) fn new(index: usize) -> Self {
        Self(u32::try_from(index).expect("an expansion reads fewer than 2^32 files"))
    }
}

type Tree = Option<Rc<Node>>;

struct Node {
    key: FileId,
    /// The number of nodes on the longest path down from this one, itself
    /// included.
    height: u8,
    left: Tree,
    right: Tree,
}

/// A set of files. Each node's subtrees differ in height by at most one,
/// so a set of n files is at most 1.4405 log2(n + 2) high.
#[derive(Clone, Default)]
pub(super) struct OpenFiles(Tree);

impl OpenFiles {
    /// This set with `key` added.
    pub(super) fn insert(&self, key: FileId) -> Self {
        Self(Some(insert(&self.0, key)))
    }

    /// The keys a lookup of `key` visits, from the root, ending with `key`
    /// when the set holds it.
    pub(super) fn search(&self, key: FileId) -> impl Iterator<Item = FileId> + '_ {
        iter::successors(self.0.as_deref(), move |node| match key.cmp(&node.key) {
            Ordering::Less => node.left.as_deref(),
            Ordering::Greater => node.right.as_deref(),
            Ordering::Equal => None,
        })
        .map(|node| node.key)
    }
}

fn height(tree: &Tree) -> u8 {
    tree.as_ref().map_or(0, |node| node.height)
}

fn node(key: FileId, left: Tree, right: Tree) -> Rc<Node> {
    let height = 1 + height(&left).max(height(&right));
    Rc::new(Node {
        key,
        height,
        left,
        right,
    })
}

/// `tree` with `key` added, rebuilt along the path to it.
fn insert(tree: &Tree, key: FileId) -> Rc<Node> {
    let Some(root) = tree else {
        return node(key, None, None);
    };
    match key.cmp(&root.key) {
        Ordering::Less => balance(root.key, Some(insert(&root.left, key)), root.right.clone()),
        Ordering::Greater => balance(root.key, root.left.clone(), Some(insert(&root.right, key))),
        Ordering::Equal => Rc::clone(root),
    }
}

/// The node of `key` over `left` and `right`, whose heights differ by at
/// most two, rotated so that they differ by at most one.
fn balance(key: FileId, left: Tree, right: Tree) -> Rc<Node> {
    let (left_height, right_height) = (height(&left), height(&right));
    if left_height > right_height + 1 {
        let left = left.expect("the taller subtree has a node");
        if height(&left.left) >= height(&left.right) {
            return node(
                left.key,
                left.left.clone(),
                Some(node(key, left.right.clone(), right)),
            );
        }
        let inner = left.right.as_ref().expect("the taller side has a node");
        return node(
            inner.key,
            Some(node(left.key, left.left.clone(), inner.left.clone())),
            Some(node(key, inner.right.clone(), right)),
        );
    }
    if right_height > left_height + 1 {
        let right = right.expect("the taller subtree has a node");
        if height(&right.right) >= height(&right.left) {
            return node(
                right.key,
                Some(node(key, left, right.left.clone())),
                right.right.clone(),
            );
        }
        let inner = right.left.as_ref().expect("the taller side has a node");
        return node(
            inner.key,
            Some(node(key, left, inner.left.clone())),
            Some(node(right.key, inner.right.clone(), right.right.clone())),
        );
    }
    node(key, left, right)
}

#[cfg(test)]
mod tests;
