//! The Insert-mode completion session: [`BufferSession`]. Every text change
//! on its buffer is carried into it by `PositionStores` ([`BufferSession::carry`]);
//! what a change means for the open menu is decided by
//! [`BufferSession::reconcile`] against the live text and cursor, unlike
//! [`super::MinibufSession`], which dismisses on any key but Tab.

use std::ops::Range;

use hume_core::{AnswerEnd, HostToken};
use hume_editing::changeset::{Assoc, ChangeSet, PosMapCursor};
use hume_editing::edit::TextChange;
use hume_editing::text::{BufferText, TextVersion};
use hume_editing::tracked::Tracked;
use hume_editing::word::{CharClass, WordChars};
use hume_rope::cluster::ClusterStart;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_scripting::ScriptCall;

use super::super::item::CompletionItem;
use super::super::registry::{BufferSourceId, SourceRegistry};
use super::slots::{Invocation, ItemKey, SlotSet, TokenFilter, sort_text};
use crate::editor::lsp::edits;

/// The coordinate system one invocation's answer was computed in: the rope
/// at invoke time (an O(1) clone, since ropey is structurally shared) and every
/// change carried since, composed. A server's wire `textEdit` range is
/// computed against the document as it stood at the *request*, which is
/// this snapshot; `accept` decodes against `rope` and maps forward through
/// `cs_since` rather than approximating drift as a scalar shift.
pub(super) struct DocSnapshot {
    pub(super) rope: ropey::Rope,
    pub(super) cs_since: ChangeSet,
}

/// Where a `Buffer` invocation's token starts, in live coordinates, and what
/// it read when the source was asked. The live token ends at the cursor.
pub(in crate::editor) struct BufferSpan {
    pub(super) doc: DocSnapshot,
    /// Fixed at invoke time by the source's token class and mapped
    /// `Assoc::Before` through every carried change (text inserted exactly
    /// at the start belongs to the token).
    pub(super) start: CharOffset,
    /// The character before `start` was deleted by a carried change: the
    /// edit reached past the token, so the answer no longer applies.
    crossed: bool,
    /// The token the source was asked about: the answer is for it and for
    /// what extends it.
    asked: String,
    /// The distinct edit-range starts of this answer's items, ascending and
    /// carried like `start`; an item's `token_group` indexes it. The server
    /// says where an item's token starts, which need not be where the
    /// source's own token rule puts `start`.
    starts: Vec<CharOffset>,
}

impl BufferSpan {
    /// Groups `items` by the start of their own edit range: decodes each
    /// against the request-time snapshot, then maps the distinct starts
    /// through the changes carried since the request, so they are live like
    /// `start`. An item whose range cannot be decoded keeps no group and is
    /// filtered against `start`; accepting it reports the problem.
    fn assign_token_groups(&mut self, items: &mut [CompletionItem], may_resolve: bool) {
        let BufferSpan { doc, starts, .. } = self;
        let item_starts: Vec<Option<CharOffset>> = items
            .iter()
            .map(|item| {
                let te = item.text_edit.as_ref()?;
                let encoding = item.wire_encoding(may_resolve, "").ok()?;
                let range = hume_lsp::position::from_lsp_range(&te.range);
                Some(
                    edits::edit_range_to_chars(&doc.rope, range, encoding)
                        .ok()?
                        .start,
                )
            })
            .collect();
        let mut distinct: Vec<CharOffset> = item_starts.iter().flatten().copied().collect();
        distinct.sort_unstable();
        distinct.dedup();
        for (item, start) in items.iter_mut().zip(&item_starts) {
            item.token_group = start
                .and_then(|s| distinct.binary_search(&s).ok())
                .map(|g| g as u32);
        }
        doc.cs_since.map_positions(&mut distinct, Assoc::Before);
        *starts = distinct;
    }
}

impl Invocation<BufferSpan> {
    /// A `Buffer`-target invocation whose token is `start..head`.
    pub(in crate::editor) fn buffer(
        text: &BufferText,
        start: CharOffset,
        head: CharOffset,
    ) -> Self {
        let rope = text.rope().clone();
        let cs_since = ChangeSet::identity(rope.len_chars());
        Self::new(BufferSpan {
            doc: DocSnapshot { rope, cs_since },
            start,
            crossed: false,
            asked: token_text(text, start, head),
            starts: Vec::new(),
        })
    }

    /// The token the source is asked about, handed to a script source as its
    /// `prefix` argument.
    pub(in crate::editor) fn prefix(&self) -> &str {
        &self.span.asked
    }

    /// Composes `cs` into this invocation's snapshot and maps its token
    /// start. Makes no decision about what the change means; see
    /// [`BufferSession::reconcile`].
    fn carry(&mut self, cs: &ChangeSet) {
        let BufferSpan {
            doc,
            start,
            crossed,
            starts,
            ..
        } = &mut self.span;
        // One cursor over the non-decreasing `[start-1, start]`:
        // `anchor_deleted` on `start-1` answers "was the token's start
        // character itself deleted?" (a Backspace at the token's own
        // start) directly, rather than inferring it from two positions
        // mapping to the same spot.
        let mut cursor = PosMapCursor::new(cs.ops());
        if *start > CharOffset::new(0)
            && cursor
                .map_anchor(start.retreat(1), Assoc::Before)
                .anchor_deleted
        {
            *crossed = true;
        }
        *start = cursor.map_anchor(*start, Assoc::Before).pos;
        cs.map_positions(starts, Assoc::Before);
        // `compose` takes `self` by value; swap the accumulated changeset
        // out (rather than cloning its whole op list, including every
        // typed-text `Insert` op, just to feed it in) and compose in place.
        let prev = std::mem::replace(&mut doc.cs_since, ChangeSet::identity(0));
        doc.cs_since = prev.compose(cs.clone());
    }

    /// Whether the token `start..head` is still the one this invocation
    /// answered for: not crossed, the cursor still at or past its start, and
    /// every character between them in the source's token class.
    fn holds(&self, text: &BufferText, head: CharOffset, chars: WordChars<'_>) -> bool {
        let BufferSpan { start, crossed, .. } = &self.span;
        !*crossed
            && *start <= head
            && text
                .slice(ExclusiveRange::new(*start, head))
                .chars()
                .all(|c| chars.classify(c) == CharClass::Word)
    }

    /// Whether the token `start..head` is the one the source was asked about
    /// or extends it, so a whole answer holds what matches it.
    fn covers(&self, text: &BufferText, head: CharOffset) -> bool {
        let BufferSpan { start, asked, .. } = &self.span;
        *start <= head
            && text
                .slice(ExclusiveRange::new(*start, head))
                .get_slice(..asked.chars().count())
                .is_some_and(|token| token == asked.as_str())
    }
}

/// The document a `Buffer` session's tokens are read against when ranking
/// the live text and the primary cursor's head.
pub(in crate::editor) struct LiveDoc<'a> {
    pub(in crate::editor) text: &'a BufferText,
    pub(in crate::editor) head: CharOffset,
}

/// What [`BufferSession::reconcile`] found.
pub(in crate::editor) enum Reconciled {
    /// The session cannot survive: its text was replaced or its buffer closed.
    Dismiss,
    /// The text and cursor are the ones the session last saw and no answer
    /// was dropped.
    Unchanged,
    /// The text or cursor moved, or an answer was dropped, so the ranking is
    /// stale. `text_changed` also asks for the sources that want a fresh
    /// call ([`BufferSession::sources_to_reinvoke`]) to be called again.
    Changed { text_changed: bool },
}

/// The Insert-mode completion session: one per open menu, on the buffer
/// and pane of the Insert session under it
/// (`InputStack::completion_owner`).
pub(in crate::editor) struct BufferSession {
    /// Text version and primary head as of the last [`Self::reconcile`]:
    /// `accept` rejects if the buffer changed since.
    pub(super) version: TextVersion,
    head: CharOffset,
    /// The buffer's text was replaced with no change to carry, or the buffer
    /// closed ([`Self::forget`]): no position in the session means anything
    /// now.
    replaced: bool,
    /// Whether an explicit `Trigger::Explicit` (Ctrl-Space) has touched
    /// this session, as opposed to only ever a trigger char. Gates the
    /// settle-time "no completions" report (`orchestrate.rs`'s
    /// `contribute`): silent for a session the user never explicitly asked
    /// anything of, reported once they did and got nothing. `false` at
    /// open; [`Self::mark_explicit_trigger`] sets it, never unset.
    explicit: bool,
    /// The leftmost live token start among the slots [`Self::rank`] just
    /// gave at least one ranked candidate, folded into that same per-slot
    /// pass rather than recomputed by a second walk over the ranked list on
    /// every render frame, snapped to the cluster holding it. `None` with
    /// nothing ranked; reads as absent once the text moves past the ranking.
    menu_anchor: Option<Tracked<ClusterStart>>,
    /// `(slot, item)` pairs a lower-priority slot's plain item (see
    /// [`CompletionItem::is_plain`]) is hidden because a strictly-higher-
    /// priority slot already shows an item with the same `filter_text`,
    /// rebuilt by [`Self::recompute_dedup`] only when the shown item *set*
    /// changes (an answer lands, a slot is dropped), not every keystroke;
    /// [`Self::rank`] only ever reads it.
    dedup_hidden: rustc_hash::FxHashSet<(u32, u32)>,
    /// `(score, priority, slot, item)` for every candidate [`Self::rank`]
    /// keeps, sorted into the ranked list's order. Retained across calls so
    /// per-keystroke filtering doesn't allocate a fresh `Vec` every time.
    /// `priority` is `BufferSourceEntry`'s own `i64`, not narrowed: it is
    /// sorted, never used as a lookup key.
    scored: Vec<(u32, i64, u32, u32)>,
    /// The selected item [`Self::doc_request`] last considered. It is not
    /// considered again until the selection leaves it: a request that failed
    /// or never called back is retried on the next visit, not on every
    /// settle.
    doc_asked: Option<ItemKey>,
    core: SlotSet<BufferSourceId, BufferSpan>,
}

/// A `completionItem/resolve` to send for the selected item's documentation.
pub(in crate::editor) struct DocRequest {
    pub(in crate::editor) key: ItemKey,
    /// The text the request is sent against.
    pub(in crate::editor) version: TextVersion,
    pub(in crate::editor) server: hume_lsp::backend::ServerId,
    pub(in crate::editor) params: serde_json::Value,
}

impl BufferSession {
    /// A session opened with the primary cursor at `head` in the text at
    /// `version`.
    pub(in crate::editor) fn open(version: TextVersion, head: CharOffset) -> Self {
        Self {
            version,
            head,
            replaced: false,
            explicit: false,
            menu_anchor: None,
            dedup_hidden: rustc_hash::FxHashSet::default(),
            scored: Vec::new(),
            doc_asked: None,
            core: SlotSet::new(),
        }
    }

    /// Whether an explicit `Trigger::Explicit` (Ctrl-Space) has touched
    /// this session; see [`Self::explicit`]'s doc.
    pub(in crate::editor) fn is_explicit(&self) -> bool {
        self.explicit
    }

    /// Records that an explicit trigger touched this session. Called by
    /// `trigger_buffer_completion` on both the fresh-open and the
    /// reused-session path, so a session a trigger char opened still
    /// reports once the user follows up with Ctrl-Space.
    pub(in crate::editor) fn mark_explicit_trigger(&mut self) {
        self.explicit = true;
    }

    // ── Sources in and out ───────────────────────────────────────────────────

    /// Records a fresh call of a source, superseding any still in flight
    /// for it.
    pub(in crate::editor) fn invoke(
        &mut self,
        source: BufferSourceId,
        invocation: Invocation<BufferSpan>,
    ) -> HostToken {
        self.core.invoke(source, invocation)
    }

    /// Lands an answer, or part of one (`end`), for invocation `id`,
    /// grouping its items by their own edit-range start. Then, if it
    /// landed, rebuilds [`Self::dedup_hidden`] against the item set as it
    /// now stands. A part's ranges decode against the document as the
    /// invocation saw it, like a whole answer's.
    pub(in crate::editor) fn contribute(
        &mut self,
        sources: &SourceRegistry,
        id: HostToken,
        items: Vec<CompletionItem>,
        incomplete: bool,
        end: AnswerEnd,
    ) -> bool {
        let landed = self
            .core
            .contribute(id, items, incomplete, end, |source, span, items| {
                let may_resolve = sources.buffer_get(source).resolve;
                span.assign_token_groups(items, may_resolve);
            });
        if landed {
            self.recompute_dedup(sources);
        }
        landed
    }

    /// Whether an answer to invocation `id` would land in this session.
    pub(in crate::editor) fn awaits(&self, id: HostToken) -> bool {
        self.core.source_of(id).is_some()
    }

    /// Whether any slot still awaits an answer. Test-only: production reads
    /// [`Self::is_spent`] instead, which already folds this in.
    #[cfg(test)]
    pub(in crate::editor) fn is_pending(&self) -> bool {
        self.core.is_pending()
    }

    /// Whether any source has answered with at least one item: a session
    /// can be `!is_pending()` yet still have nothing to show. Test-only:
    /// production reads [`Self::is_spent`] instead, which already folds
    /// this in.
    #[cfg(test)]
    pub(super) fn has_live_sources(&self) -> bool {
        self.core.is_live()
    }

    /// Whether the session has nothing left to show and nothing on its way
    /// (every source answered empty, or the cursor typed out of every
    /// token).
    pub(in crate::editor) fn is_spent(&self) -> bool {
        self.core.is_spent()
    }

    /// Ends request `id`, whose source call raised or was dropped unrun,
    /// so nothing will answer it further: a call in flight is dropped, a
    /// streaming answer closes at the part shown. `false` when this session
    /// owes no answer to `id`. A source that is merely slow is asked again
    /// by the next edit or trigger.
    pub(in crate::editor) fn end_request(&mut self, id: HostToken) -> bool {
        self.core.end_request(id)
    }

    /// The `#:cancel` calls for every request that ended without its
    /// answer since the last call: superseded by a newer call of its
    /// source, left by the cursor, or ended by [`Self::end_request`].
    pub(in crate::editor) fn take_cancels(&mut self, sources: &SourceRegistry) -> Vec<ScriptCall> {
        self.core.take_cancels(sources)
    }

    /// The sources to call again after an edit that left the primary cursor
    /// at `head` of `text`: those that flagged their latest answer
    /// `isIncomplete`, those whose answer is for a token the live one does
    /// not extend, and those still pending (their in-flight call saw an
    /// older document, so it is superseded rather than waited for).
    pub(in crate::editor) fn sources_to_reinvoke(
        &self,
        text: &BufferText,
        head: CharOffset,
    ) -> Vec<BufferSourceId> {
        self.core
            .sources_to_reinvoke(|inv| inv.incomplete() || !inv.covers(text, head))
    }

    // ── Edits ────────────────────────────────────────────────────────────────

    /// Carries every invocation's snapshot and token start through
    /// `change`, a change to this session's buffer: every keystroke, not
    /// just ones at the primary cursor (a keystroke at a cursor *before* the
    /// primary shifts every token). Called by `PositionStores::carry` for
    /// every text change to the buffer, so no edit path can skip it.
    pub(in crate::editor) fn carry(&mut self, change: &TextChange<'_>) {
        if self.replaced {
            return;
        }
        let cs = change.changes();
        for slot in self.core.slots_mut() {
            for inv in [&mut slot.inflight, &mut slot.shown].into_iter().flatten() {
                inv.carry(cs);
            }
        }
    }

    /// Marks the session dead: its buffer's text was replaced with no change
    /// to carry the session's positions through, or the buffer closed.
    pub(in crate::editor) fn forget(&mut self) {
        self.replaced = true;
    }

    /// Decides what the buffer's current `text` and primary `head` mean for
    /// the open menu, drops the answer of any slot whose token they have
    /// left, and records the state it saw. Idempotent: the same state
    /// reconciled twice reports [`Reconciled::Unchanged`] the second time.
    /// `word_chars` is this buffer's; each slot extends it with its own
    /// source's token chars.
    pub(in crate::editor) fn reconcile(
        &mut self,
        sources: &SourceRegistry,
        text: &BufferText,
        head: CharOffset,
        word_chars: &str,
    ) -> Reconciled {
        if self.replaced {
            return Reconciled::Dismiss;
        }
        let text_changed = text.version() != self.version;
        let moved = text_changed || head != self.head;
        // Whether any slot's `shown` answer was actually dropped below:
        // the one thing that can change which items dedup compares against,
        // so `recompute_dedup` runs only then.
        let dropped = self.core.drop_shown_where(|source, inv| {
            let token_chars = sources.buffer_get(source).token_chars.over(word_chars);
            !inv.holds(text, head, WordChars::new(&token_chars))
        });
        if dropped {
            self.recompute_dedup(sources);
        }
        self.version = text.version();
        self.head = head;
        if moved || dropped {
            Reconciled::Changed { text_changed }
        } else {
            Reconciled::Unchanged
        }
    }

    /// Rebuilds [`Self::dedup_hidden`] from the current shown items: a
    /// plain item ([`CompletionItem::is_plain`]) is hidden when a strictly-
    /// higher-priority slot's shown answer has an item with the same
    /// `filter_text`. An item carrying edits is never hidden: accepting it
    /// does something a duplicate-*looking* plain item from another source
    /// wouldn't, so it stays regardless of what else duplicates its label.
    /// Priority is a static, per-source fact, so this only ever needs to
    /// run when the shown item *set* changes ([`Self::contribute`] landing
    /// an answer, [`Self::reconcile`] dropping a slot), not on every
    /// keystroke, unlike scoring itself.
    fn recompute_dedup(&mut self, sources: &SourceRegistry) {
        self.dedup_hidden.clear();
        let slots = self.core.slots_mut();
        // The highest priority among every shown item (plain or not, any
        // slot) carrying a given `filter_text`: O(total items), not the
        // O(items²) an all-pairs scan across slots costs (a 20k-word
        // buffer-words slot against a 1k-item LSP slot is ~20M string
        // compares per landed answer with the naive version). A slot's own
        // priority never exceeds its own contribution to this map, so
        // below, a strict `>` against it already excludes comparing a slot
        // against itself; no separate index check needed.
        let mut max_priority: rustc_hash::FxHashMap<&str, i64> = rustc_hash::FxHashMap::default();
        for slot in slots.iter() {
            let Some(inv) = &slot.shown else { continue };
            let priority = sources.buffer_get(slot.source).priority;
            for item in inv.items() {
                max_priority
                    .entry(item.filter_text.as_str())
                    .and_modify(|p| *p = (*p).max(priority))
                    .or_insert(priority);
            }
        }
        for (s, slot) in slots.iter().enumerate() {
            let Some(inv) = &slot.shown else { continue };
            let priority = sources.buffer_get(slot.source).priority;
            for (i, item) in inv.items().iter().enumerate() {
                if !item.is_plain() {
                    continue;
                }
                let outranked = max_priority
                    .get(item.filter_text.as_str())
                    .is_some_and(|&p| p > priority);
                if outranked {
                    self.dedup_hidden.insert((s as u32, i as u32));
                }
            }
        }
    }

    // ── Ranking ──────────────────────────────────────────────────────────────

    /// Re-scores every shown item against its own slot's live token text
    /// (`live[start..head]`), with its source's `MatchKind`, dropping any
    /// item that's a no-op against that text first
    /// (`CompletionItem::is_noop_for`) regardless of `MatchKind`, and any
    /// item [`Self::dedup_hidden`] marks as a lower-priority duplicate.
    /// `live` is `None` when the session's buffer isn't focused in any pane
    /// (`rerank_open_session`): nothing scores, the ranked list empties, and
    /// `menu_anchor` becomes `None`, same as if every slot's token had
    /// fallen out of range.
    ///
    /// Rank key: score descending, then source priority descending (a
    /// tiebreaker only, match quality stays king, applied before sortText
    /// so a higher-priority source's item wins a tie regardless of how its
    /// label sorts; direction matches `register_sign_source`'s own
    /// `(priority desc, name asc)`), then sortText ascending (the server's
    /// own ordering hint, the *only* signal left on an empty filter: nucleo
    /// scores every haystack `0` for an empty pattern), skipped for a
    /// `Delegated` slot, which contributes no distinguishing sortText
    /// regardless of what its own items' `sort_text` field holds; then slot
    /// and item index (sortText is very often duplicated across a server's
    /// items).
    pub(in crate::editor) fn rank(&mut self, sources: &SourceRegistry, live: Option<LiveDoc<'_>>) {
        let Self {
            dedup_hidden,
            scored,
            core,
            ..
        } = self;
        let mut anchor: Option<CharOffset> = None;
        core.rerank(|slots, matcher, ranked| {
            scored.clear();
            let Some(doc) = live.as_ref() else {
                return;
            };
            // An answer that landed since the last reconcile may start
            // after the cursor; its items are skipped rather than sliced
            // until the next reconcile drops it.
            let token = |start: CharOffset| {
                (start <= doc.head).then(|| (token_text(doc.text, start, doc.head), start))
            };
            for (s, slot) in slots.iter().enumerate() {
                let Some(inv) = &slot.shown else { continue };
                let entry = sources.buffer_get(slot.source);
                // Index 0 is the token of an item with no `token_group`;
                // group `g` is at `g + 1`. `None` skips that token's items.
                let texts: Vec<_> = std::iter::once(inv.span.start)
                    .chain(inv.span.starts.iter().copied())
                    .map(&token)
                    .collect();
                let filters: Vec<_> = texts
                    .iter()
                    .map(|t| {
                        let (text, start) = t.as_ref()?;
                        Some((TokenFilter::new(matcher, text), *start))
                    })
                    .collect();
                for (i, item) in inv.items().iter().enumerate() {
                    let group = item.token_group.map_or(0, |g| g as usize + 1);
                    let Some(Some((filter, start))) = filters.get(group) else {
                        continue;
                    };
                    if item.is_noop_for(filter.text())
                        || dedup_hidden.contains(&(s as u32, i as u32))
                    {
                        continue;
                    }
                    if let Some(score) = filter.score(matcher, entry.match_kind, item) {
                        scored.push((score, entry.priority, s as u32, i as u32));
                        anchor = Some(anchor.map_or(*start, |cur| cur.min(*start)));
                    }
                }
            }
            let sort_key_of = |s: u32, i: u32| -> &str {
                let slot = &slots[s as usize];
                sort_text(
                    sources.buffer_get(slot.source).match_kind,
                    slot.item(i as usize),
                )
            };
            scored.sort_unstable_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| b.1.cmp(&a.1))
                    .then_with(|| sort_key_of(a.2, a.3).cmp(sort_key_of(b.2, b.3)))
                    .then((a.2, a.3).cmp(&(b.2, b.3)))
            });
            ranked.extend(scored.iter().map(|&(_, _, s, i)| (s, i)));
        });
        self.menu_anchor = anchor
            .zip(live)
            .map(|(start, doc)| Tracked::new(doc.text.snap(start), doc.text));
    }

    // ── Reads ────────────────────────────────────────────────────────────────

    pub(in crate::editor) fn len(&self) -> usize {
        self.core.len()
    }

    pub(in crate::editor) fn is_empty(&self) -> bool {
        self.core.is_empty()
    }

    pub(super) fn ranked(
        &self,
        idx: usize,
    ) -> Option<(BufferSourceId, &Invocation<BufferSpan>, &CompletionItem)> {
        self.core.ranked(idx)
    }

    /// Where the menu anchors: the leftmost live token start among the
    /// sources with a ranked candidate. Stable while cycling; moves only
    /// when ranking changes which sources contribute. `None` with nothing
    /// ranked. Computed once per [`Self::rank`] call, not per call to this
    /// accessor: both this and the per-frame render path need it. `None`
    /// too when `text`, the buffer's current text, is not the one the
    /// ranking read.
    pub(in crate::editor) fn menu_anchor(&self, text: &BufferText) -> Option<ClusterStart> {
        self.menu_anchor.as_ref()?.get(text).copied()
    }

    pub(in crate::editor) fn selected(&self) -> usize {
        self.core.selected()
    }

    pub(in crate::editor) fn step_selection(&mut self, forward: bool) -> bool {
        self.core.step_selection(forward)
    }

    pub(in crate::editor) fn selected_keyed(&self) -> Option<(ItemKey, &CompletionItem)> {
        self.core
            .keyed(self.core.selected())
            .map(|(_, key, item)| (key, item))
    }

    /// The resolve that would fetch the selected item's documentation, and
    /// marks the item considered. `None` when it was considered since it was
    /// selected, its docs are known, its source did not declare `#:resolve`,
    /// or it has no server item to resolve.
    pub(in crate::editor) fn doc_request(
        &mut self,
        sources: &SourceRegistry,
    ) -> Option<DocRequest> {
        let (source, key, item) = self.core.keyed(self.core.selected())?;
        if self.doc_asked == Some(key) {
            return None;
        }
        self.doc_asked = Some(key);
        if item.docs_known() || !sources.buffer_get(source).resolve {
            return None;
        }
        let (server, raw) = item.resolve_target()?;
        let params = raw.value().clone();
        Some(DocRequest {
            key,
            version: self.version,
            server,
            params,
        })
    }

    /// Records the server's reply to the [`DocRequest`] for `key`, sent
    /// against the text at `version`. A reply for an item off the menu
    /// is dropped.
    pub(in crate::editor) fn finish_doc_request(
        &mut self,
        key: ItemKey,
        version: TextVersion,
        reply: serde_json::Value,
    ) {
        if let Some(item) = self.core.item_mut(key) {
            item.apply_resolved(reply, version);
        }
    }

    pub(in crate::editor) fn top(
        &self,
        n: usize,
        sources: &SourceRegistry,
    ) -> Vec<hume_scripting::host::RankedCompletion> {
        self.core.top(n, sources)
    }

    /// Row content for the candidates at `range` in ranked order: the only
    /// way rows leave this session, and `range` is `menu_window`'s own
    /// window (`hume_ui::menu`), so a frame formats at most `MAX_MENU_ROWS`
    /// rows and never the whole ranked list. `with_detail` as
    /// [`CompletionItem::menu_row`] takes it.
    pub(in crate::editor) fn rows_in(
        &self,
        range: Range<usize>,
        with_detail: bool,
    ) -> Vec<hume_ui::menu::MenuRow> {
        self.core.rows_in(range, with_detail)
    }
}

/// `text[start..head]`: the token text a `Buffer` invocation is minted with,
/// and the live one [`BufferSession::rank`] scores against. Callers have
/// `start <= head`.
fn token_text(text: &BufferText, start: CharOffset, head: CharOffset) -> String {
    text.slice(ExclusiveRange::new(start, head)).to_string()
}

impl super::EndingSession for BufferSession {
    fn end_requests(&mut self, sources: &SourceRegistry) -> Vec<ScriptCall> {
        self.core.end_requests(sources)
    }
}
