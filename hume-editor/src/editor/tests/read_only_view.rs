use super::*;
use crate::editor::doc_ops;
use hume_scripting::host::CommandDispatch;
use pretty_assertions::assert_eq;

// ── Read-only view buffer properties ─────────────────────────────────────────

/// `:messages` opens a real read-only buffer with label `[messages]`.
#[test]
fn messages_opens_read_only_view_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(
        ed.doc().is_read_only(),
        ":messages must open a read-only buffer"
    );
    assert_eq!(ed.doc().display_name(), "[messages]");
}

/// Bug regression: Up/Down in a read-only view must move the cursor (collapsed),
/// not select whole lines. In Normal mode, Down maps to `move-down`.
#[test]
fn view_buffer_arrow_keys_move_cursor_not_select() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "line one");
    ed.report(Severity::Warning, "line two");
    ed.execute_typed("messages", None).unwrap();

    // Cursor starts at last content line. Move up one line.
    let head_before = ed.current_view().primary().head().offset();
    ed.handle_key(key_up());

    let sel = ed.current_view().primary();
    // Selection must be collapsed (anchor == head), not a whole-line span.
    assert_eq!(
        sel.anchor().offset(),
        sel.head().offset(),
        "Up in view buffer must produce a collapsed cursor, not a selection"
    );
    assert!(
        sel.head().offset() < head_before,
        "Up must move the cursor backward in the buffer"
    );
}

/// View buffers must carry no language so syntax highlighting from the prior focus does not bleed in.
#[test]
fn view_buffer_has_no_language() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "test");
    ed.execute_typed("messages", None).unwrap();
    assert!(
        ed.doc().language.is_none(),
        "view buffer must have no language (no syntax highlighting)"
    );
}

/// Repeated `:messages` calls reuse the same buffer rather than accumulating duplicates.
#[test]
fn messages_reuses_existing_view_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "msg1");
    ed.execute_typed("messages", None).unwrap();
    // Switch back to the scratch buffer so the second :messages performs a real switch.
    let scratch_id = ed
        .state
        .buffers
        .iter()
        .find(|(_, buf)| buf.label().is_none() && buf.path().is_none())
        .map(|(id, _)| id)
        .expect("scratch buffer must exist");
    ed.enter_buffer(FocusedPane::current(&ed.view), scratch_id);
    ed.report(Severity::Warning, "msg2");
    ed.execute_typed("messages", None).unwrap();

    assert_eq!(
        labelled_count(&ed, "[messages]"),
        1,
        ":messages must reuse the existing [messages] buffer"
    );
}

/// An edit on a read-only view buffer is refused and reported.
#[test]
fn view_buffer_refuses_edits() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "test");
    ed.execute_typed("messages", None).unwrap();
    let content_before = ed.doc().text().to_string();

    ed.handle_key(key('J'));
    assert_eq!(
        ed.doc().text().to_string(),
        content_before,
        "J must not mutate a read-only buffer"
    );
    assert_eq!(status(&ed), read_only_refusal(&ed));
}

/// Entering Insert mode on a read-only buffer must be refused.
#[test]
fn view_buffer_blocks_insert_mode() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "test");
    ed.execute_typed("messages", None).unwrap();

    ed.handle_key(key('i'));
    assert_ne!(
        ed.state.mode(),
        Mode::Insert,
        "i must not enter Insert mode on a read-only buffer"
    );
}

/// Every Insert entry that places the cursor first is refused on a
/// read-only buffer before it moves anything.
#[test]
fn insert_entry_on_a_read_only_buffer_leaves_the_selection_in_place() {
    for cmd in [
        "insert-at-line-start",
        "insert-at-line-end",
        "insert-at-selection-start",
        "insert-at-selection-end",
    ] {
        let mut ed = read_only_editor_from("  he-[ll]>o world\n");
        let before = state(&ed);

        ed.execute_keymap_command(cmd, Count::UNTYPED, false);

        assert_eq!(state(&ed), before, "{cmd}");
        assert_ne!(ed.state.mode(), Mode::Insert, "{cmd}");
        assert_eq!(status(&ed), read_only_refusal(&ed), "{cmd}");
    }
}

/// An Insert entry refused because another pane holds an Insert session on
/// the same buffer leaves this pane's selection where it was.
#[test]
fn insert_entry_beside_another_panes_insert_session_leaves_the_selection_in_place() {
    let mut ed = editor_from("he-[ll]>o world\n");
    let pid_a = ed.view.focused_pane();
    let pid_b = vsplit_focused(&mut ed);
    assert_ne!(pid_a, pid_b, "setup: the split must focus a new pane");
    ed.state.focus.set_for_test(&mut ed.view, pid_a);
    ed.feed_key(key('i'));
    assert_eq!(ed.state.mode(), Mode::Insert, "setup: pane A is in Insert");
    ed.state.focus.set_for_test(&mut ed.view, pid_b);
    let before = state(&ed);

    ed.execute_keymap_command("insert-at-selection-end", Count::UNTYPED, false);

    assert_eq!(state(&ed), before);
    assert!(
        status(&ed).contains("open insert/paste session"),
        "got {:?}",
        status(&ed)
    );
}

// ── Post-review fixes ─────────────────────────────────────────────────────────

/// `u` and `Ctrl-r` on a read-only buffer leave the text alone, report why,
/// and mark the command refused.
#[test]
fn read_only_buffer_blocks_undo_and_redo() {
    for (press, name) in [(key('u'), "undo"), (key_ctrl('r'), "redo")] {
        let mut ed = read_only_editor_from("-[h]>ello\n");

        ed.handle_key(press);
        assert_eq!(ed.doc().text().to_string(), "hello\n", "{name}");
        assert_eq!(status(&ed), read_only_refusal(&ed), "{name}");

        let pane = focused_pane(&ed);
        let ran = live_host!(ed)
            .run_command_sync(
                name,
                pane,
                hume_scripting::host::NativeCall::default(),
                hume_scripting::Standing::for_test(None),
            )
            .expect("the command must dispatch");
        assert!(!ran, "a refused {name} reports the dispatch as refused");
    }
}

/// `apply_doc_history_walk` refuses a read-only buffer: the refusal is an
/// `Err`, not the `0` steps a walk at the root takes.
#[test]
fn apply_doc_history_walk_refuses_a_read_only_buffer() {
    let mut ed = read_only_editor_from("-[h]>ello\n");

    let focused = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();
    let (buffers, mut stores) = ed.state.edit_parts();
    let refusal = doc_ops::apply_doc_history_walk(
        buffers,
        &mut stores,
        focused,
        bid,
        |b, id, stores, pane| Ok(b.undo_n(id, stores, pane, 1)),
    )
    .expect_err("a read-only buffer refuses the walk");
    assert_eq!(refusal.message(), read_only_refusal(&ed));
}

/// `p` and `P` (paste) on a read-only view buffer must report the read-only
/// refusal and leave the buffer content unchanged.
#[test]
fn view_buffer_blocks_paste() {
    let mut ed = editor_from("-[h]>ello\n");

    // Yank from the writable buffer so the kill-ring / clipboard is non-empty.
    ed.handle_key(key('y'));
    ed.handle_key(key('y'));

    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());
    let content_before = ed.doc().text().to_string();

    // p (paste after)
    ed.handle_key(key('p'));
    assert_eq!(
        ed.doc().text().to_string(),
        content_before,
        "p must not mutate a read-only buffer"
    );
    assert_eq!(
        status(&ed),
        read_only_refusal(&ed),
        "p must report the read-only refusal"
    );

    // P (paste before)
    ed.handle_key(key('P'));
    assert_eq!(
        ed.doc().text().to_string(),
        content_before,
        "P must not mutate a read-only buffer"
    );
    assert_eq!(
        status(&ed),
        read_only_refusal(&ed),
        "P must report the read-only refusal"
    );
}

/// `d` on a read-only view buffer must report the read-only refusal, leave
/// the buffer content unchanged, and must not push anything onto the kill
/// ring: the refused edit yanks nothing.
#[test]
fn read_only_buffer_blocks_delete_kill() {
    let mut ed = editor_from("-[hell]>o\n");

    // Populate the ring from the writable buffer.
    ed.handle_key(key('y'));
    let ring_before = ed.state.kill_ring.head().cloned();
    let ring_len_before = ed.state.kill_ring.len();

    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());
    let content_before = ed.doc().text().to_string();

    ed.handle_key(key('d'));

    assert_eq!(
        ed.doc().text().to_string(),
        content_before,
        "d must not mutate a read-only buffer"
    );
    assert_eq!(
        status(&ed),
        read_only_refusal(&ed),
        "d must report the read-only refusal"
    );
    assert_eq!(
        ed.state.kill_ring.head().cloned(),
        ring_before,
        "a refused d must not change the kill ring head"
    );
    assert_eq!(
        ed.state.kill_ring.len(),
        ring_len_before,
        "a refused d must not push a new entry onto the kill ring"
    );
}

/// `c` on a read-only view buffer must report the read-only refusal, leave
/// the buffer content and mode unchanged, and must not push anything onto
/// the kill ring.
#[test]
fn read_only_buffer_blocks_change_kill() {
    let mut ed = editor_from("-[hell]>o\n");

    ed.handle_key(key('y'));
    let ring_before = ed.state.kill_ring.head().cloned();

    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());
    let content_before = ed.doc().text().to_string();

    ed.handle_key(key('c'));

    assert_eq!(
        ed.doc().text().to_string(),
        content_before,
        "c must not mutate a read-only buffer"
    );
    assert_eq!(
        status(&ed),
        read_only_refusal(&ed),
        "c must report the read-only refusal"
    );
    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "a refused c must not enter Insert mode"
    );
    assert_eq!(
        ed.state.kill_ring.head().cloned(),
        ring_before,
        "a refused c must not change the kill ring head"
    );
}

/// A `"3` + `d` refused on a read-only buffer writes nothing to register
/// `3`, and the register goes with the refused command, so the next yank
/// does not write `3` either. `3`, not `a`: `a` is not a valid register
/// name (`is_valid_register_name` accepts only `0`–`9`, `q`, `k`, `c`, `b`), so
/// `"a` alone names no register, and the test could not tell whether the
/// register outlives the refused command.
#[test]
fn a_refused_read_only_delete_spends_its_register() {
    let mut ed = editor_from("-[hell]>o\n");

    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());

    ed.handle_key(key('"'));
    ed.handle_key(key('3'));
    ed.handle_key(key('d'));

    assert!(
        reg(&ed, '3').is_empty(),
        "a refused \"3d must not write register '3'"
    );
    ed.handle_key(key('y'));
    assert!(reg(&ed, '3').is_empty(), "the next yank takes no register");
}

/// The register of a `"3` + `p` refused on a read-only buffer goes with
/// the refused command, so the next yank does not write `3`. `3`, not `a`:
/// see `a_refused_read_only_delete_spends_its_register`.
#[test]
fn a_refused_read_only_paste_spends_its_register() {
    let mut ed = editor_from("-[hell]>o\n");

    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());

    ed.handle_key(key('"'));
    ed.handle_key(key('3'));
    ed.handle_key(key('p'));

    ed.handle_key(key('y'));
    assert!(reg(&ed, '3').is_empty(), "the next yank takes no register");
}

/// `:w` on a read-only view buffer ([messages]) must error with
/// the read-only refusal, not "no file name".
#[test]
fn view_buffer_blocks_write() {
    let mut ed = editor_from("-[h]>ello\n");

    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());
    ed.state.status_msg.clear();

    ed.execute_typed("w", None).unwrap_err();
    assert_eq!(
        status(&ed),
        read_only_refusal(&ed),
        ":w on a read-only view must report the read-only refusal"
    );
}

/// `:e!` on a synthetic buffer (path-less, labeled) must error with
/// "no file name": there is no source to reload from, force or not.
#[test]
fn synthetic_buffer_e_bang_errors() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    assert!(ed.doc().is_read_only());

    let err = ed.execute_typed("e!", None).unwrap_err();
    assert!(
        err.to_string().contains("no file name"),
        ":e! on synthetic must error 'no file name', got: {err}"
    );

    // Buffer must be untouched.
    assert!(ed.doc().is_read_only(), "buffer must still be a view");
    assert_eq!(
        ed.doc().display_name(),
        "[messages]",
        "label must be preserved"
    );
    assert!(ed.doc().is_read_only(), "buffer must still be read-only");
}

// ── read-only-buffer! and split-pane! ──────────────────────────────────────────

/// Defines `:probe` as `body`, with `pane` bound to the pane it runs in, and
/// runs it.
fn run_show_probe(ed: &mut Editor, body: &str) {
    let tmp = tempfile::tempdir().unwrap();
    run(
        ed,
        tmp.path(),
        &format!(r#"(define-typed-command! "probe" "" (lambda (pane) {body}))"#),
    );
    type_cmd(ed, ":probe");
}

fn labelled_count(ed: &Editor, label: &str) -> usize {
    ed.state
        .buffers
        .iter()
        .filter(|(_, buf)| buf.label().is_some_and(|l| l.to_string() == label))
        .count()
}

fn labelled(ed: &Editor, label: &str) -> BufferId {
    ed.state
        .buffers
        .iter()
        .find_map(|(bid, buf)| {
            buf.label()
                .is_some_and(|l| l.to_string() == label)
                .then_some(bid)
        })
        .unwrap_or_else(|| panic!("no buffer is labelled {label}"))
}

/// The buffer `[name]` is read-only, holds `text`, and no pane shows it.
#[test]
fn read_only_buffer_opens_the_text_without_showing_it() {
    let mut ed = editor_from("-[h]>ello\n");
    let before = ed.focused_buffer_id();
    run_show_probe(
        &mut ed,
        r#"(read-only-buffer! "report" "one\ntwo\nthree\n")"#,
    );

    assert_eq!(ed.focused_buffer_id(), before, "{:?}", error_log(&ed));
    let report = ed.state.buffers.get(labelled(&ed, "[report]"));
    assert!(report.is_read_only());
    assert_eq!(report.text().to_string(), "one\ntwo\nthree\n");
}

/// `read-only-buffer!` answers a value naming the buffer, which
/// `switch-to-buffer!` shows with the cursor on the first line.
#[test]
fn a_read_only_buffer_switched_to_shows_its_first_line() {
    let mut ed = editor_from("-[h]>ello\n");
    run_show_probe(
        &mut ed,
        r#"(switch-to-buffer! pane (read-only-buffer! "report" "one\ntwo\nthree\n"))"#,
    );

    assert_eq!(ed.doc().display_name(), "[report]", "{:?}", error_log(&ed));
    assert_eq!(ed.current_view().primary().head().offset().index(), 0);
}

/// New text replaces the old from its first line, in the pane showing the
/// buffer and in a pane that showed it before.
#[test]
fn a_read_only_buffer_shows_new_text_from_its_first_line() {
    let mut ed = editor_from("-[h]>ello\n");
    let file = ed.focused_buffer_id();
    let tmp = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "show" "" (lambda (pane arg)
             (switch-to-buffer! pane (read-only-buffer! "report" (string-append arg "\n" arg "\n" arg "\n")))))"#,
    );
    type_cmd(&mut ed, ":show one");
    press(&mut ed, "jj");
    assert_eq!(
        ed.current_view().primary().head().offset().index(),
        8,
        "setup"
    );

    type_cmd(&mut ed, ":show two");
    assert_eq!(
        ed.doc().text().to_string(),
        "two\ntwo\ntwo\n",
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(
        ed.current_view().primary().head().offset().index(),
        0,
        "shown"
    );

    press(&mut ed, "jj");
    ed.enter_buffer(FocusedPane::current(&ed.view), file);
    type_cmd(&mut ed, ":show six");
    assert_eq!(
        ed.doc().text().to_string(),
        "six\nsix\nsix\n",
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(
        ed.current_view().primary().head().offset().index(),
        0,
        "shown before"
    );
}

/// A second call with the same name replaces the first call's text in the
/// same buffer.
#[test]
fn read_only_buffer_reuses_the_named_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    run_show_probe(
        &mut ed,
        r#"(read-only-buffer! "report" "first\n")
           (read-only-buffer! "report" "second\n")"#,
    );

    assert_eq!(labelled_count(&ed, "[report]"), 1, "{:?}", error_log(&ed));
    let report = ed.state.buffers.get(labelled(&ed, "[report]"));
    assert_eq!(report.text().to_string(), "second\n");
}

/// The editor's own view names and an empty name raise.
#[test]
fn read_only_buffer_refuses_editor_view_names() {
    for name in ["messages", "plugin-status", "lsp-status", ""] {
        let mut ed = editor_from("-[h]>ello\n");
        let buffers = ed.state.buffers.len();
        run_show_probe(&mut ed, &format!(r#"(read-only-buffer! "{name}" "x\n")"#));

        assert_eq!(ed.state.buffers.len(), buffers, "{name:?}");
        assert!(has_error(&ed, "read-only-buffer!"), "{name:?} must raise");
    }
}

/// `split-pane!` stacks a new pane on the buffer, focuses it, and answers
/// the value naming it.
#[test]
fn split_pane_stacks_a_focused_pane_on_the_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.resize_terminal(80, 24);
    let first = ed.view.focused_pane();
    run_show_probe(
        &mut ed,
        r#"(log! 'info (buffer-name (split-pane! pane (read-only-buffer! "report" "one\n"))))"#,
    );

    assert_eq!(
        ed.state.status_msg.text(),
        Some("[report]"),
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(ed.view.shown_pane_ids().len(), 2);
    let new = ed.view.focused_pane();
    assert_ne!(new, first);
    assert_eq!(ed.focused_buffer_id(), labelled(&ed, "[report]"));
    assert_eq!(ed.state.pane_size(&ed.view, new).width(), 80, "stacked");
}

/// `#:vertical` puts the new pane beside the old one, as `:vsplit` does.
#[test]
fn split_pane_vertical_puts_the_pane_beside() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.resize_terminal(80, 24);
    run_show_probe(
        &mut ed,
        r#"(split-pane! pane (read-only-buffer! "report" "one\n") #:vertical #t)"#,
    );

    assert_eq!(ed.view.shown_pane_ids().len(), 2, "{:?}", error_log(&ed));
    let size = ed.state.pane_size(&ed.view, ed.view.focused_pane());
    assert!(size.width() < 80, "side by side: {size:?}");
    assert!(size.height() > 20, "side by side: {size:?}");
}

/// A split the pane is too small for answers `#f` and changes nothing.
#[test]
fn split_pane_answers_false_when_the_pane_is_too_small() {
    let mut ed = editor_from("-[h]>ello\n");
    frame(&mut ed, 80, 7);
    let before = ed.focused_buffer_id();
    run_show_probe(
        &mut ed,
        r#"(log! 'info (text-of (split-pane! pane (read-only-buffer! "report" "one\n"))))"#,
    );

    assert_eq!(
        ed.state.status_msg.text(),
        Some("#f"),
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(ed.view.shown_pane_ids().len(), 1);
    assert_eq!(ed.focused_buffer_id(), before);
}

/// A split the pane is too small for reports what `pane-split` reports.
#[test]
fn split_pane_reports_a_pane_too_small_as_pane_split_does() {
    let status = |body: &str| {
        let mut ed = editor_from("-[h]>ello\n");
        frame(&mut ed, 80, 7);
        run_show_probe(&mut ed, body);
        ed.state.status_msg.text().map(str::to_owned)
    };

    let pane_split = status(r#"(call! "pane-split" pane)"#);
    assert!(pane_split.is_some(), "pane-split reports the refusal");
    assert_eq!(
        status(r#"(split-pane! pane (read-only-buffer! "report" "one\n"))"#),
        pane_split
    );
}

/// `open-tab!` opens a tab whose one pane shows the buffer, focuses it, and
/// answers the value naming it.
#[test]
fn open_tab_opens_a_focused_tab_on_the_buffer() {
    let mut ed = editor_from("-[h]>ello\n");
    let tabs = ed.state.tabs.len();
    run_show_probe(
        &mut ed,
        r#"(log! 'info (buffer-name (open-tab! (read-only-buffer! "report" "one\n"))))"#,
    );

    assert_eq!(
        ed.state.status_msg.text(),
        Some("[report]"),
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(ed.state.tabs.len(), tabs + 1);
    assert_eq!(ed.view.shown_pane_ids().len(), 1);
    assert_eq!(ed.focused_buffer_id(), labelled(&ed, "[report]"));
}

/// `:q` in a tab `open-tab!` opened on a read-only buffer closes the tab:
/// its pane has shown no other buffer, so it has no file to go back to.
#[test]
fn quit_closes_a_tab_opened_on_a_read_only_buffer() {
    let (mut ed, _file) = editor_with_file("-[h]>ello\n", "hello\n");
    let file = ed.focused_buffer_id();
    let tabs = ed.state.tabs.len();
    run_show_probe(
        &mut ed,
        r#"(open-tab! (read-only-buffer! "report" "one\n"))"#,
    );
    assert_eq!(ed.state.tabs.len(), tabs + 1, "setup: {:?}", error_log(&ed));

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.state.tabs.len(), tabs, "{:?}", error_log(&ed));
    assert_eq!(ed.focused_buffer_id(), file);
}

/// `buffer-read-only?` is `#t` for the view and `#f` for the file buffer
/// the pane showed before it.
#[test]
fn buffer_read_only_is_true_for_a_plugin_view_only() {
    let mut ed = editor_from("-[h]>ello\n");
    run_show_probe(
        &mut ed,
        r#"(let ((view (read-only-buffer! "report" "one\n")))
             (log! 'info (string-append (text-of (buffer-read-only? pane)) " "
                                        (text-of (buffer-read-only? view)))))"#,
    );

    assert_eq!(ed.state.status_msg.text(), Some("#f #t"));
}

/// A buffer locked with `:ro` reads as read-only to a script, through
/// `buffer-read-only?` and its `read-only` option.
#[test]
fn a_locked_buffer_reads_as_read_only_to_a_script() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("ro", None).unwrap();
    run_show_probe(
        &mut ed,
        r#"(log! 'info (string-append (text-of (buffer-read-only? pane)) " "
                                     (text-of (get-buffer-option pane "read-only"))))"#,
    );

    assert_eq!(ed.state.status_msg.text(), Some("#t #t"));
}

#[test]
fn buffer_read_only_is_true_for_messages() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.report(Severity::Warning, "test message");
    ed.execute_typed("messages", None).unwrap();
    run_show_probe(
        &mut ed,
        r#"(log! 'info (text-of (buffer-read-only? pane)))"#,
    );

    assert_eq!(ed.state.status_msg.text(), Some("#t"));
}

/// `switch-to-buffer!` and a cross-buffer `goto-location!` return the pane
/// now showing their target; the value they were called with names the
/// buffer the pane left.
#[test]
fn pane_repointing_calls_return_the_pane_now_showing_the_target() {
    let mut ed = editor_from("-[h]>ello\n");
    let original = ed.doc().display_name();
    run_show_probe(
        &mut ed,
        r#"(let* ((view (switch-to-buffer! pane (read-only-buffer! "report" "one\n")))
                  (back (switch-to-buffer! view pane))
                  (view-again (goto-location! back (hashmap (make-default-comparator) 'target view 'char-offset 0))))
             (log! 'info (string-append (buffer-name back) "|" (buffer-name view-again))))"#,
    );

    assert_eq!(
        ed.state.status_msg.text(),
        Some(format!("{original}|[report]").as_str())
    );
}

/// View text is not a file: a shebang in it gives the view no language, and
/// the view still announces its open.
#[test]
fn read_only_buffer_text_gets_no_language_but_announces_its_open() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.state
        .config
        .languages
        .register_identity("python", &["py"], &[], &["python"])
        .expect("a test identity registers");
    let tmp = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        tmp.path(),
        r##"(register-hook! 'on-buffer-open (lambda (pane) (log! 'warning "opened")))
           (define-typed-command! "probe" "" (lambda (pane)
             (switch-to-buffer! pane (read-only-buffer! "report" "#!/usr/bin/env python\nprint(1)\n"))))"##,
    );
    type_cmd(&mut ed, ":probe");
    ed.settle();

    assert_eq!(ed.doc().display_name(), "[report]");
    assert_eq!(ed.doc().language, None);
    let opened = ed
        .state
        .message_log
        .entries()
        .filter(|e| e.text == "opened")
        .count();
    assert_eq!(opened, 1);
}
