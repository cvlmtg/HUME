// Tab pages: `:tabnew`/`:tabclose`/`:tabnext`/`:tabprev`/`:tabmove`, their
// mappable `tab-goto-next`/`tab-goto-prev` siblings (`Ctrl-p t`/`Ctrl-p T`),
// and the tabline's own visibility setting. See `editor::tab`'s module doc for the
// model: a tab is a saved window layout, not a per-buffer strip.

use super::*;
use crate::editor::error::CommandError;
use crate::editor::tab::{TabId, switch_to_tab};
use hume_engine::pipeline::LayoutTree;
use hume_grid::Rect;
use hume_platform::dirs::Dirs;
use hume_scripting::host::{CommandDispatch, NativeCall};

#[test]
fn tabnew_opens_a_fresh_pane_in_a_new_tab_and_focuses_it() {
    let mut ed = editor_from("-[h]>ello\n");
    let pid_a = ed.view.focused_pane();
    let tab_a = ed.state.tabs.current();

    ed.execute_typed("tabnew", None).unwrap();

    assert_eq!(ed.state.tabs.len(), 2, ":tabnew must add a tab");
    assert_ne!(
        ed.state.tabs.current(),
        tab_a,
        "the new tab becomes current"
    );
    assert_ne!(
        ed.view.focused_pane(),
        pid_a,
        "focus moves to the new tab's own pane"
    );
    assert_eq!(
        ed.view.panes.len(),
        2,
        "the new tab's pane is a real, separate pane, not a rename of A's"
    );
    assert!(
        matches!(*ed.view.layout(), LayoutTree::Leaf(id) if id == ed.view.focused_pane()),
        "the new tab's layout is a fresh single-leaf tree, not inherited from A's"
    );
}

#[test]
fn tabnew_with_no_arg_views_the_same_buffer_as_the_source_pane() {
    let mut ed = editor_from("-[h]>ello\n");
    let bid_a = ed.focused_buffer_id();

    ed.execute_typed("tabnew", None).unwrap();

    assert_eq!(
        ed.focused_buffer_id(),
        bid_a,
        "a bare :tabnew views the same buffer as the tab it was opened from"
    );
}

#[test]
fn buffer_panes_lists_other_tabs_in_tab_order_each_focused_pane_first() {
    let mut ed = editor_from("-[h]>ello\n");
    let bid = ed.focused_buffer_id();
    let home = ed.view.focused_pane();
    ed.execute_typed("tabnew", None).unwrap();
    let last = ed.view.focused_pane();
    ed.execute_typed("tabprev", None).unwrap();
    ed.execute_typed("tabnew", None).unwrap();
    let middle = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let middle_focused = ed.view.focused_pane();
    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.view.focused_pane(), home, "setup: back on the first tab");

    assert_eq!(
        ed.state
            .buffer_panes(&ed.view, bid)
            .map(|(_, pid)| pid)
            .collect::<Vec<_>>(),
        vec![home, middle_focused, middle, last],
        "tabs in display order, each tab's focused pane before its others"
    );
}

/// `tab-new`: the mappable sibling of `:tabnew` with no path argument, for
/// `bind-key!`/`call!` callers that have no typed-command dispatch path.
/// Same assertions as `tabnew_opens_a_fresh_pane_in_a_new_tab_and_focuses_it`
/// and `tabnew_with_no_arg_views_the_same_buffer_as_the_source_pane`, since
/// both share the same `open_pane_as_new_tab` core.
#[test]
fn tab_new_mappable_command_opens_a_fresh_tab_viewing_the_focused_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    let pid_a = ed.view.focused_pane();
    let tab_a = ed.state.tabs.current();
    let bid_a = ed.focused_buffer_id();

    let pane = focused_pane(&ed);
    live_host!(ed)
        .run_command_sync(
            "tab-new",
            pane,
            NativeCall::default(),
            hume_scripting::Standing::for_test(None),
        )
        .expect("tab-new must not error");

    assert_eq!(ed.state.tabs.len(), 2, "tab-new must add a tab");
    assert_ne!(
        ed.state.tabs.current(),
        tab_a,
        "the new tab becomes current"
    );
    assert_ne!(
        ed.view.focused_pane(),
        pid_a,
        "focus moves to the new tab's own pane"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        bid_a,
        "the new tab views the same buffer as the source pane"
    );
}

#[test]
fn tabclose_is_refused_on_the_last_tab() {
    let mut ed = editor_from("-[h]>ello\n");
    let tab_a = ed.state.tabs.current();

    ed.execute_typed("tabclose", None).unwrap();

    assert_eq!(ed.state.tabs.len(), 1, "the only tab must survive");
    assert_eq!(ed.state.tabs.current(), tab_a);
    assert!(
        ed.state
            .status_msg
            .text()
            .is_some_and(|m| m.contains("last tab")),
        "refusal must report a status message, got {:?}",
        ed.state.status_msg
    );
}

#[test]
fn tabclose_frees_every_pane_the_closed_tab_owns_and_restores_the_previous_tab() {
    let mut ed = editor_from("-[h]>ello\n");
    let pid_a = ed.view.focused_pane();
    let tab_a = ed.state.tabs.current();

    ed.execute_typed("tabnew", None).unwrap();
    // A split inside the new tab: tabclose must free both of its panes,
    // not just the one that was focused.
    ed.execute_typed("split", None).unwrap();
    assert_eq!(ed.view.panes.len(), 3, "A, plus B's two split panes");

    ed.execute_typed("tabclose", None).unwrap();

    assert_eq!(ed.state.tabs.len(), 1);
    assert_eq!(ed.state.tabs.current(), tab_a);
    assert_eq!(
        ed.view.focused_pane(),
        pid_a,
        "focus returns to A's own pane"
    );
    assert_eq!(
        ed.view.panes.len(),
        1,
        "both of the closed tab's panes are gone, not just the focused one"
    );
    assert!(
        matches!(*ed.view.layout(), LayoutTree::Leaf(id) if id == pid_a),
        "A's own single-leaf layout is restored, not left as a dangling split"
    );
}

// ── Per-frame work follows the active tab ──────────────────────────────────────

/// A hidden tab's pane must not get decorated by `prepare_frame`, only
/// the active tab's own pane, even when both view the same buffer and the
/// same decoration data.
#[test]
fn a_hidden_tab_s_pane_keeps_its_decoration_state_until_its_tab_is_focused() {
    let mut ed = editor_from("-[h]>ello\n");
    let bid = ed.focused_buffer_id();

    ed.execute_typed("tabnew", None).unwrap();
    let pid_b = ed.view.focused_pane();
    ed.execute_typed("tabprev", None).unwrap();

    let scope = ed.view.registry.intern("ui.virtual");
    ed.state.config.decorations.set_virtual_lines(
        "test".to_string(),
        bid,
        vec![hume_decorations::VirtualLineEntry {
            line: hume_rope::line::ContentLine::new(0),
            content: hume_rope::spanned::SpannedText::plain("x".to_string()),
            side: hume_core::Side::After,
            scope,
        }],
    );

    frame(&mut ed, 80, 25);

    let virtual_lines_b = |ed: &Editor| ed.state.panes.entries[pid_b].render.virtual_lines();
    assert!(
        virtual_lines_b(&ed).is_empty(),
        "the hidden tab's pane, viewing the same buffer, must be left untouched"
    );

    ed.execute_typed("tabnext", None).unwrap();
    ed.settle();
    ed.prepare_frame(&mut hume_engine::pipeline::RenderContext::new());

    assert!(
        virtual_lines_b(&ed).contains_key(&hume_rope::line::ContentLine::new(0)),
        "B's pane must pick up the decoration once its tab is focused"
    );
}

/// A hidden tab's pane is sized against the current terminal when read
/// (`EditorState::pane_size`), so a resize while its tab is hidden reaches
/// it without the tab being focused again.
#[test]
fn a_hidden_tab_s_pane_takes_the_terminal_size_after_a_resize() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("tabnew", None).unwrap();
    let pid_b = ed.view.focused_pane();
    frame(&mut ed, 80, 25);
    let width_before = ed.pane_size(pid_b).width();
    assert!(
        width_before > 40,
        "setup: B sized to the wide terminal while active"
    );

    ed.execute_typed("tabprev", None).unwrap();

    // Resize while B is hidden: no switch back, no extra frame.
    frame(&mut ed, 40, 10);
    assert_ne!(
        ed.pane_size(pid_b).width(),
        width_before,
        "B's pane takes the new terminal size while its tab is hidden"
    );
}

#[test]
fn hiding_the_tab_bar_resizes_a_hidden_tab_s_pane_before_the_next_frame() {
    let (path, _f) = tall_file();
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("tabnew", Some(path.to_str().unwrap()))
        .unwrap();
    let pid_b = ed.view.focused_pane();
    ed.execute_typed("tabprev", None).unwrap();
    frame(&mut ed, 80, 25);

    ed.state.settings.tabline = crate::editor::settings::TablineVisibility::Never;
    let range = crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid_b).visible;

    // Two tabs show the bar under the `dynamic` default. Without it the pane
    // keeps 25 - 1 (statusline) = 24 rows.
    assert_eq!(range.end, hume_rope::line::ContentLine::new(24));
}

/// A hidden tab's pane whose cursor moved while hidden, as a plugin's
/// `set-selections!` can move it, answers `(pane-viewport-range)` with the lines
/// it shows once its tab is focused again. Two tabs leave 23 of 25 rows to
/// the pane, so line 80, held scroll-margin (3) rows above the bottom, puts
/// the top at 61.
#[test]
fn a_hidden_tab_s_pane_reports_the_range_its_tab_shows_when_focused() {
    let (path, _f) = tall_file();
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("tabnew", Some(path.to_str().unwrap()))
        .unwrap();
    let (pid_b, bid_b) = (ed.view.focused_pane(), ed.focused_buffer_id());
    frame(&mut ed, 80, 25);
    ed.execute_typed("tabprev", None).unwrap();
    frame(&mut ed, 80, 25);

    let text = ed.state.buffers.get(bid_b).text();
    let line_80 = text
        .line_to_char(hume_rope::line::RopeyLine::new(80))
        .index();
    let sels = sels_at(text, &[(line_80, line_80)], 0);
    ed.state
        .panes
        .entries
        .seeded_mut(pid_b, bid_b)
        .set_selections(sels, text);
    let hidden = crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid_b).visible;

    ed.execute_typed("tabnext", None).unwrap();
    frame(&mut ed, 80, 25);
    let shown = crate::editor::geometry::shown_lines(&mut ed.state, &mut ed.view, pid_b).visible;

    assert_eq!(hidden.start, hume_rope::line::ContentLine::new(61));
    assert_eq!(hidden, shown);
}

/// `:q` on a tab's own last pane closes the tab (Vim's placement), not the
/// editor: `view.panes.len()` is a global pool shared by every tab, so it
/// stays `> 1` here even though the active tab has just this one pane.
#[test]
fn quit_on_a_tab_s_last_pane_closes_the_tab() {
    let mut ed = editor_from("-[h]>ello\n");
    let tab_a = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    assert_eq!(ed.state.tabs.len(), 2);

    ed.execute_typed("quit", None).unwrap();

    assert!(
        !ed.state.should_quit,
        ":q with other tabs open must not quit"
    );
    assert_eq!(ed.state.tabs.len(), 1, "the tab closes");
    assert_eq!(ed.state.tabs.current(), tab_a, "focus returns to tab A");
}

/// `Ctrl-p c` stays pane-scoped: on a tab's own last pane it refuses with a
/// status message, even with other tabs open. `:q` owns closing the tab.
#[test]
fn close_pane_is_refused_on_a_tab_s_last_pane_with_other_tabs_open() {
    let mut ed = editor_from_kitty("-[h]>ello\n");
    let tab_b = {
        ed.execute_typed("tabnew", None).unwrap();
        ed.state.tabs.current()
    };

    ed.handle_key(key_ctrl('p'));
    ed.handle_key(key('c'));

    assert_eq!(ed.state.tabs.len(), 2, "no tab was closed");
    assert_eq!(ed.state.tabs.current(), tab_b);
    assert_eq!(ed.state.status_msg.text(), Some("cannot close last pane"));
}

/// Three tabs opened in order, the last one current.
fn three_tabs() -> (Editor, [TabId; 3]) {
    let mut ed = editor_from("-[h]>ello\n");
    let a = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    let b = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    let c = ed.state.tabs.current();
    assert_eq!(ed.state.tabs.order(), &[a, b, c], "setup: opened in order");
    (ed, [a, b, c])
}

#[test]
fn tabclose_on_the_leftmost_tab_focuses_its_right_neighbour() {
    let (mut ed, [tab_a, tab_b, _]) = three_tabs();

    ed.execute_typed("tabprev", None).unwrap();
    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(
        ed.state.tabs.current(),
        tab_a,
        "sanity: focused on A, leftmost"
    );

    ed.execute_typed("tabclose", None).unwrap();

    assert_eq!(
        ed.state.tabs.current(),
        tab_b,
        "closing the leftmost tab focuses its right neighbour, not a wrap to the last tab"
    );
}

/// The common case: closing a middle tab focuses its *right* neighbour,
/// Vim's own `:tabclose` default. Left-preference only kicks in for the
/// rightmost tab (see the test below), which this codebase implements as
/// its own default rather than opting into Vim 9.1's `'tabclose'=left`.
#[test]
fn tabclose_in_the_middle_focuses_its_right_neighbour() {
    let (mut ed, [_, tab_b, tab_c]) = three_tabs();

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(
        ed.state.tabs.current(),
        tab_b,
        "sanity: focused on B, middle"
    );

    ed.execute_typed("tabclose", None).unwrap();

    assert_eq!(
        ed.state.tabs.current(),
        tab_c,
        "closing a middle tab focuses its right neighbour, not the left one \
         `open_after_current`'s own insert-after-current placement came from"
    );
}

/// Left-preference is the fallback, reachable only from the rightmost tab
/// (there is no right neighbour to prefer).
#[test]
fn tabclose_on_the_rightmost_tab_focuses_its_left_neighbour() {
    let mut ed = editor_from("-[h]>ello\n");
    let tab_a = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    assert_eq!(ed.state.tabs.order(), &[tab_a, tab_b]);
    assert_eq!(
        ed.state.tabs.current(),
        tab_b,
        "sanity: focused on B, rightmost"
    );

    ed.execute_typed("tabclose", None).unwrap();

    assert_eq!(
        ed.state.tabs.current(),
        tab_a,
        "closing the rightmost tab falls back to its left neighbour"
    );
}

#[test]
fn splitting_inside_one_tab_never_touches_another_tab_s_layout() {
    // The defining property of "a tab is a saved layout": a split issued
    // while tab B is focused must never appear in tab A's own tree.
    let mut ed = editor_from("-[h]>ello\n");
    let tab_a_layout_before = ed.view.layout().clone();

    ed.execute_typed("tabnew", None).unwrap();
    ed.execute_typed("split", None).unwrap();
    assert!(matches!(*ed.view.layout(), LayoutTree::Split { .. }));

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(
        *ed.view.layout(),
        tab_a_layout_before,
        "switching back to A must restore its own untouched single-leaf layout"
    );
}

#[test]
fn tabnext_and_tabprev_wrap_around() {
    let (mut ed, [tab_a, tab_b, tab_c]) = three_tabs();

    ed.execute_typed("tabnext", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_a, "wraps from C to A");

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_c, "wraps back from A to C");

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_b);
}

#[test]
fn tabnext_and_tabprev_aliases_work() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();

    ed.execute_typed("tabp", None).unwrap();
    ed.execute_typed("tabn", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_b);
}

/// `:tabmove arg`'s resulting tab order. A move keeps the current tab and
/// its focused pane whether or not it succeeds.
fn tabmove(ed: &mut Editor, arg: &str) -> Result<Vec<TabId>, CommandError> {
    let tab = ed.state.tabs.current();
    let pane = ed.view.focused_pane();
    let result = ed.execute_typed("tabmove", Some(arg));
    assert_eq!(ed.state.tabs.current(), tab, ":tabmove {arg} keeps the tab");
    assert_eq!(ed.view.focused_pane(), pane, ":tabmove {arg} keeps focus");
    result.map(|()| ed.state.tabs.order().to_vec())
}

#[test]
fn tabmove_moves_the_current_tab_to_a_position_or_by_places() {
    /// The tab order `:tabmove` leaves, from the order before it.
    type Reorder = fn([TabId; 3]) -> [TabId; 3];
    let cases: &[(usize, &str, Reorder)] = &[
        (2, "1", |[a, b, c]| [c, a, b]),
        (2, "2", |[a, b, c]| [a, c, b]),
        (2, "3", |[a, b, c]| [a, b, c]),
        (2, "^", |[a, b, c]| [c, a, b]),
        (2, "$", |[a, b, c]| [a, b, c]),
        (2, "-1", |[a, b, c]| [a, c, b]),
        (2, "-2", |[a, b, c]| [c, a, b]),
        (0, "3", |[a, b, c]| [b, c, a]),
        (0, "2", |[a, b, c]| [b, a, c]),
        (0, "$", |[a, b, c]| [b, c, a]),
        (0, "+1", |[a, b, c]| [b, a, c]),
        (0, "+2", |[a, b, c]| [b, c, a]),
        (0, "+0", |[a, b, c]| [a, b, c]),
    ];
    for &(start, arg, expected) in cases {
        let (mut ed, tabs) = three_tabs();
        switch_to_tab(&mut ed.state, &mut ed.view, tabs[start]);
        assert_eq!(
            tabmove(&mut ed, arg).unwrap(),
            expected(tabs),
            ":tabmove {arg} from tab {start}"
        );
    }
}

#[test]
fn tabmove_refuses_a_place_with_no_tab_and_keeps_the_order() {
    let (mut ed, tabs) = three_tabs();
    for (arg, message) in [
        ("4", "no tab at position 4"),
        ("+1", "cannot move the tab past the last one"),
        ("-3", "cannot move the tab before the first one"),
    ] {
        let err = tabmove(&mut ed, arg).expect_err(arg);
        assert_eq!(err.message(), message);
        assert_eq!(ed.state.tabs.order(), &tabs, ":tabmove {arg} moves nothing");
    }
}

#[test]
fn tabm_is_tabmoves_alias() {
    let (mut ed, [a, b, c]) = three_tabs();

    ed.execute_typed("tabm", Some("1")).unwrap();

    assert_eq!(ed.state.tabs.order(), &[c, a, b]);
}

/// `Ctrl-p t` / `Ctrl-p T`: the mappable `tab-goto-next`/`tab-goto-prev`
/// siblings of `:tabnext`/`:tabprev`.
#[test]
fn ctrl_p_t_and_shift_t_cycle_tabs() {
    let mut ed = editor_from_kitty("-[h]>ello\n");
    let tab_a = ed.state.tabs.current();
    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();

    ed.handle_key(key_ctrl('p'));
    ed.handle_key(key('T'));
    assert_eq!(
        ed.state.tabs.current(),
        tab_a,
        "Ctrl-p T goes to the previous tab"
    );

    ed.handle_key(key_ctrl('p'));
    ed.handle_key(key('t'));
    assert_eq!(
        ed.state.tabs.current(),
        tab_b,
        "Ctrl-p t goes to the next tab"
    );
}

/// `tab-goto-next` dispatched via `call!`/`run_command_sync` (the path a
/// script hook or a custom Insert-mode keybinding reaches, not a keypress or
/// mouse click) must leave the outgoing pane exactly the way
/// `clicking_another_tab_while_in_insert_...` (`tests/mouse.rs`) proves the
/// mouse path does: every tab switch ends the outgoing sessions in
/// `focus::install_layout`, so this isn't a per-caller special case.
#[test]
fn tab_goto_next_via_call_while_in_insert_exits_insert_and_commits_the_outgoing_pane() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("other.txt");
    std::fs::write(&path, "zz\n").unwrap();

    // "  x\ncd\n": cursor on line 0's own trailing '\n', same setup as
    // `clicking_another_tab_while_in_insert_...`.
    let mut ed = editor_from("  x-[\n]>cd\n");
    let bid_a = ed.focused_buffer_id();
    ed.execute_typed("tabnew", Some(path.to_str().unwrap()))
        .unwrap();
    let bid_b = ed.focused_buffer_id();
    assert_ne!(bid_a, bid_b, "setup: distinct buffers");
    ed.execute_typed("tabprev", None).unwrap();

    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    // Enter copies "  " onto a new line and lands the cursor on that blank,
    // auto-indented line. The session's own autoindent record now names it,
    // so exiting Insert now will trim it.
    assert_eq!(
        ed.state.buffers.get(bid_a).text().to_string(),
        "  x\n  \ncd\n",
        "setup: blank auto-indented line pending string-trim-both"
    );
    assert_eq!(ed.state.mode(), Mode::Insert, "setup: still typing in A");

    let pane = focused_pane(&ed);
    live_host!(ed)
        .run_command_sync(
            "tab-goto-next",
            pane,
            NativeCall::default(),
            hume_scripting::Standing::for_test(None),
        )
        .expect("tab-goto-next must not error");

    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "leaving A via call! must exit Insert, same as a pane click"
    );
    assert_eq!(
        ed.state.buffers.get(bid_a).text().to_string(),
        "  x\n\ncd\n",
        "A's blank auto-indented line's whitespace must have been trimmed on exit"
    );
    assert_eq!(
        ed.state.buffers.get(bid_b).text().to_string(),
        "zz\n",
        "B's own buffer must be untouched by A's exit"
    );
}

// ── `tabline` setting ─────────────────────────────────────────────────────────

#[test]
fn tabline_dynamic_default_hides_with_one_tab_and_shows_with_two() {
    let mut ed = editor_from("-[h]>ello\n");
    frame(&mut ed, 40, 10);
    assert_eq!(
        ed.screen_layout().tabbar_area().height,
        0,
        "one tab: tabline stays hidden under the 'dynamic' default"
    );

    ed.execute_typed("tabnew", None).unwrap();
    ed.settle();
    ed.prepare_frame(&mut hume_engine::pipeline::RenderContext::new());
    assert_eq!(
        ed.screen_layout().tabbar_area().height,
        1,
        "two tabs: tabline must show under the 'dynamic' default"
    );
}

#[test]
fn tabline_never_stays_hidden_even_with_multiple_tabs() {
    // Scheme round-tripping `set-option!` down to this same field is covered
    // by `settings::tests::set_global_tabline`. This test only needs to
    // confirm the tabline sync itself honors the setting once written.
    let mut ed = editor_from("-[h]>ello\n");
    ed.state.settings.tabline = crate::editor::settings::TablineVisibility::Never;
    ed.execute_typed("tabnew", None).unwrap();
    frame(&mut ed, 40, 10);

    assert_eq!(ed.screen_layout().tabbar_area().height, 0);
}

/// A hidden tabline must skip building any `TabEntry` at all. The bar's
/// rows control whether it paints, but `sync_tabline_view`'s fast path for
/// the hidden case returns before the per-tab loop runs.
#[test]
fn hidden_tabline_populates_no_entries() {
    let mut ed = editor_from("-[h]>ello\n");
    frame(&mut ed, 40, 10);

    assert_eq!(ed.screen_layout().tabbar_area().height, 0);
    assert!(ed.state.tabline_view.read().tabs.is_empty());
}

/// Once a narrow terminal has scrolled the tab bar forward to keep the
/// active (last-opened) tab in view, widening the terminal enough to fit
/// every tab must retreat the window back to 0, not leave earlier tabs
/// hidden behind a scroll position the row no longer needs.
#[test]
fn widening_the_terminal_after_scrolling_brings_earlier_tabs_back() {
    let mut ed = editor_from("-[h]>ello\n");
    for _ in 0..5 {
        ed.execute_typed("tabnew", None).unwrap();
    }
    assert_eq!(ed.state.tabs.len(), 6);

    // Narrow enough that only one "*scratch*" tab at a time fits. Forces
    // scroll to advance well past 0 to keep the active (last) tab visible.
    frame(&mut ed, 20, 10);
    assert!(
        ed.state.tabline_view.read().scroll > 0,
        "setup: narrow terminal must have scrolled"
    );

    // Wide enough that all six now fit together.
    frame(&mut ed, 200, 10);
    assert_eq!(
        ed.state.tabline_view.read().scroll,
        0,
        "widening must retreat the scroll window back to 0"
    );
}

/// The same retreat must happen when tabs close down to a count that fits
/// the row already open, not only when the terminal itself widens.
#[test]
fn tabclose_down_to_a_fitting_count_resets_the_scroll_window() {
    let mut ed = editor_from("-[h]>ello\n");
    for _ in 0..5 {
        ed.execute_typed("tabnew", None).unwrap();
    }

    // Wide enough to fit two "*scratch*" tabs at once, not six.
    frame(&mut ed, 30, 10);
    assert!(
        ed.state.tabline_view.read().scroll > 0,
        "setup: six tabs at this width must have scrolled"
    );

    for _ in 0..4 {
        ed.execute_typed("tabclose", None).unwrap();
    }
    assert_eq!(ed.state.tabs.len(), 2, "setup: down to two tabs");
    ed.settle();
    ed.prepare_frame(&mut hume_engine::pipeline::RenderContext::new());
    assert_eq!(
        ed.state.tabline_view.read().scroll,
        0,
        "two tabs fit together at this width: the window must reset"
    );
}

/// Full-frame render with two tabs open: the active one styled distinctly,
/// a `│` separator between them, and the pane content below unaffected.
/// `lib.rs`'s tab shows no dirty marker; `*scratch*`'s label comes from the
/// buffer that both tabs shared before `:tabnew <path>` opened a second one.
#[test]
fn two_tabs_render_with_the_active_one_styled_distinctly() {
    use super::render_snapshot::render_to_styled_string;

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("lib.rs");
    std::fs::write(&path, "fn lib() {}\n").unwrap();

    let mut ed = editor_from("-[a]>bc\n");
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.execute_typed("tabnew", Some(path.to_str().unwrap()))
        .unwrap();

    let rect = Rect::new(0, 0, 40, 4);
    let full = render_to_styled_string(&mut ed, rect);
    // The statusline (last row) shows the tempdir's own absolute path,
    // randomized per test run, trimmed so the pinned snapshot covers only
    // the deterministic tabline + pane content this test actually exercises.
    let without_statusline: String = full.lines().take(3).collect::<Vec<_>>().join("\n");
    insta::assert_snapshot!(without_statusline);
}

#[test]
fn tabline_always_shows_even_with_one_tab() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.state.settings.tabline = crate::editor::settings::TablineVisibility::Always;
    frame(&mut ed, 40, 10);

    assert_eq!(ed.screen_layout().tabbar_area().height, 1);
}

/// `close_tab`'s Insert-session teardown reads and writes exclusively through pool-based lookups
/// (`focused_buffer_id` indexes `view.panes` directly by id, never through
/// `view.layout`), so it resolves correctly whether or not `view.layout`
/// has been swapped to the survivor's tree yet. Running the teardown before
/// that swap closes a *structural* inconsistency window (layout and focus
/// transiently naming different tabs) that no current consumer observes.
/// This test pins that the closing tab's own
/// edit lands on its own buffer, not the survivor's, so a future consumer
/// that *does* resolve through the layout during teardown stays correct too.
#[test]
fn tabclose_while_in_insert_exits_insert_and_commits_the_outgoing_pane() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("other.txt");
    std::fs::write(&path, "zz\n").unwrap();

    // "  x\ncd\n": cursor on line 0's own trailing '\n', same setup as
    // `click_after_blank_line_trim_lands_on_correct_char` (mouse.rs).
    let mut ed = editor_from("  x-[\n]>cd\n");
    let tab_closing = ed.state.tabs.current();
    let bid_closing = ed.focused_buffer_id();

    ed.execute_typed("tabnew", Some(path.to_str().unwrap()))
        .unwrap();
    let tab_survivor = ed.state.tabs.current();
    assert_ne!(tab_closing, tab_survivor, "setup: distinct tabs");

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_closing, "setup: back on A");

    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    // Enter copies "  " onto a new line and lands the cursor on that blank,
    // auto-indented line. The session's own autoindent record now names it,
    // so leaving Insert now will trim it.
    assert_eq!(
        ed.state.buffers.get(bid_closing).text().to_string(),
        "  x\n  \ncd\n",
        "setup: blank auto-indented line pending string-trim-both"
    );
    assert_eq!(ed.state.mode(), Mode::Insert, "setup: still typing in A");

    ed.execute_typed("tabclose", None).unwrap();

    assert_eq!(
        ed.state.tabs.current(),
        tab_survivor,
        ":tabclose must land on the survivor tab"
    );
    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "closing a tab from Insert must exit Insert, same as any other focus switch"
    );
    assert_eq!(
        ed.state.buffers.get(bid_closing).text().to_string(),
        "  x\n\ncd\n",
        "the closing tab's own blank auto-indented line must have been trimmed on exit, \
         not left uncommitted or applied to the survivor"
    );
}

/// `prepare_frame`'s scroll pass only ever visits *active-tab* panes, so a
/// background tab's pane is not observed while it is hidden. Returning to it
/// at unchanged terminal geometry must still re-arm `on-viewport-changed`.
/// A stale `last_shown_lines` entry matching on return would leave a
/// viewport-driven consumer (LSP inlay hints) pinned to whatever it last saw
/// before the tab went to the background.
#[test]
fn returning_to_a_background_tab_at_unchanged_geometry_still_refires_viewport_change() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let tab_a = ed.state.tabs.current();

    ed.execute_typed("tabnew", None).unwrap();
    let tab_b = ed.state.tabs.current();
    let bid_b = ed.focused_buffer_id();
    seed_frame(&mut ed, 40, 10); // B observed once while its own tab is active

    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_a, "setup: back on A");
    seed_frame(&mut ed, 40, 10); // same 40x10 geometry throughout: only which
    // tab is active changes from here on

    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(register-hook! 'on-viewport-changed (lambda (pane range headers)
             (set-buffer-option! pane "indent-width" (+ 1 (get-buffer-option pane "indent-width")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    ed.execute_typed("tabnext", None).unwrap();
    assert_eq!(ed.state.tabs.current(), tab_b, "setup: back on B");
    frame(&mut ed, 40, 10);

    ed.drain_async_sources();
    ed.settle();

    assert_eq!(
        ed.state.buffers.get(bid_b).overrides.indent_width,
        Some(default_settings().indent_width + 1),
        "returning to B's tab at unchanged geometry must still re-fire on-viewport-changed"
    );
}

/// `last_shown_lines`'s key includes the `buffer_id`, so a pane switching
/// buffers (`:e`, `:b#`) at an unchanged range must re-arm
/// `on-viewport-changed` for the newly-shown buffer. Single pane, single
/// tab. This is the
/// same-tab twin of `returning_to_a_background_tab_...` above, which covers
/// the pane-dropped-from-the-active-set cause instead.
#[test]
fn switching_buffer_in_place_at_unchanged_geometry_still_refires_viewport_change() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    seed_frame(&mut ed, 40, 10); // seeds last_shown_lines[pid] keyed on A's buffer

    let file_tmp = tempfile::tempdir().unwrap();
    let file = file_tmp.path().join("second.txt");
    std::fs::write(&file, "hi\n").unwrap();

    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(register-hook! 'on-viewport-changed (lambda (pane range headers)
             (set-buffer-option! pane "indent-width" (+ 1 (get-buffer-option pane "indent-width")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    let bid_b = ed.focused_buffer_id();

    frame(&mut ed, 40, 10); // identical visible range, only buffer_id differs

    ed.drain_async_sources();
    ed.settle();

    assert_eq!(
        ed.state.buffers.get(bid_b).overrides.indent_width,
        Some(default_settings().indent_width + 1),
        "switching buffer in place at an unchanged visible range must still \
         re-fire on-viewport-changed"
    );
}

/// A pane's debounced `on-viewport-changed` timer must not fire with its
/// frozen bounds if the pane's tab went to the background before the timer
/// came due. `prepare_frame`'s own housekeeping (dropping
/// `last_shown_lines`, retiring `viewport_debounce` on close) only runs
/// for a pane no longer in the pool at all (a background-tab pane still is),
/// and the timer can come due from `settle()`'s drain, which runs
/// *before* that housekeeping even sees the pane leave the active set. The
/// guard belongs in `queue_viewport_change` itself, the one chokepoint
/// every fire (this debounce timer, a config reload's resync) goes through.
#[test]
fn a_pending_debounced_viewport_change_does_not_fire_for_a_pane_that_went_background_first() {
    let tmp = tempfile::tempdir().unwrap();
    // A second, distinct file for the new tab: `tabnew` with no argument
    // would instead duplicate A's own pane onto its same buffer, which
    // would still legitimately re-arm and fire for bid_a from the new
    // pane, defeating the point of backgrounding it.
    let other = tmp.path().join("other.txt");
    std::fs::write(&other, "hi\n").unwrap();

    let mut ed = editor_from("-[a]>bc\ndef\nghi\njkl\nmno\n");
    ed.state.settings.hook_viewport_debounce_ms = 0;
    let bid_a = ed.focused_buffer_id();
    seed_frame(&mut ed, 40, 3); // baseline last_shown_lines[pid_a] at top_line 0

    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(register-hook! 'on-viewport-changed (lambda (pane range headers)
             (set-buffer-option! pane "indent-width" (+ 1 (get-buffer-option pane "indent-width")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    // Scroll A, arming its debounce timer (ms=0, so due on the very next drain).
    seek_to_line(&mut ed, 4);
    frame(&mut ed, 40, 3);

    // Switch away before that timer is drained. The dispatch alone, no
    // frame in between, mirrors a tab-switch keypress landing right after
    // the scroll that armed the timer.
    ed.execute_typed("tabnew", Some(other.to_str().unwrap()))
        .unwrap();

    // The new tab's own next frame drains the still-pending timer, inside
    // its `settle()`, which runs before this same frame's own housekeeping
    // drops pid_a's `last_shown_lines`. Must not fire on-viewport-changed for A.
    // (It legitimately arms and fires for the new tab's own buffer, but that's
    // not under test here.)
    frame(&mut ed, 40, 3);
    ed.drain_async_sources();
    ed.settle();

    assert_eq!(
        ed.state.buffers.get(bid_a).overrides.indent_width,
        None,
        "a pane's tab going to the background before its debounce timer fires \
         must suppress that fire, not deliver it with frozen bounds"
    );

    // Returning to A must still re-fire, at whatever its (unchanged) geometry
    // now is. The suppression above must not have also skipped this.
    ed.execute_typed("tabprev", None).unwrap();
    frame(&mut ed, 40, 3);
    ed.drain_async_sources();
    ed.settle();

    assert_eq!(
        ed.state.buffers.get(bid_a).overrides.indent_width,
        Some(default_settings().indent_width + 1),
        "returning to A's tab must still re-fire on-viewport-changed exactly once"
    );
}

/// A `TablineViewState` rebuild costs one allocating `display_name()` call
/// per tab plus an O(n²) scroll probe, so `tabline_signature` gates it to
/// frames where something about the tab bar changed. This pins that a
/// second `prepare_frame` with nothing tab-affecting in between really does
/// skip it, not just happen to recompute an identical result.
#[test]
fn sync_tabline_view_skips_the_rebuild_when_nothing_changed() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.execute_typed("tabnew", None).unwrap();
    frame(&mut ed, 40, 10);

    // A value a real rebuild always overwrites: the scroll probe runs
    // unconditionally whenever the rebuild itself runs at all.
    let mut forced = ed.state.tabline_view.read().clone();
    forced.scroll = 9999;
    ed.state.tabline_view.set(forced);

    frame(&mut ed, 40, 10);

    assert_eq!(
        ed.state.tabline_view.read().scroll,
        9999,
        "an unchanged signature must skip the rebuild entirely, not just \
         recompute the same scroll value"
    );
}
