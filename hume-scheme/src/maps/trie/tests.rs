use std::collections::BTreeMap;

use super::{Cursor, Root, address, append, hashed_entries, len, remove, replace, run_at};
use crate::heap::{Child, Collection, Entry, Heap, TrieNodeHandle};
use crate::testing::as_fixnum;
use crate::value::Value;

/// A hash and the number that tells its entry from the others.
type Added = (u32, i64);

/// `count` hashes from a fixed pseudo-random sequence: some repeat an
/// earlier hash, and some keep the low 25 bits of an earlier hash under
/// other high bits, so their paths share five levels.
fn hashes(count: usize) -> Vec<u32> {
    let mut state = 0x2545_F491_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    let mut hashes: Vec<u32> = Vec::new();
    for i in 0..count {
        let fresh = next();
        let hash = match hashes.len() {
            0 => fresh,
            held if i % 5 == 0 => hashes[fresh as usize % held],
            held if i % 7 == 0 => {
                (hashes[fresh as usize % held] & 0x01FF_FFFF) | (fresh & !0x01FF_FFFF)
            }
            _ => fresh,
        };
        hashes.push(hash);
    }
    hashes
}

fn build(heap: &mut Heap, added: &[Added]) -> Root {
    let mut root = None;
    for &(hash, id) in added {
        root = Some(append(
            heap,
            root,
            hash,
            Value::Fixnum(id),
            Value::Fixnum(i64::from(hash)),
        ));
    }
    root
}

/// The order of the places a hash takes at the levels of the trie, which
/// is the order of its traversal.
fn traversal_key(hash: u32) -> [u32; 7] {
    std::array::from_fn(|level| (hash >> (5 * level)) & 31)
}

fn ids(heap: &Heap, root: Root, hash: u32) -> Vec<i64> {
    address(heap, root, hash).map_or_else(Vec::new, |address| {
        run_at(heap, address)
            .iter()
            .map(|entry| as_fixnum(entry.key))
            .collect()
    })
}

#[test]
fn a_trie_of_five_thousand_appends_reads_back_every_run_in_insertion_order_and_traverses_in_hash_order()
 {
    let mut heap = Heap::default();
    let added: Vec<Added> = hashes(5_000).into_iter().zip(0..).collect();
    let root = build(&mut heap, &added);

    let mut mirror: BTreeMap<[u32; 7], Vec<i64>> = BTreeMap::new();
    for &(hash, id) in &added {
        mirror.entry(traversal_key(hash)).or_default().push(id);
    }
    assert_eq!(len(&heap, root), 5_000);
    assert!(
        mirror.values().any(|run| run.len() > 1),
        "the sequence repeats a hash"
    );

    let mut expected = Vec::new();
    for &(hash, _) in &added {
        assert_eq!(
            ids(&heap, root, hash),
            mirror[&traversal_key(hash)],
            "the run of {hash}"
        );
    }
    for (key, ids) in &mirror {
        expected.extend(ids.iter().map(|&id| (id, key)));
    }
    let traversed: Vec<i64> = hashed_entries(&heap, root)
        .map(|(_, entry)| as_fixnum(entry.key))
        .collect();
    assert_eq!(
        traversed,
        expected.iter().map(|&(id, _)| id).collect::<Vec<_>>()
    );
    let mut cursor = Cursor::new(&heap, root);
    for (index, &(id, _)) in expected.iter().enumerate() {
        let (hash, entry) = cursor.entry(&heap).expect("an entry before the end");
        assert_eq!(as_fixnum(entry.key), id, "entry {index}");
        assert!(
            ids(&heap, root, hash).contains(&id),
            "the hash of entry {index}"
        );
        cursor.step(&heap);
    }
    assert!(cursor.entry(&heap).is_none());
    assert!(ids(&heap, root, 0xDEAD_BEEF).is_empty());
}

#[test]
fn two_tries_of_the_same_entries_added_in_two_orders_traverse_their_hashes_alike() {
    let mut heap = Heap::default();
    let added: Vec<Added> = hashes(2_000).into_iter().zip(0..).collect();
    let mut reordered = added.clone();
    reordered.sort_by_key(|&(hash, _)| std::cmp::Reverse(hash));
    let (first, second) = (build(&mut heap, &added), build(&mut heap, &reordered));

    let hashes_of = |root| -> Vec<i64> {
        hashed_entries(&heap, root)
            .map(|(_, entry)| as_fixnum(entry.value))
            .collect()
    };
    assert_eq!(len(&heap, first), added.len());
    assert_eq!(hashes_of(first), hashes_of(second));
    assert_eq!(len(&heap, second), added.len());
}

#[test]
fn an_append_leaves_the_trie_it_extends_as_it_was() {
    let mut heap = Heap::default();
    let added: Vec<Added> = hashes(300).into_iter().zip(0..).collect();
    let before = build(&mut heap, &added);
    let snapshot: Vec<i64> = hashed_entries(&heap, before)
        .map(|(_, entry)| as_fixnum(entry.key))
        .collect();
    let (hash, _) = added[10];
    let after = append(&mut heap, before, hash, Value::Fixnum(-1), Value::Fixnum(0));

    assert_eq!(len(&heap, before), 300);
    assert_eq!(len(&heap, Some(after)), 301);
    let again: Vec<i64> = hashed_entries(&heap, before)
        .map(|(_, entry)| as_fixnum(entry.key))
        .collect();
    assert_eq!(again, snapshot);
    assert_eq!(ids(&heap, Some(after), hash).last(), Some(&-1));
}

/// The shape of the trie under `node`: each node's count and bitmap, and
/// each child as the hash and keys of its entries or the shape of its node.
#[derive(Debug, PartialEq)]
enum Shape {
    Node {
        count: usize,
        bitmap: u32,
        children: Vec<Shape>,
    },
    Single(u32, i64),
    Run(u32, Vec<i64>),
}

fn shape(heap: &Heap, node: TrieNodeHandle) -> Shape {
    let node = heap.trie_node(node);
    Shape::Node {
        count: node.count,
        bitmap: node.bitmap,
        children: node
            .children
            .iter()
            .map(|child| match child {
                Child::Single { hash, entry } => Shape::Single(*hash, as_fixnum(entry.key)),
                Child::Run { hash, node } => Shape::Run(
                    *hash,
                    heap.trie_node(*node)
                        .children
                        .iter()
                        .map(|single| match single {
                            Child::Single { entry, .. } => as_fixnum(entry.key),
                            Child::Run { .. } | Child::Branch(_) => panic!("a run of a run"),
                        })
                        .collect(),
                ),
                Child::Branch(below) => shape(heap, *below),
            })
            .collect(),
    }
}

/// The shape of a trie built in a heap of its own by appending the entries
/// of `mirror`, each run in its order.
fn rebuilt(mirror: &BTreeMap<[u32; 7], (u32, Vec<i64>)>) -> Option<Shape> {
    let mut heap = Heap::default();
    let added: Vec<Added> = mirror
        .values()
        .flat_map(|(hash, ids)| ids.iter().map(|&id| (*hash, id)))
        .collect();
    build(&mut heap, &added).map(|root| shape(&heap, root))
}

#[test]
fn five_thousand_appends_replaces_and_removes_keep_the_trie_one_built_from_its_entries_would_be() {
    let mut heap = Heap::default();
    let hashes = hashes(5_000);
    let mut state = 0x9E37_79B9_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize
    };
    let mut mirror: BTreeMap<[u32; 7], (u32, Vec<i64>)> = BTreeMap::new();
    let mut root: Root = None;
    let (mut replaced, mut removed, mut emptied) = (0, 0, 0);
    for (step, &fresh) in hashes.iter().enumerate() {
        let id = step as i64;
        let choice = next();
        let held = mirror.len();
        let (hash, index) = if held == 0 || choice % 10 < 5 {
            (fresh, None)
        } else {
            let (hash, ids) = mirror.values().nth(next() % held).expect("a held hash");
            (*hash, Some(next() % ids.len()))
        };
        match index {
            None => {
                root = Some(append(
                    &mut heap,
                    root,
                    hash,
                    Value::Fixnum(id),
                    Value::Fixnum(0),
                ));
                let (_, ids) = mirror
                    .entry(traversal_key(hash))
                    .or_insert((hash, Vec::new()));
                ids.push(id);
            }
            Some(index) if choice % 10 < 7 => {
                root = Some(replace(
                    &mut heap,
                    root,
                    hash,
                    index,
                    Value::Fixnum(id),
                    Value::Fixnum(1),
                ));
                mirror.get_mut(&traversal_key(hash)).expect("a held hash").1[index] = id;
                replaced += 1;
            }
            Some(index) => {
                root = remove(&mut heap, root, hash, index);
                let ids = &mut mirror.get_mut(&traversal_key(hash)).expect("a held hash").1;
                ids.remove(index);
                if ids.is_empty() {
                    mirror.remove(&traversal_key(hash));
                    emptied += 1;
                }
                removed += 1;
                assert_eq!(
                    root.map(|root| shape(&heap, root)),
                    rebuilt(&mirror),
                    "step {step}: removal {index} of the run of {hash}"
                );
            }
        }
        let expected = mirror
            .get(&traversal_key(hash))
            .map_or_else(Vec::new, |(_, ids)| ids.clone());
        assert_eq!(
            ids(&heap, root, hash),
            expected,
            "step {step}: the run of {hash}"
        );
        let count: usize = mirror.values().map(|(_, ids)| ids.len()).sum();
        assert_eq!(len(&heap, root), count, "step {step}");
    }
    let traversed: Vec<i64> = hashed_entries(&heap, root)
        .map(|(_, entry)| as_fixnum(entry.key))
        .collect();
    let expected: Vec<i64> = mirror
        .values()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect();
    assert_eq!(traversed, expected);
    assert!(
        replaced > 500 && removed > 500 && emptied > 100,
        "{replaced} replaces, {removed} removals, {emptied} runs emptied"
    );
    assert!(
        mirror.values().any(|(_, ids)| ids.len() > 1),
        "some run holds two entries"
    );
}

#[test]
fn a_replace_and_a_remove_leave_the_trie_they_edit_as_it_was() {
    let mut heap = Heap::default();
    let added: Vec<Added> = hashes(300).into_iter().zip(0..).collect();
    let before = build(&mut heap, &added).expect("a trie of 300 entries");
    let snapshot = shape(&heap, before);
    let (hash, _) = added[10];
    let index = ids(&heap, Some(before), hash)
        .iter()
        .position(|&id| id == 10)
        .expect("entry 10 is in the run of its hash");
    let replaced = replace(
        &mut heap,
        Some(before),
        hash,
        index,
        Value::Fixnum(-1),
        Value::Fixnum(0),
    );
    let removed = remove(&mut heap, Some(before), hash, index);

    assert_eq!(shape(&heap, before), snapshot);
    assert_eq!(ids(&heap, Some(replaced), hash).get(index), Some(&-1));
    assert_eq!(len(&heap, Some(replaced)), 300);
    assert_eq!(len(&heap, removed), 299);
    assert!(!ids(&heap, removed, hash).contains(&10));
}

#[test]
fn removing_the_last_entry_leaves_the_empty_trie() {
    let mut heap = Heap::default();
    let root = append(&mut heap, None, 7, Value::Fixnum(1), Value::Fixnum(2));
    assert!(remove(&mut heap, Some(root), 7, 0).is_none());
}

#[test]
fn a_removal_that_leaves_a_node_one_entry_takes_spare_storage_for_the_nodes_it_allocates_alone() {
    let mut heap = Heap::default();
    // Two hashes at the root's place 1, and one at its place 2.
    let (first, second, other) = (1 | 1 << 5, 1 | 2 << 5, 2);
    let root =
        build(&mut heap, &[(first, 0), (second, 1), (other, 2)]).expect("a trie of three entries");
    heap.collect_as(Collection::Young, [root.into()]);
    let spare = heap.spare_storage_bytes();
    assert!(
        spare >= size_of::<Child>(),
        "a dead root of one child left its storage"
    );

    let removed = remove(&mut heap, Some(root), first, 0);
    assert_eq!(heap.spare_storage_bytes(), spare);
    assert_eq!(ids(&heap, removed, second), [1]);
    assert_eq!(ids(&heap, removed, other), [2]);
}

/// How many nodes the trie of `shape` holds: its own, its branches' and its
/// runs'.
fn nodes(shape: &Shape) -> usize {
    match shape {
        Shape::Node { children, .. } => 1 + children.iter().map(nodes).sum::<usize>(),
        Shape::Run(..) => 1,
        Shape::Single(..) => 0,
    }
}

#[test]
fn a_trie_built_from_the_entries_of_another_has_its_shape_and_allocates_each_node_once() {
    let mut heap = Heap::default();
    let added: Vec<Added> = hashes(5000).into_iter().zip(0..).collect();
    let root = build(&mut heap, &added).expect("a trie of 5000 entries");
    let entries: Vec<(u32, Entry)> = hashed_entries(&heap, Some(root)).collect();
    let before = heap.census();
    let built = super::build(&mut heap, &entries).expect("a trie of 5000 entries");
    let allocated = heap.census().since(&before).trie_nodes.slots;
    let expected = shape(&heap, root);
    assert_eq!(shape(&heap, built), expected);
    assert_eq!(allocated, nodes(&expected));
}

#[test]
fn a_cursor_path_of_a_trie_stays_inline_while_it_is_four_levels_deep() {
    let mut heap = Heap::default();
    for count in [1_u32, 3, 1000] {
        let added: Vec<Added> = (0..count)
            .map(|i| (i.wrapping_mul(0x9E37_79B1), i64::from(i)))
            .collect();
        let root = build(&mut heap, &added);
        let mut cursor = Cursor::new(&heap, root);
        while cursor.entry(&heap).is_some() {
            assert!(cursor.path.is_inline(), "{count} entries");
            cursor.step(&heap);
        }
    }
}
