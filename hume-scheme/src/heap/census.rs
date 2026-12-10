//! What tests read of a heap that the heap itself never reads: how many
//! slots each arena holds and uses, the sizes objects count for, and the
//! storage behind its tables.

use std::mem;

use super::{
    Arena, COLLECTION_FLOOR, ClosureSlot, Collection, Heap, HeapRef, PairSlot, PromiseSlot,
    PromiseState, Slot, StringHandle,
};

/// Occupied and total slot counts of one arena, read from the slots rather
/// than from the free list.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub(crate) live: usize,
    pub(crate) slots: usize,
}

impl Count {
    fn since(&self, before: &Count) -> Count {
        Count {
            live: self.live - before.live,
            slots: self.slots - before.slots,
        }
    }
}

/// The census of every arena a heap has, each arena named once.
macro_rules! census {
    ($($arena:ident),* $(,)?) => {
        /// A [`Count`] of each arena of a heap.
        #[derive(Debug, Default, PartialEq, Eq)]
        pub(crate) struct Census {
            $(pub(crate) $arena: Count,)*
        }

        impl Census {
            /// What each arena gained from `before` to `self`.
            pub(crate) fn since(&self, before: &Census) -> Census {
                Census {
                    $($arena: self.$arena.since(&before.$arena),)*
                }
            }
        }

        impl Heap {
            /// Counts every arena and checks the free lists of the arenas
            /// and the root table.
            pub(crate) fn census(&self) -> Census {
                let roots = self.roots.borrow();
                assert_free_list(&roots.free, roots.entries.iter().map(Option::is_none));
                Census {
                    $($arena: count(&self.$arena),)*
                }
            }
        }
    };
}

census!(
    pairs,
    vectors,
    strings,
    bytevectors,
    natives,
    closures,
    records,
    record_types,
    opaques,
    error_objects,
    promises,
    promise_states,
    comparators,
    mappings,
    tree_nodes,
    hashed,
    trie_nodes,
    environments,
    ports,
    boxes,
);

impl Heap {
    /// [`COLLECTION_FLOOR`], for the tests of other modules.
    pub(crate) const FLOOR: usize = COLLECTION_FLOOR;
    /// The bytes a pair counts for.
    pub(crate) const PAIR_BYTES: usize = mem::size_of::<Slot<PairSlot>>();
    /// The bytes a closure that captured nothing counts for.
    pub(crate) const CLOSURE_BYTES: usize = mem::size_of::<Slot<ClosureSlot>>();
    /// The bytes a promise counts for, with its state.
    pub(crate) const PROMISE_BYTES: usize =
        mem::size_of::<Slot<PromiseSlot>>() + mem::size_of::<Slot<PromiseState>>();

    /// The bytes of every live object.
    pub(crate) fn live_bytes(&self) -> usize {
        self.live_bytes
    }

    /// The live bytes the last collection kept.
    pub(crate) fn kept_bytes(&self) -> usize {
        self.kept()
    }

    /// How many symbols the heap has interned, the predefined ones included.
    pub(crate) fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    /// The bytes of the spare storage.
    pub(crate) fn spare_storage_bytes(&self) -> usize {
        self.spare.bytes()
    }

    /// The bytes of the string's storage beyond its characters.
    pub(crate) fn string_spare_bytes(&self, string: StringHandle) -> usize {
        self.strings.get(string.0).spare_bytes()
    }

    /// How many objects the table `equal?` keeps has room for.
    pub(crate) fn equal_classes_capacity(&self) -> usize {
        self.equal_classes.borrow().capacity()
    }

    /// Frees every object that no held root and none of `objects` reaches,
    /// and every location no environment or unit they reach names.
    pub(crate) fn collect(&mut self, objects: impl IntoIterator<Item = HeapRef>) {
        self.collect_as(Collection::Full, objects);
    }
}

/// Counts `arena` and checks that its free list names every free slot once
/// and no other slot.
fn count<T>(arena: &Arena<T>) -> Count {
    let free: Vec<bool> = arena
        .slots
        .iter()
        .map(|slot| matches!(slot, Slot::Free { .. }))
        .collect();
    assert_free_list(arena.reclaim.free_list(), free.iter().copied());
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
