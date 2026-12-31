//! A pane's geometry between and during frames: the screen layout, each
//! pane's size, gutter and content widths, the lines it shows, and the key
//! of everything it is laid out by.

use hume_core::{BufferId, PaneId};
use hume_engine::builtins::sign_column::SignColumn;
use hume_engine::display_lines::{DisplayLineInputs, DisplayLineMap};
use hume_engine::folds::HiddenLines;
use hume_engine::layout::PaneGeometry;
use hume_engine::line_set::LineSet;
use hume_engine::pane::{ViewGeometry, Viewport};
use hume_engine::pipeline::{ChromeRows, EngineView, PaneSize, ScreenLayout};
use hume_engine::providers::{GutterInputs, SyntaxSource};
use hume_engine::reveal::RevealedLines;
use hume_engine::scope_headers::{ContextSettings, HeaderLines, PaneRows, ScopeHeaderInputs};
use hume_rope::cluster::ClusterRange;
use hume_rope::line::ContentLine;
use hume_rope::offset::{ExclusiveRange, InclusiveRange};
use hume_treesitter::syntax::Syntax;

use super::input_stack::{FocusedBox, ResolvedPopupLayout};
use super::{EditorState, commands};

/// Every input a pane's layout depends on: its [`DisplayLineInputs`], its
/// viewport height and scroll-margin, which decide where the cursor's
/// display line falls, and the buffer's scope-header settings and, while
/// headers are on, its committed syntax layers, which decide how many header
/// rows the top margin grows by.
///
/// `settle::reveal_due_cursor` stores this in
/// `PaneBufferState::last_layout_key`, and a read between frames skips a
/// pane whose fresh key equals it (`settle::settle_pane_at`). It changes on a
/// resize, a wrap-mode change, a buffer switch, a write to the pane's
/// decoration mirrors, a parse landing while headers are on, a fold opening
/// or closing, the lines the selections touch changing in a pane holding
/// conceals, and any content edit to the buffer, since `buffer_tag` includes
/// `generation`.
#[derive(Clone, PartialEq, Eq)]
pub(in crate::editor) struct LayoutKey {
    inputs: DisplayLineInputs,
    size: hume_engine::pipeline::PaneSize,
    scroll_margin: usize,
    context: ContextSettings,
    /// [`Syntax::committed_gen`], `None` without committed layers or with
    /// headers off.
    layers: Option<u64>,
}

impl LayoutKey {
    /// The part of `self` a `DisplayLineMap` is built from.
    pub(in crate::editor) fn inputs(&self) -> DisplayLineInputs {
        self.inputs.clone()
    }

    /// The pane's scroll-margin geometry, `None` for a pane with no rows.
    /// `source` is the syntax of the buffer this key was built for.
    pub(in crate::editor) fn geometry<'a>(
        &self,
        source: Option<&'a dyn SyntaxSource>,
    ) -> Option<ViewGeometry<'a>> {
        self.size.geometry(
            self.scroll_margin,
            ScopeHeaderInputs {
                source,
                settings: self.context,
            },
        )
    }
}

impl EditorState {
    /// The screen's layout as the models have it now: the tab bar's
    /// visibility, the open drawer's items, a docked popup's wrapped text and
    /// the seam setting. Every size and rect read outside the frame's own
    /// pass comes from here, so it reflects a band opened or closed since the
    /// last frame. Never runs Scheme, so it is safe inside a script call.
    pub(in crate::editor) fn screen_layout(&self, view: &EngineView) -> ScreenLayout {
        self.popup_screen_layout(view).0
    }

    /// [`Self::screen_layout`], with where the open popup renders on it,
    /// `None` with no popup open. A `'fit` popup is measured against the
    /// layout without its band, the pane its cursor box would sit in, and
    /// docks when its wrapped text overflows that box. A frame takes both
    /// once, so its band and its cursor box cannot disagree.
    #[allow(clippy::disallowed_methods)]
    pub(in crate::editor) fn popup_screen_layout(
        &self,
        view: &EngineView,
    ) -> (ScreenLayout, Option<ResolvedPopupLayout>) {
        let area = view.terminal_area();
        let drawer = self.input.drawer().map_or(0, |d| {
            hume_ui::drawer::band_height(d.item_count(&self.buffers), area.height)
        });
        let tabbar = u16::from(self.tabline_visible());
        let layout_with = |popup: u16| {
            let rows = ChromeRows {
                tabbar,
                bands: hume_ui::Bands { drawer, popup }.in_stack_order(),
            };
            view.screen_layout(rows, self.settings.pane_dividers)
        };
        let base = layout_with(0);
        let Some(popup) = self.input.popup() else {
            return (base, None);
        };
        let resolved = match popup.layout {
            hume_core::PopupLayout::Cursor => ResolvedPopupLayout::Cursor,
            hume_core::PopupLayout::Docked => ResolvedPopupLayout::Docked,
            hume_core::PopupLayout::Fit => {
                let focused = FocusedBox::new(self, view, &base);
                if hume_ui::popup::fits_cursor_box(
                    popup.content(),
                    focused.bounds.height,
                    focused.content_width(),
                ) {
                    ResolvedPopupLayout::Cursor
                } else {
                    ResolvedPopupLayout::Docked
                }
            }
        };
        let screen = match resolved {
            ResolvedPopupLayout::Cursor => base,
            ResolvedPopupLayout::Docked => {
                let lines = popup.docked_total_rows(area.width);
                layout_with(hume_ui::popup::band_height(lines, area.height))
            }
        };
        (screen, Some(resolved))
    }

    /// Whether the tab bar takes a row of the screen.
    pub(in crate::editor) fn tabline_visible(&self) -> bool {
        match self.settings.tabline {
            crate::editor::settings::TablineVisibility::Always => true,
            crate::editor::settings::TablineVisibility::Never => false,
            crate::editor::settings::TablineVisibility::Dynamic => self.tabs.len() > 1,
        }
    }

    /// The size of pane `pid`, in the active tab or a background one, as
    /// [`Self::screen_layout`] lays it out.
    pub(in crate::editor) fn pane_size(&self, view: &EngineView, pid: PaneId) -> PaneSize {
        let screen = self.screen_layout(view);
        self.tabs
            .layouts(view.focused_layout())
            .find_map(|(_, layout)| screen.pane_size(layout, pid))
            .expect("every pooled pane is a leaf of one tab's layout")
    }

    /// The gutter settings pane `pid` draws by: its buffer's line-number
    /// style, its sign column's width from the buffer's `gutter-signs`
    /// setting, its registered sign sources and, for `auto`, whether the
    /// buffer has a sign to show, and whether its fold column shows. Every
    /// gutter width, the frame's and a between-frame reader's alike, comes
    /// from here.
    pub(in crate::editor) fn gutter_inputs(&self, view: &EngineView, pid: PaneId) -> GutterInputs {
        let bid = view.panes[pid].buffer_id();
        let doc = self.buffers.get(bid);
        let overrides = &doc.overrides;
        let foldable = doc.syntax.as_ref().is_some_and(Syntax::can_fold)
            || !self.hidden_lines(view, pid).is_empty();
        let collapsed = overrides.gutter_signs(&self.settings).mode
            == crate::editor::settings::SignColumnMode::Auto
            && !self.has_sign_to_show(view, pid);
        GutterInputs {
            line_numbers: overrides.gutter_line_numbers(&self.settings),
            sign_width: if collapsed {
                0
            } else {
                SignColumn::width_for_slots(self.sign_slots(bid))
            },
            folds: overrides.gutter_folds(&self.settings) && foldable,
        }
    }

    /// The sign slots buffer `bid` shows: its `gutter-signs` setting resolved
    /// against its registered sign sources. A source's slot is its rank in
    /// the buffer's registry (`DecorationStores::sign_sources`), fixed the
    /// moment it registers, independent of what any frame places.
    pub(in crate::editor) fn sign_slots(&self, bid: BufferId) -> u8 {
        self.buffers
            .get(bid)
            .overrides
            .gutter_signs(&self.settings)
            .slots_for(self.config.decorations.sign_source_count(bid))
    }

    /// Pane `pid`'s gutter and content widths at `size` with the gutter
    /// `gutter` sizes, by the same computation the render pass draws it with.
    pub(in crate::editor) fn pane_geometry(
        &self,
        view: &EngineView,
        pid: PaneId,
        size: PaneSize,
        gutter: GutterInputs,
    ) -> PaneGeometry {
        let pane = &view.panes[pid];
        hume_engine::layout::compute_viewport(
            self.buffers.get(pane.buffer_id()).text().rope(),
            size,
            pane.providers.gutter_columns(),
            gutter,
        )
    }

    /// The composition every `FormatKey` in this crate is built from: every
    /// input pane `pid`'s line formats depend on besides its content width,
    /// which reaches formatting only through the wrap mode's resolved width
    /// (see `hume_engine::display_lines::line_store::ResolvedFormatKey`'s
    /// doc).
    ///
    /// The decorations are named by the stamp of the pane's own mirrors
    /// (`PaneEntry::mirrored`), which are what a layout reads, and not by the
    /// store's generation: a decoration set since the last sync is in no
    /// layout of the pane until the next one.
    pub(in crate::editor) fn format_key(
        &self,
        view: &EngineView,
        pid: PaneId,
    ) -> hume_engine::display_lines::line_store::FormatKey {
        let pane = &view.panes[pid];
        let doc = self.buffers.get(pane.buffer_id());
        let mirrored = self.panes.entries[pid].mirrored;
        hume_engine::display_lines::line_store::FormatKey {
            buffer_tag: [
                // Not `{:?}`-formatted: this is a value to compare, not one
                // to show, and `as_ffi` folds the key's index and version
                // (the two things that distinguish a reused slot from the
                // buffer that held it before) into exactly that.
                slotmap::Key::data(&pane.buffer_id()).as_ffi(),
                doc.text().generation(),
                // A store that never held a layout decoration is at
                // generation 0, and so is a pane never synced.
                mirrored.map_or(0, |stamp| stamp.generation),
                mirrored
                    .and_then(|stamp| stamp.hidden_eol_line)
                    .map_or(0, |line| line.number() as u64),
            ],
            wrap_mode: commands::effective_wrap_mode(doc, &self.settings, pane),
            tab_width: doc.overrides.indent_width(&self.settings),
            whitespace: doc.overrides.whitespace(&self.settings),
        }
    }

    /// The lines pane `pid`'s closed folds hide in the buffer it shows.
    pub(in crate::editor) fn hidden_lines(&self, view: &EngineView, pid: PaneId) -> &HiddenLines {
        self.panes.entries.shown(&view.panes, pid).folds().hidden()
    }

    /// Pane `pid`'s [`LayoutKey`] at `size`, its layout mirrors synced first,
    /// so it names the decorations as the store holds them. A read between
    /// frames skips a pane whose key is unchanged, and the render pass draws
    /// the pane by the [`DisplayLineInputs`] it carries.
    pub(in crate::editor) fn layout_key(
        &mut self,
        view: &mut EngineView,
        pid: PaneId,
        size: PaneSize,
    ) -> LayoutKey {
        self.sync_layout_mirrors(view, pid);
        self.drawn_layout_key(view, pid, size, self.gutter_inputs(view, pid))
    }

    /// [`Self::layout_key`] by the mirrors as the last sync left them and the
    /// gutter `gutter` sizes, for a click, which aims at the frame on screen
    /// and passes the gutter it drew: a decoration set since is not drawn yet.
    pub(in crate::editor) fn drawn_layout_key(
        &self,
        view: &hume_engine::pipeline::EngineView,
        pid: hume_core::PaneId,
        size: hume_engine::pipeline::PaneSize,
        gutter: GutterInputs,
    ) -> LayoutKey {
        let bid = view.panes[pid].buffer_id();
        let doc = self.buffers.get(bid);
        let context = ContextSettings {
            enabled: doc.overrides.context_headers(&self.settings),
            outer_level: doc.overrides.context_outer_level(&self.settings),
        };
        // A pane holding no conceal lays out its buffer's raw text, so a
        // moving selection leaves the key alone.
        let revealed = if self.panes.entries[pid].render.has_conceals() {
            let sels = self.panes.entries.shown(&view.panes, pid).view(doc.text());
            RevealedLines::Lines(LineSet::from_ranges(sels.iter().map(|sel| sel.lines())))
        } else {
            RevealedLines::All
        };
        LayoutKey {
            inputs: DisplayLineInputs {
                format: self.format_key(view, pid),
                hidden: self.hidden_lines(view, pid).clone(),
                content_width: self.pane_geometry(view, pid, size, gutter).content_width,
                revealed,
            },
            size,
            scroll_margin: self.settings.scroll_margin,
            context,
            layers: doc
                .syntax
                .as_ref()
                .filter(|_| context.enabled)
                .and_then(Syntax::committed_gen),
        }
    }
}

/// What a pane shows: the lines of its body and of its scope header rows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(in crate::editor) struct ShownLines {
    /// The lines the pane lays out, end-exclusive, what `(pane-viewport-range
    /// pane)` returns: from the line on its top row, under any header row, to
    /// the last line with a row on screen, one cut off at the bottom edge or
    /// shown only by its virtual lines included, and the lines a fold hides
    /// under a shown fold head. A plugin provides a line's decorations while
    /// the line is in range. The lines under the header rows are in it
    /// because their layout decides which line the first body row shows, and
    /// a line still showing a virtual line must stay in it.
    ///
    /// Never points past the buffer's last *content* line (not ropey's
    /// phantom line past the structural trailing `\n`). A `height == 0` pane
    /// still reports its top line rather than an empty range.
    pub(in crate::editor) visible: ExclusiveRange<ContentLine>,
    /// The line each header row draws, top row first.
    pub(in crate::editor) headers: HeaderLines,
}

impl ShownLines {
    /// The lines `viewport` shows on `dlm`'s layout in a pane laid out as
    /// `rows`, `None` for a pane with no rows.
    pub(in crate::editor) fn read(
        dlm: &mut DisplayLineMap<'_>,
        viewport: &mut Viewport,
        content_lines: hume_rope::line::ContentLineCount,
        rows: Option<&PaneRows>,
    ) -> Self {
        let (top, bottom, headers) = match rows {
            Some(rows) => (rows.top(), rows.bottom(dlm), *rows.headers()),
            None => {
                let top = viewport.top_at(dlm);
                (top, top, HeaderLines::default())
            }
        };
        let end_line = dlm
            .hidden()
            .line_after_shown(bottom.line, 1)
            .min(content_lines.end_exclusive());
        Self {
            visible: ExclusiveRange::new(top.line, end_line),
            headers,
        }
    }

    /// Each header row's line as a range of that one line, top row first.
    pub(in crate::editor) fn header_ranges(
        &self,
    ) -> impl Iterator<Item = ExclusiveRange<ContentLine>> + '_ {
        self.headers.ranges().map(InclusiveRange::to_exclusive)
    }
}

/// The clusters a label can be drawn over on pane `pid`'s body rows between
/// frames ([`hume_engine::pane::Pane::label_runs`]), from the settled view
/// (`settle::settled_pane_rows`): none for a pane with no rows.
pub(in crate::editor) fn label_runs(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
) -> Vec<(ContentLine, ClusterRange)> {
    let size = state.pane_size(view, pid);
    let super::settle::SettledView { rows, key, .. } =
        super::settle::settled_pane_rows(state, view, pid, size);
    let Some(rows) = rows else {
        return Vec::new();
    };
    let pane = &mut view.panes[pid];
    let rope = state.buffers.get(pane.buffer_id()).text().rope();
    pane.label_runs(rope, &rows, key.inputs())
}

/// The lines pane `pid` shows between frames, for `(pane-viewport-range pane)`,
/// `(buffer-viewport-ranges buffer)` and the `OnViewportChanged` payload, read
/// from the settled view (`settle::settled_pane_rows`).
pub(in crate::editor) fn shown_lines(
    state: &mut EditorState,
    view: &mut EngineView,
    pid: PaneId,
) -> ShownLines {
    let size = state.pane_size(view, pid);
    let content_lines = state
        .buffers
        .get(view.panes[pid].buffer_id())
        .text()
        .content_line_count();
    let super::settle::SettledView {
        mut dlm,
        viewport,
        rows,
        ..
    } = super::settle::settled_pane_rows(state, view, pid, size);
    ShownLines::read(&mut dlm, viewport, content_lines, rows.as_ref())
}
