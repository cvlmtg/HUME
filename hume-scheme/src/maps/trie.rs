//! The trie a hashed collection holds: a hash array mapped trie of heap
//! nodes, each with the count of entries under it.
//!
//! The code here is pure Rust over the heap. It never calls a procedure, so
//! it never compares keys: it adds an entry at the hash the caller computed,
//! replaces or removes the entry at a place in the entries of a hash, and
//! reads the entries of a hash back. An edit returns a new root that shares
//! every node it does not copy, which is the nodes of one path. A node is
//! never written after it is allocated, so a trie stays valid while any
//! collection holds it.
//!
//! A node reads [`BITS`] bits of a hash, the lowest first, to pick the place
//! of a child among at most 32. A child is the one entry of its hash, a node
//! of the two or more entries of one hash, or a node that holds those of two
//! hashes or more, so the shape of a trie is a function of the hashes it
//! holds and the order that entries are added changes only the order inside
//! the entries of one hash. The traversal order, which is hash order, is the
//! order of the places at the root, then at the node under each.

use std::slice;

use crate::heap::{Child, Entry, Heap, TrieNode, TrieNodeHandle};
use crate::value::Value;

/// The root of a trie, `None` for the trie of no entries.
pub(crate) type Root = Option<TrieNodeHandle>;

/// How many bits of a hash a node reads.
const BITS: u32 = 5;

/// The place of a child among a node's at `level`, which counts from the
/// root.
fn place(hash: u32, level: u32) -> u32 {
    (hash >> (BITS * level)) & ((1 << BITS) - 1)
}

/// How many children of a node whose bitmap is `bitmap` lie before `place`.
fn before(bitmap: u32, place: u32) -> usize {
    (bitmap & ((1 << place) - 1)).count_ones() as usize
}

/// How many entries the trie under `root` holds.
pub(crate) fn len(heap: &Heap, root: Root) -> usize {
    root.map_or(0, |node| heap.trie_node(node).count)
}

/// The entries of one hash, first added first, each a [`Child::Single`].
#[derive(Clone, Copy)]
pub(crate) struct Run<'h>(&'h [Child]);

impl<'h> Run<'h> {
    pub(crate) fn len(self) -> usize {
        self.0.len()
    }

    pub(crate) fn get(self, index: usize) -> Option<Entry> {
        self.0.get(index).map(Child::entry)
    }

    pub(crate) fn iter(self) -> impl Iterator<Item = Entry> + 'h {
        self.0.iter().map(Child::entry)
    }
}

impl Child {
    /// The hash of the entries of a child that holds no node of several
    /// hashes.
    fn hash(&self) -> u32 {
        match *self {
            Self::Single { hash, .. } | Self::Run { hash, .. } => hash,
            Self::Branch(_) => unreachable!("a branch holds the entries of several hashes"),
        }
    }

    /// How many entries the child holds.
    fn count(&self, heap: &Heap) -> usize {
        match self {
            Self::Single { .. } => 1,
            Self::Run { node, .. } | Self::Branch(node) => heap.trie_node(*node).count,
        }
    }

    /// The entry of a child of the entries of a run.
    fn entry(&self) -> Entry {
        match *self {
            Self::Single { entry, .. } => entry,
            Self::Run { .. } | Self::Branch(_) => unreachable!("a run holds single entries"),
        }
    }

    /// The entries of a child that holds no node of several hashes.
    fn run<'h>(&'h self, heap: &'h Heap) -> Run<'h> {
        match self {
            Self::Single { .. } => Run(slice::from_ref(self)),
            Self::Run { node, .. } => Run(&heap.trie_node(*node).children),
            Self::Branch(_) => unreachable!("a branch holds the entries of several hashes"),
        }
    }
}

/// The child that holds `entries`, each a [`Child::Single`] of `hash`, first
/// added first, or none for no entry.
fn leaf(heap: &mut Heap, hash: u32, entries: Vec<Child>) -> Option<Child> {
    match *entries {
        [] => None,
        [single] => Some(single),
        _ => {
            let node = heap.alloc_trie_node(TrieNode {
                count: entries.len(),
                bitmap: 0,
                children: entries.into(),
            });
            Some(Child::Run { hash, node })
        }
    }
}

/// The entry of `key` and `value`, as a trie stores it: the key is frozen,
/// so mutating it raises `immutable object`; the value is not.
fn fresh(heap: &mut Heap, key: Value, value: Value) -> Entry {
    heap.freeze(key);
    Entry { key, value }
}

/// The trie of `root` with an entry `key` and `value` added at the end of
/// the entries of `hash`.
pub(crate) fn append(
    heap: &mut Heap,
    root: Root,
    hash: u32,
    key: Value,
    value: Value,
) -> TrieNodeHandle {
    let single = Child::Single {
        hash,
        entry: fresh(heap, key, value),
    };
    match root {
        Some(node) => add(heap, node, 0, single),
        None => node_of(heap, &[(place(hash, 0), single)]),
    }
}

/// A node of children at the given places, which ascend.
fn node_of(heap: &mut Heap, children: &[(u32, Child)]) -> TrieNodeHandle {
    let count = children.iter().map(|(_, child)| child.count(heap)).sum();
    let bitmap = children
        .iter()
        .fold(0, |bitmap, (place, _)| bitmap | 1 << place);
    let children = children.iter().map(|&(_, child)| child).collect();
    heap.alloc_trie_node(TrieNode {
        count,
        bitmap,
        children,
    })
}

/// The node `node`, at `level`, with `single` added to the entries of its
/// hash.
fn add(heap: &mut Heap, node: TrieNodeHandle, level: u32, single: Child) -> TrieNodeHandle {
    let TrieNode {
        count,
        bitmap,
        ref children,
    } = *heap.trie_node(node);
    let hash = single.hash();
    let place = place(hash, level);
    let at = before(bitmap, place);
    let children = if bitmap & (1 << place) == 0 {
        let mut grown = Vec::with_capacity(children.len() + 1);
        grown.extend_from_slice(&children[..at]);
        grown.push(single);
        grown.extend_from_slice(&children[at..]);
        grown
    } else {
        let held = children[at];
        let mut children = children.to_vec();
        children[at] = match held {
            Child::Branch(below) => Child::Branch(add(heap, below, level + 1, single)),
            held if held.hash() == hash => {
                let mut entries = held.run(heap).0.to_vec();
                entries.push(single);
                leaf(heap, hash, entries).expect("an added entry joins a run")
            }
            held => Child::Branch(split(heap, level + 1, held, single)),
        };
        children
    };
    heap.alloc_trie_node(TrieNode {
        count: count + 1,
        bitmap: bitmap | 1 << place,
        children: children.into(),
    })
}

/// The node, at `level`, that holds the entries of two hashes `first` and
/// `second` that differ: where their places at this level are the same, a
/// node under it holds them.
fn split(heap: &mut Heap, level: u32, first: Child, second: Child) -> TrieNodeHandle {
    let (a, b) = (place(first.hash(), level), place(second.hash(), level));
    match a.cmp(&b) {
        std::cmp::Ordering::Equal => {
            let below = Child::Branch(split(heap, level + 1, first, second));
            node_of(heap, &[(a, below)])
        }
        std::cmp::Ordering::Less => node_of(heap, &[(a, first), (b, second)]),
        std::cmp::Ordering::Greater => node_of(heap, &[(b, second), (a, first)]),
    }
}

/// The trie of `root` with the entry `index` of the entries of `hash`, which
/// it holds, replaced by an entry `key` and `value`.
pub(crate) fn replace(
    heap: &mut Heap,
    root: Root,
    hash: u32,
    index: usize,
    key: Value,
    value: Value,
) -> TrieNodeHandle {
    let single = Child::Single {
        hash,
        entry: fresh(heap, key, value),
    };
    let node = root.expect("a replaced entry is in the trie");
    replaced(heap, node, 0, index, single)
}

/// The node `node`, at `level`, with the entry `index` of the entries of
/// the hash of `single` replaced by `single`.
fn replaced(
    heap: &mut Heap,
    node: TrieNodeHandle,
    level: u32,
    index: usize,
    single: Child,
) -> TrieNodeHandle {
    let TrieNode {
        count,
        bitmap,
        ref children,
    } = *heap.trie_node(node);
    let hash = single.hash();
    let at = before(bitmap, place(hash, level));
    let held = children[at];
    let mut children = children.to_vec();
    children[at] = match held {
        Child::Branch(below) => Child::Branch(replaced(heap, below, level + 1, index, single)),
        held => {
            let mut entries = held.run(heap).0.to_vec();
            entries[index] = single;
            leaf(heap, hash, entries).expect("a replace keeps the entries of its hash")
        }
    };
    heap.alloc_trie_node(TrieNode {
        count,
        bitmap,
        children: children.into(),
    })
}

/// The trie of `root` without the entry `index` of the entries of `hash`,
/// which it holds: the trie appending its other entries would build, so a
/// node left with the entries of one hash gives way to them.
pub(crate) fn remove(heap: &mut Heap, root: Root, hash: u32, index: usize) -> Root {
    let node = root.expect("a removed entry is in the trie");
    let node = without(heap, node, 0, hash, index);
    (node.count > 0).then(|| heap.alloc_trie_node(node))
}

/// The node `node`, at `level`, without the entry `index` of the entries of
/// `hash`, not yet allocated.
fn without(heap: &mut Heap, node: TrieNodeHandle, level: u32, hash: u32, index: usize) -> TrieNode {
    let TrieNode {
        count,
        mut bitmap,
        ref children,
    } = *heap.trie_node(node);
    let place = place(hash, level);
    let at = before(bitmap, place);
    let held = children[at];
    let mut children = children.to_vec();
    let child = match held {
        Child::Branch(below) => {
            let below = without(heap, below, level + 1, hash, index);
            match *below.children {
                [only @ (Child::Single { .. } | Child::Run { .. })] => Some(only),
                _ => Some(Child::Branch(heap.alloc_trie_node(below))),
            }
        }
        held => {
            let mut entries = held.run(heap).0.to_vec();
            entries.remove(index);
            leaf(heap, hash, entries)
        }
    };
    match child {
        Some(child) => children[at] = child,
        None => {
            children.remove(at);
            bitmap &= !(1 << place);
        }
    }
    TrieNode {
        count: count - 1,
        bitmap,
        children: children.into(),
    }
}

/// The entries of `hash`, first added first.
pub(crate) fn run(heap: &Heap, root: Root, hash: u32) -> Run<'_> {
    let Some(mut node) = root else {
        return Run(&[]);
    };
    let mut level = 0;
    loop {
        let TrieNode {
            bitmap,
            ref children,
            ..
        } = *heap.trie_node(node);
        let place = place(hash, level);
        if bitmap & (1 << place) == 0 {
            return Run(&[]);
        }
        match &children[before(bitmap, place)] {
            Child::Branch(below) => node = *below,
            held if held.hash() == hash => return held.run(heap),
            Child::Single { .. } | Child::Run { .. } => return Run(&[]),
        }
        level += 1;
    }
}

/// The hash and the entry `index` places into the traversal order, `None`
/// past the last.
pub(crate) fn entry_at(heap: &Heap, root: Root, mut index: usize) -> Option<(u32, Entry)> {
    let mut node = root?;
    loop {
        let mut next = None;
        for child in &heap.trie_node(node).children {
            let count = child.count(heap);
            if index >= count {
                index -= count;
            } else if let Child::Branch(below) = child {
                next = Some(*below);
                break;
            } else {
                return child
                    .run(heap)
                    .get(index)
                    .map(|entry| (child.hash(), entry));
            }
        }
        node = next?;
    }
}

/// The trie of the entries `entries`, each with its hash, whose entries of
/// one hash keep their order.
pub(crate) fn build(heap: &mut Heap, entries: &[(u32, Entry)]) -> Root {
    entries.iter().fold(None, |root, &(hash, entry)| {
        Some(append(heap, root, hash, entry.key, entry.value))
    })
}

/// The entries of the trie under `root`, in hash order, those of one hash
/// first added first.
pub(crate) fn entries(heap: &Heap, root: Root) -> impl Iterator<Item = Entry> + '_ {
    runs(heap, root).flat_map(|(_, run)| run.iter())
}

/// The hash of each entry of the trie under `root`, in hash order.
pub(crate) fn hashes(heap: &Heap, root: Root) -> impl Iterator<Item = u32> + '_ {
    runs(heap, root).flat_map(|(hash, run)| std::iter::repeat_n(hash, run.len()))
}

/// The hashes of the trie under `root`, in hash order, each with its
/// entries.
pub(crate) fn runs(heap: &Heap, root: Root) -> Runs<'_> {
    Runs {
        heap,
        stack: root
            .map(|node| (&*heap.trie_node(node).children, 0))
            .into_iter()
            .collect(),
    }
}

/// The traversal [`runs`] returns.
pub(crate) struct Runs<'h> {
    heap: &'h Heap,
    /// The children of each node the traversal is inside, and how many of
    /// them it has taken.
    stack: Vec<(&'h [Child], usize)>,
}

impl<'h> Iterator for Runs<'h> {
    type Item = (u32, Run<'h>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (children, taken) = self.stack.last_mut()?;
            let Some(child) = children.get(*taken) else {
                self.stack.pop();
                continue;
            };
            *taken += 1;
            match child {
                Child::Branch(below) => self.stack.push((&self.heap.trie_node(*below).children, 0)),
                held => return Some((held.hash(), held.run(self.heap))),
            }
        }
    }
}

#[cfg(test)]
mod tests;
