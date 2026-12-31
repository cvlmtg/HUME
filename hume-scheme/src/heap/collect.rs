//! When a collection is due, and running one: marking from the roots,
//! sweeping every arena, and tracing what a value reaches.

use super::*;

impl Heap {
    /// Whether the bytes allocated since the last collection have reached
    /// [`COLLECTION_FLOOR`].
    pub(crate) fn needs_collection(&self) -> bool {
        #[cfg(test)]
        if self.collect_always.is_some() {
            return true;
        }
        self.live_bytes >= self.threshold
    }

    /// The live bytes the last collection kept.
    pub(super) fn kept(&self) -> usize {
        self.threshold - COLLECTION_FLOOR
    }

    /// The collection a safe point runs, if [`Heap::needs_collection`]: a
    /// full one once the bytes the last collection kept reach
    /// `full_threshold`, and a young one otherwise.
    pub(crate) fn due(&self) -> Option<Collection> {
        #[cfg(test)]
        if let Some(collection) = self.collect_always {
            return Some(collection);
        }
        if !self.needs_collection() {
            return None;
        }
        Some(if self.kept() >= self.full_threshold {
            Collection::Full
        } else {
            Collection::Young
        })
    }

    /// The collection an embedder idle between evaluations runs: a full one
    /// once the bytes young collections kept since the last full one reach
    /// [`COLLECTION_FLOOR`], a young one when anything was allocated since
    /// the last collection, and none otherwise. A pause hides a full
    /// collection, so this one comes well before a safe point's, and the
    /// floor stops a heap that keeps little from running one at every pause.
    pub(crate) fn idle_collection(&self) -> Option<Collection> {
        if self.kept().saturating_sub(self.full_kept) >= COLLECTION_FLOOR {
            Some(Collection::Full)
        } else if self.live_bytes > self.kept() {
            Some(Collection::Young)
        } else {
            None
        }
    }

    /// Every arena, for what a collection does alike to each. The pattern
    /// names every field, so a new field does not compile until it is
    /// listed here as an arena or bound to `_`.
    fn arenas(&mut self) -> [&mut dyn Sweep; 20] {
        let Self {
            owner: _,
            symbols: _,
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
            locations: _,
            roots: _,
            standard: _,
            host: _,
            equivalences: _,
            default_comparator: _,
            registered: _,
            equal_classes: _,
            spare: _,
            live_bytes: _,
            threshold: _,
            full_kept: _,
            full_threshold: _,
            #[cfg(test)]
                collect_always: _,
            #[cfg(test)]
                stats: _,
        } = self;
        [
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
        ]
    }

    /// Runs `collection` with the held roots and `objects` as roots. A young
    /// collection takes every old object as reached, and the objects a write
    /// to an old one stored and every location's value as roots too, so it
    /// frees only young objects nothing reaches and no location.
    pub(crate) fn collect_as(
        &mut self,
        collection: Collection,
        objects: impl IntoIterator<Item = HeapRef>,
    ) {
        let mut pending: Vec<HeapRef> = self
            .roots
            .borrow()
            .entries
            .iter()
            .flatten()
            .copied()
            .filter_map(HeapRef::of)
            .chain(self.standard.map(HeapRef::from))
            .chain(
                self.equivalences
                    .iter()
                    .flatten()
                    .chain(&self.default_comparator)
                    .chain(&self.registered)
                    .map(|&c| HeapRef::from(c)),
            )
            .chain(objects)
            .collect();
        // Every closure of a unit shares its constants, so they are walked
        // once per unit.
        let mut seen: FxHashSet<*const Unit> = FxHashSet::default();

        #[cfg(test)]
        {
            self.stats.mark_peak = pending.len();
        }
        match collection {
            Collection::Full => {
                for arena in self.arenas() {
                    arena.clear_marks();
                }
                self.locations.clear_marks();
            }
            Collection::Young => {
                for arena in self.arenas() {
                    arena.begin_young();
                }
                pending.extend(self.locations.values().filter_map(HeapRef::of));
                let mut written = Vec::new();
                for arena in self.arenas() {
                    arena.take_written(&mut written);
                }
                for object in written {
                    self.trace(object, Reach::Enter, collection, &mut pending, &mut seen);
                }
            }
        }
        while let Some(object) = pending.pop() {
            self.trace(object, Reach::Mark, collection, &mut pending, &mut seen);
            #[cfg(test)]
            {
                self.stats.mark_peak = self.stats.mark_peak.max(pending.len());
            }
        }

        let mut live_bytes = self.live_bytes;
        // The sweeps fill the spare storage while they change the arenas.
        let mut spare = mem::take(&mut self.spare);
        let pools = spare.pools();
        pools.reset();
        for arena in self.arenas() {
            match collection {
                Collection::Full => arena.sweep(&mut live_bytes, pools),
                Collection::Young => arena.sweep_young(&mut live_bytes, pools),
            }
        }
        pools.trim();
        self.spare = spare;
        self.live_bytes = live_bytes;
        self.threshold = live_bytes + COLLECTION_FLOOR;
        if let Collection::Full = collection {
            let slot_bytes = self.locations.slot_bytes()
                + self
                    .arenas()
                    .iter()
                    .map(|arena| arena.slot_bytes())
                    .sum::<usize>();
            let headroom = live_bytes
                .max(COLLECTION_FLOOR)
                .max(slot_bytes / SWEEP_SHARE);
            self.locations.sweep();
            for arena in self.arenas() {
                arena.release(headroom);
            }
            self.locations.release(headroom);
            self.full_kept = live_bytes;
            self.full_threshold = live_bytes + headroom;
        }
        #[cfg(test)]
        {
            self.stats.units_marked = seen.len();
            self.stats.collections += 1;
            self.stats.kept_peak = self.stats.kept_peak.max(self.live_bytes);
        }
    }

    /// Queues the objects `object` holds: when `reach` marks it, only if it
    /// was not reached yet, and when `reach` enters it, whatever its mark.
    /// A unit's locations are marked in a full collection, since a young
    /// one takes every location's value as a root.
    fn trace(
        &mut self,
        object: HeapRef,
        reach: Reach,
        collection: Collection,
        pending: &mut Vec<HeapRef>,
        seen: &mut FxHashSet<*const Unit>,
    ) {
        match object {
            HeapRef::Pair(slot) => {
                if let Some(pair) = self.pairs.reach(slot, reach) {
                    // The car goes on last, so it is traced first and
                    // walking a list's spine leaves no cars pending.
                    HeapRef::queue(pending, [pair.cdr, pair.car]);
                }
            }
            HeapRef::Vector(slot) => {
                if let Some(elements) = self.vectors.reach(slot, reach) {
                    pending.extend(elements.iter().copied().filter_map(HeapRef::of));
                }
            }
            HeapRef::String(slot) => {
                self.strings.reach(slot, reach);
            }
            HeapRef::Bytevector(slot) => {
                self.bytevectors.reach(slot, reach);
            }
            HeapRef::Native(slot) => {
                if let Some(native) = self.natives.reach(slot, reach) {
                    match native {
                        NativeCode::Record { procedure, .. } => {
                            self.record_types.mark(procedure.record_type.0);
                        }
                        NativeCode::Carried(Carried::Parameter { value, converter }) => {
                            pending.extend(
                                iter::once(*value).chain(*converter).filter_map(HeapRef::of),
                            );
                        }
                        NativeCode::Carried(Carried::Bound { bound, .. }) => {
                            pending.extend(HeapRef::of(*bound));
                        }
                        NativeCode::Carried(Carried::Defaulting(defaulting)) => {
                            pending.push(defaulting.parameter().into());
                        }
                        NativeCode::Carried(Carried::Binding { parameter, .. }) => {
                            pending.push((*parameter).into());
                        }
                        NativeCode::Carried(Carried::Load { environment, .. }) => {
                            pending.push((*environment).into());
                        }
                        NativeCode::Closed { closed, .. } => match **closed {
                            Closed::Environment(function) => {
                                pending.push(function.environment().into());
                            }
                            Closed::Nullary(_) | Closed::Unary(_) => {}
                        },
                        NativeCode::Function { .. }
                        | NativeCode::Carried(
                            Carried::Protocol { .. }
                            | Carried::Escape(_)
                            | Carried::Library { .. }
                            | Carried::Extended { .. },
                        ) => {}
                    }
                }
            }
            HeapRef::Closure(slot) => {
                if let Some(closure) = self.closures.reach(slot, reach) {
                    pending.extend(
                        closure
                            .captures
                            .iter()
                            .copied()
                            .filter_map(HeapRef::of_variable),
                    );
                    let unit = &closure.code.unit;
                    if seen.insert(Rc::as_ptr(unit)) {
                        let operators = unit.directs.iter().map(|direct| &direct.operator);
                        pending.extend(
                            unit.constants
                                .iter()
                                .chain(operators)
                                .copied()
                                .filter_map(HeapRef::of),
                        );
                        if let Collection::Full = collection {
                            mark_locations(
                                &mut self.locations,
                                unit.locations().iter().copied(),
                                pending,
                            );
                        }
                    }
                }
            }
            HeapRef::Record(slot) => {
                if let Some(record) = self.records.reach(slot, reach) {
                    self.record_types.mark(record.record_type.0);
                    pending.extend(record.fields.iter().copied().filter_map(HeapRef::of));
                }
            }
            HeapRef::RecordType(slot) => {
                self.record_types.reach(slot, reach);
            }
            HeapRef::ErrorObject(slot) => {
                if let Some(error_object) = self.error_objects.reach(slot, reach) {
                    pending.extend(HeapRef::of(error_object.message));
                    pending.extend(HeapRef::of(error_object.irritants));
                }
            }
            HeapRef::Promise(slot) => {
                if let Some(promise) = self.promises.reach(slot, reach) {
                    pending.push(promise.state.into());
                }
            }
            HeapRef::PromiseState(slot) => {
                if let Some(
                    PromiseState::Delay(value)
                    | PromiseState::DelayForce(value)
                    | PromiseState::Forced(value),
                ) = self.promise_states.reach(slot, reach)
                {
                    pending.extend(HeapRef::of(*value));
                }
            }
            HeapRef::Comparator(slot) => {
                if let Some(comparator) = self.comparators.reach(slot, reach) {
                    comparator.kind.trace(pending);
                }
            }
            HeapRef::Mapping(slot) => {
                if let Some(mapping) = self.mappings.reach(slot, reach) {
                    pending.push(mapping.comparator.into());
                    pending.extend(mapping.root.map(HeapRef::from));
                }
            }
            HeapRef::TreeNode(slot) => {
                if let Some(node) = self.tree_nodes.reach(slot, reach) {
                    HeapRef::queue(pending, [node.value, node.key]);
                    pending.extend(
                        [node.right, node.left]
                            .into_iter()
                            .flatten()
                            .map(HeapRef::from),
                    );
                }
            }
            HeapRef::Hashed(slot) => {
                if let Some(hashmap) = self.hashed.reach(slot, reach) {
                    pending.push(hashmap.comparator.into());
                    pending.extend(hashmap.root.map(HeapRef::from));
                }
            }
            HeapRef::TrieNode(slot) => {
                if let Some(node) = self.trie_nodes.reach(slot, reach) {
                    for child in &node.children {
                        match child {
                            Child::Single { entry, .. } => entry.trace(pending),
                            Child::Run { node, .. } | Child::Branch(node) => {
                                pending.push((*node).into());
                            }
                        }
                    }
                }
            }
            HeapRef::Environment(slot) => {
                if let Some(environment) = self.environments.reach(slot, reach) {
                    pending.extend(environment.exporters().iter().copied().map(HeapRef::from));
                    if let Collection::Full = collection {
                        mark_locations(&mut self.locations, environment.locations(), pending);
                    }
                }
            }
            HeapRef::Port(slot) => {
                self.ports.reach(slot, reach);
            }
            HeapRef::Opaque(slot) => {
                self.opaques.reach(slot, reach);
            }
            HeapRef::Box(slot) => {
                if let Some(&Some(value)) = self.boxes.reach(slot, reach) {
                    pending.extend(HeapRef::of(value));
                }
            }
        }
    }
}

/// Marks each of `slots` in `locations` and queues the value of each one marked
/// for the first time.
fn mark_locations(
    locations: &mut Locations,
    slots: impl IntoIterator<Item = GlobalSlot>,
    pending: &mut Vec<HeapRef>,
) {
    for slot in slots {
        pending.extend(locations.mark(slot).and_then(HeapRef::of));
    }
}

/// What a collection does alike to every arena, whatever its objects.
trait Sweep {
    /// Unmarks every slot, before a full collection marks.
    fn clear_marks(&mut self);

    /// Gives the slots filled past the last collection their age, before a
    /// young collection marks.
    fn begin_young(&mut self);

    /// Moves to `written` the old objects a write changed since the last
    /// collection, which are old and unwritten again.
    fn take_written(&mut self, written: &mut Vec<HeapRef>);

    /// Frees every occupied slot left unmarked, taking its bytes off
    /// `live_bytes` and handing its payload's storage to `spare`. The free
    /// list takes every free slot but those after the last live one, which
    /// [`Sweep::release`] releases.
    fn sweep(&mut self, live_bytes: &mut usize, spare: &mut Pools);

    /// As [`Sweep::sweep`], of the slots filled since the last collection
    /// alone.
    fn sweep_young(&mut self, live_bytes: &mut usize, spare: &mut Pools);

    /// The bytes of the slots, free ones included, which a sweep visits.
    fn slot_bytes(&self) -> usize;

    /// Releases the free slots after the last live one, and gives back the
    /// storage beyond the most of the decayed high-water mark of the slots
    /// and what those left and `headroom` more bytes of them need.
    fn release(&mut self, headroom: usize);
}

impl<T: Object> Sweep for Arena<T> {
    fn clear_marks(&mut self) {
        self.reclaim.clear_marks(self.slots.len());
    }

    fn begin_young(&mut self) {
        self.reclaim.begin_young(self.slots.len());
    }

    fn take_written(&mut self, written: &mut Vec<HeapRef>) {
        let owner = self.owner;
        written.extend(self.reclaim.take_written().into_iter().map(|index| {
            let Slot::Occupied(live) = &self.slots[index as usize] else {
                unreachable!("a written slot holds the object written");
            };
            T::REF(SlotRef {
                owner,
                index,
                generation: live.generation,
            })
        }));
    }

    fn sweep(&mut self, live_bytes: &mut usize, spare: &mut Pools) {
        self.reclaim
            .sweep(self.slots.iter_mut(), |slot| slot.free(live_bytes, spare));
    }

    fn sweep_young(&mut self, live_bytes: &mut usize, spare: &mut Pools) {
        self.reclaim
            .sweep_young(&mut self.slots, |slot| slot.free(live_bytes, spare));
    }

    fn slot_bytes(&self) -> usize {
        self.slots.len() * mem::size_of::<Slot<T>>()
    }

    fn release(&mut self, headroom: usize) {
        let kept = self.reclaim.release(mem::size_of::<Slot<T>>(), headroom);
        for slot in self.slots.drain(kept.slots..) {
            let Slot::Free { generation } = slot else {
                unreachable!("a slot after the last live one is free");
            };
            self.fresh_generation = self.fresh_generation.max(generation.wrapping_add(1));
        }
        give_back_spare(&mut self.slots, kept.room);
    }
}
