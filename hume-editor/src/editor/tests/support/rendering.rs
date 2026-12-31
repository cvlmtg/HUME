//! Drawing frames, and what they show.

use hume_core::PaneId;
use hume_decorations::LineHighlight;
use hume_engine::types::ScopeId;

use super::bc;
use crate::editor::Editor;

/// Draw a frame at the terminal size `ed` last recorded, as the run loop
/// does before it reads each event: a mouse event hit-tests against the
/// layout a frame drew.
pub(in crate::editor::tests) fn draw(ed: &mut Editor) {
    let area = ed.view.terminal_area();
    ed.render_to_buf(area);
}

/// Runs the write-side pipeline (`prepare_frame`) at a given terminal size,
/// needed before any test that depends on the synced view of a frame
/// (paging, scroll clamping), or on a decoration store
/// write reaching its pane-side `Arc` (signs, highlights, virtual lines):
/// `settle` runs any queued hook (e.g. `on-diagnostics-changed`) that writes
/// the store, `prepare_frame` is what syncs it into the pane's own view.
/// Returns the `RenderContext` `prepare_frame` filled. Most callers drop it,
/// but a test that needs `cursor_content_pos` back reads it off the result
/// instead of re-driving the same three calls by hand.
pub(in crate::editor::tests) fn frame(
    ed: &mut Editor,
    width: u16,
    height: u16,
) -> hume_engine::pipeline::RenderContext {
    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(width, height);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    ctx
}

/// `frame` at a fixed 80x25 default: every sign test's own frame-drive
/// step.
pub(in crate::editor::tests) fn render(ed: &mut Editor) {
    frame(ed, 80, 25);
}

/// A `frame` that leaves no viewport-debounce timer pending afterward, for
/// a test that seeds baseline state, then registers a real
/// `on-viewport-changed` hook and does something slow (`eval_with_real_host`
/// builds a whole interpreter from disk) before observing the *next* viewport
/// change. Plain `frame` leaves a real timer armed (`viewport_debounce_ms`,
/// default 80ms); if enough wall-clock time passes before the next drain, it
/// fires for real, reading the pane's *current* (by then transitioned)
/// state per `timer_bridge.rs`'s documented fire-site contract, and
/// double-counts whatever the test goes on to observe. Zeroing the debounce
/// and fully settling (not just draining: an unprocessed-but-queued event
/// resurfaces the same problem one layer up, in `pending_work`) retires this
/// frame's timer while nothing is registered to observe it, regardless of
/// how slow the caller's next step is.
///
/// The zeroed debounce is a permanent pin, not a save/restore: every caller
/// wants immediate-fire semantics for the rest of its body too.
pub(in crate::editor::tests) fn seed_frame(ed: &mut Editor, width: u16, height: u16) {
    ed.state.settings.hook_viewport_debounce_ms = 0;
    frame(ed, width, height);
    ed.settle();
}

/// The text drawn at one grid cell. A wide glyph's continuation cell holds
/// no text of its own, so this reads it as the blank it visually is.
pub(in crate::editor::tests) fn cell(buf: &hume_grid::Grid, x: u16, y: u16) -> String {
    buf.cell(x, y).unwrap().text().to_string()
}

/// The cursor's row on the next frame, `None` when it is off screen.
pub(in crate::editor::tests) fn cursor_row(
    ed: &mut Editor,
    width: u16,
    height: u16,
) -> Option<u16> {
    frame(ed, width, height)
        .cursor_content_pos
        .map(|(_, row)| row)
}

/// Settles until no timer is scheduled or queued and no `spawn-async!` job
/// is outstanding: every pending timer has fired and its thunk has run,
/// including timers those thunks schedule, and every job they started has
/// reported. A fixed sleep before `settle()` is too short under load and too
/// long otherwise.
///
/// The first `settle` is what schedules a timer an earlier event queued. A
/// scripted LSP reply lands one `settle` after the request that provoked it,
/// so the editor must be idle after two in a row. A request left unanswered
/// does not hold the wait, and work that never finishes fails the test after
/// 5s.
pub(in crate::editor::tests) fn settle_until_idle(ed: &mut Editor) {
    let idle = |ed: &Editor| ed.timers.is_empty() && ed.state.config.async_jobs.is_empty();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ed.settle();
        if idle(ed) {
            ed.settle();
            if idle(ed) {
                return;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "a timer or job was still pending after 5s"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// `name`'s already-interned `ScopeId`. Panics if a setter hasn't interned
/// it yet, so a test asserting against the wrong scope name fails loudly
/// here rather than passing on a coincidental default.
pub(in crate::editor::tests) fn scope(ed: &Editor, name: &str) -> ScopeId {
    ed.view
        .registry
        .get(name)
        .unwrap_or_else(|| panic!("scope '{name}' must already be interned"))
}

/// Inverse of `scope`: the name a `ScopeId` a decoration entry carries was
/// interned under.
pub(in crate::editor::tests) fn scope_name(ed: &Editor, id: ScopeId) -> &str {
    ed.view.registry.name_of(id)
}

/// The gutter sign map synced onto pane `pid`: the read side every
/// `set-signs!`/`register-sign-source!` test asserts against.
pub(in crate::editor::tests) fn pane_signs(
    ed: &Editor,
    pid: PaneId,
) -> rustc_hash::FxHashMap<
    hume_rope::line::ContentLine,
    Vec<hume_engine::builtins::sign_column::Sign>,
> {
    ed.state.panes.entries[pid].render.signs()
}

/// The highlight spans synced onto pane `pid`'s given tier (bracket, search,
/// diagnostics, or extra): the read side every highlight test asserts
/// against.
pub(in crate::editor::tests) fn pane_highlights(
    ed: &Editor,
    pid: PaneId,
    tier: hume_engine::providers::HighlightTier,
) -> Vec<LineHighlight> {
    ed.state.panes.entries[pid].render.highlights(tier)
}

/// [`pane_highlights`] without their scopes, as `(line, start byte, end
/// byte)`.
pub(in crate::editor::tests) fn pane_highlight_bytes(
    ed: &Editor,
    pid: PaneId,
    tier: hume_engine::providers::HighlightTier,
) -> Vec<(usize, usize, usize)> {
    pane_highlights(ed, pid, tier)
        .into_iter()
        .map(|LineHighlight { line, bytes, .. }| {
            (line.index(), bytes.start.index(), bytes.end.index())
        })
        .collect()
}

/// The highlight of bytes `start..end` of `line` in `scope`.
pub(in crate::editor::tests) fn line_highlight(
    line: usize,
    start: usize,
    end: usize,
    scope: ScopeId,
) -> LineHighlight {
    LineHighlight {
        line: hume_rope::line::ContentLine::new(line),
        bytes: hume_rope::offset::ExclusiveRange::new(bc(start), bc(end)),
        scope,
    }
}
