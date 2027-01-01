//! The bookkeeping shared by both completion targets: one participating
//! source's slot ([`SourceSlot`]), the current ranked list, the fuzzy
//! matcher, and the menu's selected row, bundled as [`SlotSet`], generic
//! over a target's own id type (`BufferSourceId`/`MinibufSourceId`) and
//! span shape (`BufferSpan`/`MinibufSpan`). [`super::BufferSession`]/
//! [`super::MinibufSession`] each hold one and rank it by their own rules
//! through [`SlotSet::rerank`]; [`TokenFilter`] is the matching they share.

use hume_scripting::{ScriptCall, ScriptValue};

use super::super::item::CompletionItem;
use super::super::registry::{BufferSourceId, MinibufBody, MinibufSourceId, SourceRegistry};
use crate::editor::fuzzy::{FuzzyMatcher, FuzzyPattern, FuzzyProfile};
use hume_core::{AnswerEnd, HostToken, MatchKind};

enum InvocationState {
    Pending,
    Shown {
        /// This part's own id, fresh for each answer or part that lands,
        /// so an [`ItemKey`] from a replaced part names nothing.
        answer: HostToken,
        items: Vec<CompletionItem>,
        incomplete: bool,
        /// Whether more of the answer may land: a `Final` answer closes its
        /// request.
        end: AnswerEnd,
    },
}

/// One call of one source for one trigger: the id the source answers to,
/// the span it was asked about, and its answer once it has one. Minted by
/// `orchestrate.rs` against the live document, stored in a [`SourceSlot`].
/// Generic over the span shape (`BufferSpan`/`MinibufSpan`): each session
/// type's own `SlotSet` fixes it to that target's own shape, so there is no
/// runtime tag to mismatch. `id`/`state` are this module's own; a target's
/// own `impl Invocation<ItsSpan>` (in `buffer.rs`/`minibuf.rs`) adds the
/// constructor and span-specific reads.
pub(in crate::editor) struct Invocation<S> {
    pub(super) id: HostToken,
    pub(super) span: S,
    state: InvocationState,
}

impl<S> Invocation<S> {
    pub(super) fn new(span: S) -> Self {
        Self {
            id: HostToken::mint(),
            span,
            state: InvocationState::Pending,
        }
    }

    pub(super) fn items(&self) -> &[CompletionItem] {
        match &self.state {
            InvocationState::Shown { items, .. } => items,
            InvocationState::Pending => &[],
        }
    }

    fn answer(&self) -> Option<HostToken> {
        match &self.state {
            InvocationState::Shown { answer, .. } => Some(*answer),
            InvocationState::Pending => None,
        }
    }

    fn items_mut(&mut self) -> Option<&mut [CompletionItem]> {
        match &mut self.state {
            InvocationState::Shown { items, .. } => Some(items),
            InvocationState::Pending => None,
        }
    }

    pub(super) fn incomplete(&self) -> bool {
        matches!(
            self.state,
            InvocationState::Shown {
                incomplete: true,
                ..
            }
        )
    }

    /// Whether this answer is a part with more to follow.
    fn streaming(&self) -> bool {
        matches!(
            self.state,
            InvocationState::Shown {
                end: AnswerEnd::More,
                ..
            }
        )
    }

    /// Closes a streaming answer at the part shown, so no further part
    /// lands. `false`, changing nothing, for any other: it owes none.
    fn close_stream(&mut self) -> bool {
        match &mut self.state {
            InvocationState::Shown { end, .. } if *end == AnswerEnd::More => {
                *end = AnswerEnd::Final;
                true
            }
            _ => false,
        }
    }
}

/// Names one item of one source's answer. A ranked index moves on every
/// re-rank; this stays put while that answer is shown, and names nothing
/// once it is replaced, by a newer answer or a later part of the same one,
/// since every part's id is unique.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::editor) struct ItemKey {
    answer: HostToken,
    item: u32,
}

/// One participating source: the answer currently ranked (`shown`) and, if
/// the source was re-invoked since, the newer call whose answer hasn't
/// landed yet (`inflight`). An answer lands only on the request the source
/// still owes ([`Self::owed`]). A late answer to a superseded call is
/// dropped, so a slow LSP response can never overwrite a newer one, and so
/// is a second answer to a request already answered in full. A slot never
/// holds a call in flight beside a streaming answer: a fresh call closes
/// the stream. Generic over the id type
/// (`BufferSourceId`/`MinibufSourceId`) and span shape, both fixed by
/// whichever session type's `SlotSet` holds this.
pub(super) struct SourceSlot<Id, S> {
    pub(super) source: Id,
    pub(super) shown: Option<Invocation<S>>,
    pub(super) inflight: Option<Invocation<S>>,
}

impl<Id: Copy + PartialEq, S> SourceSlot<Id, S> {
    /// The request the source still owes an answer to: its call in flight,
    /// else a shown answer with more to follow.
    fn owed(&self) -> Option<HostToken> {
        match &self.inflight {
            Some(inv) => Some(inv.id),
            None => self
                .shown
                .as_ref()
                .filter(|inv| inv.streaming())
                .map(|inv| inv.id),
        }
    }

    /// Ends the request [`Self::owed`] names, returning its id: a call in
    /// flight is dropped, a streaming answer closes at the part shown.
    fn take_owed(&mut self) -> Option<HostToken> {
        if let Some(inv) = self.inflight.take() {
            return Some(inv.id);
        }
        let inv = self.shown.as_mut()?;
        inv.close_stream().then_some(inv.id)
    }

    /// Whether the source has answered with at least one item. A slot
    /// narrowed to zero *matches* is still live (Backspace can bring its
    /// items back); one that answered empty, or whose token the cursor
    /// left, is not.
    fn is_live(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|inv| !inv.items().is_empty())
    }

    /// The item at ranked index `i` of this slot's shown answer. Every
    /// caller already knows `i` came from a still-valid ranked entry (see
    /// [`SlotSet::ranked_indices`]), so this is `.expect`, not `Option`.
    pub(super) fn item(&self, i: usize) -> &CompletionItem {
        &self.shown.as_ref().expect("ranked").items()[i]
    }
}

/// Looks up a source id's registry entry, implemented once per id type so
/// [`SlotSet`]'s generic methods (`top`, `take_cancels`) don't need a
/// per-target match to find the right registry half.
pub(super) trait SourceId: Copy + PartialEq {
    fn name(self, sources: &SourceRegistry) -> &str;

    /// The source's `#:cancel`, if it registered one.
    fn cancel(self, sources: &SourceRegistry) -> Option<&hume_scripting::Callback>;
}

impl SourceId for BufferSourceId {
    fn name(self, sources: &SourceRegistry) -> &str {
        &sources.buffer_get(self).name
    }

    fn cancel(self, sources: &SourceRegistry) -> Option<&hume_scripting::Callback> {
        sources.buffer_get(self).cancel.as_ref()
    }
}

impl SourceId for MinibufSourceId {
    fn name(self, sources: &SourceRegistry) -> &str {
        &sources.minibuf_get(self).name
    }

    fn cancel(self, sources: &SourceRegistry) -> Option<&hume_scripting::Callback> {
        match &sources.minibuf_get(self).body {
            MinibufBody::Script { cancel, .. } => cancel.as_ref(),
            MinibufBody::NativeUniverse(_) | MinibufBody::NativeDelegated(_) => None,
        }
    }
}

/// A token's text and its fuzzy pattern, parsed once and scored against
/// every item of a slot: the matching both targets' rankings share.
pub(super) struct TokenFilter<'t> {
    text: &'t str,
    pattern: FuzzyPattern,
}

impl<'t> TokenFilter<'t> {
    pub(super) fn new(matcher: &FuzzyMatcher, text: &'t str) -> Self {
        Self {
            text,
            pattern: matcher.parse(text),
        }
    }

    pub(super) fn text(&self) -> &'t str {
        self.text
    }

    /// `item`'s score against this token under its source's `match_kind`,
    /// `None` when it does not match. A `Delegated` source already filtered
    /// and ordered its items, so each scores `0` and, with no [`sort_text`],
    /// keeps its place.
    pub(super) fn score(
        &self,
        matcher: &mut FuzzyMatcher,
        match_kind: MatchKind,
        item: &CompletionItem,
    ) -> Option<u32> {
        match match_kind {
            MatchKind::Fuzzy => matcher.score(&self.pattern, &item.filter_text),
            MatchKind::String { case_sensitive } => {
                super::prefix_matches(&item.filter_text, self.text, case_sensitive).then_some(0)
            }
            MatchKind::Delegated => Some(0),
        }
    }
}

/// The sortText `item` ranks by after its score: none for a `Delegated`
/// source, so the source's own order stands.
pub(super) fn sort_text(match_kind: MatchKind, item: &CompletionItem) -> &str {
    match match_kind {
        MatchKind::Delegated => "",
        MatchKind::Fuzzy | MatchKind::String { .. } => &item.sort_text,
    }
}

/// The generic core both completion targets share: every participating
/// source's slot, the current ranked list, the fuzzy matcher, and the
/// menu's selected row. `Id`/`S` are fixed to one target's own id/span
/// types by whichever session type holds this.
pub(super) struct SlotSet<Id, S> {
    slots: Vec<SourceSlot<Id, S>>,
    /// `(slot, item)` for every candidate in menu order, rebuilt by every
    /// [`Self::rerank`] call (`len`/`ranked_indices`/`rows_in` all read it
    /// directly). Retained across calls so per-keystroke filtering doesn't
    /// allocate a fresh `Vec` every time.
    ranked: Vec<(u32, u32)>,
    /// Reusable scoring engine. `FuzzyProfile::Autocomplete` (see its doc)
    /// distinguishes this from the picker's own instance. One instance per
    /// session, consulted only for a `MatchKind::Fuzzy` slot.
    matcher: FuzzyMatcher,
    /// The menu's selected row. Reset to `0` by every [`Self::rerank`]
    /// call, not by a separate step a caller might forget: every path that
    /// re-ranks the list changes what row `0` even means, so resetting it
    /// anywhere but at the one place the list itself is rebuilt would leave
    /// a window where the two disagree.
    selected: usize,
    /// Every request that ended while its source still owed an answer,
    /// since the last [`Self::take_cancels`]: a call in flight, or an
    /// answer with more to follow, that a newer call superseded
    /// ([`Self::invoke`]), whose source call failed ([`Self::end_request`]),
    /// whose token the cursor left ([`Self::drop_shown_where`]), or that
    /// the session's end abandoned ([`Self::end_requests`]). The one record
    /// every such discard writes to.
    ended: Vec<(Id, HostToken)>,
}

impl<Id, S> SlotSet<Id, S> {
    pub(super) fn new() -> Self {
        Self {
            slots: Vec::new(),
            ranked: Vec::new(),
            matcher: FuzzyMatcher::new(FuzzyProfile::Autocomplete),
            selected: 0,
            ended: Vec::new(),
        }
    }
}

impl<Id: Copy + PartialEq, S> SlotSet<Id, S> {
    /// Records a fresh call of `source`, superseding the request it still
    /// owed an answer to, if any: a call in flight, or a streaming answer,
    /// which takes no further part. Returns the id the answer must carry.
    pub(super) fn invoke(&mut self, source: Id, invocation: Invocation<S>) -> HostToken {
        let id = invocation.id;
        let slot = match self.slots.iter().position(|s| s.source == source) {
            Some(i) => &mut self.slots[i],
            None => {
                self.slots.push(SourceSlot {
                    source,
                    shown: None,
                    inflight: None,
                });
                self.slots.last_mut().expect("just pushed")
            }
        };
        self.ended.extend(slot.take_owed().map(|old| (source, old)));
        slot.inflight = Some(invocation);
        id
    }

    /// Lands an answer for invocation `id`. `false` when no slot here
    /// still owes an answer to `id`: a superseded invocation, or one
    /// already answered in full, expected-normal for a late async source,
    /// never an error. `end` says whether more of the answer follows.
    /// `prepare` sees the answering source, the invocation's span and the
    /// items before they are stored. The items keep the resolutions of the
    /// candidates they repeat from the answer they replace: the source's
    /// earlier answer, or the earlier part of this one.
    pub(super) fn contribute(
        &mut self,
        id: HostToken,
        mut items: Vec<CompletionItem>,
        incomplete: bool,
        end: AnswerEnd,
        prepare: impl FnOnce(Id, &mut S, &mut [CompletionItem]),
    ) -> bool {
        let Some(slot) = self.slots.iter_mut().find(|s| s.owed() == Some(id)) else {
            return false;
        };
        let (mut invocation, mut replaced) = match slot.inflight.take() {
            Some(inv) => (inv, slot.shown.take()),
            None => (
                slot.shown.take().expect("owed came from one of the two"),
                None,
            ),
        };
        prepare(slot.source, &mut invocation.span, &mut items);
        let previous = match replaced.as_mut() {
            Some(answer) => answer.items_mut(),
            None => invocation.items_mut(),
        };
        if let Some(previous) = previous {
            CompletionItem::carry_resolutions(previous, &mut items);
        }
        invocation.state = InvocationState::Shown {
            answer: HostToken::mint(),
            items,
            incomplete,
            end,
        };
        slot.shown = Some(invocation);
        true
    }

    /// Whether any source still owes an answer, a whole one or the rest of
    /// one it is giving in parts.
    pub(super) fn is_pending(&self) -> bool {
        self.slots.iter().any(|s| s.owed().is_some())
    }

    /// Whether an answer to invocation `id` is a further part of the answer
    /// shown, which has more to follow.
    pub(super) fn continues_stream(&self, id: HostToken) -> bool {
        self.slots.iter().any(|s| {
            s.shown
                .as_ref()
                .is_some_and(|inv| inv.id == id && inv.streaming())
        })
    }

    /// The source that still owes an answer to invocation `id`: the one an
    /// answer to `id` would land on.
    pub(super) fn source_of(&self, id: HostToken) -> Option<Id> {
        self.slots
            .iter()
            .find(|s| s.owed() == Some(id))
            .map(|s| s.source)
    }

    pub(super) fn is_live(&self) -> bool {
        self.slots.iter().any(SourceSlot::is_live)
    }

    /// Whether this set has nothing left to show and nothing on its way:
    /// every source answered empty, or the cursor typed out of every
    /// token.
    pub(super) fn is_spent(&self) -> bool {
        !self.is_pending() && !self.is_live()
    }

    /// Ends request `id`, which its source will answer no further: a call
    /// in flight is dropped, a streaming answer closes at the part shown,
    /// and either is recorded as ended. `false` when no slot owes an answer
    /// to `id`.
    pub(super) fn end_request(&mut self, id: HostToken) -> bool {
        let Some(slot) = self.slots.iter_mut().find(|s| s.owed() == Some(id)) else {
            return false;
        };
        slot.take_owed();
        self.ended.push((slot.source, id));
        true
    }

    /// Drops every shown answer `drop` picks, recording a streaming one as
    /// ended. Returns whether any was dropped.
    pub(super) fn drop_shown_where(
        &mut self,
        mut drop: impl FnMut(Id, &Invocation<S>) -> bool,
    ) -> bool {
        let mut any = false;
        for slot in &mut self.slots {
            if let Some(inv) = slot.shown.take_if(|inv| drop(slot.source, inv)) {
                if inv.streaming() {
                    self.ended.push((slot.source, inv.id));
                }
                any = true;
            }
        }
        any
    }

    /// The sources to call again after an edit: those whose shown answer is
    /// `outdated`, and those with a call in flight.
    pub(super) fn sources_to_reinvoke(&self, outdated: impl Fn(&Invocation<S>) -> bool) -> Vec<Id> {
        self.slots
            .iter()
            .filter(|s| s.inflight.is_some() || s.shown.as_ref().is_some_and(&outdated))
            .map(|s| s.source)
            .collect()
    }

    pub(super) fn slots_mut(&mut self) -> &mut [SourceSlot<Id, S>] {
        &mut self.slots
    }

    /// Rebuilds the ranked list: `rank` reads the slots and pushes
    /// `(slot, item)` for each candidate, in menu order, into the emptied
    /// list. Resets [`Self::selected`] to `0`.
    pub(super) fn rerank(
        &mut self,
        rank: impl FnOnce(&[SourceSlot<Id, S>], &mut FuzzyMatcher, &mut Vec<(u32, u32)>),
    ) {
        self.ranked.clear();
        rank(&self.slots, &mut self.matcher, &mut self.ranked);
        self.selected = 0;
    }

    /// Number of candidates surviving the current ranking.
    pub(super) fn len(&self) -> usize {
        self.ranked.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ranked.is_empty()
    }

    /// The raw `(slot, item)` indices behind ranked position `idx`. Every
    /// other reader resolves `idx` through this first.
    fn ranked_indices(&self, idx: usize) -> Option<(u32, u32)> {
        self.ranked.get(idx).copied()
    }

    fn item(&self, s: u32, i: u32) -> &CompletionItem {
        self.slots[s as usize].item(i as usize)
    }

    pub(super) fn selected_item(&self, idx: usize) -> Option<&CompletionItem> {
        let (s, i) = self.ranked_indices(idx)?;
        Some(self.item(s, i))
    }

    /// The source, key and item behind ranked position `idx`.
    pub(super) fn keyed(&self, idx: usize) -> Option<(Id, ItemKey, &CompletionItem)> {
        let (s, i) = self.ranked_indices(idx)?;
        let slot = &self.slots[s as usize];
        let inv = slot.shown.as_ref()?;
        let key = ItemKey {
            answer: inv.answer()?,
            item: i,
        };
        Some((slot.source, key, &inv.items()[i as usize]))
    }

    /// The item `key` names, while the answer holding it is still shown.
    pub(super) fn item_mut(&mut self, key: ItemKey) -> Option<&mut CompletionItem> {
        self.slots
            .iter_mut()
            .filter_map(|slot| slot.shown.as_mut())
            .find(|inv| inv.answer() == Some(key.answer))?
            .items_mut()?
            .get_mut(key.item as usize)
    }

    /// The source/invocation/item behind ranked position `idx`. Readers
    /// that only want the item should use [`Self::selected_item`] instead.
    pub(super) fn ranked(&self, idx: usize) -> Option<(Id, &Invocation<S>, &CompletionItem)> {
        let (s, i) = self.ranked_indices(idx)?;
        let slot = &self.slots[s as usize];
        let inv = slot.shown.as_ref()?;
        Some((slot.source, inv, &inv.items()[i as usize]))
    }

    /// Row content for the candidates at `range` in ranked order: the only
    /// way rows leave this set, and `range` is `menu_window`'s own window
    /// (`hume_ui::menu`), so a frame formats at most `MAX_MENU_ROWS` rows
    /// and never the whole ranked list.
    pub(super) fn rows_in(
        &self,
        range: std::ops::Range<usize>,
        with_detail: bool,
    ) -> Vec<hume_ui::menu::MenuRow> {
        range
            .filter_map(|idx| self.selected_item(idx))
            .map(|item| item.menu_row(with_detail))
            .collect()
    }

    pub(super) fn selected(&self) -> usize {
        self.selected
    }

    /// Selects the first ranked row whose item `wanted` accepts. `false`,
    /// leaving the selection as it was, when none does.
    pub(super) fn select_where(&mut self, wanted: impl Fn(&CompletionItem) -> bool) -> bool {
        let found = self
            .ranked
            .iter()
            .position(|&(s, i)| wanted(self.item(s, i)));
        if let Some(idx) = found {
            self.selected = idx;
        }
        found.is_some()
    }

    /// Moves the menu selection by one row, wrapping at either end. `false`
    /// on an empty ranked list: a no-op, so a caller can't divide by, or
    /// subtract from, zero.
    pub(super) fn step_selection(&mut self, forward: bool) -> bool {
        let n = self.ranked.len();
        if n == 0 {
            return false;
        }
        self.selected = if forward {
            (self.selected + 1) % n
        } else {
            self.selected.checked_sub(1).unwrap_or(n - 1)
        };
        true
    }
}

impl<Id: SourceId, S> SlotSet<Id, S> {
    /// One `(cancel id)` call per request recorded as ended since the last
    /// call, for each source that registered a `#:cancel`, read from the
    /// registry as it is now.
    pub(super) fn take_cancels(&mut self, sources: &SourceRegistry) -> Vec<ScriptCall> {
        std::mem::take(&mut self.ended)
            .into_iter()
            .filter_map(|(source, id)| {
                let cancel = source.cancel(sources)?;
                Some(ScriptCall::new(
                    cancel.clone(),
                    vec![ScriptValue::Token(id)],
                ))
            })
            .collect()
    }

    /// [`Self::take_cancels`] for a session that is closing, every request
    /// it still owes an answer to included.
    pub(super) fn end_requests(&mut self, sources: &SourceRegistry) -> Vec<ScriptCall> {
        for slot in &mut self.slots {
            if let Some(id) = slot.take_owed() {
                self.ended.push((slot.source, id));
            }
        }
        self.take_cancels(sources)
    }

    pub(super) fn top(
        &self,
        n: usize,
        sources: &SourceRegistry,
    ) -> Vec<hume_scripting::host::RankedCompletion> {
        self.ranked
            .iter()
            .take(n)
            .map(|&(s, i)| {
                let slot = &self.slots[s as usize];
                slot.item(i as usize).ranked(slot.source.name(sources))
            })
            .collect()
    }
}
