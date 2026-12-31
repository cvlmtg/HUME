//! The per-buffer, per-source entry store every decoration kind shares.

use super::*;

/// One decoration kind's per-source entries, for every buffer
/// (`FxHashMap<BufferId, Vec<(source, Vec<T>)>>`, kept sorted ascending by
/// `source`; see `set`). Written once, instantiated per kind; the type
/// system carries the per-kind payload differences. Generic over the source
/// key `K` (not just `String`) so `hume-editor`'s `lsp/diagnostics.rs`'s `DiagnosticsStore`
/// (keyed by `ServerId`, otherwise the exact same shape: per-buffer,
/// per-source, wholesale-replace, remap-through-a-`ChangeSet`) can wrap
/// this instead of hand-rolling the same write/remap logic a second time.
pub struct SourceStore<K, T> {
    by_buffer: FxHashMap<BufferId, Vec<(K, Vec<T>)>>,
}

impl<K, T> Default for SourceStore<K, T> {
    fn default() -> Self {
        Self {
            by_buffer: FxHashMap::default(),
        }
    }
}

impl<K, T> SourceStore<K, T> {
    /// Every source's entries for `bid`, grouped (not flattened): the
    /// primitive `for_buffer` and a per-source-structure caller
    /// both build on.
    pub fn groups_for_buffer(&self, bid: BufferId) -> impl Iterator<Item = (&K, &[T])> {
        self.by_buffer
            .get(&bid)
            .into_iter()
            .flat_map(|entry| entry.iter().map(|(k, v)| (k, v.as_slice())))
    }

    /// All entries for `bid`, across every source in ascending source-name
    /// order (see `set`), paired with their source. Signs need the source to
    /// look up its registered slot (`DecorationStores::sign_slot`), not for a
    /// tie-break; two signs from different sources never contend for the
    /// same slot, since each registered source owns its own. Virtual lines and extra highlights (the
    /// two kinds with no per-line collapse) rely on this ascending order
    /// directly, so two sources anchored to the same line render in a
    /// name-deterministic order rather than whichever call `set-*!` happened
    /// to land first this session; every other kind's caller discards it.
    pub fn for_buffer(&self, bid: BufferId) -> impl Iterator<Item = (&K, &T)> {
        self.groups_for_buffer(bid)
            .flat_map(|(k, entries)| entries.iter().map(move |e| (k, e)))
    }

    #[cfg(any(test, feature = "test-util"))]
    pub(super) fn entries_for<Q>(&self, source: &Q, bid: BufferId) -> &[T]
    where
        K: std::borrow::Borrow<Q>,
        Q: PartialEq + ?Sized,
    {
        self.by_buffer
            .get(&bid)
            .and_then(|entry| entry.iter().find(|(s, _)| s.borrow() == source))
            .map(|(_, v)| v.as_slice())
            .unwrap_or(&[])
    }

    /// Every source's entries for `bid`, mutably: the remap chokepoint's
    /// entry point: it rewrites positions in place per source, one batch
    /// call per source rather than per entry.
    fn sources_mut(&mut self, bid: BufferId) -> impl Iterator<Item = &mut Vec<T>> {
        self.by_buffer
            .get_mut(&bid)
            .into_iter()
            .flat_map(|entry| entry.iter_mut().map(|(_, v)| v))
    }

    /// Drops every entry for `bid`. Returns whether `bid` had an entry to
    /// drop.
    pub fn remove_buffer(&mut self, bid: BufferId) -> bool {
        self.by_buffer.remove(&bid).is_some()
    }

    pub(super) fn is_empty_for(&self, bid: BufferId) -> bool {
        !self
            .by_buffer
            .get(&bid)
            .is_some_and(|entry| entry.iter().any(|(_, v)| !v.is_empty()))
    }

    /// Drops `source`'s entries for `bid` alone; a buffer left with no
    /// source is forgotten. `false` when `source` had nothing for `bid`.
    pub fn remove_source_for_buffer<Q>(&mut self, source: &Q, bid: BufferId) -> bool
    where
        K: std::borrow::Borrow<Q>,
        Q: PartialEq + ?Sized,
    {
        let Some(entry) = self.by_buffer.get_mut(&bid) else {
            return false;
        };
        let before = entry.len();
        entry.retain(|(k, _)| k.borrow() != source);
        let removed = entry.len() != before;
        if entry.is_empty() {
            self.by_buffer.remove(&bid);
        }
        removed
    }

    /// Every buffer with at least one source registered, of any kind.
    pub fn buffers(&self) -> impl Iterator<Item = BufferId> + '_ {
        self.by_buffer.keys().copied()
    }
}

impl<K, T: Anchored> SourceStore<K, T> {
    /// Every source's entries for `bid` whose anchor falls in `range`,
    /// grouped (not flattened): the anchored counterpart to
    /// [`Self::groups_for_buffer`]. Grouped because
    /// [`DecorationStores::signs_in_range`] needs each source's *name* once
    /// per group (to resolve that source's registered slot), not once per
    /// entry.
    ///
    /// Each source's slice is anchor-sorted (`set`), so both bounds come
    /// from a binary search, so a caller filtering a viewport out of a
    /// buffer-wide store pays for the entries it keeps, not for every entry
    /// the servers published. Bounds both ends by the anchor, so a
    /// range-anchored kind whose span can start before `range` (extra
    /// highlights; `DiagnosticsStore::for_range_unsorted`, which prunes only
    /// the upper bound for exactly this reason) must not build on this.
    pub(in crate::decorations) fn groups_in_range(
        &self,
        bid: BufferId,
        range: ExclusiveRange<T::Anchor>,
    ) -> impl Iterator<Item = (&K, &[T])> {
        self.groups_for_buffer(bid).map(move |(source, es)| {
            let lo = es.partition_point(|e| e.anchor() < range.start);
            let hi = es.partition_point(|e| e.anchor() < range.end);
            (source, &es[lo..hi])
        })
    }
}

impl<K: Ord, T: Anchored> SourceStore<K, T> {
    /// Replaces `source`'s entries for `bid` wholesale, sorted by anchor (see
    /// `Anchored`'s doc). `slot` itself stays sorted ascending by `source`
    /// (a binary-search insert rather than find-or-push), so
    /// `for_buffer`'s iteration order is deterministic
    /// instead of "whichever source called `set` first this session".
    pub fn set(&mut self, source: K, bid: BufferId, mut entries: Vec<T>) {
        entries.sort_by_key(Anchored::anchor);
        *self.source_entries(source, bid) = entries;
    }

    /// Appends `entries` to `source`'s entries for `bid`, keeping them
    /// sorted by anchor.
    pub fn extend(&mut self, source: K, bid: BufferId, entries: Vec<T>) {
        let existing = self.source_entries(source, bid);
        existing.extend(entries);
        existing.sort_by_key(Anchored::anchor);
    }

    /// `source`'s entries for `bid`, inserted empty at its place in the
    /// ascending source order when absent.
    fn source_entries(&mut self, source: K, bid: BufferId) -> &mut Vec<T> {
        let slot = self.by_buffer.entry(bid).or_default();
        let idx = match slot.binary_search_by(|(s, _)| s.cmp(&source)) {
            Ok(idx) => idx,
            Err(idx) => {
                slot.insert(idx, (source, Vec::new()));
                idx
            }
        };
        &mut slot[idx].1
    }
}

impl<K: Ord, T: LineAnchored> SourceStore<K, T> {
    /// [`Self::set`] for a kind with one entry per line per source: of a
    /// source's entries on one line, the first it lists is kept. Remapping
    /// maps distinct lines to distinct lines, so the rule holds through
    /// edits.
    pub fn set_one_per_line(&mut self, source: K, bid: BufferId, mut entries: Vec<T>) {
        entries.sort_by_key(Anchored::anchor);
        entries.dedup_by_key(|e| e.anchor());
        self.set(source, bid, entries);
    }
}

impl<K, T> SourceStore<K, T> {
    /// Remaps every entry for `bid`, one pass per source through a fresh
    /// `new_cursor()`, handing `map_entry` each entry in anchor order to
    /// reposition in place; it returns `false` to drop the entry. Returns
    /// whether `bid` had any entry to remap, so callers can skip a
    /// dirty-tracking stamp bump when `bid` had nothing for this kind.
    fn remap_each<C>(
        &mut self,
        bid: BufferId,
        new_cursor: impl Fn() -> C,
        mut map_entry: impl FnMut(&mut C, &mut T) -> bool,
    ) -> bool {
        let mut touched = false;
        for entries in self.sources_mut(bid) {
            if entries.is_empty() {
                continue;
            }
            touched = true;
            let mut cursor = new_cursor();
            entries.retain_mut(|entry| map_entry(&mut cursor, entry));
        }
        touched
    }
}

impl<K> SourceStore<K, InlayHintEntry> {
    /// Remaps every inlay hint for `bid` through `cs`. A hint sticks to the
    /// char it annotates rather than swallowing newly typed text
    /// (`Assoc::Before`), and a hint whose char a deletion consumed is
    /// dropped (the policy `remap_ranges` applies to a range a deletion
    /// collapses) instead of reappearing at the deletion point.
    pub(super) fn remap_points(&mut self, bid: BufferId, cs: &ChangeSet) -> bool {
        self.remap_each(
            bid,
            || PosMapCursor::new(cs.ops()),
            |cursor, hint| {
                let mapped = cursor.map_anchor(hint.pos, Assoc::Before);
                hint.pos = mapped.pos;
                !mapped.anchor_deleted
            },
        )
    }
}

impl<K, T: LineAnchored> SourceStore<K, T> {
    /// Remaps every line-anchored entry for `bid` through `change`. A line is
    /// its `\n`: each content line owns one, so an entry follows
    /// its line's break and is dropped only when a deletion consumes it.
    /// Any edit inside the line keeps the entry; joining a line with the
    /// next drops this line's entries and keeps the next one's, on the
    /// joined line. Text inserted at the break stays after it, so typing at
    /// the line's end or opening a line below leaves the entry on its line.
    pub(super) fn remap_lines(&mut self, bid: BufferId, change: &TextChange) -> bool {
        self.remap_each(
            bid,
            || change.line_cursor(),
            |cursor, entry| match cursor.map_line(entry.anchor()) {
                Some(line) => {
                    entry.set_line(line);
                    true
                }
                None => false,
            },
        )
    }
}

impl<K, T: RangeAnchored> SourceStore<K, T> {
    /// Remaps every range-anchored entry for `bid` through `cs`, dropping any
    /// range a covering deletion collapsed to zero width. Returns whether
    /// `bid` had any entry to remap, same as `remap_points`. Both
    /// range-anchored stores use it: `ExtraHighlightEntry` here and
    /// `StoredDiag` in `hume-editor`'s diagnostics store.
    pub fn remap_ranges(&mut self, bid: BufferId, cs: &ChangeSet) -> bool {
        let mut touched = false;
        for spans in self.sources_mut(bid) {
            if spans.is_empty() {
                continue;
            }
            touched = true;
            let mut ranges: Vec<ExclusiveRange<CharOffset>> = spans
                .iter()
                .map(|s| ExclusiveRange::new(s.anchor(), s.end()))
                .collect();
            cs.map_ranges(&mut ranges);
            debug_assert!(
                ranges.windows(2).all(|w| w[0].start <= w[1].start),
                "map_ranges must preserve sort order"
            );
            let mut idx = 0;
            spans.retain_mut(|s| {
                let range = ranges[idx];
                idx += 1;
                if range.end <= range.start {
                    false // collapsed by a covering deletion: drop
                } else {
                    s.set_range(range);
                    true
                }
            });
        }
        touched
    }
}

impl<K> SourceStore<K, ConcealEntry> {
    /// Remaps every conceal for `bid` through `change`. Not a
    /// [`RangeAnchored`] kind: the two spans map through different rules.
    ///
    /// A `Hidden` span maps as a range (`ChangeSet::map_ranges`, the rule
    /// `remap_ranges` applies to extra highlights), so text typed at either
    /// edge lands outside it; it is dropped when its range collapses or the
    /// edit left it across a line break ([`ConcealEntry::within_line`]). An
    /// `Inserted` point stays before the char it was drawn before
    /// (`Assoc::Before`, the inlay-hint rule) and is kept even when a deletion
    /// consumed that char. A `reveal` span maps as a range and becomes `None`
    /// when it collapses. Returns whether `bid` had any entry to remap, same
    /// as `remap_points`.
    pub(super) fn remap_conceals(&mut self, bid: BufferId, change: &TextChange) -> bool {
        let cs = change.changes();
        let mut touched = false;
        for entries in self.sources_mut(bid) {
            if entries.is_empty() {
                continue;
            }
            touched = true;

            let mut hidden: Vec<ExclusiveRange<CharOffset>> = entries
                .iter_mut()
                .filter_map(|e| e.hidden_chars_mut().map(|chars| *chars))
                .collect();
            cs.map_ranges(&mut hidden);
            for (chars, range) in entries
                .iter_mut()
                .filter_map(|e| e.hidden_chars_mut())
                .zip(hidden)
            {
                *chars = range;
            }

            // Reveal spans are not sorted along the entries, so they map in
            // their own start order.
            let mut reveals: Vec<(usize, ExclusiveRange<CharOffset>)> = entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.reveal.map(|r| (i, r)))
                .collect();
            reveals.sort_by_key(|&(_, r)| r.start);
            let mut spans: Vec<ExclusiveRange<CharOffset>> =
                reveals.iter().map(|&(_, r)| r).collect();
            cs.map_ranges(&mut spans);
            for (&(i, _), span) in reveals.iter().zip(spans) {
                entries[i].reveal = (!span.is_empty()).then_some(span);
            }

            let mut points = PosMapCursor::new(cs.ops());
            entries.retain_mut(|entry| match entry.span {
                ConcealEntrySpan::Hidden { chars, .. } => {
                    !chars.is_empty() && entry.within_line(change.after())
                }
                ConcealEntrySpan::Inserted { ref mut at, .. } => {
                    *at = points.map(*at, Assoc::Before);
                    true
                }
            });
            // A `Hidden` start maps past text typed at it where an
            // `Inserted` at the same offset stays before it.
            entries.sort_by_key(Anchored::anchor);
        }
        touched
    }
}
