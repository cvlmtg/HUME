use std::iter;

use super::*;
use crate::code::{Instr, Reg};
use crate::comparators::Procedures;
use crate::globals::GlobalSlot;
use crate::interpreter::Interpreter;
use crate::lists;
use crate::probes::{self, Probe};
use crate::testing::{
    MILLION, as_fixnum, as_pair, as_vector, car_chain, cycle, eval, fixnums, form_unit, library,
    panic_message, singleton, top_level, vector_chain, writable,
};
use crate::value::eqv;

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

    let written = writable(&heap, pair);
    heap.set_car(written, Value::Fixnum(3));
    heap.set_cdr(written, Value::Fixnum(4));
    assert_eq!(as_fixnum(heap.car(pair)), 3);
    assert_eq!(as_fixnum(heap.cdr(pair)), 4);
}

#[test]
fn vector_set_replaces_one_element() {
    let mut heap = Heap::default();
    let vector = fixnum_vector(&mut heap, &[10, 20, 30]);
    assert_eq!(fixnums(&heap, vector), [10, 20, 30]);

    heap.vector_set(writable(&heap, vector), 1, Value::Fixnum(99));
    assert_eq!(fixnums(&heap, vector), [10, 99, 30]);
}

#[test]
#[should_panic(expected = "index out of bounds")]
fn vector_set_past_the_end_panics() {
    let mut heap = Heap::default();
    let vector = fixnum_vector(&mut heap, &[10, 20, 30]);
    heap.vector_set(writable(&heap, vector), 3, Value::Fixnum(99));
}

#[test]
fn rooted_reads_its_value_through_the_root_table() {
    let mut heap = Heap::default();
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    let root = heap.root(Value::Pair(pair));
    assert_eq!(as_pair(heap.rooted(&root)), pair);

    heap.collect([]);
    assert_eq!(as_pair(heap.rooted(&root)), pair);
    let clone = root.clone();
    assert_eq!(as_pair(heap.rooted(&clone)), pair);
}

#[test]
#[should_panic(expected = "another heap")]
fn rooted_from_another_heap_panics() {
    let mut first = Heap::default();
    let mut second = Heap::default();
    let pair = first.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    let foreign = first.root(Value::Pair(pair));
    let pair = second.alloc_pair(Value::Fixnum(2), Value::EmptyList);
    let _own = second.root(Value::Pair(pair));
    let _ = second.rooted(&foreign);
}

#[test]
fn a_value_no_heap_owns_is_rooted_without_an_entry() {
    let mut heap = Heap::default();
    let other = Heap::default();
    for value in [
        Value::Fixnum(1),
        Value::Flonum(0.5),
        Value::Char('λ'),
        Value::Bool(false),
        Value::EmptyList,
        Value::Unspecified,
        Value::Eof,
    ] {
        let root = heap.root(value);
        assert_eq!(root_entries(&heap), 0, "{value:?}");
        assert!(eqv(other.rooted(&root), value), "{value:?}");
    }
    let symbol = heap.intern("s");
    let _root = heap.root(Value::Symbol(symbol));
    assert_eq!(root_entries(&heap), 1);
}

#[test]
fn a_heap_takes_the_symbols_of_its_own_table_alone() {
    let foreign = Heap::default().intern("s");
    let writes: [fn(&mut Heap, Value); 7] = [
        |heap, value| drop(heap.root(value)),
        |heap, value| {
            heap.alloc_pair(value, Value::EmptyList);
        },
        |heap, value| {
            heap.alloc_pair(Value::EmptyList, value);
        },
        |heap, value| {
            let pair = heap.alloc_pair(Value::EmptyList, Value::EmptyList);
            heap.set_car(writable(heap, pair), value);
        },
        |heap, value| {
            let pair = heap.alloc_pair(Value::EmptyList, Value::EmptyList);
            heap.set_cdr(writable(heap, pair), value);
        },
        |heap, value| {
            heap.alloc_vector(vec![Value::Fixnum(1), value]);
        },
        |heap, value| {
            let vector = heap.alloc_vector(vec![Value::Fixnum(1)]);
            heap.vector_set(writable(heap, vector), 0, value);
        },
    ];
    for (at, write) in writes.into_iter().enumerate() {
        for named_by in [Value::Symbol, Value::Keyword] {
            let mut heap = Heap::default();
            assert_eq!(
                panic_message(|| write(&mut heap, named_by(foreign))),
                "symbol given to a heap whose symbol table did not intern it",
                "write {at}"
            );
            let own = named_by(heap.intern("s"));
            write(&mut heap, own);
            write(&mut heap, named_by(Symbol::QUOTE));
        }
    }
}

#[test]
fn a_heap_takes_the_objects_of_its_own_alone() {
    let mut other = Heap::default();
    let foreign = Value::Pair(other.alloc_pair(Value::Fixnum(1), Value::EmptyList));
    let writes: [fn(&mut Heap, Value); 6] = [
        |heap, value| {
            heap.alloc_pair(value, Value::EmptyList);
        },
        |heap, value| {
            heap.alloc_pair(Value::EmptyList, value);
        },
        |heap, value| {
            let pair = heap.alloc_pair(Value::EmptyList, Value::EmptyList);
            heap.set_car(writable(heap, pair), value);
        },
        |heap, value| {
            let pair = heap.alloc_pair(Value::EmptyList, Value::EmptyList);
            heap.set_cdr(writable(heap, pair), value);
        },
        |heap, value| {
            heap.alloc_vector(vec![Value::Fixnum(1), value]);
        },
        |heap, value| {
            let vector = heap.alloc_vector(vec![Value::Fixnum(1)]);
            heap.vector_set(writable(heap, vector), 0, value);
        },
    ];
    for (at, write) in writes.into_iter().enumerate() {
        let mut heap = Heap::default();
        assert_eq!(
            panic_message(|| write(&mut heap, foreign)),
            "access through a handle from another heap",
            "write {at}"
        );
        let own = Value::Pair(heap.alloc_pair(Value::Fixnum(1), Value::EmptyList));
        write(&mut heap, own);
    }
}

#[test]
#[should_panic(expected = "from another heap")]
fn rooting_an_object_of_another_heap_panics() {
    let mut first = Heap::default();
    let pair = first.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    let _ = Heap::default().root(Value::Pair(pair));
}

#[test]
#[should_panic(expected = "swept slot")]
fn rooting_a_swept_object_panics() {
    let mut heap = Heap::default();
    let kept = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    let _kept = heap.root(Value::Pair(kept));
    let swept = heap.alloc_pair(Value::Fixnum(2), Value::EmptyList);
    heap.collect([]);
    let _ = heap.root(Value::Pair(swept));
}

#[test]
fn freed_root_entries_are_reused() {
    let mut heap = Heap::default();
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    drop(heap.root(Value::Pair(pair)));
    heap.collect([]);
    heap.census();
    let entries = root_entries(&heap);

    let pair = heap.alloc_pair(Value::Fixnum(2), Value::EmptyList);
    let _root = heap.root(Value::Pair(pair));
    assert_eq!(root_entries(&heap), entries);
}

/// How many entries the root table holds, live or free.
fn root_entries(heap: &Heap) -> usize {
    heap.roots.borrow().entries.len()
}

#[test]
fn dropping_a_root_frees_its_entry_without_a_collection() {
    let mut heap = Heap::default();
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    for _ in 0..1_000 {
        drop(heap.root(Value::Pair(pair)));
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

    heap.collect([]);
    for n in 100..100 + FREED {
        heap.alloc_pair(Value::Fixnum(n), Value::Fixnum(n));
        fixnum_vector(&mut heap, &[n, n]);
    }

    assert_eq!(as_vector(heap.car(pair)), elements);
    assert_eq!(as_fixnum(heap.cdr(pair)), 9);
    assert_eq!(fixnums(&heap, elements), [7, 8]);
    let census = heap.census();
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
    // The pair above them keeps their slots in the arena.
    let top = heap.alloc_pair(Value::Fixnum(N), Value::EmptyList);
    let _top = heap.root(Value::Pair(top));
    heap.collect([]);
    let slots = heap.census().pairs.slots;

    for n in 0..N {
        heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
    }
    assert_eq!(heap.census().pairs.slots, slots);
    heap.alloc_pair(Value::Fixnum(N), Value::EmptyList);
    assert_eq!(heap.census().pairs.slots, slots + 1);
}

#[test]
fn swept_vector_slots_are_reused_before_the_arena_grows() {
    const N: i64 = 8;
    let mut heap = Heap::default();
    for n in 0..N {
        fixnum_vector(&mut heap, &[n]);
    }
    // The vector above them keeps their slots in the arena.
    let top = fixnum_vector(&mut heap, &[N]);
    let _top = heap.root(Value::Vector(top));
    heap.collect([]);
    let slots = heap.census().vectors.slots;

    for n in 0..N {
        fixnum_vector(&mut heap, &[n]);
    }
    assert_eq!(heap.census().vectors.slots, slots);
    fixnum_vector(&mut heap, &[N]);
    assert_eq!(heap.census().vectors.slots, slots + 1);
}

#[test]
fn repeated_collections_free_each_slot_once() {
    const N: i64 = 6;
    let mut heap = Heap::default();
    for n in 0..N {
        heap.alloc_pair(Value::Fixnum(n), Value::Fixnum(n));
        fixnum_vector(&mut heap, &[n]);
    }
    // The objects above them keep their slots in the arenas.
    let top_pair = heap.alloc_pair(Value::Fixnum(N), Value::Fixnum(N));
    let top_vector = fixnum_vector(&mut heap, &[N]);
    let _tops = [
        heap.root(Value::Pair(top_pair)),
        heap.root(Value::Vector(top_vector)),
    ];
    heap.collect([]);
    heap.census();
    heap.collect([]);
    let before = heap.census();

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
    let after = heap.census();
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
    cycle(&mut heap, &[Value::Fixnum(4)]);
    fixnum_vector(&mut heap, &[5]);
    let cycle_vector = heap.alloc_vector(vec![Value::Unspecified]);
    let cycle_pair = heap.alloc_pair(Value::Vector(cycle_vector), Value::EmptyList);
    heap.store_element(writable(&heap, cycle_vector), 0, Value::Pair(cycle_pair));
    let allocated = heap.census();

    heap.collect([]);
    let after = heap.census();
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

    assert_eq!(heap.string(ascii).to_str(), "abc");
    assert_eq!(heap.string(wide).to_str(), "aλb");
    assert!(heap.string(ascii).is_ascii());
    assert!(!heap.string(wide).is_ascii());
    assert_eq!(heap.string(ascii).char_count(), 3);
    assert_eq!(heap.string(wide).char_count(), 3);
    assert_eq!(heap.bytevector(bytes), [0, 255, 7]);
}

#[test]
fn collect_keeps_rooted_strings_and_bytevectors_and_sweeps_the_rest() {
    let mut heap = Heap::default();
    let kept_string = heap.alloc_string("kept".to_owned());
    let kept_bytes = heap.alloc_bytevector(vec![1, 2, 3]);
    let list = lists::from_slice(
        &mut heap,
        &[Value::String(kept_string), Value::Bytevector(kept_bytes)],
    );
    let _root = heap.root(list);
    heap.alloc_string("dropped".to_owned());
    heap.alloc_bytevector(vec![9]);

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.strings.live, 1);
    assert_eq!(census.bytevectors.live, 1);
    assert_eq!(heap.string(kept_string).to_str(), "kept");
    assert_eq!(heap.bytevector(kept_bytes), [1, 2, 3]);
}

/// A native of `heap` called `name` that takes no arguments.
fn native(heap: &mut Heap, name: &str) -> NativeHandle {
    let name = heap.intern(name);
    heap.alloc_library_native(name, Signature::Counts(Arity::Exactly(0)), 0)
}

#[test]
fn natives_are_marked_from_roots_and_swept_otherwise() {
    let mut heap = Heap::default();
    let kept = native(&mut heap, "kept");
    native(&mut heap, "dropped");
    let _root = heap.root(Value::Native(kept));
    assert_eq!(heap.census().natives.live, 2);

    heap.collect([]);
    assert_eq!(heap.census().natives.live, 1);
    assert_eq!(
        heap.native(kept).name().map(|name| heap.symbol_name(name)),
        Some("kept")
    );
}

#[test]
fn a_rooted_parameter_keeps_its_value_and_converter_and_an_unreachable_one_is_swept() {
    let mut heap = Heap::default();
    let value = heap.alloc_string("value".to_owned());
    let converter = native(&mut heap, "converter");
    let kept = heap.alloc_parameter(Value::String(value), Some(Value::Native(converter)));
    let dropped = heap.alloc_string("dropped".to_owned());
    heap.alloc_parameter(Value::String(dropped), None);
    let _root = heap.root(Value::Native(kept));
    assert_eq!(heap.census().natives.live, 3);

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.natives.live, 2);
    assert_eq!(census.strings.live, 1);
    assert!(heap.native(kept).name().is_none());
    let NativeCode::Carried(Carried::Parameter {
        value: kept_value,
        converter: Some(Value::Native(kept_converter)),
    }) = *heap.native(kept)
    else {
        panic!("the parameter keeps its value and converter");
    };
    assert!(matches!(kept_value, Value::String(string) if string == value));
    assert_eq!(heap.string(value).to_str(), "value");
    assert_eq!(kept_converter, converter);
}

#[test]
#[should_panic(expected = "swept slot")]
fn a_swept_native_panics() {
    let mut heap = Heap::default();
    let dropped = native(&mut heap, "dropped");
    heap.collect([]);
    heap.native(dropped);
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
    let list = lists::from_slice(&mut heap, &elements.map(Value::Vector));
    let _root = heap.root(list);
    heap.alloc_pair(Value::Fixnum(99), Value::EmptyList);
    fixnum_vector(&mut heap, &[99]);

    heap.collect([]);
    let census = heap.census();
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
        heap.store_cdr(
            writable(&heap, pair),
            Value::Pair(ring[(at + 1) % ring.len()]),
        );
    }
    let _ring_root = heap.root(Value::Pair(ring[0]));
    let vector = heap.alloc_vector(vec![Value::Unspecified, Value::Fixnum(7)]);
    let pair = heap.alloc_pair(Value::Vector(vector), Value::Fixnum(8));
    heap.store_element(writable(&heap, vector), 0, Value::Pair(pair));
    let _cycle_root = heap.root(Value::Pair(pair));

    heap.collect([]);
    heap.collect([]);
    let census = heap.census();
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
    let before = heap.census();

    drop(a);
    heap.collect([]);
    assert_eq!(heap.census().pairs.live, before.pairs.live);

    drop(a_clone);
    heap.collect([]);
    assert_eq!(heap.census().pairs.live, before.pairs.live - 2);
    assert_eq!(as_pair(heap.rooted(&b)), tail);
    assert_eq!(as_fixnum(heap.car(tail)), 3);
}

#[test]
fn collect_marks_a_million_pair_list() {
    let mut heap = Heap::default();
    let list = lists::from_slice(&mut heap, &vec![Value::Fixnum(0); MILLION]);
    let _root = heap.root(list);

    heap.collect([]);
    assert_eq!(heap.census().pairs.live, MILLION);
    assert_eq!(heap.stats.mark_peak, 1);
}

#[test]
fn collect_marks_a_million_pair_car_chain() {
    let mut heap = Heap::default();
    let chain = car_chain(&mut heap, MILLION);
    let _root = heap.root(chain);

    heap.collect([]);
    assert_eq!(heap.census().pairs.live, MILLION);
    assert_eq!(heap.stats.mark_peak, 1);
}

#[test]
fn collect_marks_a_million_vector_chain() {
    let mut heap = Heap::default();
    let chain = vector_chain(&mut heap, MILLION);
    let _root = heap.root(chain);

    heap.collect([]);
    assert_eq!(heap.census().vectors.live, MILLION);
    assert_eq!(heap.stats.mark_peak, 1);
}

/// The longest the marking worklist gets while a collection keeps a rooted
/// chain of `length` records, each the one field of the record before it.
fn record_chain_mark_peak(length: usize) -> usize {
    let mut heap = Heap::default();
    let name = heap.intern("link");
    let record_type = heap.alloc_record_type(name);
    let chain = (0..length).fold(Value::EmptyList, |next, _| {
        Value::Record(heap.alloc_record(record_type, Box::new([next])))
    });
    let _root = heap.root(chain);

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.records.live, length);
    assert_eq!(census.record_types.live, 1);
    heap.stats.mark_peak
}

/// An error object whose message is a new string of `message` and whose
/// irritants are a new list of `irritants`.
fn error_object(heap: &mut Heap, message: &str, irritants: &[Value]) -> ErrorObjectHandle {
    let message = Value::String(heap.alloc_string(message.to_owned()));
    let irritants = lists::from_slice(heap, irritants);
    heap.alloc_error_object(ErrorKind::Other, message, irritants)
}

#[test]
fn a_rooted_error_object_keeps_its_fields_and_an_unreachable_one_is_swept() {
    let mut heap = Heap::default();
    let element = heap.alloc_string("element".to_owned());
    let kept = error_object(
        &mut heap,
        "kept",
        &[Value::Fixnum(1), Value::String(element)],
    );
    error_object(&mut heap, "dropped", &[Value::Fixnum(2)]);
    let _root = heap.root(Value::ErrorObject(kept));

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.error_objects.live, 1);
    assert_eq!(census.strings.live, 2);
    assert_eq!(census.pairs.live, 2);
    let kept = heap.error_object(kept);
    let Value::String(message) = kept.message else {
        panic!("the message is {:?}", kept.message);
    };
    assert_eq!(heap.string(message).to_str(), "kept");
    let first = as_pair(kept.irritants);
    assert_eq!(as_fixnum(heap.car(first)), 1);
    let second = as_pair(heap.cdr(first));
    assert!(matches!(heap.car(second), Value::String(string) if string == element));
    assert_eq!(heap.string(element).to_str(), "element");
    assert!(matches!(heap.cdr(second), Value::EmptyList));
}

/// A comparator whose four procedures are new strings, standing in for
/// procedures the heap does not call.
fn comparator(heap: &mut Heap, ordered: bool) -> ComparatorHandle {
    let [type_test, equality, ordering, hash] = ["type-test", "equality", "ordering", "hash"]
        .map(|name| Value::String(heap.alloc_string(name.to_owned())));
    let kind = ComparatorKind::Made(Procedures {
        type_test,
        equality,
        ordering,
        hash,
    });
    heap.alloc_comparator(kind, ordered, false)
}

#[test]
fn a_rooted_comparator_keeps_its_procedures_and_an_unreachable_one_is_swept() {
    for collection in [Collection::Full, Collection::Young] {
        let mut heap = Heap::default();
        let old = comparator(&mut heap, true);
        let _old = heap.root(Value::Comparator(old));
        heap.collect([]);
        let young = comparator(&mut heap, false);
        let _young = heap.root(Value::Comparator(young));
        comparator(&mut heap, false);
        assert_eq!(heap.census().comparators.live, 3);
        assert_eq!(heap.census().strings.live, 12);

        heap.collect_as(collection, []);
        let census = heap.census();
        assert_eq!(census.comparators.live, 2, "{collection:?}");
        assert_eq!(census.strings.live, 8, "{collection:?}");
        for (comparator, ordered) in [(old, true), (young, false)] {
            let slot = heap.comparator(comparator);
            assert_eq!(slot.ordered, ordered);
            let ComparatorKind::Made(procedures) = slot.kind else {
                panic!("a made comparator");
            };
            let texts = [
                procedures.type_test,
                procedures.equality,
                procedures.ordering,
                procedures.hash,
            ]
            .map(|value| {
                let Value::String(string) = value else {
                    panic!("a procedure stand-in is {value:?}");
                };
                heap.string(string).to_str().into_owned()
            });
            assert_eq!(texts, ["type-test", "equality", "ordering", "hash"]);
        }
    }
}

#[test]
fn a_promise_keeps_its_state_and_an_unreachable_one_is_swept() {
    let mut heap = Heap::default();
    let thunk = heap.alloc_string("thunk".to_owned());
    let value = heap.alloc_string("value".to_owned());
    let delayed = heap.alloc_promise(PromiseState::Delay(Value::String(thunk)));
    let forced = heap.alloc_promise(PromiseState::Forced(Value::String(value)));
    heap.alloc_promise(PromiseState::DelayForce(Value::Fixnum(1)));
    let _delayed = heap.root(Value::Promise(delayed));
    let _forced = heap.root(Value::Promise(forced));

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.promises.live, 2);
    assert_eq!(census.promise_states.live, 2);
    assert_eq!(census.strings.live, 2);
    assert!(matches!(
        heap.promise_state(delayed),
        PromiseState::Delay(Value::String(string)) if string == thunk
    ));
    assert!(matches!(
        heap.promise_state(forced),
        PromiseState::Forced(Value::String(string)) if string == value
    ));
}

#[test]
fn an_updated_promise_shares_its_state_with_the_promise_it_took_it_from() {
    let mut heap = Heap::default();
    let old = heap.alloc_promise(PromiseState::DelayForce(Value::Fixnum(1)));
    let new = heap.alloc_promise(PromiseState::Delay(Value::Fixnum(2)));
    heap.promise_update(old, new);
    assert!(matches!(
        heap.promise_state(old),
        PromiseState::Delay(Value::Fixnum(2))
    ));

    heap.set_promise_state(new, PromiseState::Forced(Value::Fixnum(3)));
    assert!(matches!(
        heap.promise_state(old),
        PromiseState::Forced(Value::Fixnum(3))
    ));

    let _new = heap.root(Value::Promise(new));
    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.promises.live, 1);
    assert_eq!(census.promise_states.live, 1);
    assert!(matches!(
        heap.promise_state(new),
        PromiseState::Forced(Value::Fixnum(3))
    ));
}

#[test]
fn a_rooted_record_type_survives_alone() {
    let mut heap = Heap::default();
    let name = heap.intern("<pare>");
    let record_type = heap.alloc_record_type(name);
    let root = heap.root(Value::RecordType(record_type));

    heap.collect([]);
    assert_eq!(heap.census().record_types.live, 1);
    assert_eq!(heap.record_type_name(record_type), name);

    drop(root);
    heap.collect([]);
    assert_eq!(heap.census().record_types.live, 0);
}

#[test]
fn collect_marks_a_million_record_chain() {
    assert_eq!(
        record_chain_mark_peak(MILLION),
        record_chain_mark_peak(1000)
    );
}

#[test]
fn collect_keeps_the_worklist_constant_on_a_list_of_vectors() {
    let mut heap = Heap::default();
    let vectors: Vec<Value> = (0..MILLION)
        .map(|_| Value::Vector(fixnum_vector(&mut heap, &[0])))
        .collect();
    let list = lists::from_slice(&mut heap, &vectors);
    let _root = heap.root(list);

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.pairs.live, MILLION);
    assert_eq!(census.vectors.live, MILLION);
    assert_eq!(heap.stats.mark_peak, 2);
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
    heap.collect([]);

    let objects: Vec<(i64, PairHandle, VectorHandle)> = (0..COUNT)
        .map(|n| {
            let pair = heap.alloc_pair(Value::Fixnum(n), Value::EmptyList);
            (n, pair, fixnum_vector(&mut heap, &[n]))
        })
        .collect();

    let census = heap.census();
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
    heap.collect([]);
    pair
}

fn swept_vector(heap: &mut Heap) -> VectorHandle {
    let vector = fixnum_vector(heap, &[1, 2]);
    heap.collect([]);
    vector
}

/// As [`swept_pair`], through a handle checked writable before the sweep.
fn swept_writable_pair(heap: &mut Heap) -> Writable<PairHandle> {
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    let pair = writable(heap, pair);
    heap.collect([]);
    pair
}

/// As [`swept_vector`], through a handle checked writable before the sweep.
fn swept_writable_vector(heap: &mut Heap) -> Writable<VectorHandle> {
    let vector = fixnum_vector(heap, &[1, 2]);
    let vector = writable(heap, vector);
    heap.collect([]);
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
    let pair = swept_writable_pair(&mut heap);
    heap.set_car(pair, Value::Fixnum(3));
}

#[test]
#[should_panic(expected = "swept slot")]
fn set_cdr_of_a_swept_pair_panics() {
    let mut heap = Heap::default();
    let pair = swept_writable_pair(&mut heap);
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
    let vector = swept_writable_vector(&mut heap);
    heap.vector_set(vector, 0, Value::Fixnum(3));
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
    let stale = swept_writable_pair(&mut heap);
    let fresh = heap.alloc_pair(Value::Fixnum(3), Value::Fixnum(4));
    assert_ne!(stale, writable(&heap, fresh));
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
    let stale = swept_writable_vector(&mut heap);
    let fresh = fixnum_vector(&mut heap, &[3, 4]);
    assert_ne!(stale, writable(&heap, fresh));
    heap.vector_set(stale, 0, Value::Fixnum(5));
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
    heap_with_one_of_each().set_cdr(writable(&first, pair), Value::Fixnum(3));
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
    heap_with_one_of_each().vector_set(writable(&first, vector), 0, Value::Fixnum(3));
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

/// The one code of a unit whose code takes no arguments and returns, with
/// `constants`.
fn code_with(constants: Vec<Value>) -> CodeRef {
    CodeRef {
        unit: form_unit(
            constants,
            vec![
                Instr::Unspecified { dst: Reg::new(0) },
                Instr::Return { src: Reg::new(0) },
            ],
            1,
            Vec::new(),
        ),
        index: CodeIndex::new(0),
    }
}

#[test]
fn closures_mark_their_captures_and_unit_constants() {
    let mut heap = Heap::default();
    let captured = singleton(&mut heap, Value::Fixnum(1));
    let boxed = singleton(&mut heap, Value::Fixnum(2));
    let constant = singleton(&mut heap, Value::Fixnum(3));
    let unreachable = singleton(&mut heap, Value::Fixnum(4));
    let variable_box = heap.alloc_variable_box(Some(Value::Pair(boxed)));
    let kept = heap.alloc_closure(
        code_with(vec![Value::Pair(constant)]),
        Box::new([
            Variable::Value(Value::Pair(captured)),
            Variable::Boxed(variable_box),
        ]),
    );
    let swept_variable_box = heap.alloc_variable_box(Some(Value::Pair(unreachable)));
    heap.alloc_closure(
        code_with(Vec::new()),
        Box::new([Variable::Boxed(swept_variable_box)]),
    );
    let _root = heap.root(Value::Closure(kept));

    heap.collect([]);
    let census = heap.census();
    assert_eq!(census.closures.live, 1);
    assert_eq!(census.boxes.live, 1);
    assert_eq!(census.pairs.live, 3);
    for (pair, n) in [(captured, 1), (boxed, 2), (constant, 3)] {
        assert_eq!(as_fixnum(heap.car(pair)), n);
    }
    assert!(
        matches!(heap.variable_box_value(variable_box), Some(Value::Pair(pair)) if pair == boxed)
    );
}

#[test]
fn two_closures_of_one_unit_mark_its_constants_once() {
    let mut heap = Heap::default();
    let constant = singleton(&mut heap, Value::Fixnum(1));
    let shared = code_with(vec![Value::Pair(constant)]);
    let closures = [
        heap.alloc_closure(shared.clone(), Box::new([])),
        heap.alloc_closure(shared, Box::new([])),
        heap.alloc_closure(code_with(Vec::new()), Box::new([])),
    ];
    let _roots = closures.map(|closure| heap.root(Value::Closure(closure)));

    heap.collect([]);
    assert_eq!(heap.stats.units_marked, 2);
    assert_eq!(heap.census().closures.live, 3);
}

#[test]
fn set_variable_box_replaces_its_value() {
    let mut heap = Heap::default();
    let variable_box = heap.alloc_variable_box(Some(Value::Fixnum(1)));
    heap.set_variable_box(variable_box, Value::Fixnum(2));
    assert!(matches!(
        heap.variable_box_value(variable_box),
        Some(Value::Fixnum(2))
    ));
    assert_eq!(as_fixnum(Variable::Boxed(variable_box).get(&heap)), 2);
    assert_eq!(as_fixnum(Variable::Value(Value::Fixnum(3)).get(&heap)), 3);
}

#[test]
fn an_unassigned_variable_has_no_value_until_set() {
    let mut heap = Heap::default();
    let variable_box = heap.alloc_variable_box(None);
    assert!(Variable::Boxed(variable_box).assigned(&heap).is_none());
    assert!(Variable::Unassigned.assigned(&heap).is_none());
    assert!(HeapRef::of_variable(Variable::Unassigned).is_none());
    heap.set_variable_box(variable_box, Value::Fixnum(4));
    assert!(matches!(
        Variable::Boxed(variable_box).assigned(&heap),
        Some(Value::Fixnum(4))
    ));
}

#[test]
fn variable_is_sixteen_bytes() {
    assert_eq!(mem::size_of::<Variable>(), 16);
}

#[test]
fn allocation_counts_slot_and_payload_bytes() {
    let mut heap = Heap::default();
    let mut counted = 0;
    // The bytes allocated since the last call.
    let mut added = |heap: &Heap| {
        let added = heap.live_bytes - counted;
        counted = heap.live_bytes;
        added
    };

    heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    assert_eq!(added(&heap), mem::size_of::<Slot<PairSlot>>());
    heap.alloc_string("0123456789".to_owned());
    assert_eq!(added(&heap), mem::size_of::<Slot<Text>>() + 10);
    fixnum_vector(&mut heap, &[1, 2, 3]);
    assert_eq!(added(&heap), mem::size_of::<Slot<Box<[Value]>>>() + 3 * 16);
    heap.alloc_bytevector(vec![1, 2, 3, 4]);
    assert_eq!(added(&heap), mem::size_of::<Slot<Box<[u8]>>>() + 4);
    heap.alloc_closure(
        code_with(Vec::new()),
        Box::new([
            Variable::Value(Value::Fixnum(1)),
            Variable::Value(Value::Fixnum(2)),
        ]),
    );
    assert_eq!(added(&heap), mem::size_of::<Slot<ClosureSlot>>() + 2 * 16);
    heap.alloc_variable_box(Some(Value::Fixnum(1)));
    assert_eq!(added(&heap), mem::size_of::<Slot<Option<Value>>>());
    native(&mut heap, "f");
    assert_eq!(added(&heap), mem::size_of::<Slot<NativeCode>>());
    let name = heap.intern("t");
    let record_type = heap.alloc_record_type(name);
    assert_eq!(added(&heap), mem::size_of::<Slot<Symbol>>());
    heap.alloc_record(record_type, Box::new([Value::Fixnum(1), Value::Fixnum(2)]));
    assert_eq!(added(&heap), mem::size_of::<Slot<RecordSlot>>() + 2 * 16);
    let name = heap.intern("make");
    heap.alloc_native_slot(NativeCode::Record {
        name,
        procedure: RecordProcedure {
            record_type,
            op: RecordOp::Construct {
                fields: 2,
                arguments: Box::new([1, 0]),
            },
        },
    });
    assert_eq!(
        added(&heap),
        mem::size_of::<Slot<NativeCode>>() + 2 * mem::size_of::<usize>()
    );

    heap.collect([]);
    assert_eq!(heap.live_bytes, 0);
}

/// The width a string is stored at.
fn width(heap: &Heap, string: StringHandle) -> &'static str {
    heap.string(string).storage_width()
}

/// Asserts that `live_bytes` is the string's slot and its storage's
/// capacity, and that the string reads as `text`.
fn assert_string_exact(heap: &Heap, string: StringHandle, text: &str) {
    assert_eq!(heap.string(string).to_str(), text);
    assert_eq!(
        heap.string(string).char_count(),
        text.chars().count(),
        "{text}"
    );
    assert_eq!(heap.string(string).is_ascii(), text.is_ascii(), "{text}");
    assert_eq!(
        heap.live_bytes,
        mem::size_of::<Slot<Text>>() + heap.strings.get(string.0).capacity_bytes(),
        "{text}"
    );
}

#[test]
fn new_strings_start_at_the_narrowest_width() {
    let mut heap = Heap::default();
    for (text, expected) in [
        ("", "ascii"),
        ("abc", "ascii"),
        ("a\u{7F}", "ascii"),
        ("a\u{80}", "bmp"),
        ("aλ€", "bmp"),
        ("a\u{FFFF}", "bmp"),
        ("a\u{10000}", "wide"),
        ("λ\u{1F700}", "wide"),
    ] {
        let string = heap.alloc_string(text.to_owned());
        assert_eq!(width(&heap, string), expected, "{text:?}");
        assert_eq!(heap.string(string).to_str(), text);
        let built = heap.alloc_text(Text::from_chars(heap.spare(), text.chars()));
        assert_eq!(width(&heap, built), expected, "{text:?} from characters");
        assert_eq!(heap.string(built).to_str(), text);
        let storage = heap.strings.get(built.0).capacity_bytes();
        let unit = match expected {
            "ascii" => 1,
            "bmp" => 2,
            _ => 4,
        };
        assert_eq!(
            storage,
            sized(text.chars().count() * unit),
            "{text:?} has the storage of its size class"
        );
    }
}

#[test]
fn string_writes_keep_length_ascii_and_live_bytes_exact() {
    let mut heap = Heap::default();
    let string = heap.alloc_string("abc".to_owned());
    assert_string_exact(&heap, string, "abc");
    let written = writable(&heap, string);

    heap.string_put(written.handle(), 1, 'λ')
        .expect("a string that is no constant takes a character below its end");
    assert_string_exact(&heap, string, "aλc");
    assert_eq!(width(&heap, string), "bmp");
    heap.string_put(written.handle(), 1, '\u{1F700}')
        .expect("a string that is no constant takes a character below its end");
    assert_string_exact(&heap, string, "a\u{1F700}c");
    assert_eq!(width(&heap, string), "wide");
    heap.string_put(written.handle(), 1, 'a')
        .expect("a string that is no constant takes a character below its end");
    assert_string_exact(&heap, string, "aac");
    assert_eq!(width(&heap, string), "wide", "a string never narrows");
    heap.string_fill(written, 0..3, 'x');
    assert_string_exact(&heap, string, "xxx");
    heap.string_put(written.handle(), 1, 'y')
        .expect("a string that is no constant takes a character below its end");
    heap.string_put(written.handle(), 2, 'z')
        .expect("a string that is no constant takes a character below its end");
    assert_string_exact(&heap, string, "xyz");

    for c in "λ€\u{1F700}d".chars() {
        heap.string_push(writable(&heap, string), c);
    }
    assert_string_exact(&heap, string, "xyzλ€\u{1F700}d");
    heap.string_shrink(writable(&heap, string));
    assert_string_exact(&heap, string, "xyzλ€\u{1F700}d");
    assert_eq!(heap.strings.get(string.0).capacity_bytes(), 7 * 4);

    heap.collect([]);
    assert_eq!(heap.live_bytes, 0);
}

#[test]
fn ascii_writes_into_an_ascii_string_keep_its_storage() {
    let mut heap = Heap::default();
    let string = heap.alloc_string("abcdef".to_owned());
    let ascii_source = heap.alloc_string("xyz".to_owned());
    let bmp_held_ascii = heap.alloc_string("λ".to_owned());
    heap.string_put(bmp_held_ascii, 0, 'w')
        .expect("a string that is no constant takes a character below its end");
    let written = writable(&heap, string);
    let assert_ascii = |heap: &Heap, expected: &str| {
        assert_eq!(heap.string(string).to_str(), expected);
        assert_eq!(width(heap, string), "ascii", "{expected}");
        assert_eq!(heap.strings.get(string.0).capacity_bytes(), 6, "{expected}");
    };

    heap.string_put(written.handle(), 1, 'q')
        .expect("a string that is no constant takes a character below its end");
    assert_ascii(&heap, "aqcdef");
    heap.string_fill(written, 2..5, 'r');
    assert_ascii(&heap, "aqrrrf");
    heap.string_fill(written, 3..3, 's');
    assert_ascii(&heap, "aqrrrf");
    heap.string_copy(written, 3, ascii_source, 0..3);
    assert_ascii(&heap, "aqrxyz");
    heap.string_copy(written, 0, bmp_held_ascii, 0..1);
    assert_ascii(&heap, "wqrxyz");
}

#[test]
fn string_push_widens_and_appends() {
    let mut heap = Heap::default();
    let string = heap.alloc_string(String::new());
    for (c, expected_width, expected) in [
        ('a', "ascii", "a"),
        ('λ', "bmp", "aλ"),
        ('b', "bmp", "aλb"),
        ('\u{1F700}', "wide", "aλb\u{1F700}"),
        ('c', "wide", "aλb\u{1F700}c"),
    ] {
        heap.string_push(writable(&heap, string), c);
        assert_eq!(width(&heap, string), expected_width, "{c:?}");
        assert_string_exact(&heap, string, expected);
    }
}

#[test]
fn string_reverse_keeps_the_width_and_the_storage() {
    for (text, expected_width, expected) in [
        ("", "ascii", ""),
        ("abc", "ascii", "cba"),
        ("aλb", "bmp", "bλa"),
        ("a\u{1F700}bc", "wide", "cb\u{1F700}a"),
    ] {
        let mut heap = Heap::default();
        let string = heap.alloc_string(text.to_owned());
        let before = heap.string_spare_bytes(string);
        heap.string_reverse(writable(&heap, string));
        assert_eq!(width(&heap, string), expected_width, "{text:?}");
        assert_string_exact(&heap, string, expected);
        assert_eq!(heap.string_spare_bytes(string), before, "{text:?}");
    }
}

#[test]
fn a_string_widens_once_per_width() {
    let mut heap = Heap::default();
    let n = 100;
    let string = heap.alloc_string("a".repeat(n));
    let string = writable(&heap, string);
    let widened = |heap: &mut Heap, at: usize, c: char| {
        let before = probes::taken(Probe::Widen);
        heap.string_put(string.handle(), at, c)
            .expect("a string that is no constant takes a character below its end");
        probes::taken(Probe::Widen) - before
    };
    assert_eq!(widened(&mut heap, 0, 'b'), 0, "ASCII into ASCII");
    assert_eq!(widened(&mut heap, 1, 'λ'), n, "ASCII to BMP");
    assert_eq!(widened(&mut heap, 2, 'λ'), 0, "BMP into BMP");
    assert_eq!(widened(&mut heap, 3, 'a'), 0, "ASCII into BMP");
    assert_eq!(widened(&mut heap, 4, '\u{1F700}'), n, "BMP to wide");
    assert_eq!(widened(&mut heap, 5, 'λ'), 0, "BMP into wide");
    assert_eq!(widened(&mut heap, 1, 'a'), 0, "ASCII into wide");
    let narrow = heap.alloc_string("a".repeat(n));
    let before = probes::taken(Probe::Widen);
    heap.string_put(narrow, 0, '\u{1F700}')
        .expect("a string that is no constant takes a character below its end");
    assert_eq!(
        probes::taken(Probe::Widen) - before,
        n,
        "ASCII to wide at once"
    );
}

/// Allocates a string whose slot and text together take `bytes`.
fn string_of_bytes(heap: &mut Heap, bytes: usize) -> StringHandle {
    heap.alloc_string(" ".repeat(bytes - mem::size_of::<Slot<Text>>()))
}

#[test]
fn needs_collection_follows_the_floor_whatever_the_live_size() {
    assert!(!Heap::default().needs_collection());
    for (allocated, needed) in [(COLLECTION_FLOOR - 1, false), (COLLECTION_FLOOR, true)] {
        let mut heap = Heap::default();
        string_of_bytes(&mut heap, allocated);
        assert_eq!(heap.needs_collection(), needed, "{allocated} bytes");
    }

    const LIVE: usize = 4 * COLLECTION_FLOOR;
    for (since, needed) in [(COLLECTION_FLOOR - 1, false), (COLLECTION_FLOOR, true)] {
        let mut heap = Heap::default();
        let live = string_of_bytes(&mut heap, LIVE);
        let _root = heap.root(Value::String(live));
        string_of_bytes(&mut heap, 100);
        heap.collect([]);
        assert_eq!(heap.kept(), LIVE);
        assert!(!heap.needs_collection());

        string_of_bytes(&mut heap, since);
        assert_eq!(heap.live_bytes - heap.kept(), since);
        assert_eq!(heap.needs_collection(), needed, "{since} bytes since");
    }
}

/// A full collection visits every slot, free or not, so after a spike the
/// bytes young collections keep before the next one grow with the slots it
/// will sweep.
#[test]
fn a_full_collection_waits_in_proportion_to_the_slots_it_sweeps() {
    const SPIKE: usize = 2_000_000;
    let mut heap = Heap::default();
    for _ in 1..SPIKE {
        heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    }
    // The last pair keeps every slot below it in the arena.
    let top = heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    let _top = heap.root(Value::Pair(top));
    heap.collect([]);
    assert_eq!(heap.live_bytes, Heap::PAIR_BYTES);
    let swept_bytes = SPIKE * Heap::PAIR_BYTES;
    assert!(swept_bytes / 8 > COLLECTION_FLOOR);

    let mut chunks = Vec::new();
    let young = loop {
        let chunk = string_of_bytes(&mut heap, COLLECTION_FLOOR / 4);
        chunks.push(heap.root(Value::String(chunk)));
        match heap.due() {
            None => {}
            Some(Collection::Young) => heap.collect_as(Collection::Young, []),
            Some(Collection::Full) => break heap.kept() - Heap::PAIR_BYTES,
        }
    };
    assert!(
        young >= swept_bytes / 8,
        "{young} bytes kept by young collections before a sweep of {swept_bytes}"
    );
}

#[test]
fn a_spike_released_by_a_collection_leaves_its_tail_free() {
    const SPIKE: usize = 1_000_000;
    const KEPT: usize = 10;
    const COLLECTIONS: usize = 20;
    let mut heap = Heap::default();
    for _ in 1..SPIKE {
        heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    }
    let top = heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    let top = heap.root(Value::Pair(top));
    heap.collect([]);
    // Allocated once the spike is swept, these take its lowest slots.
    let kept: Vec<Rooted> = (0..KEPT)
        .map(|_| {
            let pair = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
            heap.root(Value::Pair(pair))
        })
        .collect();
    drop(top);
    heap.collect([]);
    assert_eq!(heap.census().pairs.slots, KEPT);
    // The storage goes back once collections that find few slots have
    // decayed the arena's high-water mark.
    let given_back = (0..COLLECTIONS).any(|_| {
        heap.collect([]);
        heap.pairs.slots.capacity() < SPIKE / 4
    });
    assert!(given_back, "{} slots kept", heap.pairs.slots.capacity());
    drop(kept);
}

/// A collection keeps the storage an arena may need before the next one, so
/// a heap whose size swings between collections does not regrow it.
#[test]
fn an_arena_keeps_the_storage_the_next_collection_allows() {
    const SPIKE: usize = 1_000_000;
    let mut heap = Heap::default();
    let first = heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    let _first = heap.root(Value::Pair(first));
    for _ in 1..SPIKE {
        heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    }
    heap.collect([]);
    let capacity = heap.pairs.slots.capacity();
    while !heap.needs_collection() {
        heap.alloc_pair(Value::Fixnum(0), Value::EmptyList);
    }
    assert_eq!(heap.pairs.slots.capacity(), capacity);
}

/// A released slot that regrows starts above every generation it held, so
/// a handle to any object it held still panics.
#[test]
#[should_panic(expected = "swept slot")]
fn a_released_slot_regrows_above_every_generation_it_held() {
    let mut heap = Heap::default();
    let first = swept_pair(&mut heap);
    swept_pair(&mut heap);
    let fresh = heap.alloc_pair(Value::Fixnum(3), Value::Fixnum(4));
    assert_ne!(first, fresh);
    let _ = heap.car(first);
}

#[test]
fn trailing_free_locations_are_released() {
    let mut heap = Heap::default();
    let before = heap.locations().slots();
    for n in 0..100 {
        let name = heap.intern(&format!("x{n}"));
        heap.locations_mut().mint(name);
    }
    heap.collect([]);
    assert_eq!(heap.locations().slots(), before);
}

#[test]
fn collect_marks_the_roots_passed_in() {
    let mut heap = Heap::default();
    let object = singleton(&mut heap, Value::Fixnum(1));
    singleton(&mut heap, Value::Fixnum(2));

    heap.collect([HeapRef::from(object)]);
    assert_eq!(heap.census().pairs.live, 1);
    assert_eq!(as_fixnum(heap.car(object)), 1);
}

#[test]
fn freeze_marks_pairs_through_pairs_and_vectors() {
    let mut heap = Heap::default();
    let inner = singleton(&mut heap, Value::Fixnum(1));
    let vector = heap.alloc_vector(vec![Value::Pair(inner)]);
    let tail = singleton(&mut heap, Value::Vector(vector));
    let head = heap.alloc_pair(Value::Fixnum(0), Value::Pair(tail));
    let circular = as_pair(cycle(&mut heap, &[Value::Fixnum(2)]));
    let later = singleton(&mut heap, Value::Fixnum(3));
    assert!(
        ![inner, tail, head, circular, later]
            .map(|pair| heap.is_immutable(pair.into()))
            .contains(&true)
    );

    heap.freeze(Value::Pair(head));
    heap.freeze(Value::Pair(circular));
    let marked = [inner, tail, head, circular].map(|pair| heap.is_immutable(pair.into()));
    assert_eq!(marked, [true; 4]);
    assert!(!heap.is_immutable(later.into()));
    let after = singleton(&mut heap, Value::Fixnum(4));
    assert!(!heap.is_immutable(after.into()));
}

#[test]
fn freeze_marks_strings_and_bytevectors() {
    let mut heap = Heap::default();
    let string = heap.alloc_string("a".to_owned());
    let listed = heap.alloc_string("b".to_owned());
    let bytevector = heap.alloc_bytevector(vec![1]);
    let held = heap.alloc_bytevector(vec![2]);
    let list = singleton(&mut heap, Value::String(listed));
    let vector = heap.alloc_vector(vec![Value::Bytevector(held)]);
    let objects = [
        HeapRef::from(string),
        listed.into(),
        bytevector.into(),
        held.into(),
    ];
    assert_eq!(objects.map(|object| heap.is_immutable(object)), [false; 4]);

    for value in [
        Value::String(string),
        Value::Bytevector(bytevector),
        Value::Pair(list),
        Value::Vector(vector),
    ] {
        heap.freeze(value);
    }
    assert_eq!(objects.map(|object| heap.is_immutable(object)), [true; 4]);
}

#[test]
fn literal_strings_and_bytevectors_are_marked() {
    let mut interpreter = Interpreter::new();
    for source in ["\"abc\"", "'\"abc\"", "#u8(1 2)", "'#u8(1 2)"] {
        let value = eval(&mut interpreter, source);
        let object = HeapRef::of(value).expect("a string or bytevector is an object");
        assert!(interpreter.heap().is_immutable(object), "{source}");
    }
}

#[test]
fn a_reused_slot_starts_mutable() {
    let mut heap = Heap::default();
    let frozen = singleton(&mut heap, Value::Fixnum(1));
    heap.freeze(Value::Pair(frozen));
    assert!(heap.is_immutable(frozen.into()));
    let index = frozen.0.index;
    let slots = heap.census().pairs.slots;

    heap.collect([]);
    let reused = singleton(&mut heap, Value::Fixnum(2));
    assert_eq!(reused.0.index, index);
    assert_eq!(heap.census().pairs.slots, slots);
    assert!(!heap.is_immutable(reused.into()));
}

#[test]
fn the_immutable_flag_adds_no_bytes() {
    assert_eq!(Heap::PAIR_BYTES, 8 + 2 * mem::size_of::<Value>());
}

#[test]
fn freeze_enters_an_object_once() {
    let mut heap = Heap::default();
    let items = [Value::Fixnum(0); 1000];
    let list = lists::from_slice(&mut heap, &items);

    heap.freeze(list);
    assert_eq!(heap.stats.freeze_steps, 1000);
    heap.freeze(list);
    assert_eq!(heap.stats.freeze_steps, 1000);
}

#[test]
fn repeat_and_pair_reservation_refuse_storage_they_cannot_have() {
    let spare = Spare::default();
    assert!(Text::repeat(&spare, 'a', 1 << 62).is_err());
    let text = Text::repeat(&spare, 'λ', 3).expect("three characters fit");
    assert_eq!(text.view().to_str(), "λλλ");
    assert_eq!(text.capacity_bytes(), sized(3 * 2));

    let mut heap = Heap::default();
    let before = heap.census();
    assert_eq!(heap.try_reserve_pairs(1 << 62), Err(OutOfMemory));
    assert_eq!(heap.census(), before);
    assert_eq!(heap.try_reserve_pairs(3), Ok(()));
    assert_eq!(heap.census(), before);
    assert_eq!(heap.live_bytes, 0);
}

#[test]
fn concatenation_refuses_a_length_past_usize() {
    let longest = [(); usize::MAX];
    assert_eq!(
        spare::summed_length([&longest[..], &longest[..]].into_iter().map(Ok)),
        Err(OutOfMemory)
    );
    let joined = Spare::default()
        .concatenated(
            [&[1u8, 2][..], &[], &[3]]
                .into_iter()
                .map(Ok::<_, OutOfMemory>),
        )
        .expect("three bytes fit");
    assert_eq!(*joined, [1, 2, 3]);
}

/// Why a concatenation of parts that may fail stops.
#[derive(Debug, Clone, PartialEq)]
enum Refusal {
    Part,
    Length,
}

impl From<OutOfMemory> for Refusal {
    fn from(OutOfMemory: OutOfMemory) -> Self {
        Self::Length
    }
}

#[test]
fn a_part_error_after_a_length_past_usize_is_the_one_raised() {
    let longest = [(); usize::MAX];
    let parts = [Ok(&longest[..]), Ok(&longest[..]), Err(Refusal::Part)];
    assert_eq!(spare::summed_length(parts.into_iter()), Err(Refusal::Part));
}

#[test]
fn text_concatenation_takes_the_narrowest_width_of_its_characters() {
    let mut heap = Heap::default();
    let ascii = heap.alloc_string("ab".to_owned());
    let bmp_held_ascii = heap.alloc_string("λ".to_owned());
    heap.string_put(bmp_held_ascii, 0, 'c')
        .expect("a string that is no constant takes a character below its end");
    let wide = heap.alloc_string("𝔸".to_owned());
    let parts = |handles: &[StringHandle]| -> Vec<StringText<'_>> {
        handles.iter().map(|&handle| heap.string(handle)).collect()
    };

    let narrow = Text::concat(
        heap.spare(),
        parts(&[ascii, bmp_held_ascii])
            .into_iter()
            .map(Ok::<_, OutOfMemory>),
    )
    .expect("three characters fit");
    assert_eq!(narrow.view().storage_width(), "ascii");
    assert_eq!(narrow.view().to_str(), "abc");
    assert_eq!(narrow.capacity_bytes(), sized(3));

    let widest = Text::concat(
        heap.spare(),
        parts(&[bmp_held_ascii, wide, ascii])
            .into_iter()
            .map(Ok::<_, OutOfMemory>),
    )
    .expect("four characters fit");
    assert_eq!(widest.view().storage_width(), "wide");
    assert_eq!(widest.view().to_str(), "c𝔸ab");
    assert_eq!(widest.capacity_bytes(), sized(4 * 4));

    assert_eq!(
        Text::concat(heap.spare(), iter::empty::<Result<_, OutOfMemory>>())
            .expect("no characters fit")
            .view()
            .to_str(),
        ""
    );
}

#[test]
fn string_copy_keeps_characters_and_live_bytes_exact() {
    let mut heap = Heap::default();
    let to = heap.alloc_string("abcde".to_owned());
    let from = heap.alloc_string("xλ\u{1F700}".to_owned());
    let target = writable(&heap, to);
    let mut assert_copy = |at, source, range, text: &str, expected_width| {
        heap.string_copy(target, at, source, range);
        assert_eq!(heap.string(to).to_str(), text);
        assert_eq!(width(&heap, to), expected_width, "{text}");
        assert_eq!(heap.string(from).to_str(), "xλ\u{1F700}", "{text}");
        assert_eq!(
            heap.live_bytes,
            2 * mem::size_of::<Slot<Text>>()
                + heap.strings.get(to.0).capacity_bytes()
                + heap.strings.get(from.0).capacity_bytes(),
            "{text}"
        );
    };

    assert_copy(3, from, 0..1, "abcxe", "ascii");
    assert_copy(0, to, 2..5, "cxexe", "ascii");
    assert_copy(1, to, 0..3, "ccxee", "ascii");
    assert_copy(0, from, 1..2, "λcxee", "bmp");
    assert_copy(1, to, 0..2, "λλcee", "bmp");
    assert_copy(4, from, 2..3, "λλce\u{1F700}", "wide");
    assert_copy(0, to, 2..5, "ce\u{1F700}e\u{1F700}", "wide");
    assert_copy(5, from, 1..1, "ce\u{1F700}e\u{1F700}", "wide");
}

#[test]
fn vector_copy_and_fill_keep_live_bytes() {
    let mut heap = Heap::default();
    let to = fixnum_vector(&mut heap, &[1, 2, 3, 4, 5]);
    let from = fixnum_vector(&mut heap, &[10, 20, 30]);
    let target = writable(&heap, to);
    let live_bytes = heap.live_bytes;

    heap.vector_copy(target, 1, from, 0..3);
    assert_eq!(fixnums(&heap, to), [1, 10, 20, 30, 5]);
    assert_eq!(fixnums(&heap, from), [10, 20, 30]);
    heap.vector_copy(target, 1, to, 0..3);
    assert_eq!(fixnums(&heap, to), [1, 1, 10, 20, 5]);
    heap.vector_copy(target, 0, to, 2..5);
    assert_eq!(fixnums(&heap, to), [10, 20, 5, 20, 5]);
    heap.vector_copy(target, 4, from, 1..1);
    assert_eq!(fixnums(&heap, to), [10, 20, 5, 20, 5]);
    assert_eq!(heap.live_bytes, live_bytes);

    heap.vector_fill(target, 1..3, Value::Fixnum(0));
    assert_eq!(fixnums(&heap, to), [10, 0, 0, 20, 5]);
    heap.vector_fill(target, 5..5, Value::Fixnum(7));
    assert_eq!(fixnums(&heap, to), [10, 0, 0, 20, 5]);
    assert_eq!(heap.live_bytes, live_bytes);
}

#[test]
fn bytevector_writes_keep_live_bytes() {
    let mut heap = Heap::default();
    let to = heap.alloc_bytevector(vec![1, 2, 3, 4, 5]);
    let from = heap.alloc_bytevector(vec![10, 20, 30]);
    let target = writable(&heap, to);
    let live_bytes = heap.live_bytes;

    heap.bytevector_put(target.handle(), 4, 255)
        .expect("a bytevector that is no constant takes a byte below its end");
    assert_eq!(heap.bytevector(to), [1, 2, 3, 4, 255]);
    heap.bytevector_copy(target, 1, from, 0..3);
    assert_eq!(heap.bytevector(to), [1, 10, 20, 30, 255]);
    assert_eq!(heap.bytevector(from), [10, 20, 30]);
    heap.bytevector_copy(target, 1, to, 0..3);
    assert_eq!(heap.bytevector(to), [1, 1, 10, 20, 255]);
    heap.bytevector_copy(target, 0, to, 2..5);
    assert_eq!(heap.bytevector(to), [10, 20, 255, 20, 255]);
    heap.bytevector_copy(target, 5, from, 1..1);
    assert_eq!(heap.bytevector(to), [10, 20, 255, 20, 255]);
    assert_eq!(heap.live_bytes, live_bytes);
}

#[test]
fn environments_are_swept_when_unreachable() {
    let mut heap = Heap::default();
    let kept = heap.alloc_environment(Environment::standard([]));
    heap.alloc_environment(Environment::standard([]));
    let _root = heap.root(Value::Environment(kept));
    heap.collect([]);
    assert_eq!(heap.census().environments.live, 1);
}

/// An environment of `heap` that binds `name` to a new location holding a
/// new pair, with that location.
fn environment_with_a_pair(heap: &mut Heap, name: Symbol) -> (EnvironmentHandle, GlobalSlot) {
    let slot = heap.locations_mut().mint(name);
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    heap.locations_mut().assign(slot, Value::Pair(pair));
    let environment = heap.alloc_environment(Environment::standard([(name, slot)]));
    (environment, slot)
}

#[test]
fn a_location_lives_while_an_environment_or_a_unit_names_it() {
    let mut heap = Heap::default();
    let name = heap.intern("x");
    let (locations, pairs) = (heap.locations().live(), heap.census().pairs.live);

    environment_with_a_pair(&mut heap, name);
    heap.collect([]);
    assert_eq!(heap.locations().live(), locations);
    assert_eq!(heap.census().pairs.live, pairs);

    let (environment, slot) = environment_with_a_pair(&mut heap, name);
    let root = heap.root(Value::Environment(environment));
    heap.collect([]);
    assert_eq!(heap.locations().live(), locations + 1);
    assert_eq!(heap.census().pairs.live, pairs + 1);

    let unit = form_unit(
        Vec::new(),
        vec![
            Instr::Global {
                dst: Reg::new(0),
                slot,
            },
            Instr::Return { src: Reg::new(0) },
        ],
        1,
        Vec::new(),
    );
    let closure = heap.alloc_form(unit);
    let held = heap.root(Value::Closure(closure));
    drop(root);
    heap.collect([]);
    assert_eq!(heap.census().environments.live, 0);
    assert_eq!(heap.locations().live(), locations + 1);
    assert_eq!(heap.census().pairs.live, pairs + 1);

    drop(held);
    heap.collect([]);
    assert_eq!(heap.locations().live(), locations);
    assert_eq!(heap.census().pairs.live, pairs);
}

#[test]
fn a_freed_location_slot_is_minted_again_unbound() {
    let mut heap = Heap::default();
    let name = heap.intern("x");
    let freed = heap.locations_mut().mint(name);
    heap.locations_mut().assign(freed, Value::Fixnum(1));
    // An environment that names a location above it keeps its slot in the
    // table.
    let name = heap.intern("top");
    let (environment, _) = environment_with_a_pair(&mut heap, name);
    let _environment = heap.root(Value::Environment(environment));
    heap.collect([]);
    let slots = heap.locations().slots();
    let name = heap.intern("y");
    let minted = heap.locations_mut().mint(name);
    assert_eq!(heap.locations().slots(), slots);
    assert_eq!(minted, freed);
    assert!(heap.locations().get(minted).is_none());
}

#[test]
fn a_freed_constant_location_slot_is_minted_again_not_constant() {
    let mut heap = Heap::default();
    let name = heap.intern("x");
    let freed = heap.locations_mut().constant(name, Value::Fixnum(1));
    assert!(heap.locations().is_constant(freed));
    // An environment that names a location above it keeps its slot in the
    // table.
    let name = heap.intern("top");
    let (environment, _) = environment_with_a_pair(&mut heap, name);
    let _environment = heap.root(Value::Environment(environment));
    heap.collect([]);
    let name = heap.intern("y");
    let minted = heap.locations_mut().mint(name);
    assert_eq!(minted, freed);
    assert!(!heap.locations().is_constant(minted));
}

#[test]
fn an_environment_keeps_the_environments_it_imports_from_alive() {
    let mut heap = Heap::default();
    let name = heap.intern("x");
    let census = heap.census();
    let locations = heap.locations().live();
    let pair = heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2));
    let slot = heap.locations_mut().bound(name, Value::Pair(pair));
    let exporter = Environment::provided([(name, slot)], []);
    let export = exporter.export(name, heap.locations()).expect("x is bound");
    let exporter = heap.alloc_environment(exporter);
    let mut importer = Environment::open();
    importer
        .import_all(exporter, [(name, export)])
        .expect("one import binds a name once");
    let importer = heap.alloc_environment(importer);
    let _importer = heap.root(Value::Environment(importer));
    heap.collect([]);
    assert_eq!(
        heap.census().environments.live,
        census.environments.live + 2
    );
    assert_eq!(heap.locations().live(), locations + 1);
    assert_eq!(heap.census().pairs.live, census.pairs.live + 1);
    assert_eq!(as_fixnum(heap.car(pair)), 1);
}

#[test]
fn imported_locations_are_marked_through_their_exporter() {
    let (mut heap, mut top) = top_level();
    let minted = heap.locations().live();
    let standard = heap.standard();
    let base = library(&mut heap, &mut top, "(scheme base)");
    let exporter = base.environment();
    let exports: Vec<_> = base
        .exports()
        .map(|(name, export)| (name, export.clone()))
        .collect();
    let mut attempts = Vec::new();
    for importers in [1, 20] {
        let roots: Vec<Rooted> = (0..importers)
            .map(|_| {
                let mut importer = Environment::open();
                importer
                    .import_all(exporter, exports.iter().cloned())
                    .expect("one library binds a name once");
                let importer = heap.alloc_environment(importer);
                heap.root(Value::Environment(importer))
            })
            .collect();
        heap.collect(top.roots().collect::<Vec<_>>());
        let marked = heap.locations().stats.mark_attempts;
        assert_eq!(marked, heap.locations().live(), "{importers} importers");
        attempts.push(marked);
        drop(roots);
    }
    assert_eq!(attempts[0], attempts[1]);

    heap.collect(top.roots().collect::<Vec<_>>());
    assert_eq!(heap.locations().live(), minted);
    let mut held = heap.environment(standard).locations().peekable();
    assert!(held.peek().is_some());
    assert!(held.all(|slot| heap.locations().get(slot).is_some()));
}

#[test]
fn a_write_to_an_old_object_notes_it_once() {
    let mut heap = Heap::default();
    let old = heap.cons(Value::Fixnum(1), Value::Fixnum(2));
    let old_string = heap.alloc_string("ab".to_owned());
    let _roots = [
        heap.root(Value::Pair(old)),
        heap.root(Value::String(old_string)),
    ];
    heap.collect([]);
    let young = heap.cons(Value::Fixnum(3), Value::Fixnum(4));

    heap.store_car(writable(&heap, young), Value::Fixnum(5));
    assert_eq!(heap.pairs.reclaim.written_list(), []);
    heap.store_car(writable(&heap, old), Value::Pair(young));
    heap.store_cdr(writable(&heap, old), Value::Pair(young));
    assert_eq!(heap.pairs.reclaim.written_list(), [old.0.index]);
    // A string holds no value, so a write to it has nothing to note.
    heap.string_push(writable(&heap, old_string), 'c');
    assert_eq!(heap.strings.reclaim.written_list(), []);

    heap.collect([]);
    assert_eq!(heap.pairs.reclaim.written_list(), []);
}

#[test]
fn spending_an_old_mapping_or_hashmap_notes_nothing() {
    let mut heap = Heap::default();
    let comparator = comparator(&mut heap, true);
    let mapping = heap.alloc_mapping(MappingSlot {
        comparator,
        root: None,
        spent: false,
    });
    let hashmap = heap.alloc_hashmap_slot(HashedSlot {
        comparator,
        root: None,
        spent: false,
    });
    let _roots = [
        heap.root(Value::Mapping(mapping)),
        heap.root(Value::Hashmap(hashmap)),
    ];
    heap.collect([]);

    heap.spend_mapping(mapping);
    heap.spend_hashmap(hashmap);
    assert!(heap.mapping(mapping).spent);
    assert!(heap.hashmap(hashmap).spent);
    assert_eq!(heap.mappings.reclaim.written_list(), []);
    assert_eq!(heap.hashed.reclaim.written_list(), []);
}

#[test]
fn a_young_object_a_patch_or_a_shared_promise_stores_survives_a_young_collection() {
    let mut heap = Heap::default();
    let unit = form_unit(
        Vec::new(),
        vec![Instr::Return { src: Reg::new(0) }],
        1,
        Vec::new(),
    );
    let closure = heap.alloc_closure(
        CodeRef {
            unit,
            index: CodeIndex::new(0),
        },
        Box::new([Variable::Unassigned]),
    );
    let promise = heap.alloc_promise(PromiseState::Forced(Value::Fixnum(0)));
    let _roots = [
        heap.root(Value::Closure(closure)),
        heap.root(Value::Promise(promise)),
    ];
    heap.collect([]);

    let patched = heap.cons(Value::Fixnum(1), Value::EmptyList);
    heap.patch_capture(closure, CaptureIndex::new(0), Value::Pair(patched));
    let shared = heap.cons(Value::Fixnum(2), Value::EmptyList);
    let forced = heap.alloc_promise(PromiseState::Forced(Value::Pair(shared)));
    heap.promise_update(promise, forced);
    heap.collect_as(Collection::Young, []);

    // A swept pair would panic on its read.
    let Variable::Value(Value::Pair(captured)) = heap.closure(closure).captures[0] else {
        panic!("the capture holds the pair");
    };
    assert_eq!(as_fixnum(heap.car(captured)), 1);
    let PromiseState::Forced(Value::Pair(value)) = heap.promise_state(promise) else {
        panic!("the promise holds the pair");
    };
    assert_eq!(as_fixnum(heap.car(value)), 2);
}

/// The bytes of a string's storage that holds `bytes` bytes of characters,
/// when the heap sized it.
fn sized(bytes: usize) -> usize {
    bytes.next_multiple_of(16)
}

#[test]
fn a_dead_strings_storage_serves_the_next_string_of_its_size() {
    for collection in [Collection::Young, Collection::Full] {
        for (dead, next) in [
            ("twenty characters...", "seventeen of them"),
            ("λλλλλλλλλλ", "€€€€€€€€€€€€€€€€"),
            (
                "\u{1F700}\u{1F701}\u{1F702}\u{1F703}\u{1F704}",
                "\u{1F705}\u{1F706}\u{1F707}\u{1F708}\u{1F709}\u{1F70A}\u{1F70B}\u{1F70C}",
            ),
        ] {
            let mut heap = Heap::default();
            let first = heap.alloc_str(dead);
            let storage = heap.strings.get(first.0).capacity_bytes();
            assert_eq!(storage, 32, "{dead}");
            assert_eq!(heap.spare_storage_bytes(), 0);

            heap.collect_as(collection, []);
            assert_eq!(heap.live_bytes, 0, "spare storage is no live byte");
            assert_eq!(heap.spare_storage_bytes(), 32, "{dead}");

            let second = heap.alloc_str(next);
            assert_eq!(heap.spare_storage_bytes(), 0, "{next}");
            assert_eq!(heap.string(second).to_str(), next);
            assert_eq!(heap.live_bytes, mem::size_of::<Slot<Text>>() + 32);
        }
    }
}

#[test]
fn spare_storage_serves_only_its_width_and_its_size() {
    let mut heap = Heap::default();
    heap.alloc_str("twenty characters...");
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare_storage_bytes(), 32);

    let _roots = [
        "λλλλλλλλλλ",
        "a string of more than thirty-two characters",
        "sixteen or fewer",
    ]
    .map(|text| {
        let string = heap.alloc_str(text);
        assert_eq!(heap.spare_storage_bytes(), 32, "{text}");
        assert_eq!(heap.string(string).to_str(), text);
        heap.root(Value::String(string))
    });

    let taker = heap.alloc_str("thirty-two characters, the most.");
    assert_eq!(heap.spare_storage_bytes(), 0);
    assert_eq!(
        heap.string(taker).to_str(),
        "thirty-two characters, the most."
    );
}

#[test]
fn storage_a_caller_handed_over_serves_a_string_it_holds() {
    let mut heap = Heap::default();
    heap.alloc_string("twenty characters...".to_owned());
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare_storage_bytes(), 20);

    let string = heap.alloc_str("sixteen or fewer");
    assert_eq!(heap.spare_storage_bytes(), 0);
    assert_eq!(heap.string(string).to_str(), "sixteen or fewer");
    assert_eq!(heap.live_bytes, mem::size_of::<Slot<Text>>() + 20);
}

#[test]
fn a_collection_drops_the_spare_storage_the_one_before_left() {
    for collection in [Collection::Young, Collection::Full] {
        let mut heap = Heap::default();
        heap.alloc_str("twenty characters...");
        heap.collect_as(Collection::Young, []);
        assert_eq!(heap.spare_storage_bytes(), 32);
        heap.collect_as(collection, []);
        assert_eq!(heap.spare_storage_bytes(), 0);
    }
}

#[test]
fn spare_storage_stays_within_the_collection_floor() {
    const STORAGE: usize = 4 << 10;
    let mut heap = Heap::default();
    let text = "a".repeat(STORAGE);
    let strings = COLLECTION_FLOOR / STORAGE + 100;
    for _ in 0..strings {
        heap.alloc_str(&text);
    }
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.live_bytes, 0);
    let kept = COLLECTION_FLOOR / (mem::size_of::<String>() + STORAGE);
    assert_eq!(heap.spare_storage_bytes(), kept * STORAGE);
}

#[test]
fn spare_storage_of_small_payloads_stays_within_the_collection_floor() {
    // What one kept bytevector takes: its list entry and its allocation.
    const KEPT: usize = mem::size_of::<Box<[u8]>>() + 16;
    let mut heap = Heap::default();
    for _ in 0..COLLECTION_FLOOR / KEPT + 100 {
        heap.alloc_bytevector(vec![7]);
    }
    heap.collect_as(Collection::Full, []);
    assert_eq!(heap.live_bytes, 0);
    assert_eq!(heap.spare_storage_bytes(), COLLECTION_FLOOR / KEPT);
}

#[test]
fn a_collection_that_frees_nothing_gives_the_lists_storage_back() {
    const VECTORS: usize = 1000;
    let mut heap = Heap::default();
    for _ in 0..VECTORS {
        fixnum_vector(&mut heap, &[1]);
    }
    heap.collect_as(Collection::Young, []);
    assert!(heap.spare.list_bytes() >= VECTORS * mem::size_of::<Box<[Value]>>());
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare.list_bytes(), 0);
}

#[test]
fn storage_past_the_largest_class_is_not_kept() {
    const STORAGE: usize = (4 << 10) + 17;
    let mut heap = Heap::default();
    let string = heap.alloc_str(&"a".repeat(STORAGE));
    assert_eq!(
        heap.strings.get(string.0).capacity_bytes(),
        STORAGE,
        "storage of its exact size"
    );
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare_storage_bytes(), 0);
}

#[test]
fn a_dead_vectors_storage_serves_the_next_elements_of_its_count() {
    const BYTES: usize = 3 * mem::size_of::<Value>();
    for collection in [Collection::Young, Collection::Full] {
        let mut heap = Heap::default();
        fixnum_vector(&mut heap, &[1, 2, 3]);
        heap.collect_as(collection, []);
        assert_eq!(heap.live_bytes, 0, "spare storage is no live byte");
        assert_eq!(heap.spare_storage_bytes(), BYTES);

        let longer = heap
            .spare()
            .repeated(Value::Fixnum(7), 4)
            .expect("four elements fit");
        assert_eq!(longer.len(), 4);
        assert_eq!(
            heap.spare_storage_bytes(),
            BYTES,
            "another count takes none"
        );

        let filled = heap
            .spare()
            .repeated(Value::Fixnum(7), 3)
            .expect("three elements fit");
        assert_eq!(heap.spare_storage_bytes(), 0);
        let vector = heap.vector_of(filled);
        assert_eq!(fixnums(&heap, vector), [7, 7, 7]);
        assert_eq!(
            heap.live_bytes,
            mem::size_of::<Slot<Box<[Value]>>>() + BYTES
        );
    }
}

#[test]
fn every_way_of_filling_spare_elements_replaces_each_of_them() {
    let source = [4, 5, 6].map(Value::Fixnum);
    type Fill = fn(&Spare, &[Value]) -> Box<[Value]>;
    let fills: [Fill; 3] = [
        |spare, source| spare.copied(source),
        |spare, source| spare.collected(source.iter().copied()),
        |spare, source| {
            spare
                .concatenated(
                    [&source[..1], &source[1..]]
                        .into_iter()
                        .map(Ok::<_, OutOfMemory>),
                )
                .expect("three elements fit")
        },
    ];
    for (way, fill) in fills.into_iter().enumerate() {
        let mut heap = Heap::default();
        fixnum_vector(&mut heap, &[1, 2, 3]);
        heap.collect_as(Collection::Young, []);
        let elements = fill(heap.spare(), &source);
        assert_eq!(heap.spare_storage_bytes(), 0, "way {way}");
        let vector = heap.vector_of(elements);
        assert_eq!(fixnums(&heap, vector), [4, 5, 6], "way {way}");
    }
}

#[test]
fn a_dead_records_fields_serve_a_vector_of_their_count() {
    let mut heap = Heap::default();
    let name = heap.intern("point");
    let record_type = heap.alloc_record_type(name);
    heap.alloc_record(record_type, Box::new([Value::Fixnum(1), Value::Fixnum(2)]));
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare_storage_bytes(), 2 * mem::size_of::<Value>());

    let elements = heap.spare().copied(&[3, 4].map(Value::Fixnum));
    assert_eq!(heap.spare_storage_bytes(), 0);
    let vector = heap.vector_of(elements);
    assert_eq!(fixnums(&heap, vector), [3, 4]);
}

#[test]
fn a_dead_bytevectors_storage_serves_the_next_bytes_of_its_count() {
    let mut heap = Heap::default();
    heap.alloc_bytevector(b"hello".to_vec());
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare_storage_bytes(), 5);

    let bytes = heap.spare().copied(b"world");
    assert_eq!(heap.spare_storage_bytes(), 0);
    let bytevector = heap.bytevector_of(bytes);
    assert_eq!(heap.bytevector(bytevector), b"world");
    assert_eq!(heap.live_bytes, mem::size_of::<Slot<Box<[u8]>>>() + 5);
}

#[test]
fn elements_past_the_largest_class_are_not_kept() {
    let mut heap = Heap::default();
    fixnum_vector(&mut heap, &[0; 257]);
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.spare_storage_bytes(), 0);
}

#[test]
fn a_dead_closures_captures_serve_the_next_closure_of_their_count() {
    const BYTES: usize = 2 * mem::size_of::<Variable>();
    let mut heap = Heap::default();
    let unit = form_unit(
        Vec::new(),
        vec![Instr::Return { src: Reg::new(0) }],
        1,
        Vec::new(),
    );
    let code = CodeRef {
        unit,
        index: CodeIndex::new(0),
    };
    heap.alloc_closure(
        code.clone(),
        Box::new([Variable::Value(Value::Fixnum(1)), Variable::Unassigned]),
    );
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.live_bytes, 0);
    assert_eq!(heap.spare_storage_bytes(), BYTES);

    let captures = heap.spare().collected(
        [2, 3]
            .into_iter()
            .map(|n| Variable::Value(Value::Fixnum(n))),
    );
    assert_eq!(heap.spare_storage_bytes(), 0);
    let closure = heap.alloc_closure(code, captures);
    let held: Vec<i64> = heap
        .closure(closure)
        .captures
        .iter()
        .map(|variable| as_fixnum(variable.get(&heap)))
        .collect();
    assert_eq!(held, [2, 3]);
    assert_eq!(heap.live_bytes, Heap::CLOSURE_BYTES + BYTES);
}

#[test]
fn a_splice_replaces_a_range_of_the_elements() {
    let spare = Spare::default();
    assert_eq!(*spare.spliced(b"abcd", 1..2, b"xy"), *b"axycd");
    assert_eq!(*spare.spliced(b"abcd", 2..2, b"x"), *b"abxcd");
    assert_eq!(*spare.spliced(b"abcd", 4..4, b"x"), *b"abcdx");
    assert_eq!(*spare.spliced(b"abcd", 0..1, b""), *b"bcd");
    assert_eq!(*spare.spliced(b"abcd", 0..4, b""), *b"");
}

#[test]
fn a_dead_trie_nodes_children_serve_the_next_node_of_their_count() {
    const BYTES: usize = 2 * mem::size_of::<Child>();
    let single = |hash: u32| Child::Single {
        hash,
        entry: Entry {
            key: Value::Fixnum(i64::from(hash)),
            value: Value::Bool(true),
        },
    };
    let hashes = |children: &[Child]| -> Vec<u32> {
        children
            .iter()
            .map(|child| match child {
                Child::Single { hash, .. } => *hash,
                _ => panic!("a single entry"),
            })
            .collect()
    };
    let mut heap = Heap::default();
    heap.alloc_trie_node(TrieNode {
        count: 2,
        bitmap: 0b11,
        children: Box::new([single(0), single(1)]),
    });
    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.live_bytes, 0);
    assert_eq!(heap.spare_storage_bytes(), BYTES);

    let children = heap.spare().spliced(&[single(2)], 1..1, &[single(3)]);
    assert_eq!(heap.spare_storage_bytes(), 0);
    assert_eq!(hashes(&children), [2, 3]);
    let node = heap.alloc_trie_node(TrieNode {
        count: 2,
        bitmap: 0b1100,
        children,
    });
    assert_eq!(hashes(&heap.trie_node(node).children), [2, 3]);
    assert_eq!(heap.live_bytes, mem::size_of::<Slot<TrieNode>>() + BYTES);
}

#[test]
fn a_dead_error_objects_backtrace_storage_serves_the_next_backtrace_of_its_size() {
    let mut heap = Heap::default();
    let dead = heap.alloc_error_object(ErrorKind::Other, Value::Unspecified, Value::EmptyList);
    let mut raised = heap.backtrace_room(2);
    raised.push(crate::testing::at(Some(0..1)));
    heap.record_raise(dead, raised);
    let storage = 2 * mem::size_of::<Location>();
    assert_eq!(
        heap.live_bytes,
        mem::size_of::<Slot<ErrorObjectSlot>>() + storage
    );

    heap.collect_as(Collection::Young, []);
    assert_eq!(heap.live_bytes, 0);
    assert_eq!(heap.spare_storage_bytes(), storage);

    let next = heap.backtrace_room(2);
    assert_eq!(heap.spare_storage_bytes(), 0);
    assert!(next.is_empty(), "the dead object's entries are dropped");
    assert_eq!(next.capacity(), 2);
}
