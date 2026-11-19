use super::*;
use crate::testing::{as_fixnum, as_pair, as_vector};

const MILLION: usize = 1_000_000;

/// Occupied and total slot counts of one arena, read from the slot
/// generations rather than from the free list.
struct Count {
    live: usize,
    slots: usize,
}

struct Census {
    pairs: Count,
    vectors: Count,
    strings: Count,
    bytevectors: Count,
}

/// Counts every arena and checks the free lists of the arenas and the root
/// table.
fn census(heap: &Heap) -> Census {
    let roots = heap.roots.borrow();
    assert_free_list(&roots.free, roots.entries.iter().map(Option::is_none));
    Census {
        pairs: count(&heap.pairs, |_| true),
        vectors: count(&heap.vectors, |elements| elements.is_empty()),
        strings: count(&heap.strings, |string| string.text.is_empty()),
        bytevectors: count(&heap.bytevectors, |bytes| bytes.is_empty()),
    }
}

/// Counts `arena`, whose free slots are those with an even generation, and
/// checks that its free list names every free slot once and no other slot,
/// and that every free slot `is_vacant`.
fn count<T>(arena: &Arena<T>, is_vacant: impl Fn(&T) -> bool) -> Count {
    assert_eq!(arena.generations.len(), arena.slots.len());
    let free: Vec<bool> = arena
        .generations
        .iter()
        .map(|generation| generation % 2 == 0)
        .collect();
    assert_free_list(&arena.free, free.iter().copied());
    for (&free, slot) in free.iter().zip(&arena.slots) {
        assert!(!free || is_vacant(slot), "a free slot holds no object");
    }
    Count {
        live: free.iter().filter(|&&free| !free).count(),
        slots: free.len(),
    }
}

fn assert_free_list(free: &[u32], is_free: impl Iterator<Item = bool>) {
    let mut listed = free.to_vec();
    listed.sort_unstable();
    let expected: Vec<u32> = (0u32..)
        .zip(is_free)
        .filter_map(|(index, is_free)| is_free.then_some(index))
        .collect();
    assert_eq!(listed, expected);
}

fn list(heap: &mut Heap, items: &[Value]) -> Value {
    items.iter().rev().fold(Value::EmptyList, |tail, &item| {
        Value::Pair(heap.alloc_pair(item, tail))
    })
}

fn fixnums(heap: &Heap, vector: VectorHandle) -> Vec<i64> {
    heap.vector(vector)
        .iter()
        .map(|&value| as_fixnum(value))
        .collect()
}

fn fixnum_vector(heap: &mut Heap, items: &[i64]) -> VectorHandle {
    heap.alloc_vector(items.iter().map(|&n| Value::Fixnum(n)).collect())
}

fn assert_pairwise_distinct<T: PartialEq + std::fmt::Debug>(handles: &[T]) {
    for (at, handle) in handles.iter().enumerate() {
        for other in &handles[at + 1..] {
            assert_ne!(handle, other);
        }
    }
}

#[test]
fn pair_fields_read_back_and_set_replaces_them() {
    let mut heap = Heap::default();
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    assert_eq!(as_fixnum(heap.car(pair)), 1);
    assert_eq!(as_fixnum(heap.cdr(pair)), 2);

    heap.set_car(pair, Value::Fixnum(3));
    heap.set_cdr(pair, Value::Fixnum(4));
    assert_eq!(as_fixnum(heap.car(pair)), 3);
    assert_eq!(as_fixnum(heap.cdr(pair)), 4);
}

#[test]
fn vector_set_replaces_one_element() {
    let mut heap = Heap::default();
    let vector = fixnum_vector(&mut heap, &[10, 20, 30]);
    assert_eq!(fixnums(&heap, vector), [10, 20, 30]);

    assert_eq!(heap.vector_set(vector, 1, Value::Fixnum(99)), Ok(()));
    assert_eq!(fixnums(&heap, vector), [10, 99, 30]);
}

#[test]
fn vector_set_past_the_end_is_an_error() {
    let mut heap = Heap::default();
    let vector = fixnum_vector(&mut heap, &[10, 20, 30]);

    assert_eq!(
        heap.vector_set(vector, 3, Value::Fixnum(99)),
        Err(IndexOutOfRange)
    );
    assert_eq!(fixnums(&heap, vector), [10, 20, 30]);
}

#[test]
fn rooted_reads_its_value_through_the_root_table() {
    let mut heap = Heap::default();
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    let root = heap.root(Value::Pair(pair));
    assert_eq!(as_pair(heap.rooted(&root)), pair);

    heap.collect();
    assert_eq!(as_pair(heap.rooted(&root)), pair);
    let clone = root.clone();
    assert_eq!(as_pair(heap.rooted(&clone)), pair);
}

#[test]
#[should_panic(expected = "another heap")]
fn rooted_from_another_heap_panics() {
    let mut first = Heap::default();
    let mut second = Heap::default();
    let foreign = first.root(Value::Fixnum(1));
    let _own = second.root(Value::Fixnum(2));
    let _ = second.rooted(&foreign);
}

#[test]
fn freed_root_entries_are_reused() {
    let mut heap = Heap::default();
    drop(heap.root(Value::Fixnum(1)));
    heap.collect();
    census(&heap);
    let entries = root_entries(&heap);

    let _root = heap.root(Value::Fixnum(2));
    assert_eq!(root_entries(&heap), entries);
}

/// How many entries the root table holds, live or free.
fn root_entries(heap: &Heap) -> usize {
    heap.roots.borrow().entries.len()
}

#[test]
fn dropping_a_root_frees_its_entry_without_a_collection() {
    let mut heap = Heap::default();
    for value in 0..1_000 {
        drop(heap.root(Value::Fixnum(value)));
    }
    assert_eq!(root_entries(&heap), 1);
}

#[test]
fn collect_keeps_rooted_objects_at_their_handles() {
    const UNROOTED_BEFORE: i64 = 3;
    const UNROOTED_AFTER: i64 = 2;
    const FREED: i64 = UNROOTED_BEFORE + UNROOTED_AFTER;
    let mut heap = Heap::default();
    for n in 0..UNROOTED_BEFORE {
        heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
        fixnum_vector(&mut heap, &[n]);
    }
    let elements = fixnum_vector(&mut heap, &[7, 8]);
    let pair = heap.alloc_pair(Value::Vector(elements), Value::Fixnum(9));
    let _root = heap.root(Value::Pair(pair));
    for n in 0..UNROOTED_AFTER {
        heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
        fixnum_vector(&mut heap, &[n]);
    }

    heap.collect();
    for n in 100..100 + FREED {
        heap.alloc_pair(Value::Fixnum(n), Value::Fixnum(n));
        fixnum_vector(&mut heap, &[n, n]);
    }

    assert_eq!(as_vector(heap.car(pair)), elements);
    assert_eq!(as_fixnum(heap.cdr(pair)), 9);
    assert_eq!(fixnums(&heap, elements), [7, 8]);
    let census = census(&heap);
    assert_eq!(census.pairs.live, 1 + FREED as usize);
    assert_eq!(census.vectors.live, 1 + FREED as usize);
}

#[test]
fn swept_pair_slots_are_reused_before_the_arena_grows() {
    const N: i64 = 8;
    let mut heap = Heap::default();
    for n in 0..N {
        heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
    }
    heap.collect();
    let slots = census(&heap).pairs.slots;

    for n in 0..N {
        heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
    }
    assert_eq!(census(&heap).pairs.slots, slots);
    heap.alloc_pair(Value::Fixnum(N), Value::EmptyList);
    assert_eq!(census(&heap).pairs.slots, slots + 1);
}

#[test]
fn swept_vector_slots_are_reused_before_the_arena_grows() {
    const N: i64 = 8;
    let mut heap = Heap::default();
    for n in 0..N {
        fixnum_vector(&mut heap, &[n]);
    }
    heap.collect();
    let slots = census(&heap).vectors.slots;

    for n in 0..N {
        fixnum_vector(&mut heap, &[n]);
    }
    assert_eq!(census(&heap).vectors.slots, slots);
    fixnum_vector(&mut heap, &[N]);
    assert_eq!(census(&heap).vectors.slots, slots + 1);
}

#[test]
fn repeated_collections_free_each_slot_once() {
    const N: i64 = 6;
    let mut heap = Heap::default();
    for n in 0..N {
        heap.alloc_pair(Value::Fixnum(n), Value::Fixnum(n));
        fixnum_vector(&mut heap, &[n]);
    }
    heap.collect();
    census(&heap);
    heap.collect();
    let before = census(&heap);

    let fresh = 100..=100 + N;
    let pairs: Vec<PairHandle> = fresh
        .clone()
        .map(|n| heap.alloc_pair(Value::Fixnum(n), Value::Fixnum(-n)))
        .collect();
    let vectors: Vec<VectorHandle> = fresh
        .clone()
        .map(|n| fixnum_vector(&mut heap, &[n]))
        .collect();

    assert_pairwise_distinct(&pairs);
    assert_pairwise_distinct(&vectors);
    for (n, &pair) in fresh.clone().zip(&pairs) {
        assert_eq!(as_fixnum(heap.car(pair)), n);
        assert_eq!(as_fixnum(heap.cdr(pair)), -n);
    }
    for (n, &vector) in fresh.zip(&vectors) {
        assert_eq!(fixnums(&heap, vector), [n]);
    }
    let after = census(&heap);
    assert_eq!(after.pairs.slots, before.pairs.slots + 1);
    assert_eq!(after.vectors.slots, before.vectors.slots + 1);
}

#[test]
fn collect_reclaims_unreachable_data_and_cycles() {
    const UNREACHABLE_PAIRS: usize = 4;
    const UNREACHABLE_VECTORS: usize = 2;
    let mut heap = Heap::default();
    let kept = heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    let _root = heap.root(Value::Pair(kept));

    heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    heap.alloc_pair(Value::Fixnum(3), Value::EmptyList);
    let self_loop = heap.alloc_pair(Value::Fixnum(4), Value::EmptyList);
    heap.set_cdr(self_loop, Value::Pair(self_loop));
    fixnum_vector(&mut heap, &[5]);
    let cycle_vector = heap.alloc_vector(vec![Value::Unspecified]);
    let cycle_pair = heap.alloc_pair(Value::Vector(cycle_vector), Value::EmptyList);
    assert_eq!(
        heap.vector_set(cycle_vector, 0, Value::Pair(cycle_pair)),
        Ok(())
    );
    let allocated = census(&heap);

    heap.collect();
    let after = census(&heap);
    assert_eq!(after.pairs.live, allocated.pairs.live - UNREACHABLE_PAIRS);
    assert_eq!(
        after.vectors.live,
        allocated.vectors.live - UNREACHABLE_VECTORS
    );
}

#[test]
fn strings_and_bytevectors_read_back() {
    let mut heap = Heap::default();
    let ascii = heap.alloc_string("abc".to_owned());
    let wide = heap.alloc_string("aλb".to_owned());
    let bytes = heap.alloc_bytevector(vec![0, 255, 7]);

    assert_eq!(heap.string(ascii), "abc");
    assert_eq!(heap.string(wide), "aλb");
    assert!(heap.string_is_ascii(ascii));
    assert!(!heap.string_is_ascii(wide));
    assert_eq!(heap.bytevector(bytes), [0, 255, 7]);
}

#[test]
fn collect_keeps_rooted_strings_and_bytevectors_and_sweeps_the_rest() {
    let mut heap = Heap::default();
    let kept_string = heap.alloc_string("kept".to_owned());
    let kept_bytes = heap.alloc_bytevector(vec![1, 2, 3]);
    let list = list(
        &mut heap,
        &[Value::String(kept_string), Value::Bytevector(kept_bytes)],
    );
    let _root = heap.root(list);
    heap.alloc_string("dropped".to_owned());
    heap.alloc_bytevector(vec![9]);

    heap.collect();
    let census = census(&heap);
    assert_eq!(census.strings.live, 1);
    assert_eq!(census.bytevectors.live, 1);
    assert_eq!(heap.string(kept_string), "kept");
    assert_eq!(heap.bytevector(kept_bytes), [1, 2, 3]);
}

#[test]
fn collect_keeps_a_rooted_list_and_the_vectors_it_reaches() {
    let mut heap = Heap::default();
    let nested = fixnum_vector(&mut heap, &[30]);
    let elements = [
        fixnum_vector(&mut heap, &[10]),
        fixnum_vector(&mut heap, &[20, 21]),
        heap.alloc_vector(vec![Value::Vector(nested)]),
    ];
    let list = list(&mut heap, &elements.map(Value::Vector));
    let _root = heap.root(list);
    heap.alloc_pair(Value::Fixnum(99), Value::EmptyList);
    fixnum_vector(&mut heap, &[99]);

    heap.collect();
    let census = census(&heap);
    assert_eq!(census.pairs.live, elements.len());
    assert_eq!(census.vectors.live, elements.len() + 1);

    let mut read = Vec::new();
    let mut cursor = list;
    while let Value::Pair(pair) = cursor {
        read.push(as_vector(heap.car(pair)));
        cursor = heap.cdr(pair);
    }
    assert!(matches!(cursor, Value::EmptyList));
    assert_eq!(read, elements);
    assert_eq!(fixnums(&heap, elements[0]), [10]);
    assert_eq!(fixnums(&heap, elements[1]), [20, 21]);
    let [inner] = heap.vector(elements[2]) else {
        panic!("expected one element");
    };
    assert_eq!(as_vector(*inner), nested);
    assert_eq!(fixnums(&heap, nested), [30]);
}

#[test]
fn rooted_cycles_survive_repeated_collections() {
    let mut heap = Heap::default();
    let ring = [0, 1, 2].map(|n| heap.alloc_pair(Value::Fixnum(n), Value::EmptyList));
    for (at, &pair) in ring.iter().enumerate() {
        heap.set_cdr(pair, Value::Pair(ring[(at + 1) % ring.len()]));
    }
    let _ring_root = heap.root(Value::Pair(ring[0]));
    let vector = heap.alloc_vector(vec![Value::Unspecified, Value::Fixnum(7)]);
    let pair = heap.alloc_pair(Value::Vector(vector), Value::Fixnum(8));
    assert_eq!(heap.vector_set(vector, 0, Value::Pair(pair)), Ok(()));
    let _cycle_root = heap.root(Value::Pair(pair));

    heap.collect();
    heap.collect();
    let census = census(&heap);
    assert_eq!(census.pairs.live, ring.len() + 1);
    assert_eq!(census.vectors.live, 1);

    let mut cursor = ring[0];
    for (n, &member) in (0..).zip(&ring) {
        assert_eq!(cursor, member);
        assert_eq!(as_fixnum(heap.car(cursor)), n);
        cursor = as_pair(heap.cdr(cursor));
    }
    assert_eq!(cursor, ring[0]);
    assert_eq!(as_vector(heap.car(pair)), vector);
    assert_eq!(as_fixnum(heap.cdr(pair)), 8);
    let [first, second] = heap.vector(vector) else {
        panic!("expected two elements");
    };
    assert_eq!(as_pair(*first), pair);
    assert_eq!(as_fixnum(*second), 7);
}

#[test]
fn root_is_released_when_its_last_clone_drops() {
    let mut heap = Heap::default();
    let tail = heap.alloc_pair(Value::Fixnum(3), Value::EmptyList);
    let b = heap.root(Value::Pair(tail));
    let middle = heap.alloc_pair(Value::Fixnum(2), Value::Pair(tail));
    let head = heap.alloc_pair(Value::Fixnum(1), Value::Pair(middle));
    let a = heap.root(Value::Pair(head));
    let a_clone = a.clone();
    let before = census(&heap);

    drop(a);
    heap.collect();
    assert_eq!(census(&heap).pairs.live, before.pairs.live);

    drop(a_clone);
    heap.collect();
    assert_eq!(census(&heap).pairs.live, before.pairs.live - 2);
    assert_eq!(as_pair(heap.rooted(&b)), tail);
    assert_eq!(as_fixnum(heap.car(tail)), 3);
}

#[test]
fn collect_marks_a_million_pair_list() {
    let mut heap = Heap::default();
    let list = list(&mut heap, &vec![Value::Fixnum(0); MILLION]);
    let _root = heap.root(list);

    heap.collect();
    assert_eq!(census(&heap).pairs.live, MILLION);
    assert_eq!(heap.mark_peak, 1);
}

#[test]
fn collect_marks_a_million_pair_car_chain() {
    let mut heap = Heap::default();
    let chain = (0..MILLION).fold(Value::EmptyList, |next, _| {
        Value::Pair(heap.alloc_pair(next, Value::EmptyList))
    });
    let _root = heap.root(chain);

    heap.collect();
    assert_eq!(census(&heap).pairs.live, MILLION);
    assert_eq!(heap.mark_peak, 1);
}

#[test]
fn collect_marks_a_million_vector_chain() {
    let mut heap = Heap::default();
    let chain = (0..MILLION).fold(Value::EmptyList, |next, _| {
        Value::Vector(heap.alloc_vector(vec![next]))
    });
    let _root = heap.root(chain);

    heap.collect();
    assert_eq!(census(&heap).vectors.live, MILLION);
    assert_eq!(heap.mark_peak, 1);
}

#[test]
fn collect_keeps_the_worklist_constant_on_a_list_of_vectors() {
    let mut heap = Heap::default();
    let vectors: Vec<Value> = (0..MILLION)
        .map(|_| Value::Vector(fixnum_vector(&mut heap, &[0])))
        .collect();
    let list = list(&mut heap, &vectors);
    let _root = heap.root(list);

    heap.collect();
    let census = census(&heap);
    assert_eq!(census.pairs.live, MILLION);
    assert_eq!(census.vectors.live, MILLION);
    assert_eq!(heap.mark_peak, 2);
}

#[test]
fn allocation_never_collects_unrooted_values() {
    const COUNT: i64 = 5_000;
    let mut heap = Heap::default();
    let objects: Vec<(i64, PairHandle, VectorHandle)> = (0..COUNT)
        .map(|n| {
            let pair = heap.alloc_pair(Value::Fixnum(n), Value::Fixnum(-n));
            (n, pair, fixnum_vector(&mut heap, &[n]))
        })
        .collect();

    for (n, pair, vector) in objects {
        assert_eq!(as_fixnum(heap.car(pair)), n);
        assert_eq!(as_fixnum(heap.cdr(pair)), -n);
        assert_eq!(fixnums(&heap, vector), [n]);
    }
}

#[test]
fn allocating_past_the_live_heap_keeps_every_object() {
    const COUNT: i64 = 1_000;
    let mut heap = Heap::default();
    let kept = heap.alloc_pair(Value::Fixnum(-1), Value::EmptyList);
    let _root = heap.root(Value::Pair(kept));
    heap.collect();

    let objects: Vec<(i64, PairHandle, VectorHandle)> = (0..COUNT)
        .map(|n| {
            let pair = heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
            (n, pair, fixnum_vector(&mut heap, &[n]))
        })
        .collect();

    let census = census(&heap);
    assert_eq!(census.pairs.live, COUNT as usize + 1);
    assert_eq!(census.vectors.live, COUNT as usize);
    assert_eq!(as_fixnum(heap.car(kept)), -1);
    for (n, pair, vector) in objects {
        assert_eq!(as_fixnum(heap.car(pair)), n);
        assert_eq!(fixnums(&heap, vector), [n]);
    }
}

fn swept_pair(heap: &mut Heap) -> PairHandle {
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    heap.collect();
    pair
}

fn swept_vector(heap: &mut Heap) -> VectorHandle {
    let vector = fixnum_vector(heap, &[1, 2]);
    heap.collect();
    vector
}

#[test]
#[should_panic(expected = "swept slot")]
fn car_of_a_swept_pair_panics() {
    let mut heap = Heap::default();
    let pair = swept_pair(&mut heap);
    let _ = heap.car(pair);
}

#[test]
#[should_panic(expected = "swept slot")]
fn cdr_of_a_swept_pair_panics() {
    let mut heap = Heap::default();
    let pair = swept_pair(&mut heap);
    let _ = heap.cdr(pair);
}

#[test]
#[should_panic(expected = "swept slot")]
fn set_car_of_a_swept_pair_panics() {
    let mut heap = Heap::default();
    let pair = swept_pair(&mut heap);
    heap.set_car(pair, Value::Fixnum(3));
}

#[test]
#[should_panic(expected = "swept slot")]
fn set_cdr_of_a_swept_pair_panics() {
    let mut heap = Heap::default();
    let pair = swept_pair(&mut heap);
    heap.set_cdr(pair, Value::Fixnum(3));
}

#[test]
#[should_panic(expected = "swept slot")]
fn reading_a_swept_vector_panics() {
    let mut heap = Heap::default();
    let vector = swept_vector(&mut heap);
    let _ = heap.vector(vector);
}

#[test]
#[should_panic(expected = "swept slot")]
fn writing_a_swept_vector_panics() {
    let mut heap = Heap::default();
    let vector = swept_vector(&mut heap);
    let _ = heap.vector_set(vector, 0, Value::Fixnum(3));
}

#[test]
#[should_panic(expected = "swept slot")]
fn reading_a_stale_pair_handle_panics_after_its_slot_is_reused() {
    let mut heap = Heap::default();
    let stale = swept_pair(&mut heap);
    let fresh = heap.alloc_pair(Value::Fixnum(3), Value::Fixnum(4));
    assert_ne!(stale, fresh);
    let _ = heap.car(stale);
}

#[test]
#[should_panic(expected = "swept slot")]
fn writing_a_stale_pair_handle_panics_after_its_slot_is_reused() {
    let mut heap = Heap::default();
    let stale = swept_pair(&mut heap);
    let fresh = heap.alloc_pair(Value::Fixnum(3), Value::Fixnum(4));
    assert_ne!(stale, fresh);
    heap.set_car(stale, Value::Fixnum(5));
}

#[test]
#[should_panic(expected = "swept slot")]
fn reading_a_stale_vector_handle_panics_after_its_slot_is_reused() {
    let mut heap = Heap::default();
    let stale = swept_vector(&mut heap);
    let fresh = fixnum_vector(&mut heap, &[3, 4]);
    assert_ne!(stale, fresh);
    let _ = heap.vector(stale);
}

#[test]
#[should_panic(expected = "swept slot")]
fn writing_a_stale_vector_handle_panics_after_its_slot_is_reused() {
    let mut heap = Heap::default();
    let stale = swept_vector(&mut heap);
    let fresh = fixnum_vector(&mut heap, &[3, 4]);
    assert_ne!(stale, fresh);
    let _ = heap.vector_set(stale, 0, Value::Fixnum(5));
}

/// A heap whose first pair and first object sit in the same slots, with the
/// same generations, as those of every other new heap.
fn heap_with_one_of_each() -> Heap {
    let mut heap = Heap::default();
    heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    fixnum_vector(&mut heap, &[1]);
    heap
}

#[test]
#[should_panic(expected = "another heap")]
fn reading_a_pair_from_another_heap_panics() {
    let mut first = Heap::default();
    let pair = first.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    let _ = heap_with_one_of_each().car(pair);
}

#[test]
#[should_panic(expected = "another heap")]
fn writing_a_pair_from_another_heap_panics() {
    let mut first = Heap::default();
    let pair = first.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    heap_with_one_of_each().set_cdr(pair, Value::Fixnum(3));
}

#[test]
#[should_panic(expected = "another heap")]
fn reading_a_vector_from_another_heap_panics() {
    let mut first = Heap::default();
    let vector = fixnum_vector(&mut first, &[1]);
    let _ = heap_with_one_of_each().vector(vector);
}

#[test]
#[should_panic(expected = "another heap")]
fn writing_a_vector_from_another_heap_panics() {
    let mut first = Heap::default();
    let vector = fixnum_vector(&mut first, &[1]);
    let _ = heap_with_one_of_each().vector_set(vector, 0, Value::Fixnum(3));
}

#[test]
#[should_panic(expected = "another heap")]
fn reading_a_string_from_another_heap_panics() {
    let mut first = Heap::default();
    let string = first.alloc_string("a".to_owned());
    let _ = heap_with_one_of_each().string(string);
}

#[test]
#[should_panic(expected = "another heap")]
fn reading_a_bytevector_from_another_heap_panics() {
    let mut first = Heap::default();
    let bytevector = first.alloc_bytevector(vec![1]);
    let _ = heap_with_one_of_each().bytevector(bytevector);
}
