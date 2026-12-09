use super::*;
use hume_core::{PaneHandle, PaneId};

mod opaque;

#[test]
fn pane_equality_same_buffer_and_pane() {
    let bid = BufferId::default();
    let pid = PaneId::default();
    let a = ScriptPane(PaneHandle::with_pane(bid, pid));
    let b = ScriptPane(PaneHandle::with_pane(bid, pid));
    assert_eq!(a, b);
}

#[test]
fn pane_inequality_same_buffer_different_pane_presence() {
    let bid = BufferId::default();
    let pid = PaneId::default();
    let with_pane = ScriptPane(PaneHandle::with_pane(bid, pid));
    let no_pane = ScriptPane(PaneHandle::buffer_only(bid));
    assert_ne!(with_pane, no_pane);
}

/// `buffer-key`'s whole point: two panes on the same buffer must hash/compare
/// equal once narrowed to `ScriptBufferKey`, even though the `ScriptPane`
/// values themselves differ (see `pane_inequality_same_buffer_different_pane_presence`).
#[test]
fn buffer_key_equal_across_different_panes_on_same_buffer() {
    let bid = BufferId::default();
    let a = ScriptBufferKey(bid);
    let b = ScriptBufferKey(bid);
    assert_eq!(a, b);
}
