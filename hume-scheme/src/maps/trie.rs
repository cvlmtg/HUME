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

use super::path::Path;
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
fn leaf(heap: &mut Heap, hash: u32, entries: Box<[Child]>) -> Option<Child> {
    match *entries {
        [] => None,
        [single] => Some(single),
        _ => {
            let node = heap.alloc_trie_node(TrieNode {
                count: entries.len(),
                bitmap: 0,
                children: entries,
            });
            Some(Child::Run { hash, node })
        }
    }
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
        entry: Entry { key, value },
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
    let children = heap
        .spare()
        .collected(children.iter().map(|&(_, child)| child));
    heap.alloc_trie_node(TrieNode {
        count,
        bitmap,
        children,
    })
}

/// The children of `node` with the one at `at` replaced by `child`.
fn with_child(heap: &Heap, node: TrieNodeHandle, at: usize, child: Child) -> Box<[Child]> {
    let mut children = heap.spare().copied(&heap.trie_node(node).children);
    children[at] = child;
    children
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
        heap.spare().spliced(children, at..at, &[single])
    } else {
        let child = match children[at] {
            Child::Branch(below) => Child::Branch(add(heap, below, level + 1, single)),
            held if held.hash() == hash => {
                let entries = held.run(heap).0.iter().copied().chain([single]).collect();
                leaf(heap, hash, entries).expect("an added entry joins a run")
            }
            held => Child::Branch(split(heap, level + 1, held, single)),
        };
        with_child(heap, node, at, child)
    };
    heap.alloc_trie_node(TrieNode {
        count: count + 1,
        bitmap: bitmap | 1 << place,
        children,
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
        entry: Entry { key, value },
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
    let child = match children[at] {
        Child::Branch(below) => Child::Branch(replaced(heap, below, level + 1, index, single)),
        Child::Single { .. } => single,
        held @ Child::Run { .. } => {
            let mut entries: Box<[Child]> = held.run(heap).0.into();
            entries[index] = single;
            leaf(heap, hash, entries).expect("a replace keeps the entries of its hash")
        }
    };
    let children = with_child(heap, node, at, child);
    heap.alloc_trie_node(TrieNode {
        count,
        bitmap,
        children,
    })
}

/// The trie of `root` without the entry `index` of the entries of `hash`,
/// which it holds: the trie appending its other entries would build, so a
/// node left with the entries of one hash gives way to them.
pub(crate) fn remove(heap: &mut Heap, root: Root, hash: u32, index: usize) -> Root {
    let node = root.expect("a removed entry is in the trie");
    match without(heap, node, 0, hash, index) {
        Rest::Node(node) => (node.count > 0).then(|| heap.alloc_trie_node(node)),
        Rest::Child(only) => Some(node_of(heap, &[(place(only.hash(), 0), only)])),
    }
}

/// What a node becomes without one of its entries.
enum Rest {
    /// The node, not yet allocated.
    Node(TrieNode),
    /// The one child left, which holds the entries of one hash and takes
    /// the node's place in its parent.
    Child(Child),
}

/// The node `node`, at `level`, without the entry `index` of the entries of
/// `hash`.
fn without(heap: &mut Heap, node: TrieNodeHandle, level: u32, hash: u32, index: usize) -> Rest {
    let TrieNode {
        count,
        mut bitmap,
        ref children,
    } = *heap.trie_node(node);
    let place = place(hash, level);
    let at = before(bitmap, place);
    let child = match children[at] {
        Child::Branch(below) => Some(match without(heap, below, level + 1, hash, index) {
            Rest::Node(below) => Child::Branch(heap.alloc_trie_node(below)),
            Rest::Child(only) => only,
        }),
        Child::Single { .. } => None,
        held @ Child::Run { .. } => {
            let entries = held.run(heap).0;
            let rest = entries[..index].iter().chain(&entries[index + 1..]);
            let rest = rest.copied().collect();
            leaf(heap, hash, rest)
        }
    };
    let children = &heap.trie_node(node).children;
    let mut kept = children[..at]
        .iter()
        .chain(&child)
        .chain(&children[at + 1..]);
    if let (Some(&only @ (Child::Single { .. } | Child::Run { .. })), None) =
        (kept.next(), kept.next())
    {
        return Rest::Child(only);
    }
    if child.is_none() {
        bitmap &= !(1 << place);
    }
    Rest::Node(TrieNode {
        count: count - 1,
        bitmap,
        children: heap.spare().spliced(children, at..at + 1, child.as_slice()),
    })
}

/// Where the run of a hash lies: the node whose children hold the hash's
/// child, and that child's place among them. It names a node the trie it
/// was read from holds, so it stays valid while that trie is held.
#[derive(Clone, Copy)]
pub(crate) struct RunAddress {
    node: TrieNodeHandle,
    place: u32,
}

/// The address of the run of `hash`, or `None` when the trie holds no entry
/// of it.
pub(crate) fn address(heap: &Heap, root: Root, hash: u32) -> Option<RunAddress> {
    let mut node = root?;
    let mut level = 0;
    loop {
        let TrieNode {
            bitmap,
            ref children,
            ..
        } = *heap.trie_node(node);
        let place = place(hash, level);
        if bitmap & (1 << place) == 0 {
            return None;
        }
        let at = before(bitmap, place);
        match &children[at] {
            Child::Branch(below) => node = *below,
            held if held.hash() == hash => {
                let place = u32::try_from(at).expect("a node has at most 32 children");
                return Some(RunAddress { node, place });
            }
            Child::Single { .. } | Child::Run { .. } => return None,
        }
        level += 1;
    }
}

/// The run at `address`.
pub(crate) fn run_at(heap: &Heap, address: RunAddress) -> Run<'_> {
    address.child(heap).run(heap)
}

impl RunAddress {
    /// The child the address names, or `None` past its node's last.
    fn get(self, heap: &Heap) -> Option<&Child> {
        heap.trie_node(self.node).children.get(self.place as usize)
    }

    fn child(self, heap: &Heap) -> &Child {
        self.get(heap).expect("a run's address names a child")
    }
}

/// The trie of `entries`, each with its hash, in the traversal order of a
/// trie that held them. It is the trie appending them in order builds, and
/// allocates each of its nodes once.
pub(crate) fn build(heap: &mut Heap, entries: &[(u32, Entry)]) -> Root {
    (!entries.is_empty()).then(|| built(heap, entries, 0))
}

/// The node at `level` of `entries`, which are some, share the places of
/// their hashes above `level`, and lie in traversal order: those of one
/// place at this level are adjacent, the places ascending.
fn built(heap: &mut Heap, entries: &[(u32, Entry)], level: u32) -> TrieNodeHandle {
    let mut children = Vec::new();
    let mut bitmap = 0;
    let mut rest = entries;
    while let Some(&(hash, _)) = rest.first() {
        let at = place(hash, level);
        debug_assert!(bitmap >> at == 0, "entries in traversal order");
        let ends = rest
            .iter()
            .position(|&(other, _)| place(other, level) != at)
            .unwrap_or(rest.len());
        let (group, after) = rest.split_at(ends);
        let child = if let [(hash, entry)] = *group {
            Child::Single { hash, entry }
        } else if group.iter().all(|&(other, _)| other == hash) {
            let singles = group
                .iter()
                .map(|&(hash, entry)| Child::Single { hash, entry })
                .collect();
            leaf(heap, hash, singles).expect("a group holds an entry")
        } else {
            Child::Branch(built(heap, group, level + 1))
        };
        children.push(child);
        bitmap |= 1 << at;
        rest = after;
    }
    heap.alloc_trie_node(TrieNode {
        count: entries.len(),
        bitmap,
        children: children.into(),
    })
}

/// Puts `entries`, each with its hash, in the traversal order [`build`]
/// takes them in. Those of one hash keep their order.
pub(crate) fn order(entries: &mut [(u32, Entry)]) {
    entries.sort_by_key(|&(hash, _)| {
        (0..LEVELS as u32).fold(0_u64, |key, level| {
            key << BITS | u64::from(place(hash, level))
        })
    });
}

/// The entries of the trie under `root`, each with its hash, in hash order,
/// those of one hash first added first.
pub(crate) fn hashed_entries(heap: &Heap, root: Root) -> impl Iterator<Item = (u32, Entry)> + '_ {
    let mut cursor = Cursor::new(heap, root);
    std::iter::from_fn(move || {
        let entry = cursor.entry(heap)?;
        cursor.step(heap);
        Some(entry)
    })
}

/// How many levels a trie has at most, the most nodes a cursor's path
/// holds: a node reads [`BITS`] bits of a 32-bit hash.
const LEVELS: usize = 32_usize.div_ceil(BITS as usize);

/// A place in a walk of a trie, in hash order: the path from the root of
/// each node the walk is inside and the place among its children of the
/// child it is in, the last being the address of the run it is in, and the
/// index of the entry it is at in that run. It holds handles, not borrows,
/// so a walk keeps it across calls; it stays valid while its trie is held,
/// as nodes are never written.
pub(crate) struct Cursor {
    root: Root,
    path: Path<RunAddress>,
    index: usize,
}

impl Cursor {
    /// A cursor at the first entry of the trie under `root`.
    pub(crate) fn new(heap: &Heap, root: Root) -> Self {
        let mut cursor = Self {
            root,
            path: Path::new(LEVELS),
            index: 0,
        };
        cursor.reset(heap);
        cursor
    }

    /// Puts the cursor back at its first entry.
    pub(crate) fn reset(&mut self, heap: &Heap) {
        self.path.clear();
        self.index = 0;
        if let Some(node) = self.root {
            self.path.push(RunAddress { node, place: 0 });
            self.settle(heap);
        }
    }

    /// The hash of the run the cursor is in, and the run, or `None` past
    /// the last.
    pub(crate) fn run<'h>(&self, heap: &'h Heap) -> Option<(u32, Run<'h>)> {
        let child = self.path.last()?.child(heap);
        Some((child.hash(), child.run(heap)))
    }

    /// The hash and the entry the cursor is at, or `None` past the last.
    pub(crate) fn entry(&self, heap: &Heap) -> Option<(u32, Entry)> {
        let child = self.path.last()?.child(heap);
        let entry = child
            .run(heap)
            .get(self.index)
            .expect("a cursor's index is within its run");
        Some((child.hash(), entry))
    }

    /// Steps to the next entry.
    pub(crate) fn step(&mut self, heap: &Heap) {
        let Some(address) = self.path.last() else {
            return;
        };
        self.index += 1;
        if self.index == address.child(heap).run(heap).len() {
            self.next_run(heap);
        }
    }

    /// Steps to the first entry of the next run.
    pub(crate) fn next_run(&mut self, heap: &Heap) {
        self.index = 0;
        if let Some(top) = self.path.last_mut() {
            top.place += 1;
            self.settle(heap);
        }
    }

    /// Moves the path from the place it names to the next run at or after
    /// it: down a branch, or up past a node whose children are spent.
    fn settle(&mut self, heap: &Heap) {
        while let Some(&address) = self.path.last() {
            match address.get(heap) {
                Some(Child::Branch(below)) => self.path.push(RunAddress {
                    node: *below,
                    place: 0,
                }),
                Some(Child::Single { .. } | Child::Run { .. }) => return,
                None => {
                    self.path.pop();
                    if let Some(top) = self.path.last_mut() {
                        top.place += 1;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
