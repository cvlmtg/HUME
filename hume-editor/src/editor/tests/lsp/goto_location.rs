// goto-location!: a jump to a pane offset, an open buffer, or a path.

use super::edits::utf8_rig;
use super::*;
use pretty_assertions::assert_eq;

#[test]
fn goto_location_pane_target_takes_a_char_offset() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let bid = ed.focused_buffer_id();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 3))))"#,
    );
    let before = state(&ed);
    type_cmd(&mut ed, ":go");
    assert_ne!(state(&ed), before);
    assert_eq!(ed.current_view().primary().head().offset(), co(3));

    // A jump entry was pushed: Ctrl-o must return to the origin.
    ed.handle_key(key_ctrl('o'));
    assert_eq!(state(&ed), before);
    let _ = bid;
}

/// `goto-location!` to the position the cursor is already on is a no-op and
/// must not truncate forward jump-list history.
#[test]
fn goto_location_noop_does_not_clobber_forward_history() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 0))))"#,
    );

    // `%`: jump-flagged, moves elsewhere, records a jump.
    ed.handle_key(key('%'));
    let after_percent = state(&ed);

    // Jump backward to the original head-0 position.
    ed.handle_key(key_ctrl('o'));
    let back_at_start = state(&ed);
    assert_ne!(back_at_start, after_percent);
    assert_eq!(ed.current_view().primary().head().offset(), co(0));

    // `:go` targets char 0 (already there): a no-op.
    type_cmd(&mut ed, ":go");
    assert_eq!(
        state(&ed),
        back_at_start,
        ":go to the current position must not move"
    );

    // Forward history (the jump from `%`) must still be there.
    ed.handle_key(key_ctrl('i'));
    assert_eq!(
        state(&ed),
        after_percent,
        "a no-op goto-location! must not have truncated forward jump-list history"
    );
}

#[test]
fn goto_location_other_open_buffer_by_path_string() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("other.txt");
    std::fs::write(&file, "xyz\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();

    let mut ed = editor_from("-[a]>bcdef\n");
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    let other_bid = ed.state.buffers.find_by_path(&canonical).unwrap();
    // `:e` recorded a jump. Jump back to the original scratch buffer, so
    // goto has to switch panes to reach the already-open "other.txt" buffer.
    ed.handle_key(key_ctrl('o'));
    assert_ne!(ed.focused_buffer_id(), other_bid);

    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (goto-location! pane (hashmap (make-default-comparator) 'target {:?} 'line 0 'char-col 1))))"#,
            file.to_str().unwrap()
        ),
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.focused_buffer_id(), other_bid);
    assert_eq!(ed.current_view().primary().head().offset(), co(1));
}

#[test]
fn goto_location_unopened_path_opens_it() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("fresh.txt");
    std::fs::write(&file, "hello\n").unwrap();

    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (goto-location! pane (hashmap (make-default-comparator) 'target {:?} 'line 0 'char-col 2))))"#,
            file.to_str().unwrap()
        ),
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.doc().text().to_string(), "hello\n");
    assert_eq!(ed.current_view().primary().head().offset(), co(2));
}

/// Each `é` here is two chars and one character as the user sees it.
#[test]
fn goto_location_path_target_counts_its_column_in_the_unit_its_key_names() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("accents.txt");
    std::fs::write(&file, "one\ne\u{301}e\u{301}xy\n").unwrap();
    for (col, landed) in [
        ("'char-col 2", "one\ne\u{301}-[e\u{301}]>xy\n"),
        ("'grapheme-col 2", "one\ne\u{301}e\u{301}-[x]>y\n"),
        ("'grapheme-col 99", "one\ne\u{301}e\u{301}x-[y]>\n"),
    ] {
        let mut ed = editor_from("-[a]>bcdef\n");
        run(
            &mut ed,
            tmp.path(),
            &format!(
                r#"(define-typed-command! "go" "" (lambda (pane)
                     (goto-location! pane (hashmap (make-default-comparator) 'target {:?} 'line 1 {col}))))"#,
                file.to_str().unwrap()
            ),
        );
        type_cmd(&mut ed, ":go");
        assert_eq!(state(&ed), landed, "{col}");
    }
}

/// The offset at the buffer's end follows the final line break: the jump
/// lands on the last character, the structural newline.
#[test]
fn goto_location_pane_offset_at_the_buffer_end_lands_on_the_last_char() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 7))))"#,
    );
    type_cmd(&mut ed, ":go");
    let len_chars = ed.doc().text().end();
    let head = ed.current_view().primary().head().offset();
    assert!(
        head < len_chars,
        "head must satisfy head < len_chars(): got head={head:?}, len_chars={len_chars:?}"
    );
    assert_eq!(head, len_chars.shift(-1));
}

/// A pane target's char offset inside a character lands on the character's
/// start, for a combining sequence and for a ZWJ emoji sequence.
#[test]
fn goto_location_pane_offset_inside_a_character_lands_on_its_start() {
    let tmp = tempfile::tempdir().unwrap();
    // "ae\u{301}x\n": `e` + U+0301 is chars 1..3.
    let mut ed = editor_from("-[a]>e\u{301}x\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 2))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.current_view().primary().head().offset(), co(1));

    let tmp = tempfile::tempdir().unwrap();
    // "a" + man + ZWJ + woman + "x\n": the sequence is chars 1..4.
    let mut ed = editor_from("-[a]>\u{1F468}\u{200D}\u{1F469}x\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 3))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.current_view().primary().head().offset(), co(1));
}

/// A char offset past the buffer's end was computed wrongly by the script:
/// the call raises and nothing moves.
#[test]
fn goto_location_pane_offset_past_the_end_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 8))))"#,
    );
    let before = state(&ed);
    type_cmd(&mut ed, ":go");
    assert_eq!(state(&ed), before);
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("goto-location!") && log.contains("past the end of the buffer"),
        "got: {log:?}"
    );
}

/// A path target whose line is past the file's last line names a place that
/// does not exist: the call answers `#f`, nothing moves, and the file it had
/// to open for the check is not left behind.
#[test]
fn goto_location_path_target_past_the_last_line_answers_false() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("short.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let target = script_path(&file);
    let answer = log_probe(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(text-of (goto-location! pane (hashmap (make-default-comparator) 'target {target} 'line 2 'char-col 0)))"#
        ),
    );
    assert_eq!(answer, "#f");
    assert!(
        ed.state.buffers.find_by_path(&canonical).is_none(),
        "the file opened for the check must be closed again"
    );
    assert_eq!(ed.doc().text().to_string(), "abcdef\n", "no jump happened");
}

/// An existing line answers the pane, now showing the file, and a file
/// already open stays open when the answer is `#f`.
#[test]
fn goto_location_answers_the_pane_after_a_jump_and_keeps_an_open_buffer_on_false() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("other.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    let other = ed.state.buffers.find_by_path(&canonical).unwrap();
    ed.handle_key(key_ctrl('o'));
    let target = script_path(&file);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "missing" "" (lambda (pane)
                 (log! 'info (text-of (goto-location! pane (hashmap (make-default-comparator) 'target {target} 'line 5 'char-col 0))))))
               (define-typed-command! "hit" "" (lambda (pane)
                 (log! 'info (buffer-name (goto-location! pane (hashmap (make-default-comparator) 'target {target} 'line 1 'char-col 1))))))"#
        ),
    );

    type_cmd(&mut ed, ":missing");
    assert_eq!(ed.state.status_msg.text(), Some("#f"));
    assert_eq!(
        ed.state.buffers.find_by_path(&canonical),
        Some(other),
        "a buffer that was already open is not closed"
    );

    type_cmd(&mut ed, ":hit");
    assert_eq!(ed.state.status_msg.text(), Some("other.txt"));
    assert_eq!(ed.focused_buffer_id(), other);
}

/// `goto_location` must center the jump the same way `zz` does (by display
/// line, via `scroll::scroll_cursor_to_display_line`), not by re-deriving a
/// buffer-line-based centering of its own. The two only agree when nothing
/// wraps; under wrap they diverge, and a hand-rolled line-based centering
/// leaves `top()`'s slot untouched entirely (`Viewport::top_at`'s own
/// doc names this exact call site as why a stale write must self-heal on
/// the next read).
#[test]
fn goto_location_centers_by_display_line_not_buffer_line_under_wrap() {
    // Each line is 25 'x's, wrapped at width 10 into three display lines:
    // 10 + 10 + 5, the last one short of the wrap width so it doesn't also
    // trigger the trailing '\n' sentinel's own wrap onto a further display
    // line (`format_buffer_line`'s end-of-line sentinel handling). A jump
    // deep into the file makes buffer-line and display-line centering
    // diverge sharply: line-based would center on line 20 directly;
    // display-line must center on line 20's own first display line, three
    // times as far down.
    let content: String = (0..30).map(|_| format!("{}\n", "x".repeat(25))).collect();
    let text = hume_editing::text::BufferText::from(content.as_str());
    let sels = sels_at(&text, &[(0, 0)], 0);
    let mut ed = Editor::for_testing_with(test_fixtures::testing::state(text, sels));
    let pid = ed.view.focused_pane();
    ed.execute_typed("set", Some("pane wrap-mode=soft:10"))
        .unwrap();
    ed.resize_terminal(80, 11);

    let tmp = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 520))))"#,
    );
    type_cmd(&mut ed, ":go");

    let cursor_char = ed.current_view().primary().head();
    let size = ed.pane_size(pid);
    let Editor { state, view, .. } = &mut ed;
    let crate::editor::settle::SettledView {
        mut dlm, viewport, ..
    } = crate::editor::settle::settled_pane_rows(state, view, pid, size);
    let top = viewport.top();
    let cursor_pos = dlm.locate_display_line(cursor_char);
    assert_eq!(
        dlm.distance(top, cursor_pos, 20),
        Some(5),
        "the cursor must land exactly height/2 (5) display lines below the new top"
    );
}

/// A directory target can't be opened (`NewBuffer::file_or_new`
/// only tolerates `NotFound`, not `IsADirectory`). A plain missing path
/// would not do here: `resolve_or_open` shares `:e`'s tolerance for those
/// (see `goto_missing_path_opens_new_file_buffer` below).
#[test]
fn goto_location_directory_target_errors_with_no_jump_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let dir_target = script_path(tmp.path());
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target {dir_target} 'line 0 'char-col 0))))"#
        ),
    );
    let before = state(&ed);
    type_cmd(&mut ed, ":go");
    assert_eq!(state(&ed), before, "a failed goto must not move the cursor");

    // No jump entry means Ctrl-o has nothing to do: state stays put.
    ed.handle_key(key_ctrl('o'));
    assert_eq!(state(&ed), before);
}

/// `(goto-location! loc)`'s wire shape decodes `loc`'s position in the
/// response's own tagged encoding. Same divergent fixture as
/// `apply_text_edits_utf8_server_uses_byte_offsets_not_utf16_units`: on
/// "aébcdef", byte offset 3 is `b`, UTF-16 code-unit offset 3 is `c`.
#[test]
fn goto_location_wire_shape_decodes_with_the_responses_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("target.txt");
    std::fs::write(&file, "aébcdef\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |backend| {
        backend.respond_to(
            "test/gotoTarget",
            serde_json::json!({
                "uri": uri.as_str(),
                "range": {"start": {"line": 0, "character": 3}, "end": {"line": 0, "character": 3}},
            }),
        );
    })
    .ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (lsp-request! pane "test/gotoTarget" (hashmap (make-default-comparator)) (lambda (err res)
               (goto-location! pane res)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.drain_lsp();
    ed.settle();

    let bid = ed
        .state
        .buffers
        .find_by_path(&canonical)
        .expect("goto-location! must have opened the target file");
    assert_eq!(ed.focused_buffer_id(), bid);
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(2),
        "byte offset 3 on \"aébcdef\" names char index 2 ('b'); a UTF-16 guess would land on \
         char index 3 ('c') instead"
    );
}

/// A location that cannot be decoded raises with the builtin's name once.
#[test]
fn goto_location_names_itself_once_in_a_decode_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |backend| {
        backend.respond_to(
            "test/gotoTarget",
            serde_json::json!({
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}},
            }),
        );
    })
    .ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (lsp-request! pane "test/gotoTarget" (hashmap (make-default-comparator)) (lambda (err res)
               (goto-location! pane res)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.drain_lsp();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(log.contains("missing uri"), "got: {log:?}");
    assert_eq!(
        log.matches("goto-location!").count(),
        1,
        "the builtin's name appears once: {log:?}"
    );
}

/// A wire location whose line is past the file's last line names a place
/// that does not exist: `goto-location!` answers `#f` and the file it opened
/// to find out is closed again.
#[test]
fn goto_location_wire_shape_past_the_last_line_answers_false() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("target.txt");
    std::fs::write(&file, "one\ntwo\n").unwrap();
    let canonical = AbsolutePath::canonicalize(&file).unwrap();
    let uri = hume_lsp::uri::path_to_uri(&canonical).unwrap();

    let mut ed = utf8_rig(tmp.path(), "-[a]>bcdef\n", |backend| {
        backend.respond_to(
            "test/gotoTarget",
            serde_json::json!({
                "uri": uri.as_str(),
                "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 0}},
            }),
        );
    })
    .ed;
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (lsp-request! pane "test/gotoTarget" (hashmap (make-default-comparator)) (lambda (err res)
               (log! 'info (text-of (goto-location! pane res)))))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.drain_lsp();
    ed.settle();

    assert_eq!(ed.state.status_msg.text(), Some("#f"));
    assert!(ed.state.buffers.find_by_path(&canonical).is_none());
    assert_eq!(ed.doc().text().to_string(), "abcdef\n");
}

/// `goto-location!` with a path target, a `'line` and a `'char-col`, on a path that doesn't exist yet
/// must open a new-file buffer and jump to it, the same tolerance `:e` has:
/// both go through `lifecycle::open_or_dedup_and_notify` and its
/// `NewBuffer::file_or_new` chokepoint.
#[test]
fn goto_missing_path_opens_new_file_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let target = tmp.path().join("not-yet-created.txt");
    let target_str = script_path(&target);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target {target_str} 'line 0 'char-col 0))))"#
        ),
    );
    let start_bid = ed.focused_buffer_id();

    type_cmd(&mut ed, ":go");

    assert_ne!(
        ed.focused_buffer_id(),
        start_bid,
        "goto must have switched to the new-file buffer"
    );
    assert!(ed.doc().is_new_file());
}

/// A script's path is a file name, not shell input: a `$HOME` in it names
/// the file called `$HOME`.
#[test]
fn goto_path_takes_a_variable_sigil_literally() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let target = tmp.path().join("$HOME");
    std::fs::write(&target, "found\n").unwrap();
    let target_str = script_path(&target);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
             (goto-location! pane (hashmap (make-default-comparator) 'target {target_str} 'line 0 'char-col 0))))"#
        ),
    );

    type_cmd(&mut ed, ":go");

    assert_eq!(ed.doc().text().to_string(), "found\n");
}
