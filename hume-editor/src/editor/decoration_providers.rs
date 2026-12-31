//! Sync of highlight/sign/inlay-hint/virtual-line/EOL-text/conceal/
//! line-background/label decoration data from editor-authoritative stores
//! to the shared `Arc` buffers the engine's providers read.
//!
//! What a line is laid out with (inlay hints, EOL text, virtual lines,
//! conceals, and whether an `auto` sign column is open) syncs before every
//! layout ([`EditorState::sync_layout_mirrors`]) and covers the whole buffer.
//! A view move is computed on the layout of lines not yet in view, so a
//! mirror of the lines in view alone would place it by the wrong rows. What
//! only paints syncs once per frame for the lines the reveal settled on,
//! from `prepare_frame`.

use std::cmp::Reverse;

use hume_core::{BufferId, DiagSeverity, PaneId, PaneRef, Side};
use hume_engine::interval_sweep::SpanSweep;
use hume_engine::pipeline::{EngineView, PaneSize, SettledRows};
use hume_engine::scope_headers::PaintedText;
use hume_engine::theme::{CURSOR_MATCH, CURSOR_MATCH_SEARCH, diagnostic_scopes, ui_scopes};
use hume_engine::types::EditorMode;

use super::pane_state::MirrorStamp;
use super::{Editor, EditorState};
use hume_decorations::{ConcealEntry, ConcealEntrySpan, ExtraHighlightEntry, LineHighlight};
use hume_engine::providers::{CellLabel, Conceal, ConcealSpan, conceal_ranges_overlap};
use hume_ops::pair::{matching_bracket, matching_bracket_beside};
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange, InclusiveRange};

/// One pane's identity and what its settled rows paint, as of the moment
/// [`Editor::painted_panes`] was called, after the frame's reveal. The
/// paint-only bridges read their ranges from `painted`, and have no
/// whole-line range to read instead: a highlight is worked out for the text
/// on screen, however long its line is.
pub(super) struct PaintedPane<'r> {
    pub(super) pid: PaneId,
    pub(super) bid: BufferId,
    /// The lines shown, end-exclusive, for signs and line backgrounds: a row
    /// has both whether or not it paints any of its line's text. One buffer
    /// line per row from the top plus one more row, skipping the lines a
    /// closed fold hides, clamped to `bid`'s content lines.
    pub(super) lines: ExclusiveRange<hume_rope::line::ContentLine>,
    pub(super) painted: &'r PaintedText,
    /// The primary cursor's line while this pane owns the Insert session,
    /// `None` otherwise. Diagnostic decorations on it are hidden unless
    /// `lsp-diagnostics-on-insert-line` is set.
    pub(super) insert_line: Option<hume_rope::line::ContentLine>,
}

impl EditorState {
    /// Bring everything pane `pid`'s layout reads from the decoration store
    /// up to date: whether its sign column has a sign to show, and its
    /// mirrors of the inlay hints, EOL text, virtual lines and conceals of
    /// the buffer it shows.
    ///
    /// The mirrors cover the whole buffer and clone every entry, so they are
    /// rebuilt only when the pane's [`MirrorStamp`] changed. The stamp is
    /// per-buffer (not a single store-wide counter): an edit only bumps the
    /// buffer it edited, so typing in one buffer does not force every pane on
    /// every *other* buffer to resync too. A cursor moving between lines in
    /// Insert mode changes the EOL text alone.
    ///
    /// A mirror changing above the cursor can move its display line without
    /// the selection itself moving. A rebuild that changes a mirror moves the
    /// pane's `PaneDecorationHandles::layout_version`, which
    /// `EditorState::format_key` carries, so the pane's layout key changes
    /// with it.
    pub(in crate::editor) fn sync_layout_mirrors(&mut self, view: &mut EngineView, pid: PaneId) {
        let has_signs = self.has_sign_to_show(view, pid);
        let stamp = self.mirror_stamp(view, pid);
        let entry = &mut self.panes.entries[pid];
        entry.has_signs = has_signs;
        let mirrored = entry.mirrored.replace(stamp);
        if mirrored == Some(stamp) {
            return;
        }
        let bid = stamp.buffer;
        let store_unchanged =
            mirrored.is_some_and(|m| (m.buffer, m.generation) == (bid, stamp.generation));
        if !store_unchanged {
            self.update_inlay_hint_providers(view, pid, bid);
            self.update_virtual_line_providers(pid, bid);
            self.update_conceal_providers(pid, bid);
        }
        self.update_eol_text_providers(pid, bid, stamp.insert_line);
    }

    /// What pane `pid`'s mirrors are of once synced from the store as it
    /// stands.
    fn mirror_stamp(&self, view: &EngineView, pid: PaneId) -> MirrorStamp {
        let buffer = view.panes[pid].buffer_id();
        MirrorStamp {
            buffer,
            generation: self.config.decorations.generation(buffer),
            insert_line: self.insert_line(view, pid),
        }
    }

    /// The primary cursor's line while pane `pid` owns the Insert session,
    /// `None` otherwise.
    fn insert_line(&self, view: &EngineView, pid: PaneId) -> Option<ContentLine> {
        let bid = view.panes[pid].buffer_id();
        self.input.inserting_into(pid, bid).then(|| {
            self.panes
                .entries
                .shown(&view.panes, pid)
                .view(self.buffers.get(bid).text())
                .primary()
                .head_line()
        })
    }

    /// Whether the buffer pane `pid` shows has a sign its gutter can draw, in
    /// view or not: one whose source has a slot, on a line no closed fold
    /// hides.
    fn has_sign_to_show(&self, view: &EngineView, pid: PaneId) -> bool {
        let bid = view.panes[pid].buffer_id();
        let slots = usize::from(self.sign_slots(bid));
        let hidden = self.hidden_lines(view, pid);
        let content_end = self
            .buffers
            .get(bid)
            .text()
            .content_line_count()
            .end_exclusive();
        self.config
            .decorations
            .signs_in_range(
                bid,
                ExclusiveRange::new(ContentLine::default(), content_end),
            )
            .any(|(slot, sign)| slot < slots && !hidden.is_hidden(sign.line))
    }
}

impl Editor {
    /// Snapshot of every pane of `shown` that `rows`, the rows the frame's
    /// reveal settled, hold rows for, with what those rows paint: the entry
    /// point of the paint-only bridges. A collapsed pane has no row and
    /// paints nothing, so it gets none.
    pub(super) fn painted_panes<'r>(
        &self,
        shown: &[(PaneId, PaneSize)],
        rows: &'r [(PaneId, SettledRows)],
    ) -> Vec<PaintedPane<'r>> {
        shown
            .iter()
            .filter_map(|&(pid, size)| {
                let (_, settled) = rows.iter().find(|(row_pid, _)| *row_pid == pid)?;
                let pane = &self.view.panes[pid];
                let bid = pane.buffer_id();
                #[allow(clippy::disallowed_methods)] // the view the reveal settled
                let top = pane.viewport().top().line;
                let content_end = self
                    .state
                    .buffers
                    .get(bid)
                    .text()
                    .content_line_count()
                    .end_exclusive();
                let end = self
                    .state
                    .hidden_lines(&self.view, pid)
                    .line_after_shown(top, usize::from(size.height()) + 1);
                Some(PaintedPane {
                    pid,
                    bid,
                    lines: ExclusiveRange::new(top.min(content_end), end.min(content_end)),
                    painted: &settled.painted,
                    insert_line: self.state.insert_line(&self.view, pid),
                })
            })
            .collect()
    }

    /// Write per-frame highlight data to every pane's own decoration
    /// handles, read by that pane's `ScopedHighlighter` providers.
    ///
    /// Called once per frame, after scroll is resolved and before `term.draw`.
    /// Search matches are hidden in Insert mode, where the bracket match is
    /// the one beside the cursor. Each pane's search highlights are computed
    /// from **that pane's own buffer, viewport and header lines**:
    /// panes never share highlight data (see [`hume_decorations::PaneDecorationHandles`]),
    /// so a pane viewing a different buffer, or the same buffer scrolled
    /// elsewhere, never inherits another pane's matches. The bracket match
    /// is the focused pane's, both its scans kept to the chars that pane's
    /// body rows paint.
    pub(super) fn update_highlight_providers(&mut self, panes: &[PaintedPane<'_>]) {
        let in_insert = self.state.mode() == EditorMode::Insert;

        let search_scope = self.view.registry.intern(CURSOR_MATCH_SEARCH);
        let bracket_scope = self.view.registry.intern(CURSOR_MATCH);

        // ── Search match highlights — one pane at a time ─────────────────────
        for p in panes {
            let (pid, bid) = (p.pid, p.bid);
            // Hidden in Insert mode: matches aren't actionable while typing and
            // clutter the view.
            if in_insert {
                self.state.panes.entries[pid].render.set_search(Vec::new());
                continue;
            }

            // Keep this buffer's match cache current regardless of focus: a
            // non-focused pane's buffer may carry its own active search
            // pattern that the focused-pane-only `sync_search_cache` never
            // refreshes. No-op when the cache already matches this revision.
            super::search::ops::update_buffer_matches(&mut self.state.buffers, bid);

            let buf = self.state.buffers.get(bid);
            let text = buf.text();

            // Matches are sorted by document order and do not overlap: paint
            // the part of each inside a painted line.
            let matches = buf.search_matches.matches(text);
            let mut spans = Vec::new();
            for range in p.painted.lines().map(|painted| painted.chars) {
                for piece in range.clip_sorted(matches, |span| span.chars()) {
                    spans.extend(line_highlights(text, piece, search_scope));
                }
            }
            // The provider reads by line: painted lines come in text order.
            debug_assert!(spans.is_sorted_by_key(|span| (span.line, span.bytes.start)));
            self.state.panes.entries[pid].render.set_search(spans);
        }

        // ── Bracket match highlight — cursor concept, focused pane only ──────
        // Brackets only, not `goto-matching-pair`'s tag partner too: that
        // partner comes from `hume_ops::tag::matching_tag`'s backward
        // tag-boundary scan, unbounded per position, or from the grammar's
        // elements, a whole-tree collection after each edit, where the bracket
        // resolvers' partner scans read only the painted chars. `#` still
        // jumps to a tag's partner; it just isn't highlighted.
        //
        // Clear every pane first: a bracket match lingers only on whichever
        // pane last had focus, so moving focus away must blank the old one.
        for p in panes {
            self.state.panes.entries[p.pid].render.set_bracket(None);
        }
        let focused = self.view.focused_pane();
        let text = self.doc().text();
        let pbs = self.state.panes.entries.shown(&self.view.panes, focused);
        let primary = pbs.view(text).primary();
        let partner = panes
            .iter()
            .find(|p| p.pid == focused)
            .and_then(|p| p.painted.body_hull())
            .and_then(|chars| {
                if in_insert {
                    matching_bracket_beside(text, primary.head(), chars)
                } else {
                    matching_bracket(primary, chars)
                }
            })
            .and_then(|match_pos| {
                // The whole cluster holding the partner bracket, which never
                // holds a line break, so it is one segment.
                let cluster = hume_rope::cluster::ClusterRange::of(text.full_slice(), match_pos);
                line_highlights(text, cluster.chars(), bracket_scope).next()
            });
        self.state.panes.entries[focused]
            .render
            .set_bracket(partner);

        // ── Diagnostic + extra highlights — every pane ───────────────────────
        // Unlike search highlights, these stay visible in
        // Insert mode, except on the primary cursor's line unless
        // `lsp-diagnostics-on-insert-line` is set.
        {
            let floor = self.state.settings.lsp_diagnostics_min_severity;
            let on_insert_line = self.state.settings.lsp_diagnostics_on_insert_line;
            // Indexed by `DiagSeverity::rank`. The gutter counterpart (the
            // bare `error`/`warning`/`info`/`hint` name) is interned by
            // `core:lsp`'s `set-signs!` call, at the script boundary in
            // `host_impl.rs`, the same as any other plugin sign source's
            // scope.
            let diag_scopes = DiagSeverity::ALL.map(|severity| {
                self.view
                    .registry
                    .intern(diagnostic_scopes::highlight(severity))
            });
            for p in panes {
                let (pid, bid) = (p.pid, p.bid);
                let buf = self.state.buffers.get(bid);
                let text = buf.text();

                let diag_spans = {
                    let mut raw = Vec::new();
                    let painted = p.painted.hull().into_iter().flat_map(|hull| {
                        self.state
                            .buffer_positions
                            .diagnostics
                            .for_range_unsorted(bid, hull, floor)
                    });
                    for d in painted {
                        // The most severe diagnostic wins an overlap.
                        let priority = d.severity.rank();
                        let scope = diag_scopes[usize::from(priority)];
                        for piece in p.painted.clip(ExclusiveRange::new(d.start, d.end)) {
                            raw.extend(
                                line_highlights(text, piece, scope).map(|span| (priority, span)),
                            );
                        }
                    }
                    let mut spans = flatten_priority_overlaps(raw);
                    if !on_insert_line {
                        spans.retain(|span| Some(span.line) != p.insert_line);
                    }
                    spans
                };

                // `extra_highlights_starting_before` yields sources in
                // ascending name order, so of two spans starting together
                // the alphabetically-first source's wins, the same in every
                // session rather than whichever source called
                // `set-extra-highlights!` first.
                let extra_spans = p.painted.hull().map_or_else(Vec::new, |hull| {
                    extra_highlight_spans(
                        text,
                        self.state
                            .config
                            .decorations
                            .extra_highlights_starting_before(bid, hull.end),
                        |span| p.painted.clip(span),
                    )
                });

                let render = &self.state.panes.entries[pid].render;
                render.set_diagnostics(diag_spans);
                render.text().set_extra(extra_spans);
            }
        }
    }

    /// Write each pane's word labels to its own decoration handle: those of
    /// the label read the next key goes to, on the pane it is for, and none
    /// on any other pane. Called once per frame with the highlights, as
    /// labels only paint.
    pub(super) fn update_label_providers(&mut self, panes: &[PaintedPane<'_>]) {
        let label_scope = self.view.registry.intern(ui_scopes::VIRTUAL_JUMP_LABEL);
        let reads = self.state.input.find::<super::input_stack::KeyReadLayer>();
        for p in panes {
            let text = self.state.buffers.get(p.bid).text();
            let pick =
                reads.and_then(|reads| reads.labels_shown_in(PaneRef::new(p.bid, p.pid), text));
            let mut labels: Vec<CellLabel> = pick
                .into_iter()
                .flat_map(|pick| pick.cells())
                .map(|(at, glyph)| CellLabel {
                    at,
                    glyph,
                    scope: label_scope,
                })
                .collect();
            labels.sort_unstable_by_key(|label| label.at);
            // In text order the labels of a line are one run.
            let mut by_line = rustc_hash::FxHashMap::default();
            let mut below = labels.as_slice();
            while let Some(first) = below.first() {
                let line = text.lines().of(first.at);
                let newline = text.lines().newline(line);
                let (on_line, rest) =
                    below.split_at(below.partition_point(|label| label.at <= newline));
                by_line.insert(line, on_line.to_vec());
                below = rest;
            }
            self.state.panes.entries[p.pid].render.set_labels(by_line);
        }
    }
}

impl EditorState {
    /// Mirror `decorations.inlay_hints` into pane `pid`'s inlay-hint
    /// decoration handle. Ungated: the store is per source, so a plugin
    /// turning its hints off clears its own source (`core:lsp`'s
    /// `inlay.scm`).
    fn update_inlay_hint_providers(&mut self, view: &mut EngineView, pid: PaneId, bid: BufferId) {
        use hume_engine::providers::InlineInsert;

        // Every inlay hint shares this one scope: hints have no per-hint
        // styling.
        let scope = view.registry.intern(ui_scopes::VIRTUAL_INLAY_HINT);
        let text = self.buffers.get(bid).text();

        let mut by_line: rustc_hash::FxHashMap<hume_rope::line::ContentLine, Vec<InlineInsert>> =
            rustc_hash::FxHashMap::default();
        for entry in self.config.decorations.inlay_hints_for_buffer(bid) {
            // `Side::Before`: byte offset of the char at `pos` itself, so
            // the hint text is spliced in immediately before it.
            // `Side::After`: the next char boundary, so it's spliced in
            // immediately after. `char_to_line_byte` resolves a trailing `\n`'s
            // own position to the *same* line (ropey's line boundaries
            // include their `\n`), so a hint at end-of-line-content
            // never bleeds onto the following line.
            let (line, byte_offset) = match entry.side {
                Side::Before => text.columns().byte_position(entry.pos),
                Side::After => text.columns().byte_position(entry.pos.shift(1)),
            };
            // Trusted narrow: `host_impl.rs`'s `validate_offset` already
            // rejects an 'after anchor that would land on the phantom
            // line at set-time, so `line` here is always real content.
            let line = hume_rope::line::ContentLine::new(line.index());
            by_line.entry(line).or_default().push(InlineInsert {
                byte_offset,
                text: entry.text.clone(),
                scope,
            });
        }

        self.panes.entries[pid].render.set_inlay_hints(by_line);
    }

    /// Mirror `decorations.eol_text` into pane `pid`'s second
    /// inline-decoration handle (`PaneDecorationHandles::set_eol_text`),
    /// without the entries that hide on `insert_line`. EOL text draws past
    /// its line's last cell and never wraps the line, but its cells are part
    /// of the line's cached format, so it must be there before anything lays
    /// the line out.
    fn update_eol_text_providers(
        &mut self,
        pid: PaneId,
        bid: BufferId,
        insert_line: Option<ContentLine>,
    ) {
        use hume_engine::providers::InlineInsert;

        let text = self.buffers.get(bid).text();
        let per_line = self
            .config
            .decorations
            .eol_text_for_buffer(bid)
            .filter(|&(_, e)| !(e.hide_on_insert_line && Some(e.line) == insert_line))
            .map(|(_, e)| {
                let line = e.line;
                // End-of-line placement: the line's own trailing '\n'
                // char resolves to a byte offset within `line` (never
                // the next line; see `char_to_line_byte`'s doc comment
                // on the same pattern used for inlay hints' `'after`
                // anchor).
                let line_newline = text.lines().newline(line);
                let (_, byte_offset) = text.columns().byte_position(line_newline.offset());
                (
                    line,
                    InlineInsert {
                        byte_offset,
                        text: e.text.clone(),
                        scope: e.scope,
                    },
                )
            });
        let by_line: rustc_hash::FxHashMap<hume_rope::line::ContentLine, Vec<InlineInsert>> =
            first_per_line(per_line)
                .into_iter()
                .map(|(line, insert)| (line, vec![insert]))
                .collect();

        self.panes.entries[pid].render.set_eol_text(by_line);
    }

    /// Mirror `decorations.virtual_lines` into pane `pid`'s virtual-line
    /// decoration handle, a `DisplayLineMap::block` provider, so this feeds
    /// row *counts* the same way inlay hints feed wrap columns. Two
    /// sources anchored to the same line stack rather than collapse (unlike
    /// EOL text and line backgrounds, which `first_per_line` folds):
    /// `virtual_lines_for_buffer` (`SourceStore::for_buffer`) yields sources
    /// ascending by name, and `DisplayLineMap::block`'s side sort is stable, so
    /// they render in alphabetical-by-source order, not registration order.
    ///
    /// `entry.scope`, already resolved to the `ui.virtual` fallback at the
    /// `set-virtual-lines!` boundary when the script call passed none
    /// (`host_impl.rs`), becomes `VirtualLine::base_scope`: the engine
    /// falls back to it for bytes no segment covers, and reads its
    /// `bg` to fill the row past the last grapheme (see
    /// `format_virtual_lines`/`pane_render.rs`'s virtual-display-line `row_bg`).
    /// Always `Some`, never left as the engine's own `None` fallback, so a
    /// theme that puts a `bg` on `ui.virtual` reaches the row fill exactly
    /// the same way an explicit `scope` would.
    fn update_virtual_line_providers(&mut self, pid: PaneId, bid: BufferId) {
        use hume_engine::providers::VirtualLine;

        let mut by_line: rustc_hash::FxHashMap<hume_rope::line::ContentLine, Vec<VirtualLine>> =
            rustc_hash::FxHashMap::default();
        for entry in self.config.decorations.virtual_lines_for_buffer(bid) {
            let line = entry.line;
            by_line.entry(line).or_default().push(VirtualLine {
                line,
                side: entry.side,
                // Overwritten by the engine at collection time with the
                // registration-assigned id (see `ProviderSet::add_decoration_source`).
                provider_id: 0,
                content: entry.content.clone(),
                base_scope: Some(entry.scope),
            });
        }

        self.panes.entries[pid].render.set_virtual_lines(by_line);
    }

    /// Mirror `decorations.conceals` into pane `pid`'s conceal handle, as
    /// [`conceals_by_line`] lays them out. Sources go in ascending name
    /// order, so an earlier source wins an overlap.
    fn update_conceal_providers(&mut self, pid: PaneId, bid: BufferId) {
        let text = self.buffers.get(bid).text();
        let by_line = conceals_by_line(text, self.config.decorations.conceals_for_buffer(bid));
        self.panes.entries[pid].render.text().set_conceals(by_line);
    }
}

impl Editor {
    /// Write per-frame gutter sign data (`set-signs!`, all sources
    /// pre-merged at write time, diagnostics included via `core:lsp`'s own
    /// `"lsp-diagnostics"` source) to every pane's own decoration handle,
    /// read by that pane's `SignColumn`. Stays visible in Insert mode:
    /// the gutter doesn't crowd the text being typed. Which signs are drawn
    /// has no say in the column's width (`PaneEntry::has_signs`).
    pub(super) fn update_sign_providers(&mut self, panes: &[PaintedPane<'_>]) {
        use hume_engine::builtins::sign_column::Sign;

        for p in panes {
            let (pid, bid) = (p.pid, p.bid);
            let slots = self.state.sign_slots(bid);

            // `signs_in_range` filters to the visible lines so this pass
            // never touches a sign the viewport can't show, and already
            // resolves each entry's source to its registered slot
            // (`DecorationStores::signs_in_range`). This loop places, it
            // never looks a source up.
            let mut by_line: rustc_hash::FxHashMap<ContentLine, Vec<Sign>> =
                rustc_hash::FxHashMap::default();
            for (slot, e) in self.state.config.decorations.signs_in_range(bid, p.lines) {
                if slot >= slots as usize {
                    continue;
                }
                let slot = slot as u8;
                let entries = by_line.entry(e.line).or_default();
                // A slot is a source's fixed registry rank, and the store
                // holds one sign per line per source.
                let i = entries
                    .binary_search_by_key(&slot, |s| s.slot)
                    .expect_err("a source holds one sign per line");
                entries.insert(
                    i,
                    Sign {
                        text: std::sync::Arc::clone(&e.text),
                        scope: e.scope,
                        slot,
                    },
                );
            }

            self.state.panes.entries[pid].render.set_signs(by_line);
        }
    }

    /// Write per-frame line-background data to every pane's own
    /// line-background decoration handle, read by that pane's
    /// `TextLineBackgrounds` provider. Rebuilds unconditionally each frame:
    /// unlike `virtual_lines`, the payload is filtered to the viewport
    /// before any per-entry clone or scope resolution runs (mirrors
    /// `update_sign_providers`), so the per-frame cost is one `ScopeId` per
    /// *visible* tinted line, not per tinted line in the whole buffer,
    /// cheap enough that a dedicated generation-gated sync buys nothing.
    pub(super) fn update_line_bg_providers(&mut self, panes: &[PaintedPane<'_>]) {
        for p in panes {
            let (pid, bid) = (p.pid, p.bid);

            // Like the sign path above (`update_sign_providers`): a tinted
            // line scrolled out of view costs nothing but the filter check.
            let by_line = first_per_line(
                self.state
                    .config
                    .decorations
                    .line_backgrounds_in_range(bid, p.lines)
                    .map(|(_, e)| (e.line, e.scope)),
            );

            self.state.panes.entries[pid]
                .render
                .text()
                .set_line_backgrounds(by_line);
        }
    }
}

/// `entries`, conceals of `text`, as the per-line lists the formatter reads.
/// A conceal is kept only when it overlaps none already kept on its line
/// under [`conceal_ranges_overlap`], so an earlier entry wins and a dropped
/// conceal is dropped whole.
pub(in crate::editor) fn conceals_by_line<'e>(
    text: &hume_editing::text::BufferText,
    entries: impl IntoIterator<Item = &'e ConcealEntry>,
) -> rustc_hash::FxHashMap<ContentLine, Vec<Conceal>> {
    let mut by_line: rustc_hash::FxHashMap<ContentLine, Vec<Conceal>> =
        rustc_hash::FxHashMap::default();
    for entry in entries {
        let (line, conceal) = line_conceal(text, entry);
        let kept = by_line.entry(line).or_default();
        if !kept
            .iter()
            .any(|k| conceal_ranges_overlap(k.bytes(), conceal.bytes()))
        {
            kept.push(conceal);
        }
    }
    by_line
}

/// The parts of `entries`, extra highlights of `text`, that `shown` keeps
/// of each, one span per line they touch. Plugin spans have no severity, so
/// where two overlap the one starting earlier wins, and of two starting
/// together the one listed first. A part cut at the edge of what is shown
/// ranks by where its entry starts, so scrolling never changes which of two
/// overlapping highlights is drawn.
pub(in crate::editor) fn extra_highlight_spans<'e, I>(
    text: &hume_editing::text::BufferText,
    entries: impl IntoIterator<Item = &'e ExtraHighlightEntry>,
    shown: impl Fn(ExclusiveRange<CharOffset>) -> I,
) -> Vec<LineHighlight>
where
    I: Iterator<Item = ExclusiveRange<CharOffset>>,
{
    let mut pieces = Vec::new();
    for e in entries {
        pieces.extend(
            shown(ExclusiveRange::new(e.start, e.end)).map(|piece| (e.start, piece, e.scope)),
        );
    }
    // Stable, so entries starting together stay in the order listed.
    pieces.sort_by_key(|&(start, ..)| start);
    let mut raw = Vec::new();
    for (_, piece, scope) in pieces {
        raw.extend(line_highlights(text, piece, scope).map(|span| (0, span)));
    }
    flatten_priority_overlaps(raw)
}

/// `entry` as the engine's per-line [`Conceal`], with the line it sits on.
/// A `\n` char resolves to its own line, so a span ending at or an insert
/// drawn before a line's `\n` stays on that line.
fn line_conceal(
    text: &hume_editing::text::BufferText,
    entry: &ConcealEntry,
) -> (ContentLine, Conceal) {
    let columns = text.columns();
    let (line, span) = match &entry.span {
        ConcealEntrySpan::Hidden { chars, text: shown } => {
            let (line, bytes) = columns.byte_range_in_line(*chars);
            let text = shown.clone();
            (line, ConcealSpan::Hidden { bytes, text })
        }
        ConcealEntrySpan::Inserted { at, text: shown } => {
            let (line, at) = columns.byte_position(*at);
            let text = shown.clone();
            (line, ConcealSpan::Inserted { at, text })
        }
    };
    // The span's last char is the one before its exclusive end: a span that
    // ends where a line starts stops at the previous line.
    let reveal = entry.reveal.filter(|r| r.end > r.start).map(|r| {
        InclusiveRange::new(
            text.char_to_line(r.start),
            text.char_to_line(r.end.retreat(1)),
        )
    });
    // Trusted narrow: a conceal sits on a real line, never the phantom one.
    (ContentLine::new(line.index()), Conceal { span, reveal })
}

/// The first entry for each line of `entries`. The EOL text and line
/// background stores hold one entry per line per source and yield sources in
/// ascending name order, so a line two sources write goes to the
/// alphabetically first. Signs need no such fold: each source has its own
/// gutter slot.
pub(in crate::editor) fn first_per_line<T>(
    entries: impl IntoIterator<Item = (hume_rope::line::ContentLine, T)>,
) -> rustc_hash::FxHashMap<hume_rope::line::ContentLine, T> {
    let mut by_line = rustc_hash::FxHashMap::default();
    for (line, entry) in entries {
        by_line.entry(line).or_insert(entry);
    }
    by_line
}

/// `range` drawn in `scope`, as one highlight per line it covers content on.
fn line_highlights(
    text: &hume_editing::text::BufferText,
    range: ExclusiveRange<CharOffset>,
    scope: hume_engine::types::ScopeId,
) -> impl Iterator<Item = LineHighlight> + '_ {
    text.columns()
        .segments(range)
        .map(move |(line, bytes)| LineHighlight { line, bytes, scope })
}

/// Flattens overlapping highlights, each given with its priority, into the
/// sorted, non-overlapping sequence the engine's `Decoration::Highlight`
/// contract requires: a single source's own output must not overlap itself
/// (cross-tier layering, e.g. diagnostics vs. search matches, is
/// handled automatically by the engine's per-tier `HighlightStack`; this
/// only resolves overlaps *within* one tier, e.g. two diagnostics on the
/// same line).
///
/// The lowest priority number wins. Of two highlights of one priority, the
/// one starting earlier wins, and of two starting together the one that comes
/// first in `raw`, pinned by
/// `overlapping_extra_highlights_from_two_sources_resolve_alphabetically`
/// (`raw`'s order comes from `extra_highlights_starting_before`'s
/// ascending source-name order). `raw` need not be sorted.
fn flatten_priority_overlaps(mut raw: Vec<(u8, LineHighlight)>) -> Vec<LineHighlight> {
    // Stable, so highlights starting together stay in the order given.
    raw.sort_by_key(|(_, span)| (span.line, span.bytes.start));

    let mut sweep = SpanSweep::default();
    let mut pieces = Vec::new();
    let mut flattened = Vec::new();
    for same_line in raw.chunk_by(|(_, a), (_, b)| a.line == b.line) {
        let line = same_line[0].1.line;
        // Backwards: the sweep gives a tie to the span pushed last.
        for (priority, span) in same_line.iter().rev() {
            sweep.push(span.bytes, Reverse(*priority), span.scope);
        }
        sweep.flatten_into(&mut pieces);
        flattened.extend(pieces.drain(..).map(|(bytes, scope)| LineHighlight {
            line,
            bytes,
            scope,
        }));
    }
    flattened
}

#[cfg(test)]
mod tests;
