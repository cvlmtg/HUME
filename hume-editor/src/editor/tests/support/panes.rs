//! Splitting, sizing and scrolling panes.

use hume_core::{BufferId, Count, PaneId};
use hume_scripting::host::{CommandDispatch, NativeCall};

use super::{live_host, set_cursor, sized_editor};
use crate::editor::Editor;

/// `ed`'s focused pane paired with the buffer it shows: the pane a test
/// hands a command or a pane-taking host call, as dispatch does for a key.
pub(in crate::editor::tests) fn focused_pane(ed: &Editor) -> hume_core::PaneRef {
    hume_core::PaneRef::new(ed.focused_buffer_id(), ed.view.focused_pane())
}

/// The width of each of `panes` on screen.
pub(in crate::editor::tests) fn widths(ed: &Editor, panes: &[PaneId]) -> Vec<u16> {
    panes.iter().map(|&p| ed.pane_size(p).width()).collect()
}

/// The height of each of `panes` on screen.
pub(in crate::editor::tests) fn heights(ed: &Editor, panes: &[PaneId]) -> Vec<u16> {
    panes.iter().map(|&p| ed.pane_size(p).height()).collect()
}

/// `a | b | c` on the 80×25 terminal, 26 columns each once the two seams
/// take theirs, focused on `b`.
pub(in crate::editor::tests) fn width_split_of_three_focused_on_the_middle() -> (Editor, [PaneId; 3])
{
    let mut ed = sized_editor("-[h]>ello\n");
    let a = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let b = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let c = ed.view.focused_pane();
    ed.state.focus.set_for_test(&mut ed.view, b);
    pretty_assertions::assert_eq!(widths(&ed, &[a, b, c]), vec![26, 26, 26], "setup");
    (ed, [a, b, c])
}

/// Splits the focused pane with `pane-vsplit` and returns the new pane,
/// which the split focuses. Both panes show the same buffer.
pub(in crate::editor::tests) fn vsplit_focused(ed: &mut Editor) -> PaneId {
    let pane = focused_pane(ed);
    live_host!(ed)
        .run_command_sync(
            "pane-vsplit",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("pane-vsplit succeeds");
    ed.view.focused_pane()
}

/// Split the focused pane so B (a sibling on the same buffer) survives, then
/// close the original pane A while it's focused, leaving A's slot vacant
/// with no new pane reusing it. Returns `(pid_a, bid)`, the closed pane's own
/// id (now stale) and the buffer both panes viewed.
///
/// Shared setup for `pane_state`'s trusted-mint (`ensure`) and
/// liveness-checked (`try_ensure`) tests against a closed pane whose slot was
/// never reused, as opposed to the reused-slot case, which needs its own,
/// different setup.
pub(in crate::editor) fn close_pane_leaving_slot_vacant(ed: &mut Editor) -> (PaneId, BufferId) {
    use hume_core::PaneRef;

    let pid_a = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();

    vsplit_focused(ed);

    ed.state.focus.set_for_test(&mut ed.view, pid_a);
    live_host!(ed)
        .run_command_sync(
            "pane-close",
            PaneRef::new(bid, pid_a),
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("pane-close must succeed");
    assert_ne!(
        ed.view.focused_pane(),
        pid_a,
        "setup: closing A must move focus off it"
    );

    (pid_a, bid)
}

/// Pin the focused pane to `WrapMode::None`, so a display line is a buffer
/// line regardless of the global default, which wraps (`DEFAULT_WRAP_STYLE`,
/// `hume-engine/src/pane.rs`). Shared by every test that reasons about
/// buffer-line columns or viewport rows rather than display-line wrapping.
pub(in crate::editor::tests) fn pin_no_wrap(ed: &mut Editor) {
    pin_wrap(ed, hume_engine::pane::WrapMode::None);
}

/// Pin the focused pane to `mode`, leaving no saved mode to restore.
pub(in crate::editor::tests) fn pin_wrap(ed: &mut Editor, mode: hume_engine::pane::WrapMode) {
    let focused_pid = ed.view.focused_pane();
    ed.view.panes[focused_pid].set_wrap(hume_engine::pane::WrapOverride {
        mode: Some(mode),
        saved: None,
    });
}

/// Pane `pid`'s layout key by its mirrors as the last sync left them and its
/// gutter as the models have it now.
pub(in crate::editor::tests) fn mirrored_key(
    ed: &Editor,
    pid: PaneId,
) -> crate::editor::geometry::LayoutKey {
    let gutter = ed.state.gutter_inputs(&ed.view, pid);
    ed.state
        .drawn_layout_key(&ed.view, pid, ed.pane_size(pid), gutter)
}

/// The sign column's gutter width for pane `pid`.
pub(in crate::editor::tests) fn sign_column_width(ed: &Editor, pid: PaneId) -> u8 {
    ed.state.gutter_inputs(&ed.view, pid).sign_width
}

/// The lines pane `pid` showed on the last frame.
pub(in crate::editor::tests) fn visible_lines(ed: &Editor, pid: PaneId) -> std::ops::Range<usize> {
    let range = ed.last_shown_lines[&pid].1.visible;
    range.start.index()..range.end.index()
}

/// Move the focused pane's primary cursor to the start of buffer line `line`.
/// Avoids depending on a specific motion command.
pub(in crate::editor::tests) fn seek_to_line(ed: &mut Editor, line: usize) {
    let head = hume_rope::lines::line_start_char(
        ed.doc().text().rope(),
        hume_rope::line::RopeyLine::new(line),
    )
    .index();
    set_cursor(ed, head);
}

/// Moves the focused pane's view to line 0 without moving the cursor, as
/// no scroll command does: each one carries the cursor along. The pane is
/// parked when that leaves its cursor outside the scroll-margin band, as
/// after a view move.
pub(in crate::editor::tests) fn park_view_at_top(ed: &mut Editor) {
    let pid = ed.view.focused_pane();
    ed.pane_viewport_mut(pid)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(0),
            0,
        ));
    let size = ed.pane_size(pid);
    crate::editor::settle::sync_after_move(&mut ed.state, &mut ed.view, pid, size);
}
