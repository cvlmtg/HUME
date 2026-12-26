//! Per-frame sync of highlight/sign/inlay-hint/virtual-line/EOL-text/
//! conceal/line-background decoration data from editor-authoritative stores
//! to the shared `Arc` buffers the engine's providers read during rendering.
//! Driven by `prepare_frame`'s decoration syncs, and for the providers that
//! change layout also by `Editor::settle_views` before each input.

use hume_core::{BufferId, DiagSeverity, PaneId, Side};
use hume_engine::pipeline::{PaneSize, SettledRows};
use hume_engine::scope_headers::PaintedText;
use hume_engine::theme::{CURSOR_MATCH, CURSOR_MATCH_SEARCH, diagnostic_scopes, ui_scopes};
use hume_engine::types::EditorMode;

use super::Editor;
use hume_decorations::{Anchored, ConcealEntry, ConcealEntrySpan, ExtraHighlightEntry};
use hume_engine::providers::{Conceal, ConcealSpan, conceal_ranges_overlap};
use hume_ops::pair::{matching_bracket, matching_bracket_beside};
use hume_rope::column::ByteCol;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange, InclusiveRange};

/// One pane's identity and the lines it shows, as of the moment
/// [`Editor::laid_out_panes`] was called, before a reveal. The bridges that
/// shape layout read `lines`/`chars` instead of asking the viewport
/// directly, so a bridge can only ever see the viewport its group was
/// handed (see `laid_out_panes`'s doc for why that matters across the
/// scroll step).
pub(super) struct LaidOutPane {
    pub(super) pid: PaneId,
    pub(super) bid: BufferId,
    /// Line range, end-exclusive, used by line-anchored stores (gutter
    /// signs, EOL text) instead of `chars`. Content-domain, clamped to
    /// `bid`'s content lines: no decoration starts on the phantom trailing
    /// line.
    pub(super) lines: ExclusiveRange<hume_rope::line::ContentLine>,
    /// The chars of `lines`, whole: an inlay hint moves every column to its
    /// right, so one left of what the pane paints still shapes it.
    pub(super) chars: ExclusiveRange<CharOffset>,
    /// The primary cursor's line while this pane owns the Insert session,
    /// `None` otherwise. EOL text that hides on the Insert line reads it.
    pub(super) insert_line: Option<hume_rope::line::ContentLine>,
}

/// One pane's identity and what its settled rows paint, as of the moment
/// [`Editor::painted_panes`] was called, after the frame's reveal. The
/// paint-only bridges read their ranges from `painted`, and have no
/// whole-line range to read instead: a highlight is worked out for the text
/// on screen, however long its line is.
pub(super) struct PaintedPane<'r> {
    pub(super) pid: PaneId,
    pub(super) bid: BufferId,
    /// The lines shown, as [`LaidOutPane::lines`], for line backgrounds:
    /// a row is tinted whether or not it paints any of its line's text.
    pub(super) lines: ExclusiveRange<hume_rope::line::ContentLine>,
    pub(super) painted: &'r PaintedText,
    /// The primary cursor's line while this pane owns the Insert session,
    /// `None` otherwise. Diagnostic decorations on it are hidden unless
    /// `lsp-diagnostics-on-insert-line` is set.
    pub(super) insert_line: Option<hume_rope::line::ContentLine>,
}

impl Editor {
    /// Snapshot of every pane's identity and the lines it shows, before a
    /// reveal: the entry point of the bridges that shape layout, so a loop
    /// body can freely mutate `self.state` without conflicting with a live
    /// borrow of `self.view.panes`, and so a bridge's `lines`/`chars` can
    /// never drift from what every other bridge in the same call sees.
    ///
    /// Called before each reveal, by `frame.rs`'s `sync_layout_providers`
    /// (from `prepare_frame` and from `settle_views` before an input). The
    /// sign/inlay-hint/virtual-line/EOL-text bridges read the viewport
    /// before the reveal moves it: their output decides display-line
    /// counts/columns the reveal's `DisplayLineMap` resolves against, so it
    /// must already be visible before that math runs. The paint-only
    /// bridges want the view the reveal settled, and take theirs from
    /// [`Self::painted_panes`]. Two snapshots of two types make that
    /// straddle a property of *where* each is taken, not something each of
    /// the six bridges has to individually get right.
    ///
    /// `lines` counts one buffer line per row from the top plus one more row,
    /// skipping the lines a closed fold hides, and `chars` spans the same
    /// lines. The stores these fill are what lays the pane out, so the exact
    /// range `geometry::ShownLines::read` reads from that layout is not
    /// known yet. Both are end-exclusive.
    ///
    /// Scoped to `shown` (each pane `EngineView::shown_pane_ids` lists, with
    /// its size in the frame's layout) rather than the whole pool: a background tab's pane, or one a zoom hides, isn't
    /// decorated or mirrored while hidden, so it has no "current frame"
    /// viewport for this to snapshot.
    pub(super) fn laid_out_panes(&self, shown: &[(PaneId, PaneSize)]) -> Vec<LaidOutPane> {
        shown
            .iter()
            .map(|&(pid, size)| {
                let (bid, lines, insert_line) = self.pane_lines(pid, size);
                let text = self.state.buffers.get(bid).text();
                LaidOutPane {
                    pid,
                    bid,
                    lines,
                    chars: ExclusiveRange::new(
                        text.line_to_char(lines.start.into()),
                        text.line_to_char(lines.end.into()),
                    ),
                    insert_line,
                }
            })
            .collect()
    }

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
                let (bid, lines, insert_line) = self.pane_lines(pid, size);
                Some(PaintedPane {
                    pid,
                    bid,
                    lines,
                    painted: &settled.painted,
                    insert_line,
                })
            })
            .collect()
    }

    /// Pane `pid`'s buffer, the lines it shows at `size` as its viewport
    /// stands, and its Insert line.
    fn pane_lines(
        &self,
        pid: PaneId,
        size: PaneSize,
    ) -> (BufferId, ExclusiveRange<ContentLine>, Option<ContentLine>) {
        let pane = &self.view.panes[pid];
        let bid = pane.buffer_id();
        #[allow(clippy::disallowed_methods)]
        // the view as it stands, on either side of a reveal
        let vp = pane.viewport();
        let text = self.state.buffers.get(bid).text();
        let content_end = text.content_line_count().end_exclusive();
        let lines = ExclusiveRange::new(
            vp.top().line.min(content_end),
            self.state
                .hidden_lines(&self.view, pid)
                .line_after_shown(vp.top().line, usize::from(size.height()) + 1)
                .min(content_end),
        );
        let insert_line = self.state.input.inserting_into(pid, bid).then(|| {
            self.state
                .panes
                .entries
                .shown(&self.view.panes, pid)
                .view(text)
                .primary()
                .head_line()
        });
        (bid, lines, insert_line)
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
                    push_match_highlight_lines(text, piece, search_scope, &mut spans);
                }
            }
            // The provider reads by line: painted lines come in text order.
            debug_assert!(spans.is_sorted_by_key(|&(line, start, ..)| (line, start)));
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
        let partner_span = panes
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
                text.columns().segments(cluster.chars()).next()
            });
        if let Some((line, byte, byte_end)) = partner_span {
            self.state.panes.entries[focused].render.set_bracket(Some((
                line,
                byte,
                byte_end,
                bracket_scope,
            )));
        }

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
                        for piece in p.painted.clip(ExclusiveRange::new(d.start, d.end)) {
                            // The most severe diagnostic wins an overlap.
                            push_priority_highlight_lines(
                                text,
                                piece,
                                d.severity.rank(),
                                diag_scopes[usize::from(d.severity.rank())],
                                &mut raw,
                            );
                        }
                    }
                    let mut spans = flatten_priority_overlaps(raw);
                    if !on_insert_line {
                        spans.retain(|&(line, ..)| Some(line) != p.insert_line);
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

    /// Write per-frame gutter sign data (`set-signs!`, all sources
    /// pre-merged at write time, diagnostics included via `core:lsp`'s own
    /// `"lsp-diagnostics"` source) to every pane's own decoration handle,
    /// read by that pane's `SignColumn`. Stays visible in Insert mode:
    /// the gutter doesn't crowd the text being typed. Called before each
    /// reveal (`frame.rs`'s `sync_layout_providers`), against the pre-scroll
    /// snapshot (see [`Self::laid_out_panes`]), because whether it placed
    /// any sign sizes an `auto` sign column (`EditorState::gutter_inputs`), whose width
    /// feeds `EditorState::pane_geometry`, which decides the wrap column the scroll step's
    /// `DisplayLineMap` resolves against.
    pub(super) fn update_sign_providers(&mut self, panes: &[LaidOutPane]) {
        use hume_engine::builtins::sign_column::Sign;

        for p in panes {
            let (pid, bid) = (p.pid, p.bid);
            let slots = self.state.sign_slots(bid);

            // `signs_in_range` filters to the visible lines so this pass
            // never touches a sign the viewport can't show, and already
            // resolves each entry's source to its registered slot
            // (`DecorationStores::signs_in_range`). This loop places, it
            // never looks a source up.
            // A sign on a line a closed fold hides is not drawn, so an `auto`
            // sign column does not open for it.
            let hidden = self.state.hidden_lines(&self.view, pid);
            let mut by_line: rustc_hash::FxHashMap<hume_rope::line::ContentLine, Vec<Sign>> =
                rustc_hash::FxHashMap::default();
            for (slot, e) in self.state.config.decorations.signs_in_range(bid, p.lines) {
                if slot >= slots as usize || hidden.is_hidden(e.line) {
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

    /// Sync per-pane inlay-hint decorations from the
    /// `decorations.inlay_hints` store to each pane's inlay-hint decoration
    /// handle. Ungated: the store is per source, so a plugin turning its
    /// hints off clears its own source (`core:lsp`'s `inlay.scm`). An
    /// inlay hint appearing or changing shape can shift a line's wrap
    /// column, moving the cursor's own display line without the selection
    /// itself moving. `EditorState::layout_key`'s `buffer_tag` carries
    /// `decorations.generation(bid)`, so `settle::reveal_due_cursor` derives
    /// the reveal from that rather than this function raising it.
    pub(super) fn update_inlay_hint_providers(&mut self, panes: &[LaidOutPane]) {
        use hume_engine::providers::InlineInsert;

        // Every inlay hint shares this one scope: hints have no per-hint
        // styling.
        let scope = self.view.registry.intern(ui_scopes::VIRTUAL_INLAY_HINT);
        for p in panes {
            let (pid, bid) = (p.pid, p.bid);
            let visible = p.chars;
            let text = self.state.buffers.get(bid).text();

            let mut by_line: rustc_hash::FxHashMap<
                hume_rope::line::ContentLine,
                Vec<InlineInsert>,
            > = rustc_hash::FxHashMap::default();
            for entry in self
                .state
                .config
                .decorations
                .inlay_hints_in_range(bid, visible)
            {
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

            self.state.panes.entries[pid]
                .render
                .set_inlay_hints(by_line);
        }
    }

    /// Sync per-pane EOL-text decorations from the `decorations.eol_text`
    /// store to each pane's second inline-decoration handle
    /// (`PaneDecorationHandles::set_eol_text`). Unconditional per-frame
    /// rebuild, same as `update_inlay_hint_providers`, cheap enough that,
    /// unlike `virtual_lines`, it doesn't need a dirty-tracking generation
    /// gate to skip needless work; filtered to the viewport before any
    /// per-entry clone or scope resolution runs, same as the sign/line-bg
    /// bridges above, so the per-frame cost is one entry per *visible* EOL
    /// line, not per EOL line in the whole buffer. Both write into a pane's
    /// inline-decoration providers, which `DisplayLineMap::ensure_formatted`
    /// reads, so this feeds wrap display-line counts and columns exactly
    /// like inlay hints do. Called before each reveal (`frame.rs`'s
    /// `sync_layout_providers`), against the pre-scroll snapshot (see
    /// [`Self::laid_out_panes`]). EOL text appearing can push a line onto a
    /// further wrapped display line, moving the cursor's own row without the
    /// selection itself moving.
    /// `EditorState::layout_key`'s `buffer_tag` carries
    /// `decorations.generation(bid)`, so `settle::reveal_due_cursor` derives
    /// the reveal from that rather than this function raising it.
    pub(super) fn update_eol_text_providers(&mut self, panes: &[LaidOutPane]) {
        use hume_engine::providers::InlineInsert;

        for p in panes {
            let (pid, bid) = (p.pid, p.bid);
            let text = self.state.buffers.get(bid).text();
            let per_line = self
                .state
                .config
                .decorations
                .eol_text_in_range(bid, p.lines)
                .filter(|&(_, e)| !(e.hide_on_insert_line && Some(e.line) == p.insert_line))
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

            self.state.panes.entries[pid].render.set_eol_text(by_line);
        }
    }

    /// Rebuild every pane's whole-buffer mirrors (virtual lines and conceals)
    /// when `decorations.generation(bid)` changed since the pane's last
    /// sync, or the pane's buffer changed. They are whole-buffer rebuilds
    /// (not viewport-filtered, since `DisplayLineMap::block` needs every
    /// anchor regardless of scroll position, and a conceal's reveal span can
    /// reach any line) that clone every entry, so redoing them
    /// unconditionally every frame costs more than the other bridges'
    /// viewport-filtered passes. The stamp is per-buffer (not a single
    /// store-wide counter): an edit only bumps the buffer it edited, so
    /// typing in one buffer does not force every pane on every *other*
    /// buffer to resync too. One stamp covers both mirrors, so this is the
    /// only place that stamps it. No viewport dependency: any
    /// [`Self::laid_out_panes`] snapshot works, since only `pid`/`bid` are
    /// read per pane.
    ///
    /// A mirror appearing or changing shape above the cursor can move its
    /// own display line relative to the viewport without the selection
    /// itself moving. `EditorState::layout_key`'s `buffer_tag` carries
    /// `decorations.generation(bid)`, so `settle::reveal_due_cursor` derives
    /// the reveal from that rather than this function raising it directly.
    pub(super) fn sync_buffer_mirrors(&mut self, panes: &[LaidOutPane]) {
        for p in panes {
            let (pid, bid) = (p.pid, p.bid);
            let stamp = (bid, self.state.config.decorations.generation(bid));
            if self.buffer_mirrors_synced.get(&pid) == Some(&stamp) {
                continue;
            }
            self.update_virtual_line_providers(pid, bid);
            self.update_conceal_providers(pid, bid);
            self.buffer_mirrors_synced.insert(pid, stamp);
        }
    }

    /// Mirror `decorations.virtual_lines` into pane `pid`'s virtual-line
    /// decoration handle, a `DisplayLineMap::block` provider, so this feeds
    /// row *counts* the same way inlay hints/EOL text feed wrap columns. Two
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
        for entry in self.state.config.decorations.virtual_lines_for_buffer(bid) {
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

        self.state.panes.entries[pid]
            .render
            .set_virtual_lines(by_line);
    }

    /// Mirror `decorations.conceals` into pane `pid`'s conceal handle, as
    /// [`conceals_by_line`] lays them out. Sources go in ascending name
    /// order, so an earlier source wins an overlap.
    fn update_conceal_providers(&mut self, pid: PaneId, bid: BufferId) {
        let text = self.state.buffers.get(bid).text();
        let by_line =
            conceals_by_line(text, self.state.config.decorations.conceals_for_buffer(bid));
        self.state.panes.entries[pid]
            .render
            .text()
            .set_conceals(by_line);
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
) -> Vec<(ContentLine, ByteCol, ByteCol, hume_engine::types::ScopeId)>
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
        push_priority_highlight_lines(text, piece, 0, scope, &mut raw);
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
    let (line, start) = columns.byte_position(entry.anchor());
    let span = match &entry.span {
        ConcealEntrySpan::Hidden { chars, text: shown } => ConcealSpan::Hidden {
            bytes: ExclusiveRange::new(start, columns.byte_position(chars.end).1),
            text: shown.clone(),
        },
        ConcealEntrySpan::Inserted { text: shown, .. } => ConcealSpan::Inserted {
            at: start,
            text: shown.clone(),
        },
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

/// Push one `(line, byte_start, byte_end, scope)` quadruple per line `range`
/// touches, all sharing `scope`. See [`ColumnView::segments`](hume_editing::text::ColumnView::segments).
fn push_match_highlight_lines(
    text: &hume_editing::text::BufferText,
    range: ExclusiveRange<CharOffset>,
    scope: hume_engine::types::ScopeId,
    data: &mut Vec<(
        hume_rope::line::ContentLine,
        ByteCol,
        ByteCol,
        hume_engine::types::ScopeId,
    )>,
) {
    if range.is_empty() {
        return;
    }
    data.extend(
        text.columns()
            .segments(range)
            .map(|(l, s, e)| (l, s, e, scope)),
    );
}

/// Push one `(line, byte_start, byte_end, priority, scope)` quintuple per
/// line `range` touches. See [`ColumnView::segments`](hume_editing::text::ColumnView::segments); `priority` and `scope` are
/// carried through unchanged for [`flatten_priority_overlaps`] to resolve
/// same-line overlaps from (lower `priority` wins; see that function).
fn push_priority_highlight_lines(
    text: &hume_editing::text::BufferText,
    range: ExclusiveRange<CharOffset>,
    priority: u8,
    scope: hume_engine::types::ScopeId,
    data: &mut Vec<(
        hume_rope::line::ContentLine,
        ByteCol,
        ByteCol,
        u8,
        hume_engine::types::ScopeId,
    )>,
) {
    if range.is_empty() {
        return;
    }
    data.extend(
        text.columns()
            .segments(range)
            .map(|(l, s, e)| (l, s, e, priority, scope)),
    );
}

/// Flattens overlapping same-line `(start, end, priority, scope)` spans
/// (already split per-line by [`push_priority_highlight_lines`]) into the
/// sorted, non-overlapping sequence the engine's `Decoration::Highlight`
/// contract requires: a single source's own output must not overlap itself
/// (cross-tier layering, e.g. diagnostics vs. search matches, is
/// handled automatically by the engine's per-tier `HighlightStack`; this
/// only resolves overlaps *within* one tier, e.g. two diagnostics on the
/// same line). One line's worth of spans at a time through
/// [`hume_engine::interval_sweep::flatten_overlapping_spans`], the same
/// event-sweep `hume-treesitter/src/highlight.rs` uses for nested injection
/// layers. `Reverse<priority>` makes "lower priority number wins" read as
/// "highest rank wins" with no inversion arithmetic. Of two spans of one
/// priority, the one starting earlier wins, and of two starting together
/// the one pushed to `raw` first: `raw` is sorted stably by start, then
/// swept with `TieBreak::FirstPushed`, pinned by
/// `overlapping_extra_highlights_from_two_sources_resolve_alphabetically`
/// (`raw`'s push order comes from `extra_highlights_starting_before`'s
/// ascending source-name order). `raw` need not be pre-sorted.
///
/// Takes `raw` by value and returns the flattened spans; the caller assigns
/// the result straight into its target `Vec` (a brief write-lock for the
/// assignment alone) instead of holding a write guard across the whole
/// sweep.
fn flatten_priority_overlaps(
    mut raw: Vec<(
        hume_rope::line::ContentLine,
        ByteCol,
        ByteCol,
        u8,
        hume_engine::types::ScopeId,
    )>,
) -> Vec<(
    hume_rope::line::ContentLine,
    ByteCol,
    ByteCol,
    hume_engine::types::ScopeId,
)> {
    use hume_engine::interval_sweep::{TieBreak, flatten_overlapping_spans};
    use std::cmp::Reverse;

    let mut out = Vec::new();
    if raw.is_empty() {
        return out;
    }
    raw.sort_by_key(|&(line, start, _, _, _)| (line, start));

    let mut group: Vec<(ByteCol, ByteCol, Reverse<u8>, hume_engine::types::ScopeId)> = Vec::new();
    let mut stack = Vec::new();
    let mut events = Vec::new();
    let mut line_out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let line = raw[i].0;
        let mut j = i;
        group.clear();
        while j < raw.len() && raw[j].0 == line {
            let (_, start, end, priority, scope) = raw[j];
            group.push((start, end, Reverse(priority), scope));
            j += 1;
        }
        flatten_overlapping_spans(
            &mut group,
            &mut stack,
            &mut events,
            &mut line_out,
            TieBreak::FirstPushed,
        );
        out.extend(
            line_out
                .drain(..)
                .map(|(range, scope)| (line, range.start, range.end, scope)),
        );
        i = j;
    }
    out
}

#[cfg(test)]
mod tests;
