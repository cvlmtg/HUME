//! Dirty-buffer tracking, `:q`/`:qa` semantics, and writing.

use super::*;
use pretty_assertions::assert_eq;

// ── Dirty-buffer tracking and :q guard ───────────────────────────────────────

#[test]
fn fresh_editor_is_not_dirty() {
    let ed = editor_from("-[h]>ello\n");
    assert!(!focused_unsaved(&ed));
}

#[test]
fn typing_in_insert_mode_makes_dirty() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed));
}

#[test]
fn colon_w_marks_buffer_clean() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    // Make the buffer dirty.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed));
    // Write: should clear dirty flag.
    for ch in ":w".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();
    assert!(!focused_unsaved(&ed));
}

#[test]
fn colon_q_on_dirty_buffer_refuses() {
    let mut ed = editor_from("-[h]>ello\n");
    // Make dirty.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    // :q should refuse.
    for ch in ":q".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert!(!ed.state.should_quit);
    let name = ed.state.buffers.get(ed.focused_buffer_id()).display_name();
    assert_eq!(status(&ed), format!("{name} has unsaved changes. Use :q!"));
}

#[test]
fn colon_e_on_a_dirty_file_buffer_refuses_and_names_it() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    type_cmd(&mut ed, ":e");

    let name = ed.state.buffers.get(ed.focused_buffer_id()).display_name();
    assert_eq!(status(&ed), format!("{name} has unsaved changes. Use :e!"));
    assert!(focused_unsaved(&ed), "a refused reload keeps the edits");
}

#[test]
fn colon_q_bang_on_dirty_buffer_quits() {
    let mut ed = editor_from("-[h]>ello\n");
    // Make dirty.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    // :q! should quit regardless.
    for ch in ":q!".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert!(ed.state.should_quit);
}

#[test]
fn colon_q_on_clean_buffer_quits() {
    let mut ed = editor_from("-[h]>ello\n");
    // Text is fresh (not dirty), so :q should quit.
    for ch in ":q".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert!(ed.state.should_quit);
}

// ── :q multi-buffer behavior ──────────────────────────────────────────────────

#[test]
fn colon_q_view_buffer_with_real_buffer_switches_not_quits() {
    // :q on a view buffer when a real (file) buffer is also open should
    // close the view buffer and switch to the file buffer, not exit hume.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let file_buf = ed.focused_buffer_id();
    // Open a read-only view buffer (simulates :messages).
    ed.open_read_only_view(
        FocusedPane::current(&ed.view),
        &view_label("test-view"),
        "log line\n",
        Some(hume_rope::line::ContentLine::new(0)),
    );
    let view_buf = ed.focused_buffer_id();
    assert_ne!(file_buf, view_buf, "must have switched to view buffer");

    type_cmd(&mut ed, ":q");

    assert!(
        !ed.state.should_quit,
        ":q must not exit when a real buffer remains"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        file_buf,
        ":q must switch focus back to the file buffer"
    );
    assert_eq!(ed.state.buffers.len(), 1, "view buffer must be removed");
}

#[test]
fn colon_q_real_buffer_with_clean_scratch_quits() {
    // An empty scratch buffer is disposable: :q on the last file buffer should
    // exit rather than parking on the scratch.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let file_buf = ed.focused_buffer_id();
    ed.open_scratch(hume_editing::text::BufferText::empty());
    ed.enter_buffer(FocusedPane::current(&ed.view), file_buf);

    type_cmd(&mut ed, ":q");

    assert!(
        ed.state.should_quit,
        ":q must exit when the only remaining buffer is an empty scratch"
    );
}

#[test]
fn colon_q_with_dirty_scratch_remaining_stays() {
    // A scratch buffer with unsaved edits is worth preserving: :q on the file
    // buffer must switch to the dirty scratch rather than discard it.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let file_buf = ed.focused_buffer_id();
    let scratch_id = ed.open_scratch(hume_editing::text::BufferText::empty());

    // Dirty the scratch by switching to it and typing into it.
    ed.enter_buffer(FocusedPane::current(&ed.view), scratch_id);
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed), "scratch must be dirty");

    ed.enter_buffer(FocusedPane::current(&ed.view), file_buf);

    type_cmd(&mut ed, ":q");

    assert!(
        !ed.state.should_quit,
        ":q must not exit when a dirty scratch remains"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        scratch_id,
        ":q must switch to the dirty scratch buffer"
    );
}

#[test]
fn colon_q_one_of_two_file_buffers_switches_not_quits() {
    // :q with two file buffers open closes the current one and switches.
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let first_buf = ed.focused_buffer_id();

    let second_buf = open_second_file_buffer(&mut ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), second_buf);
    assert_eq!(ed.focused_buffer_id(), second_buf);

    type_cmd(&mut ed, ":q");

    assert!(
        !ed.state.should_quit,
        ":q must not exit when another file buffer remains"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        first_buf,
        ":q must switch to the MRU other buffer"
    );
    assert_eq!(ed.state.buffers.len(), 1, "closed buffer must be removed");
}

#[test]
fn colon_q_real_buffer_with_only_view_buffer_remaining_quits() {
    // View buffers (labeled, no path) count as scratch: :q on the last
    // file buffer should exit hume even when a view buffer is still open.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let file_buf = ed.focused_buffer_id();
    ed.open_read_only_view(
        FocusedPane::current(&ed.view),
        &view_label("test-view"),
        "log line\n",
        Some(hume_rope::line::ContentLine::new(0)),
    );
    // Switch focus back to the file buffer.
    ed.enter_buffer(FocusedPane::current(&ed.view), file_buf);

    type_cmd(&mut ed, ":q");

    assert!(
        ed.state.should_quit,
        ":q must exit when the only remaining buffer is a view buffer"
    );
}

#[test]
fn colon_q_bang_on_dirty_buffer_with_other_real_buffer_closes_not_quits() {
    // :q! on a dirty file buffer must discard changes and close the buffer,
    // not quit, when another real (file-backed) buffer is open.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let dirty_buf = ed.focused_buffer_id();

    // Dirty the buffer.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed), "buffer must be dirty before :q!");

    // Open a second real file-backed buffer.
    let other_buf = open_second_file_buffer(&mut ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), dirty_buf);

    type_cmd(&mut ed, ":q!");

    assert!(
        !ed.state.should_quit,
        ":q! must not quit when another real buffer remains"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        other_buf,
        ":q! must switch focus to the remaining real buffer"
    );
    assert_eq!(ed.state.buffers.len(), 1, "dirty buffer must be removed");
}

/// Show `[messages]` in the focused pane, logging a message first so the log
/// has something to show, and return its buffer.
fn show_messages(ed: &mut Editor) -> BufferId {
    ed.report(Severity::Warning, "logged");
    ed.execute_typed("messages", None).unwrap();
    let bid = ed.focused_buffer_id();
    assert_eq!(
        ed.state.buffers.get(bid).label(),
        Some(&ViewLabel::editor(
            crate::editor::buffer::EditorView::Messages
        )),
    );
    bid
}

/// File A, file B, then `[messages]` viewed last before B: the buffer list's
/// most recent other buffer is the view, and the closed buffer's pane lands
/// on A instead.
fn file_b_after_messages(ed: &mut Editor) -> (BufferId, BufferId) {
    let a = ed.focused_buffer_id();
    let b = open_second_file_buffer(ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);
    show_messages(ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);
    (a, b)
}

#[test]
fn colon_q_lands_on_a_file_buffer_before_a_view() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let (a, b) = file_b_after_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert!(!ed.state.should_quit);
    assert!(ed.state.buffers.try_get(b).is_none(), "B is closed");
    assert_eq!(ed.focused_buffer_id(), a);
}

#[test]
fn colon_bd_lands_on_a_file_buffer_before_a_view() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let (a, b) = file_b_after_messages(&mut ed);

    type_cmd(&mut ed, ":bd");

    assert!(ed.state.buffers.try_get(b).is_none(), "B is closed");
    assert_eq!(ed.focused_buffer_id(), a);
}

// ── :q on a view or untouched scratch ────────────────────────────────────────

fn shows(ed: &Editor, pid: PaneId) -> BufferId {
    ed.view.panes[pid].buffer_id()
}

fn focus(ed: &mut Editor, pid: PaneId) {
    crate::editor::focus::focus_pane(&mut ed.state, &mut ed.view, pid);
}

#[test]
fn colon_q_on_messages_in_a_second_tab_returns_to_the_tab_s_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.execute_typed("tabnew", None).unwrap();
    let b = open_second_file_buffer(&mut ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);
    let messages = show_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert!(!ed.state.should_quit);
    assert_eq!(ed.state.tabs.len(), 2, "the tab stays open");
    assert_eq!(ed.focused_buffer_id(), b);
    assert!(ed.state.buffers.try_get(messages).is_none());
}

#[test]
fn colon_q_on_messages_in_a_split_keeps_the_split() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    let left = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let right = ed.view.focused_pane();
    let messages = show_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.view.shown_pane_ids().len(), 2, "the split stays");
    assert_eq!((shows(&ed, left), shows(&ed, right)), (a, a));
    assert!(ed.state.buffers.try_get(messages).is_none());
}

#[test]
fn colon_q_on_messages_shown_twice_switches_only_the_focused_pane() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    let left = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let right = ed.view.focused_pane();
    let messages = show_messages(&mut ed);
    focus(&mut ed, left);
    show_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert_eq!((shows(&ed, left), shows(&ed, right)), (a, messages));
    assert!(ed.state.buffers.try_get(messages).is_some());
}

/// The left pane moves to B after the right one opened `[messages]`, so B is
/// the most recently viewed buffer; the right pane still goes back to A, the
/// buffer it showed before.
#[test]
fn colon_q_on_messages_returns_to_the_pane_s_own_previous_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    let b = open_second_file_buffer(&mut ed);
    let left = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let right = ed.view.focused_pane();
    show_messages(&mut ed);
    focus(&mut ed, left);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);
    focus(&mut ed, right);

    type_cmd(&mut ed, ":q");

    assert_eq!((shows(&ed, left), shows(&ed, right)), (b, a));
}

/// As with `:q`, the right pane goes back to A, the buffer it showed before,
/// though B is the most recently viewed buffer.
#[test]
fn colon_bd_on_messages_returns_to_the_pane_s_own_previous_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    let b = open_second_file_buffer(&mut ed);
    let left = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let right = ed.view.focused_pane();
    let messages = show_messages(&mut ed);
    focus(&mut ed, left);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);
    focus(&mut ed, right);

    type_cmd(&mut ed, ":bd");

    assert_eq!((shows(&ed, left), shows(&ed, right)), (b, a));
    assert!(ed.state.buffers.try_get(messages).is_none());
}

/// The left pane showed A before B, the right pane showed C before B: each
/// goes back to its own buffer.
#[test]
fn colon_bd_on_a_buffer_shown_twice_sends_each_pane_to_its_own_previous_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    let b = open_second_file_buffer(&mut ed);
    let c = open_second_file_buffer(&mut ed);
    let left = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let right = ed.view.focused_pane();
    ed.enter_buffer(FocusedPane::current(&ed.view), c);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);
    focus(&mut ed, left);
    ed.enter_buffer(FocusedPane::current(&ed.view), b);

    type_cmd(&mut ed, ":bd");

    assert!(ed.state.buffers.try_get(b).is_none(), "B is closed");
    assert_eq!((shows(&ed, left), shows(&ed, right)), (a, c));
}

#[test]
fn colon_q_on_a_view_opened_from_messages_returns_to_the_file() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    ed.execute_typed("vsplit", None).unwrap();
    show_messages(&mut ed);
    ed.open_read_only_view(
        FocusedPane::current(&ed.view),
        &view_label("test-view"),
        "log line\n",
        None,
    );
    let view = ed.focused_buffer_id();

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.view.shown_pane_ids().len(), 2, "the split stays");
    assert_eq!(ed.focused_buffer_id(), a);
    assert!(ed.state.buffers.try_get(view).is_none());
}

#[test]
fn colon_q_on_messages_skips_an_untouched_scratch() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    ed.execute_typed("vsplit", None).unwrap();
    ed.execute_typed("new", None).unwrap();
    assert_ne!(ed.focused_buffer_id(), a, "setup: the scratch is shown");
    show_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.view.shown_pane_ids().len(), 2, "the split stays");
    assert_eq!(ed.focused_buffer_id(), a);
}

#[test]
fn colon_q_on_messages_in_a_split_that_showed_no_file_closes_the_split() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let messages = show_messages(&mut ed);
    ed.execute_typed("vsplit", None).unwrap();

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.view.shown_pane_ids().len(), 1, "the split closes");
    assert_eq!(ed.focused_buffer_id(), messages);
}

/// `split-pane!` opens the pane on the view, so the pane never showed the
/// file the split started from.
#[test]
fn colon_q_on_a_view_split_pane_opened_closes_the_split() {
    let (mut ed, _file) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    let tmp = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "report" "" (lambda (pane)
             (split-pane! pane (read-only-buffer! "report" "one\n"))))"#,
    );
    type_cmd(&mut ed, ":report");
    assert_eq!(
        ed.view.shown_pane_ids().len(),
        2,
        "setup: {:?}",
        error_log(&ed)
    );

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.view.shown_pane_ids().len(), 1, "the split closes");
    assert_eq!(ed.focused_buffer_id(), a);
}

#[test]
fn colon_q_on_messages_in_a_tab_that_showed_no_file_closes_the_tab() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let messages = show_messages(&mut ed);
    ed.execute_typed("tabnew", None).unwrap();
    assert_eq!(ed.state.tabs.len(), 2, "setup: a second tab");

    type_cmd(&mut ed, ":q");

    assert!(!ed.state.should_quit);
    assert_eq!(ed.state.tabs.len(), 1, "the tab closes");
    assert!(ed.state.buffers.try_get(messages).is_some());
}

/// The pane showed only a scratch and `[messages]`, and the file was opened
/// without being shown.
#[test]
fn colon_q_on_messages_on_the_last_pane_lands_on_a_file_it_never_showed() {
    let mut ed = editor_from("-[h]>ello\n");
    let file = open_second_file_buffer(&mut ed);
    let messages = show_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert!(!ed.state.should_quit);
    assert_eq!(ed.focused_buffer_id(), file);
    assert!(ed.state.buffers.try_get(messages).is_none());
}

#[test]
fn colon_q_on_messages_after_it_followed_the_log_returns_to_the_file() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let a = ed.focused_buffer_id();
    ed.execute_typed("vsplit", None).unwrap();
    let messages = show_messages(&mut ed);
    ed.report(Severity::Warning, "later");
    ed.follow_message_log();
    assert!(
        ed.state
            .buffers
            .get(messages)
            .text()
            .to_string()
            .contains("later"),
        "setup: the view shows the new message"
    );

    type_cmd(&mut ed, ":q");

    assert!(!ed.state.should_quit);
    assert_eq!(ed.view.shown_pane_ids().len(), 2, "the split stays");
    assert_eq!(ed.focused_buffer_id(), a);
}

#[test]
fn colon_q_on_messages_with_only_a_scratch_quits() {
    let mut ed = editor_from("-[h]>ello\n");
    show_messages(&mut ed);

    type_cmd(&mut ed, ":q");

    assert!(ed.state.should_quit);
}

// ── :qa quit-all behavior ─────────────────────────────────────────────────────

#[test]
fn colon_qa_quits_single_clean_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    type_cmd(&mut ed, ":qa");
    assert!(ed.state.should_quit);
}

#[test]
fn colon_qa_quits_with_multiple_clean_buffers() {
    // :qa must exit even when :q would only close the focused buffer.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let _scratch = ed.open_scratch(hume_editing::text::BufferText::empty());

    type_cmd(&mut ed, ":qa");

    assert!(
        ed.state.should_quit,
        ":qa must quit with multiple clean buffers"
    );
}

#[test]
fn colon_qa_refused_when_a_background_buffer_is_dirty() {
    // :qa must check ALL buffers, not just the focused one, and it must switch
    // focus to the first unsaved buffer so the user knows where to look.
    let (mut ed, _tmp1) = editor_with_file("-[h]>el-{l}>o\n", "hello\n");
    let file_buf = ed.focused_buffer_id();
    let departed = state(&ed);

    // Open a second file buffer and dirty it.
    let bg_buf = open_second_file_buffer(&mut ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), bg_buf);
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed), "background buffer must be dirty");

    // Switch focus back to the clean file buffer.
    ed.enter_buffer(FocusedPane::current(&ed.view), file_buf);
    assert!(!focused_unsaved(&ed), "focused buffer must be clean");

    type_cmd(&mut ed, ":qa");

    assert!(
        !ed.state.should_quit,
        ":qa must be refused when any buffer is dirty"
    );
    // Focus must have jumped to the dirty buffer.
    assert_eq!(
        ed.focused_buffer_id(),
        bg_buf,
        ":qa must switch focus to the first unsaved buffer"
    );
    let name = ed.state.buffers.get(bg_buf).display_name();
    assert_eq!(status(&ed), format!("{name} has unsaved changes. Use :qa!"));

    ed.handle_key(key_ctrl('o'));
    assert_eq!(
        ed.focused_buffer_id(),
        file_buf,
        "Ctrl-o returns to the buffer :qa left"
    );
    assert_eq!(state(&ed), departed, "and to every selection it had");
}

#[test]
fn colon_qa_bang_quits_despite_dirty_buffers() {
    // :qa! must discard unsaved changes and quit unconditionally.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed));

    type_cmd(&mut ed, ":qa!");

    assert!(ed.state.should_quit, ":qa! must quit despite dirty buffer");
}

#[test]
fn colon_qa_stays_on_focused_dirty_buffer() {
    // When the focused buffer is already dirty, :qa must stay on it (not jump
    // to another buffer) and still refuse to quit.
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let dirty_buf = ed.focused_buffer_id();

    // Dirty the focused buffer.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed));

    type_cmd(&mut ed, ":qa");

    assert!(
        !ed.state.should_quit,
        ":qa must refuse when focused buffer is dirty"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        dirty_buf,
        ":qa must not move focus when the focused buffer is already dirty"
    );
}

#[test]
fn colon_qa_lands_on_first_dirty_buffer_in_open_order() {
    // With multiple dirty buffers and a clean focused buffer, :qa must land on
    // the first dirty buffer in open-order, not just any dirty buffer.
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let clean_buf = ed.focused_buffer_id();

    // Open two more buffers and dirty them both; open-order = clean_buf, buf2, buf3.
    let mk_dirty_buf = |ed: &mut Editor| {
        let (buf, _tmp) = file_buffer("content\n");
        let id = ed.open_buffer(buf);
        ed.enter_buffer(FocusedPane::current(&ed.view), id);
        ed.handle_key(key('i'));
        ed.handle_key(key('x'));
        ed.handle_key(key_esc());
        assert!(focused_unsaved(ed));
        id
    };

    let first_dirty = mk_dirty_buf(&mut ed);
    let _second_dirty = mk_dirty_buf(&mut ed);

    ed.enter_buffer(FocusedPane::current(&ed.view), clean_buf);
    assert!(!focused_unsaved(&ed), "focused buffer must be clean");

    type_cmd(&mut ed, ":qa");

    assert!(!ed.state.should_quit);
    assert_eq!(
        ed.focused_buffer_id(),
        first_dirty,
        ":qa must land on the first dirty buffer in open-order"
    );
}

#[test]
fn colon_qa_walk_through_dirty_buffers() {
    // Save the first unsaved buffer and run :qa again. It should move to the
    // next dirty buffer, verifying the "first in open-order" iteration works
    // across multiple :qa invocations.
    let (mut ed, tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let clean_buf = ed.focused_buffer_id();

    // Open two dirty file buffers.
    let mk_dirty_buf = |ed: &mut Editor| {
        let (buf, tmp_path) = file_buffer("content\n");
        let id = ed.open_buffer(buf);
        ed.enter_buffer(FocusedPane::current(&ed.view), id);
        ed.handle_key(key('i'));
        ed.handle_key(key('x'));
        ed.handle_key(key_esc());
        assert!(focused_unsaved(ed));
        (id, tmp_path)
    };

    let (first_dirty, tmp2) = mk_dirty_buf(&mut ed);
    let (second_dirty, _tmp3) = mk_dirty_buf(&mut ed);

    // Start from the clean buffer.
    ed.enter_buffer(FocusedPane::current(&ed.view), clean_buf);

    // First :qa → lands on first_dirty.
    type_cmd(&mut ed, ":qa");
    assert!(!ed.state.should_quit);
    assert_eq!(
        ed.focused_buffer_id(),
        first_dirty,
        "first :qa must land on first dirty buffer"
    );

    // Save first_dirty, then :qa → lands on second_dirty.
    let save_path = tmp2.to_path_buf();
    let cmd = format!(":w {}", save_path.display());
    for ch in cmd.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();
    assert!(!focused_unsaved(&ed), "first buffer must be clean after :w");

    type_cmd(&mut ed, ":qa");
    assert!(!ed.state.should_quit);
    assert_eq!(
        ed.focused_buffer_id(),
        second_dirty,
        "second :qa must land on second dirty buffer"
    );

    // Suppress unused-variable warnings from the tempfiles.
    let _ = tmp1;
}

/// Open a second file in the focused pane and leave it unsaved.
fn open_dirty_second_file(ed: &mut Editor) -> BufferId {
    let bid = open_second_file_buffer(ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    dirty_focused(ed);
    bid
}

#[test]
fn colon_qa_switches_to_the_tab_showing_the_dirty_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let clean_buf = ed.focused_buffer_id();
    let clean_pane = ed.view.focused_pane();
    let first_tab = ed.state.tabs.current();

    ed.execute_typed("tabnew", None).unwrap();
    let second_tab = ed.state.tabs.current();
    let dirty_buf = open_dirty_second_file(&mut ed);
    let dirty_pane = ed.view.focused_pane();
    ed.execute_typed("tabprev", None).unwrap();
    assert_eq!(ed.state.tabs.current(), first_tab, "setup: back on tab 1");

    type_cmd(&mut ed, ":qa");

    assert!(!ed.state.should_quit);
    assert_eq!(
        ed.state.tabs.current(),
        second_tab,
        ":qa moves to the tab showing the dirty buffer"
    );
    assert_eq!(ed.view.focused_pane(), dirty_pane);
    assert_eq!(
        ed.view.panes[clean_pane].buffer_id(),
        clean_buf,
        "the pane :qa left keeps its buffer"
    );
    let name = ed.state.buffers.get(dirty_buf).display_name();
    assert_eq!(status(&ed), format!("{name} has unsaved changes. Use :qa!"));
}

#[test]
fn colon_qa_focuses_the_split_pane_showing_the_dirty_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let clean_buf = ed.focused_buffer_id();
    let clean_pane = ed.view.focused_pane();

    ed.execute_typed("vsplit", None).unwrap();
    let dirty_pane = ed.view.focused_pane();
    assert_ne!(dirty_pane, clean_pane, "setup: the split pane is focused");
    open_dirty_second_file(&mut ed);
    crate::editor::focus::focus_pane(&mut ed.state, &mut ed.view, clean_pane);

    type_cmd(&mut ed, ":qa");

    assert!(!ed.state.should_quit);
    assert_eq!(
        ed.view.focused_pane(),
        dirty_pane,
        ":qa focuses the pane showing the dirty buffer"
    );
    assert_eq!(
        ed.view.panes[clean_pane].buffer_id(),
        clean_buf,
        "the pane :qa left keeps its buffer"
    );
}

#[test]
fn colon_qa_in_another_tab_focuses_the_pane_showing_the_buffer() {
    let (mut ed, _tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let clean_buf = ed.focused_buffer_id();

    ed.execute_typed("tabnew", None).unwrap();
    let second_tab = ed.state.tabs.current();
    open_dirty_second_file(&mut ed);
    let dirty_pane = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    ed.enter_buffer(FocusedPane::current(&ed.view), clean_buf);
    assert_ne!(
        ed.view.focused_pane(),
        dirty_pane,
        "setup: tab 2's focused pane shows the clean buffer"
    );
    ed.execute_typed("tabprev", None).unwrap();

    type_cmd(&mut ed, ":qa");

    assert!(!ed.state.should_quit);
    assert_eq!(ed.state.tabs.current(), second_tab);
    assert_eq!(
        ed.view.focused_pane(),
        dirty_pane,
        ":qa focuses the tab's pane showing the dirty buffer, not its focused one"
    );
}

#[test]
fn colon_w_path_creates_new_file() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let new_path = tmp_dir.path().join("new_file.txt");
    assert!(!new_path.exists());

    let mut ed = editor_from("-[h]>ello\n");
    let cmd = format!(":w {}", new_path.display());
    for ch in cmd.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();

    assert!(
        ed.state
            .status_msg
            .text()
            .unwrap_or("")
            .starts_with("Written")
    );
    assert!(new_path.exists());
    assert_eq!(std::fs::read_to_string(&new_path).unwrap(), "hello\n");
    // file_path should be updated.
    assert!(ed.doc_mut().path().is_some());
    // Text should now be clean.
    assert!(!focused_unsaved(&ed));
}

#[test]
fn colon_w_path_updates_file_path_for_subsequent_writes() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let new_path = tmp_dir.path().join("subsequent.txt");

    let mut ed = editor_from("-[h]>ello\n");
    // First :w with path: the written file becomes the buffer's file.
    let cmd = format!(":w {}", new_path.display());
    for ch in cmd.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();
    assert!(
        ed.doc()
            .file()
            .and_then(crate::editor::buffer::BufferFile::file_meta)
            .is_some()
    );

    // Make dirty again and write without a path; should use the new path.
    ed.handle_key(key('i'));
    ed.handle_key(key('y'));
    ed.handle_key(key_esc());
    for ch in ":w".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();
    assert!(
        ed.state
            .status_msg
            .text()
            .unwrap_or("")
            .starts_with("Written")
    );
    assert!(!focused_unsaved(&ed));
}

#[test]
fn colon_w_path_on_read_only_buffer_exports_without_mutating_source() {
    // :w <path> on a read-only buffer is an export: the content lands on
    // disk at the new path, and the buffer does not become that file.
    let mut ed = editor_with_read_only_view("hello\n", "view");

    let tmp_dir = tempfile::tempdir().unwrap();
    let new_path = tmp_dir.path().join("exported.txt");
    let cmd = format!(":w {}", new_path.display());
    for ch in cmd.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();

    assert!(new_path.exists(), "export target must be written");
    assert_eq!(std::fs::read_to_string(&new_path).unwrap(), "hello\n");
    assert_eq!(
        ed.doc().path(),
        None,
        "export must not bind the source buffer to the path"
    );
    assert!(ed.doc().is_read_only());
}

#[test]
fn colon_wq_path_saves_to_new_file_and_quits() {
    let tmp_dir = tempfile::tempdir().unwrap();
    let new_path = tmp_dir.path().join("wq_test.txt");
    assert!(!new_path.exists());

    let mut ed = editor_from("-[h]>ello\n");
    let cmd = format!(":wq {}", new_path.display());
    for ch in cmd.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();

    assert!(ed.state.should_quit);
    assert!(new_path.exists());
    assert_eq!(std::fs::read_to_string(&new_path).unwrap(), "hello\n");
}

#[test]
fn colon_w_bang_writes_writable_file() {
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    for ch in ":w!".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text(), Some("Written 1 lines"));
    assert_eq!(std::fs::read_to_string(&tmp).unwrap(), "hello\n");
    assert!(!ed.state.should_quit);
}

/// `:wq!` force-writes and then quits. Even for a writable (scratch-free)
/// file, `should_quit` must be `true` after the command.
#[test]
fn colon_wq_bang_force_writes_and_quits() {
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    for ch in ":wq!".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text(), Some("Written 1 lines"));
    assert_eq!(std::fs::read_to_string(&tmp).unwrap(), "hello\n");
    assert!(ed.state.should_quit);
}

/// A scratch buffer has no file to write, and `:wq!` keeps it open with
/// its changes rather than quitting.
#[test]
fn colon_wq_bang_stays_open_when_the_write_fails() {
    let mut ed = editor_from("-[h]>ello\n");
    dirty_focused(&mut ed);
    for ch in ":wq!".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert!(!ed.state.should_quit);
    assert!(focused_unsaved(&ed));
}

#[test]
fn colon_wq_single_pane_other_buffer_closes_buffer_and_stays() {
    // :wq delegates to :q after a successful write, so with another real
    // (file-backed) buffer open it must write, close the current buffer, and
    // switch focus, not quit the editor.
    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");
    let dirty_buf = ed.focused_buffer_id();

    // Dirty the buffer.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed), "buffer must be dirty before :wq");
    let expected_content = ed.doc().text().to_string();

    // Open a second real file-backed buffer.
    let other_buf = open_second_file_buffer(&mut ed);
    ed.enter_buffer(FocusedPane::current(&ed.view), dirty_buf);

    type_cmd(&mut ed, ":wq");
    ed.settle();

    assert!(
        !ed.state.should_quit,
        ":wq must not quit when another real buffer remains"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        other_buf,
        ":wq must switch focus to the remaining real buffer"
    );
    assert_eq!(ed.state.buffers.len(), 1, "written buffer must be removed");
    assert_eq!(
        std::fs::read_to_string(&tmp).unwrap(),
        expected_content,
        "the edit must have been written to disk before the buffer closed"
    );
}
