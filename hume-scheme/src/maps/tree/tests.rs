use super::super::path::Path;
use super::{
    Cursor, DELTA, Direction, Root, build, entries, entry_at, insert, join, len, remove, replace,
    slice,
};
use crate::heap::{Heap, TreeNodeHandle};
use crate::testing::as_fixnum;
use crate::value::Value;

/// The entries `2 * i -> -i` for `i` below `count`.
fn ascending(count: usize) -> Vec<(i64, i64)> {
    (0..count as i64).map(|i| (2 * i, -i)).collect()
}

fn values(entries: &[(i64, i64)]) -> Vec<(Value, Value)> {
    entries
        .iter()
        .map(|&(key, value)| (Value::Fixnum(key), Value::Fixnum(value)))
        .collect()
}

fn numbers((key, value): (Value, Value)) -> (i64, i64) {
    (as_fixnum(key), as_fixnum(value))
}

/// The size and the height of the tree under `node`, after checking that
/// each node's count is its children's plus one and that, unless its two
/// children hold at most one entry between them, neither child's count
/// exceeds `DELTA` times the other's.
fn check(heap: &Heap, node: Option<TreeNodeHandle>) -> (usize, usize) {
    let Some(node) = node else {
        return (0, 0);
    };
    let node = heap.tree_node(node);
    let (left, left_height) = check(heap, node.left);
    let (right, right_height) = check(heap, node.right);
    assert_eq!(node.size, left + right + 1);
    assert!(
        left + right <= 1 || (left <= DELTA * right && right <= DELTA * left),
        "children of {left} and {right} entries"
    );
    (node.size, left_height.max(right_height) + 1)
}

#[test]
fn a_tree_built_from_an_ascending_run_reads_back_by_rank_and_in_both_orders() {
    let mut heap = Heap::default();
    for count in 0..=300 {
        let expected = ascending(count);
        let root = build(&mut heap, &values(&expected));
        assert_eq!(len(&heap, root), count);
        let (size, height) = check(&heap, root);
        assert_eq!(size, count);
        assert!(
            height <= (usize::BITS - count.leading_zeros()) as usize,
            "{count} entries stand {height} high"
        );
        for (rank, &entry) in expected.iter().enumerate() {
            let read = entry_at(&heap, root, rank).expect("a rank below the length");
            assert_eq!(numbers(read), entry, "{count} entries, rank {rank}");
        }
        assert!(entry_at(&heap, root, count).is_none());
        let forward: Vec<_> = entries(&heap, root).map(numbers).collect();
        assert_eq!(forward, expected, "{count} entries forward");
        let mut cursor = Cursor::new(&heap, root, Direction::Reverse);
        let mut reverse = Vec::new();
        while let Some(entry) = cursor.entry(&heap) {
            reverse.push(numbers(entry));
            cursor.step(&heap);
        }
        let mut backward = expected.clone();
        backward.reverse();
        assert_eq!(reverse, backward, "{count} entries in reverse");
    }
}

#[test]
fn a_cursor_put_back_at_its_first_entry_walks_the_tree_again() {
    let mut heap = Heap::default();
    let expected = ascending(40);
    let root = build(&mut heap, &values(&expected));
    let mut cursor = Cursor::new(&heap, root, Direction::Forward);
    for _ in 0..25 {
        cursor.step(&heap);
    }
    assert_eq!(cursor.entry(&heap).map(numbers), Some(expected[25]));
    cursor.reset(&heap);
    let mut walked = Vec::new();
    while let Some(entry) = cursor.entry(&heap) {
        walked.push(numbers(entry));
        cursor.step(&heap);
    }
    assert_eq!(walked, expected);
}

/// The entries of the tree under `root`, in key order.
fn contents(heap: &Heap, root: Root) -> Vec<(i64, i64)> {
    entries(heap, root).map(numbers).collect()
}

/// The next number of a fixed pseudo-random sequence.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

#[test]
fn edits_by_rank_read_back_as_a_vec_and_keep_the_tree_balanced() {
    let mut heap = Heap::default();
    let mut state = 7;
    let mut root: Root = None;
    let mut mirror: Vec<(i64, i64)> = Vec::new();
    let mut snapshots = Vec::new();
    for step in 0..2000_i64 {
        let choice = next(&mut state) % 10;
        let (key, value) = (step, -step);
        if mirror.is_empty() || choice < 5 {
            let rank = next(&mut state) as usize % (mirror.len() + 1);
            root = Some(insert(
                &mut heap,
                root,
                rank,
                Value::Fixnum(key),
                Value::Fixnum(value),
            ));
            mirror.insert(rank, (key, value));
        } else if choice < 7 {
            let rank = next(&mut state) as usize % mirror.len();
            root = Some(replace(
                &mut heap,
                root,
                rank,
                Value::Fixnum(key),
                Value::Fixnum(value),
            ));
            mirror[rank] = (key, value);
        } else {
            let rank = next(&mut state) as usize % mirror.len();
            let (rest, removed) = remove(&mut heap, root, rank);
            root = rest;
            assert_eq!(numbers(removed), mirror.remove(rank), "step {step}");
        }
        assert_eq!(contents(&heap, root), mirror, "step {step}");
        let (size, height) = check(&heap, root);
        assert_eq!(size, mirror.len(), "step {step}");
        assert!(
            height <= 5 * (size.max(1).ilog2() as usize + 1) / 2 + 1,
            "step {step}: {size} entries stand {height} high"
        );
        if step % 100 == 0 {
            snapshots.push((root, mirror.clone()));
        }
    }
    assert!(mirror.len() > 100, "the sequence keeps a tree to edit");
    for (root, expected) in snapshots {
        assert_eq!(contents(&heap, root), expected, "a root keeps its content");
    }
}

#[test]
fn an_edit_allocates_a_number_of_nodes_that_grows_with_the_height() {
    let mut allocated = Vec::new();
    for count in [1 << 8, 1 << 16] {
        let mut heap = Heap::default();
        let root = build(&mut heap, &values(&ascending(count)));
        let before = heap.census();
        let rank = count / 3;
        insert(&mut heap, root, rank, Value::Fixnum(1), Value::Fixnum(1));
        allocated.push(heap.census().since(&before).tree_nodes.slots);
    }
    assert!(
        allocated[1] <= 2 * allocated[0],
        "nodes allocated at 2^8 and 2^16 entries: {allocated:?}"
    );
}

#[test]
fn a_slice_of_every_range_of_ranks_gives_a_balanced_tree_of_those_entries() {
    let mut heap = Heap::default();
    for count in 0..=30 {
        let entries = ascending(count);
        let root = build(&mut heap, &values(&entries));
        for start in 0..=count {
            for end in start..=count {
                let kept = slice(&mut heap, root, start..end);
                assert_eq!(check(&heap, kept).0, end - start);
                assert_eq!(contents(&heap, kept), entries[start..end]);
            }
        }
    }
}

#[test]
fn a_join_of_trees_of_any_counts_keeps_the_order_and_the_balance() {
    let mut heap = Heap::default();
    for first in 0..=40 {
        for second in [0, 1, 2, 7, 40, 300] {
            let left: Vec<(i64, i64)> = (0..first as i64).map(|i| (i, -i)).collect();
            let right: Vec<(i64, i64)> = (0..second as i64).map(|i| (1000 + i, i)).collect();
            let (left_root, right_root) = (
                build(&mut heap, &values(&left)),
                build(&mut heap, &values(&right)),
            );
            let joined = join(
                &mut heap,
                left_root,
                Value::Fixnum(500),
                Value::Fixnum(5),
                right_root,
            );
            let expected: Vec<(i64, i64)> = left
                .iter()
                .copied()
                .chain([(500, 5)])
                .chain(right)
                .collect();
            assert_eq!(check(&heap, Some(joined)).0, first + second + 1);
            assert_eq!(contents(&heap, Some(joined)), expected);
        }
    }
}

#[test]
fn a_slice_keeps_the_entries_of_its_ranks_and_copies_none_it_keeps() {
    let mut heap = Heap::default();
    let entries = ascending(1000);
    let root = build(&mut heap, &values(&entries));
    for ranks in [
        0..1000,
        0..0,
        500..500,
        500..501,
        0..499,
        501..1000,
        250..750,
        999..1000,
    ] {
        let before = heap.census();
        let kept = slice(&mut heap, root, ranks.clone());
        let allocated = heap.census().since(&before).tree_nodes.slots;
        assert_eq!(contents(&heap, kept), entries[ranks.clone()]);
        check(&heap, kept);
        assert!(allocated <= 4 * 11, "{ranks:?} allocated {allocated}");
        if ranks.is_empty() {
            assert_eq!(allocated, 0, "{ranks:?} allocated {allocated}");
        }
    }
}

/// The capacity of the buffer `cursor` holds its path in, `None` while the
/// path is inline.
fn spilled(cursor: &Cursor) -> Option<usize> {
    match &cursor.path {
        Path::Inline { .. } => None,
        Path::Spilled(items) => Some(items.capacity()),
    }
}

#[test]
fn a_cursor_path_stays_inline_in_a_small_tree_and_allocates_once_in_a_large_one() {
    let mut heap = Heap::default();
    for count in [0, 1, 3, 7, 100, 1000, 20_000] {
        let root = build(&mut heap, &values(&ascending(count)));
        for direction in [Direction::Forward, Direction::Reverse] {
            let mut cursor = Cursor::new(&heap, root, direction);
            let mut buffer = spilled(&cursor);
            while cursor.entry(&heap).is_some() {
                cursor.step(&heap);
                match (buffer, spilled(&cursor)) {
                    (None, now) => buffer = now,
                    (Some(before), now) => assert_eq!(now, Some(before), "{count} entries"),
                }
            }
            if count <= 7 {
                assert_eq!(buffer, None, "{count} entries");
            }
        }
    }
}
