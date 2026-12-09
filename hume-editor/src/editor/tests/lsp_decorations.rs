// Decoration stores (set-inlay-hints!,
// set-signs!, set-virtual-lines!, set-extra-highlights!, set-eol-text!) and
// the diagnostics pull (diagnostics-for-buffer, diagnostic-counts).

use super::lsp_rig::{LspRig, RigSpec};
use super::*;
use hume_lsp::test_util::RecordingLspBackend;
use hume_platform::dirs::Dirs;

/// `marked` in a file attached to a `Running` scripted server (UTF-16
/// encoding, the negotiated default): several tests below compose
/// `lsp-position->char-offset`, which needs a resolvable server to convert a
/// wire position, and `inlay_hints_remap_through_an_edit` needs a real
/// attachment for the remap chokepoint to have somewhere to (not) send a
/// `didChange`.
fn attached_editor(tmp: &std::path::Path, marked: &str) -> Editor {
    LspRig::rust(tmp, marked, serde_json::json!({"capabilities": {}})).ed
}

#[test]
fn set_inlay_hints_composes_with_lsp_position_to_char_offset() {
    let tmp = tempfile::tempdir().unwrap();
    // "🎉" is 1 char, 2 UTF-16 code units, 4 UTF-8 bytes: a wire character
    // offset of 2 (the emoji's UTF-16 width) must land on char index 1, the
    // char right after it, not byte/char index 2 or 4. `set-inlay-hints!`
    // does not decode wire positions itself: a plugin composes
    // `lsp-position->char-offset` before calling the setter.
    //
    // The position must arrive as a real tagged handle (`lsp-position->
    // offset` rejects a hand-built (untagged) one outright), so this echoes
    // it through a scripted `test/echo` request/response round trip rather
    // than reusing `attached_editor`, which sets up no such response.
    let (mut backend, _, _) = RecordingLspBackend::new();
    backend.respond_to("initialize", serde_json::json!({"capabilities": {}}));
    backend.respond_to("test/echo", serde_json::json!({"line": 0, "character": 2}));
    let rig = LspRig::drained(tmp.path(), RigSpec::rust("-[x]>🎉bcdef\n"), backend);
    let bid = rig.bid;
    let mut ed = rig.ed;

    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-hints-a" "" (lambda (bid)
             (lsp-request! bid "test/echo" (hashmap (make-default-comparator)) (lambda (err res)
               (set-inlay-hints! bid "linter"
                 (list (hashmap (make-default-comparator) 'char-offset (lsp-position->char-offset bid res) 'text "hint" 'side 'after)))))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-hints-a");
    ed.drain_lsp();
    ed.settle();

    let hints: Vec<_> = ed
        .state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .collect();
    assert_eq!(hints.len(), 1);
    assert_eq!(
        hints[0].pos,
        co(1),
        "wire char 2 (UTF-16) must land right after the emoji, at char index 1"
    );
    assert_eq!(&*hints[0].text, "hint");
    assert_eq!(hints[0].side, hume_core::Side::After);
}

#[test]
fn set_inlay_hints_replaces_wholesale_not_appends() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = attached_editor(tmp.path(), "-[x]>abcdef\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-hints-a" "" (lambda (bid)
             (set-inlay-hints! bid "linter"
               (list (hashmap (make-default-comparator) 'char-offset 0 'text "first" 'side 'before)))))
           (define-typed-command! "arm-hints-b" "" (lambda (bid)
             (set-inlay-hints! bid "linter"
               (list (hashmap (make-default-comparator) 'char-offset 1 'text "second" 'side 'before)))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-hints-a");
    type_cmd(&mut ed, ":arm-hints-b");

    let hints: Vec<_> = ed
        .state
        .config
        .decorations
        .inlay_hints_for_buffer(bid)
        .collect();
    assert_eq!(
        hints.len(),
        1,
        "the second set-inlay-hints! must replace, not append"
    );
    assert_eq!(&*hints[0].text, "second");
}

/// A malformed offset (non-integer, or negative) must error loudly at the
/// `set-inlay-hints!` boundary rather than being silently dropped. Silent
/// extraction would leave a plugin author's typo producing fewer hints with
/// no explanation.
#[test]
fn set_inlay_hints_errors_loudly_on_a_malformed_offset() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = attached_editor(tmp.path(), "-[x]>abcdef\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-bad" "" (lambda (bid)
             (set-inlay-hints! bid "linter"
               (list (hashmap (make-default-comparator) 'char-offset "not-a-number" 'text "oops" 'side 'before)))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-bad");

    assert!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .next()
            .is_none(),
        "a malformed entry must not land in the store at all"
    );
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("offset"),
        "must report which field is invalid: {log:?}"
    );
}

/// An `'after` hint anchored on the buffer's trailing structural `\n` must
/// error loudly at `set-inlay-hints!`, not store an entry the render bridge
/// (`update_inlay_hint_providers`) can only resolve onto the unrendered
/// trailing phantom line: the end-to-end companion to
/// `host_impl::tests::validate_offset_rejects_after_on_the_trailing_newline`,
/// exercised here through the actual `set-inlay-hints!` builtin rather than
/// the bare validation function.
#[test]
fn set_inlay_hints_errors_loudly_on_an_after_hint_at_the_trailing_newline() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = attached_editor(tmp.path(), "-[x]>abcdef\n"); // "xabcdef\n", 8 chars; offset 7 is the trailing '\n'
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-bad" "" (lambda (bid)
             (set-inlay-hints! bid "linter"
               (list (hashmap (make-default-comparator) 'char-offset 7 'text "hint" 'side 'after)))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-bad");

    assert!(
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .next()
            .is_none(),
        "an 'after hint at the trailing newline must not land in the store"
    );
    let errors = error_log(&ed);
    assert!(
        raised_by(&errors, "set-inlay-hints!", "trailing"),
        "must explain why this offset is rejected: {errors:?}"
    );
    assert!(
        raised_by(&errors, "set-inlay-hints!", "hints 0: "),
        "must name the rejected entry: {errors:?}"
    );
}

/// An out-of-range char offset must error loudly at `set-extra-highlights!`
/// rather than storing a span that never renders: the fail-fast contract
/// every kind's host-boundary conversion holds to.
#[test]
fn set_extra_highlights_errors_loudly_on_an_out_of_range_end() {
    let log = extra_highlights_error(0, 100);
    assert!(
        log.contains("100"),
        "must name the offending value: {log:?}"
    );
}

/// The message of the error a `set-extra-highlights!` call raises when its
/// one span runs from `start` to `end`, with the store checked empty.
fn extra_highlights_error(start: usize, end: usize) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdef\n"); // 8 chars total
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        &format!(
            r#"(define-typed-command! "arm-bad" "" (lambda (bid)
                 (set-extra-highlights! bid "linter" (list (hashmap (make-default-comparator) 'start-char {start} 'end-char {end} 'scope "unused")))))"#
        ),
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-bad");

    assert!(
        ed.state
            .config
            .decorations
            .extra_highlights_for_buffer(bid)
            .next()
            .is_none(),
        "a refused span must not land in the store"
    );
    let errors = error_log(&ed);
    let [error] = &errors[..] else {
        panic!("one error: {errors:?}");
    };
    let (message, call) = raised(error);
    assert!(call.starts_with("(set-extra-highlights! "), "{call}");
    message
}

#[test]
fn set_extra_highlights_errors_on_a_reversed_span() {
    let log = extra_highlights_error(5, 3);
    assert!(
        log.contains("spans 0: range 5..3 ends before it starts"),
        "must name the offending span: {log:?}"
    );
}

#[test]
fn set_extra_highlights_errors_on_an_empty_span() {
    let log = extra_highlights_error(3, 3);
    assert!(
        log.contains("spans 0: range 3..3 is empty"),
        "must name the offending span: {log:?}"
    );
}

/// An out-of-range `line` must error loudly at the boundary shared by
/// signs/virtual-lines/EOL-text/line-backgrounds, rather than leaving the
/// entry to never render, and the error names the entry by its place in the
/// list.
#[test]
fn set_signs_set_virtual_lines_set_eol_text_and_set_line_backgrounds_error_loudly_on_an_out_of_range_line()
 {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdef\n"); // one real line
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-signs" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "error")
                                            (hashmap (make-default-comparator) 'line 99 'text "!" 'scope "error")))))
           (define-typed-command! "arm-vlines" "" (lambda (bid)
             (set-virtual-lines! bid "git-diff" (list (hashmap (make-default-comparator) 'line 0 'text "note")
                                                      (hashmap (make-default-comparator) 'line 99 'text "note")))))
           (define-typed-command! "arm-eol" "" (lambda (bid)
             (set-eol-text! bid "diagnostics" (list (hashmap (make-default-comparator) 'line 0 'text "msg" 'scope "diagnostic.error")
                                                    (hashmap (make-default-comparator) 'line 99 'text "msg" 'scope "diagnostic.error")))))
           (define-typed-command! "arm-linebg" "" (lambda (bid)
             (set-line-backgrounds! bid "git-diff" (list (hashmap (make-default-comparator) 'line 0 'scope "diff.plus")
                                                         (hashmap (make-default-comparator) 'line 99 'scope "diff.plus")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":arm-signs");
    assert!(
        ed.state
            .config
            .decorations
            .signs_for("linter", bid)
            .is_empty(),
        "set-signs! must not store an entry for an out-of-range line"
    );

    type_cmd(&mut ed, ":arm-vlines");
    assert!(
        ed.state
            .config
            .decorations
            .virtual_lines_for("git-diff", bid)
            .is_empty(),
        "set-virtual-lines! must not store an entry for an out-of-range line"
    );

    type_cmd(&mut ed, ":arm-eol");
    assert!(
        ed.state
            .config
            .decorations
            .eol_text_for_buffer(bid)
            .next()
            .is_none(),
        "set-eol-text! must not store an entry for an out-of-range line"
    );

    type_cmd(&mut ed, ":arm-linebg");
    assert!(
        ed.state
            .config
            .decorations
            .line_backgrounds_for("git-diff", bid)
            .is_empty(),
        "set-line-backgrounds! must not store an entry for an out-of-range line"
    );

    let log = ed.state.message_log.format_for_display();
    // `set-virtual-lines!` and `set-eol-text!` both name their list `lines`.
    for (expected, calls) in [
        ("signs 1: line 99 is out of range", 1),
        ("lines 1: line 99 is out of range", 2),
        ("entries 1: line 99 is out of range", 1),
    ] {
        assert_eq!(
            log.matches(expected).count(),
            calls,
            "each call must name its out-of-range entry: {expected:?} in {log:?}"
        );
    }
}

/// An entry with `'end-line` marks every line in `['line, 'end-line)`, and a
/// line two entries share goes to the first entry in the list.
#[test]
fn a_span_marks_each_line_and_the_first_entry_wins_a_shared_line() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\nd\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 0 'end-line 3 'text "A" 'scope "error")
                                            (hashmap (make-default-comparator) 'line 2 'end-line 4 'text "B" 'scope "warning")))
             (set-line-backgrounds! bid "git-diff" (list (hashmap (make-default-comparator) 'line 1 'end-line 3 'scope "diff.plus")
                                                         (hashmap (make-default-comparator) 'line 0 'end-line 2 'scope "diff.minus")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":arm");

    let decorations = &ed.state.config.decorations;
    let signs: Vec<(usize, &str)> = decorations
        .signs_for("linter", bid)
        .iter()
        .map(|e| (e.line.index(), &*e.text))
        .collect();
    assert_eq!(signs, [(0, "A"), (1, "A"), (2, "A"), (3, "B")]);
    let plus = ed.view.registry.intern("diff.plus");
    let minus = ed.view.registry.intern("diff.minus");
    let backgrounds: Vec<_> = decorations
        .line_backgrounds_for("git-diff", bid)
        .iter()
        .map(|e| (e.line.index(), e.scope))
        .collect();
    assert_eq!(backgrounds, [(0, minus), (1, plus), (2, plus)]);
}

#[test]
fn a_span_past_the_last_line_is_refused_and_nothing_is_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 0 'text "A" 'scope "error")
                                            (hashmap (make-default-comparator) 'line 1 'end-line 3 'text "B" 'scope "error")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":arm");

    assert!(
        ed.state
            .config
            .decorations
            .signs_for("linter", bid)
            .is_empty()
    );
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("signs 1: 'end-line 3 is past the last line (buffer has 2 content lines)"),
        "{log}"
    );
}

#[test]
fn an_end_line_not_after_its_line_is_refused_and_nothing_is_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\nd\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (guard (e (#t (log! 'warning (error-text e))))
               (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 3 'end-line 3 'text "!" 'scope "error"))))
             (guard (e (#t (log! 'warning (error-text e))))
               (set-line-backgrounds! bid "git-diff" (list (hashmap (make-default-comparator) 'line 0 'scope "diff.plus")
                                                           (hashmap (make-default-comparator) 'line 2 'end-line 1 'scope "diff.plus"))))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":arm");

    let decorations = &ed.state.config.decorations;
    assert!(decorations.signs_for("linter", bid).is_empty());
    assert!(decorations.line_backgrounds_for("git-diff", bid).is_empty());
    let log = ed.state.message_log.format_for_display();
    for expected in [
        "signs 0: 'end-line 3 is not after 'line 3",
        "entries 1: 'end-line 1 is not after 'line 2",
    ] {
        assert!(log.contains(expected), "{expected:?} in {log}");
    }
}

#[test]
fn inlay_hints_remap_through_an_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = attached_editor(tmp.path(), "-[x]>abcdef\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-hints-a" "" (lambda (bid)
             (set-inlay-hints! bid "linter"
               (list (hashmap (make-default-comparator) 'char-offset 3 'text "hint" 'side 'after)))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-hints-a");
    let hint_pos = |ed: &Editor| {
        ed.state
            .config
            .decorations
            .inlay_hints_for_buffer(bid)
            .next()
            .unwrap()
            .pos
    };
    assert_eq!(hint_pos(&ed), co(3));

    // Insert two chars before the hint's position; the hint must move with
    // the text it annotates, not stay pinned to the old char index.
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key('Y'));
    ed.feed_key(key_esc());
    ed.drain_lsp();

    assert_eq!(
        hint_pos(&ed),
        co(5),
        "the hint must remap forward by the 2 inserted chars"
    );
}

/// A highlight edge inside a character widens to the whole character: the
/// renderer paints a character at a time, so a split one can't be drawn as
/// asked. "ae\u{301}x\n": `e` + U+0301 is chars 1..3, one character.
#[test]
fn extra_highlights_inside_a_character_widen_to_whole_characters() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>e\u{301}x\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-extra-highlights! bid "linter"
               (list (hashmap (make-default-comparator) 'start-char 2 'end-char 4 'scope "a")
                     (hashmap (make-default-comparator) 'start-char 0 'end-char 2 'scope "b")
                     (hashmap (make-default-comparator) 'start-char 1 'end-char 2 'scope "c")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let mut spans: Vec<_> = ed
        .state
        .config
        .decorations
        .extra_highlights_for_buffer(bid)
        .map(|e| (e.start, e.end))
        .collect();
    spans.sort();
    assert_eq!(spans, vec![(co(0), co(3)), (co(1), co(3)), (co(1), co(4))]);
}

/// The same widening across a ZWJ emoji sequence: man + ZWJ + woman is chars
/// 1..4 of "a\u{1F468}\u{200D}\u{1F469}x\n", one character.
#[test]
fn extra_highlights_inside_a_zwj_sequence_widen_to_the_whole_sequence() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\u{1F468}\u{200D}\u{1F469}x\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-extra-highlights! bid "linter"
               (list (hashmap (make-default-comparator) 'start-char 2 'end-char 3 'scope "a")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let spans: Vec<_> = ed
        .state
        .config
        .decorations
        .extra_highlights_for_buffer(bid)
        .map(|e| (e.start, e.end))
        .collect();
    assert_eq!(spans, vec![(co(1), co(4))]);
}

/// Regression: decorations are not LSP-owned. LSP is just their first
/// client (any plugin can call `set-extra-highlights!`/`set-inlay-hints!`
/// on any buffer). `record_lsp_edits` must queue a buffer's edits for the
/// remap chokepoint whether or not an LSP server is attached, or a buffer
/// with decorations but no server drifts out of position on every edit.
#[test]
fn extra_highlights_remap_through_an_edit_on_a_buffer_with_no_lsp_server() {
    let tmp = tempfile::tempdir().unwrap();
    // No attached server: this buffer has no LSP
    // server and no path, nothing but the decoration itself.
    let mut ed = editor_from("-[x]>abcdef\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-extra-highlights! bid "linter" (list (hashmap (make-default-comparator) 'start-char 3 'end-char 5 'scope "unused")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let before: Vec<_> = ed
        .state
        .config
        .decorations
        .extra_highlights_for_buffer(bid)
        .map(|e| (e.start, e.end))
        .collect();
    assert_eq!(
        before,
        vec![(co(3), co(5))],
        "seed highlight must land before the edit"
    );

    // Insert two chars before the highlight's start.
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key('Y'));
    ed.feed_key(key_esc());
    ed.drain_lsp();

    let after: Vec<_> = ed
        .state
        .config
        .decorations
        .extra_highlights_for_buffer(bid)
        .map(|e| (e.start, e.end))
        .collect();
    assert_eq!(
        after,
        vec![(co(5), co(7))],
        "the highlight must remap forward by the 2 inserted chars, even with no attached LSP server"
    );
}

/// `signs`/`virtual_lines`/`eol_text` remap through edits like every other
/// kind. A line-indexed sign that never remapped would silently drift onto
/// the wrong line the moment a line was inserted or deleted above it.
/// No attached server: `has_any`
/// covers every kind, so a signs-only buffer with no LSP server still
/// gets its edits queued for the remap chokepoint.
#[test]
fn sign_remaps_through_a_line_inserted_above_it() {
    let tmp = tempfile::tempdir().unwrap();
    // "xaaaa\nbbbb\ncccc\n": the sign below sits on "bbbb\n", line 1.
    let mut ed = editor_from("-[x]>aaaa\nbbbb\ncccc\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 1 'text "!" 'scope "error")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let sign_line = |ed: &Editor| ed.state.config.decorations.signs_for("linter", bid)[0].line;
    assert_eq!(
        sign_line(&ed),
        hume_rope::line::ContentLine::new(1),
        "sanity: sign starts on line 1"
    );

    // Insert a whole new blank line above line 0: "bbbb" (and the sign on
    // it) must shift from line 1 to line 2.
    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    ed.feed_key(key_esc());
    ed.drain_lsp();

    assert_eq!(
        sign_line(&ed),
        hume_rope::line::ContentLine::new(2),
        "the sign must remap forward with the line it annotates"
    );
}

/// Same drift regression as the sign test above, for the other two
/// line-anchored kinds together.
#[test]
fn virtual_line_and_eol_text_remap_through_a_line_inserted_above_them() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>aaaa\nbbbb\ncccc\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-virtual-lines! bid "git-diff" (list (hashmap (make-default-comparator) 'line 1 'text "note")))
             (set-eol-text! bid "diagnostics" (list (hashmap (make-default-comparator) 'line 1 'text "msg" 'scope "diagnostic.error")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let vline_line = |ed: &Editor| {
        ed.state
            .config
            .decorations
            .virtual_lines_for("git-diff", bid)[0]
            .line
    };
    let eol_line = |ed: &Editor| {
        ed.state
            .config
            .decorations
            .eol_text_for_buffer(bid)
            .next()
            .unwrap()
            .1
            .line
    };
    assert_eq!(
        vline_line(&ed),
        hume_rope::line::ContentLine::new(1),
        "sanity: virtual line starts on line 1"
    );
    assert_eq!(
        eol_line(&ed),
        hume_rope::line::ContentLine::new(1),
        "sanity: EOL text starts on line 1"
    );

    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    ed.feed_key(key_esc());
    ed.drain_lsp();

    assert_eq!(
        vline_line(&ed),
        hume_rope::line::ContentLine::new(2),
        "the virtual line must remap forward with the line it annotates"
    );
    assert_eq!(
        eol_line(&ed),
        hume_rope::line::ContentLine::new(2),
        "the EOL text must remap forward with the line it annotates"
    );
}

/// An "open line above" edit (a newline inserted at the decorated
/// line's start) must leave the decoration on the original line's content,
/// now one line further down, not stranded on the newly inserted blank
/// line.
#[test]
fn line_anchored_decoration_follows_its_content_past_an_open_line_above_it() {
    let tmp = tempfile::tempdir().unwrap();
    // "xaaaa\n" is line 0 (chars 0..6); "bbbb\n" is line 1, starting
    // exactly at char 6, and the insertion below lands exactly there.
    let mut ed = editor_from("-[x]>aaaa\nbbbb\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 1 'text "!" 'scope "error")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");
    assert_eq!(
        ed.state.config.decorations.signs_for("linter", bid)[0].line,
        hume_rope::line::ContentLine::new(1),
        "sanity: the sign starts on line 1"
    );

    // Move the cursor onto "bbbb"'s first char (char 6) and open a blank
    // line exactly there: `i` + Enter inserts "\n" at position 6 without
    // touching anything before or after it.
    select(&mut ed, &[(6, 6)], 0);
    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    ed.feed_key(key_esc());
    ed.drain_lsp();

    assert_eq!(
        ed.state.config.decorations.signs_for("linter", bid)[0].line,
        hume_rope::line::ContentLine::new(2),
        "the sign must render on line 2, where \"bbbb\" now is, not line 1's new blank line"
    );
}

#[test]
fn deleting_a_lines_first_char_keeps_its_line_decorations() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>aaa\nbbbb\ncccc\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 1 'text "!" 'scope "error")))
             (set-virtual-lines! bid "linter" (list (hashmap (make-default-comparator) 'line 1 'text "note")))
             (set-eol-text! bid "linter" (list (hashmap (make-default-comparator) 'line 1 'text "msg" 'scope "error")))
             (set-line-backgrounds! bid "linter" (list (hashmap (make-default-comparator) 'line 1 'scope "error")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    select(&mut ed, &[(5, 5)], 0);
    ed.feed_key(key('d'));
    ed.drain_lsp();

    assert_eq!(state(&ed), "aaaa\n-[b]>bb\ncccc\n");
    let decorations = &ed.state.config.decorations;
    assert_eq!(decorations.signs_for("linter", bid).len(), 1);
    assert_eq!(decorations.virtual_lines_for("linter", bid).len(), 1);
    assert_eq!(decorations.eol_text_for_buffer(bid).count(), 1);
    assert_eq!(decorations.line_backgrounds_for("linter", bid).len(), 1);
}

#[test]
fn set_signs_virtual_lines_and_extra_highlights_round_trip_and_replace_per_source() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdef\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-hints-a" "" (lambda (bid)
             (register-sign-source! bid "linter" 10)
             (register-sign-source! bid "vcs" 5)
             (set-signs! bid "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "error")))
             (set-signs! bid "vcs" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "added")))
             (set-virtual-lines! bid "linter" (list (hashmap (make-default-comparator) 'line 0 'text "note: …")))
             (set-extra-highlights! bid "linter" (list (hashmap (make-default-comparator) 'start-char 0 'end-char 3 'scope "unused")))))
           (define-typed-command! "clear-linter-signs" "" (lambda (bid)
             (set-signs! bid "linter" '())))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-hints-a");

    let linter_signs = ed.state.config.decorations.signs_for("linter", bid);
    assert_eq!(linter_signs.len(), 1);
    assert_eq!(
        (
            linter_signs[0].line,
            &*linter_signs[0].text,
            scope_name(&ed, linter_signs[0].scope),
        ),
        (hume_rope::line::ContentLine::new(0), "!", "error"),
    );

    let vcs_signs = ed.state.config.decorations.signs_for("vcs", bid);
    assert_eq!(
        vcs_signs.len(),
        1,
        "different sources' signs for the same buffer must coexist"
    );
    assert_eq!(&*vcs_signs[0].text, "+");

    let vlines = ed.state.config.decorations.virtual_lines_for("linter", bid);
    assert_eq!(vlines.len(), 1);
    assert_eq!(vlines[0].content.text(), "note: …");

    let highlights = ed
        .state
        .config
        .decorations
        .extra_highlights_for("linter", bid);
    assert_eq!(highlights.len(), 1);
    assert_eq!(
        (
            highlights[0].start,
            highlights[0].end,
            scope_name(&ed, highlights[0].scope)
        ),
        (co(0), co(3), "unused")
    );

    // Replace semantics: a second set-signs! for the same source clears the first.
    type_cmd(&mut ed, ":clear-linter-signs");
    assert!(
        ed.state
            .config
            .decorations
            .signs_for("linter", bid)
            .is_empty(),
        "an empty set-signs! must clear, not leave the previous entries"
    );
    assert_eq!(
        ed.state.config.decorations.signs_for("vcs", bid).len(),
        1,
        "clearing one source must not affect another source's signs"
    );
}

/// Every `set-*!` decoration setter must intern its scope name at the call
/// itself, not lazily, the first time a render bridge happens to resolve
/// it. Asserted with no `prepare_frame` anywhere in this test: if a scope
/// were still resolved by a render bridge, the registry would not yet know
/// its name at this point.
#[test]
fn every_setter_interns_its_scope_at_the_set_call_not_at_first_render() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdef\n");
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (register-sign-source! bid "src" 10)
             (set-signs! bid "src" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "scope-sign")))
             (set-virtual-lines! bid "src"
               (list (hashmap (make-default-comparator) 'line 0 'text "x" 'scope "scope-vline")))
             (set-eol-text! bid "src" (list (hashmap (make-default-comparator) 'line 0 'text "x" 'scope "scope-eol")))
             (set-line-backgrounds! bid "src" (list (hashmap (make-default-comparator) 'line 0 'scope "scope-linebg")))
             (set-extra-highlights! bid "src" (list (hashmap (make-default-comparator) 'start-char 0 'end-char 3 'scope "scope-extra")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    for name in [
        "scope-sign",
        "scope-vline",
        "scope-eol",
        "scope-linebg",
        "scope-extra",
    ] {
        assert!(
            ed.view.registry.get(name).is_some(),
            "{name} must already be interned by its set-*! call, before any prepare_frame runs"
        );
    }
}

#[test]
fn set_virtual_lines_anchor_scope_and_segments_round_trip_into_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    // Four content lines: line 3 (0-indexed) is in range.
    let mut ed = editor_from("-[x]>aaaa\nbbbb\ncccc\ndddd\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-virtual-lines! bid "git-diff"
               (list (hashmap (make-default-comparator) 'line 3 'side 'before 'text "- let x = 5" 'scope "diff.minus"
                           'segments (list (hashmap (make-default-comparator) 'start-char-col 2 'end-char-col 5 'scope "keyword")))))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let vlines = ed
        .state
        .config
        .decorations
        .virtual_lines_for("git-diff", bid);
    assert_eq!(vlines.len(), 1);
    assert_eq!(vlines[0].line, hume_rope::line::ContentLine::new(3));
    assert_eq!(vlines[0].content.text(), "- let x = 5");
    assert_eq!(vlines[0].side, hume_core::Side::Before);
    assert_eq!(scope_name(&ed, vlines[0].scope), "diff.minus");
    assert_eq!(
        vlines[0].content.spans(),
        &[(
            hume_rope::offset::ExclusiveRange::new(bc(2), bc(5)),
            scope(&ed, "keyword")
        )],
        "'segments' are char columns at the script surface; on this ASCII fixture the \
         char\u{2192}byte conversion is a no-op, so they reach the store unchanged"
    );
}

/// The error names the entry whose segments don't fit its text, and a
/// rejected entry's scope never reaches the scope registry.
#[test]
fn a_set_virtual_lines_segment_error_names_its_entry_and_interns_none_of_its_scopes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>aaaa\nbbbb\n");
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-virtual-lines! bid "git-diff"
               (list (hashmap (make-default-comparator) 'line 0 'text "fine")
                     (hashmap (make-default-comparator) 'line 1 'text "abcd" 'scope "zz.rejected"
                           'segments (list (hashmap (make-default-comparator) 'start-char-col 0 'end-char-col 2 'scope "keyword")
                                           (hashmap (make-default-comparator) 'start-char-col 1 'end-char-col 3 'scope "string")))))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("lines 1 'segments 1: (1, 3) overlaps"),
        "{log:?}"
    );
    assert_eq!(ed.view.registry.get("zz.rejected"), None);
}

#[test]
fn set_eol_text_round_trips_and_replaces_per_source() {
    let tmp = tempfile::tempdir().unwrap();
    // `-[x]>` puts the 1-char cursor marker "x" at the very start, so line 0
    // is "xabcdef\n" (8 chars) and line 1 ("ghijkl\n") starts at char 8.
    let mut ed = editor_from("-[x]>abcdef\nghijkl\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-a" "" (lambda (bid)
             (set-eol-text! bid "diagnostics"
               (list (hashmap (make-default-comparator) 'line 0 'text "[2] first problem" 'scope "diagnostic.error")))))
           (define-typed-command! "arm-b" "" (lambda (bid)
             (set-eol-text! bid "diagnostics"
               (list (hashmap (make-default-comparator) 'line 1 'text "second problem" 'scope "diagnostic.warning")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-a");

    let entries: Vec<_> = ed
        .state
        .config
        .decorations
        .eol_text_for_buffer(bid)
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.line, hume_rope::line::ContentLine::new(0));
    assert_eq!(&*entries[0].1.text, "[2] first problem");
    assert_eq!(scope_name(&ed, entries[0].1.scope), "diagnostic.error");

    // A second call for the same source must replace wholesale, not append.
    type_cmd(&mut ed, ":arm-b");
    let entries: Vec<_> = ed
        .state
        .config
        .decorations
        .eol_text_for_buffer(bid)
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "the second set-eol-text! must replace, not append"
    );
    assert_eq!(entries[0].1.line, hume_rope::line::ContentLine::new(1));
    assert_eq!(&*entries[0].1.text, "second problem");
    assert_eq!(scope_name(&ed, entries[0].1.scope), "diagnostic.warning");
}

#[test]
fn set_eol_text_hide_on_insert_line_defaults_off_and_round_trips() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdef\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-plain" "" (lambda (bid)
             (set-eol-text! bid "s"
               (list (hashmap (make-default-comparator) 'line 0 'text "t" 'scope "diagnostic.error")))))
           (define-typed-command! "arm-hidden" "" (lambda (bid)
             (set-eol-text! bid "s"
               (list (hashmap (make-default-comparator) 'line 0 'text "t" 'scope "diagnostic.error"))
               #:hide-on-insert-line #t)))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-plain");
    assert_eq!(eol_hide_flags(&ed, bid), vec![false]);
    type_cmd(&mut ed, ":arm-hidden");
    assert_eq!(eol_hide_flags(&ed, bid), vec![true]);
}

#[test]
fn set_line_backgrounds_round_trips_and_replaces_per_source() {
    let tmp = tempfile::tempdir().unwrap();
    // "xabcdef\n" is line 0 (8 chars); "ghijkl\n" (line 1) starts at char 8.
    let mut ed = editor_from("-[x]>abcdef\nghijkl\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-a" "" (lambda (bid)
             (set-line-backgrounds! bid "git-diff" (list (hashmap (make-default-comparator) 'line 0 'scope "diff.plus")))))
           (define-typed-command! "arm-b" "" (lambda (bid)
             (set-line-backgrounds! bid "git-diff" (list (hashmap (make-default-comparator) 'line 1 'scope "diff.minus")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-a");

    let entries = ed
        .state
        .config
        .decorations
        .line_backgrounds_for("git-diff", bid);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].line, hume_rope::line::ContentLine::new(0));
    assert_eq!(scope_name(&ed, entries[0].scope), "diff.plus");

    // A second call for the same source must replace wholesale, not append.
    type_cmd(&mut ed, ":arm-b");
    let entries = ed
        .state
        .config
        .decorations
        .line_backgrounds_for("git-diff", bid);
    assert_eq!(
        entries.len(),
        1,
        "the second set-line-backgrounds! must replace, not append"
    );
    assert_eq!(entries[0].line, hume_rope::line::ContentLine::new(1));
    assert_eq!(scope_name(&ed, entries[0].scope), "diff.minus");
}

/// Same drift regression as `sign_remaps_through_a_line_inserted_above_it`,
/// for line backgrounds: remap coverage applies to every
/// line-anchored kind (all four implement `LineAnchored`), not just signs.
#[test]
fn line_background_remaps_through_a_line_inserted_above_it() {
    let tmp = tempfile::tempdir().unwrap();
    // The tint below sits on "bbbb\n", line 1.
    let mut ed = editor_from("-[x]>aaaa\nbbbb\ncccc\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm" "" (lambda (bid)
             (set-line-backgrounds! bid "git-diff" (list (hashmap (make-default-comparator) 'line 1 'scope "diff.plus")))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm");

    let tint_line = |ed: &Editor| {
        ed.state
            .config
            .decorations
            .line_backgrounds_for("git-diff", bid)[0]
            .line
    };
    assert_eq!(
        tint_line(&ed),
        hume_rope::line::ContentLine::new(1),
        "sanity: tint starts on line 1"
    );

    // Insert a whole new blank line above line 0: "bbbb" (and its tint)
    // must shift from line 1 to line 2.
    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    ed.feed_key(key_esc());
    ed.drain_lsp();

    assert_eq!(
        tint_line(&ed),
        hume_rope::line::ContentLine::new(2),
        "the tint must remap forward with the line it annotates"
    );
}

/// A rig over "abcdefghij" with the cursor on `a`, holding an error on
/// `a`, a warning on `c` and a hint on `i`.
fn rig_with_three_diagnostics(tmp: &std::path::Path) -> LspRig {
    let mut rig = LspRig::rust(
        tmp,
        "-[a]>bcdefghij\n",
        serde_json::json!({"capabilities": {}}),
    );
    let sid = rig.sid("rust-analyzer");
    rig.publish(
        sid,
        serde_json::json!([
            {
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                "severity": 1,
                "message": "an error",
            },
            {
                "range": {"start": {"line": 0, "character": 2}, "end": {"line": 0, "character": 3}},
                "severity": 2,
                "message": "a warning",
            },
            {
                "range": {"start": {"line": 0, "character": 8}, "end": {"line": 0, "character": 9}},
                "severity": 4,
                "message": "a hint",
            },
        ]),
    );
    rig
}

#[test]
fn diagnostics_for_buffer_takes_a_request_range_as_its_range() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = rig_with_three_diagnostics(tmp.path());

    rig.probe(
        r#"(let ((range (hashmap-ref (lsp-primary-range-params pane) "range")))
             (log! 'warning (text-of (map (lambda (d) (hashmap-ref d 'message))
                                            (diagnostics-for-buffer pane #:severity 'hint #:range range)))))"#,
    );

    assert_eq!(rig.warnings(), vec![r#"("an error")"#.to_string()]);
}

#[test]
fn diagnostics_for_buffer_refuses_a_request_range_from_an_earlier_text() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = rig_with_three_diagnostics(tmp.path());

    rig.probe(
        r#"(let ((range (hashmap-ref (lsp-primary-range-params pane) "range")))
             (call! "delete" pane)
             (log! 'warning (text-of (diagnostics-for-buffer pane #:range range))))"#,
    );

    assert!(rig.warnings().is_empty());
    let errors = error_log(&rig.ed);
    assert!(
        raised_by(
            &errors,
            "diagnostics-for-buffer",
            "#:range position is from an earlier version of the buffer"
        ),
        "{errors:?}"
    );
}

#[test]
fn diagnostics_for_buffer_refuses_a_request_range_of_another_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = rig_with_three_diagnostics(tmp.path());
    rig.eval("(define *range* #f)");
    rig.probe(r#"(set! *range* (hashmap-ref (lsp-primary-range-params pane) "range"))"#);
    rig.show_other_file();

    rig.probe("(log! 'warning (text-of (diagnostics-for-buffer pane #:range *range*)))");

    assert!(rig.warnings().is_empty());
    let errors = error_log(&rig.ed);
    assert!(
        raised_by(
            &errors,
            "diagnostics-for-buffer",
            "#:range position belongs to another buffer"
        ),
        "{errors:?}"
    );
}

#[test]
fn diagnostics_for_buffer_and_diagnostic_counts_reflect_the_published_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = LspRig::rust(
        tmp.path(),
        "-[a]>bcdefghij\n",
        serde_json::json!({"capabilities": {}}),
    );
    let sid = rig.sid("rust-analyzer");
    rig.publish(
        sid,
        serde_json::json!([
            {
                "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
                "severity": 1,
                "message": "an error",
            },
            {
                "range": {"start": {"line": 0, "character": 2}, "end": {"line": 0, "character": 3}},
                "severity": 2,
                "message": "a warning",
            },
            {
                "range": {"start": {"line": 0, "character": 8}, "end": {"line": 0, "character": 9}},
                "severity": 4,
                "message": "a hint",
            },
        ]),
    );
    let bid = rig.bid;
    let mut ed = rig.ed;

    assert_eq!(
        ed.diagnostic_counts(bid),
        (1, 1),
        "counts must tally exactly the one error and one warning"
    );

    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "counts" "" (lambda (bid)
             (let ((c (diagnostic-counts bid)))
               (log! 'info (text-of (hashmap-ref c 'error) (hashmap-ref c 'warning)
                                      (hashmap-ref c 'info) (hashmap-ref c 'hint))))))
           (define-typed-command! "floored-counts" "" (lambda (bid)
             (let ((c (diagnostic-counts bid #:severity 'warning)))
               (log! 'info (text-of (hashmap-ref c 'error) (hashmap-ref c 'warning)
                                      (hashmap-ref c 'info) (hashmap-ref c 'hint))))))
           (define-typed-command! "all" "" (lambda (bid)
             (log! 'info (text-of (length (diagnostics-for-buffer bid))))))
           (define-typed-command! "floored" "" (lambda (bid)
             (log! 'info (text-of (length (diagnostics-for-buffer bid #:severity 'warning))))))
           (define-typed-command! "ranged" "" (lambda (bid)
             (log! 'info (text-of (length (diagnostics-for-buffer bid #:range (hashmap (make-default-comparator) 'start-char 5 'end-char 10)))))))
           (define-typed-command! "first" "" (lambda (bid)
             (let ((d (car (diagnostics-for-buffer bid))))
               (log! 'info (text-of (hashmap-ref d 'message) "@" (hashmap-ref d 'start-char)
                                      (equal? (hashmap-ref d 'severity) 'error))))))
           (define-typed-command! "hint-rank" "" (lambda (bid)
             (let ((d (car (diagnostics-for-buffer bid #:range (hashmap (make-default-comparator) 'start-char 5 'end-char 10)))))
               (log! 'info (text-of (hashmap-ref d 'severity) (hashmap-ref d 'severity-rank))))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":counts");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "1 1 0 1",
        "one count per severity, under the option's floor (hint)"
    );
    type_cmd(&mut ed, ":floored-counts");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "1 1 0 0",
        "#:severity drops the counts below it"
    );

    type_cmd(&mut ed, ":all");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "3",
        "no floor/range must return all three"
    );

    type_cmd(&mut ed, ":floored");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "2",
        "a warning floor keeps error+warning, drops the hint"
    );

    type_cmd(&mut ed, ":ranged");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "1",
        "range 5..10 must keep only the hint at char 8"
    );

    type_cmd(&mut ed, ":first");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "an error @ 0 #t",
        "an entry's fields are read by symbol key, its severity a symbol"
    );

    type_cmd(&mut ed, ":hint-rank");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "hint 3",
        "an entry carries its severity as a symbol and its rank, 0 for error to 3 for hint"
    );
}

/// A `#:range` names a span of the buffer's text: it may end at the text's
/// end, but not past it, and it may not end before it starts.
#[test]
fn diagnostics_for_buffer_rejects_a_range_outside_the_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "to-end" "" (lambda (bid)
             (diagnostics-for-buffer bid #:range (hashmap (make-default-comparator) 'start-char 0 'end-char 4))))
           (define-typed-command! "past-end" "" (lambda (bid)
             (diagnostics-for-buffer bid #:range (hashmap (make-default-comparator) 'start-char 0 'end-char 5))))
           (define-typed-command! "reversed" "" (lambda (bid)
             (diagnostics-for-buffer bid #:range (hashmap (make-default-comparator) 'start-char 3 'end-char 1))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":to-end");
    assert_eq!(
        ed.state.message_log.format_for_display(),
        "",
        "a range ending at the text's end is valid"
    );

    for command in [":past-end", ":reversed"] {
        let before = error_log(&ed).len();
        type_cmd(&mut ed, command);
        let errors = error_log(&ed);
        assert!(
            raised_by(&errors[before..], "diagnostics-for-buffer", "#:range"),
            "{command} must raise naming #:range: {errors:?}"
        );
    }
}

/// A `#:range` whose start is past the buffer's end and whose end is not
/// raises naming the start.
#[test]
fn diagnostics_for_buffer_range_error_names_the_end_that_is_past() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "start-past" "" (lambda (bid)
             (diagnostics-for-buffer bid #:range (hashmap (make-default-comparator) 'start-char 5 'end-char 4))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":start-past");
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("#:range start: offset 5 is past the end of the buffer (4 chars)"),
        "got: {log:?}"
    );
}

/// An unknown `#:severity` name (e.g. a typo like `'warn` for `'warning`)
/// must error loudly rather than silently returning nothing that qualifies.
/// A silent empty result is indistinguishable from "no diagnostics at
/// that floor".
#[test]
fn diagnostics_for_buffer_errors_loudly_on_an_unknown_severity_name() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>\n");
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "typo" "" (lambda (bid)
             (diagnostics-for-buffer bid #:severity 'warn)))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    type_cmd(&mut ed, ":typo");

    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("warn") && log.to_lowercase().contains("severity"),
        "an unknown severity name must be reported loudly, naming the bad value: {log:?}"
    );
}

/// A `'reveal` is stored as the char span from its first line's start to the
/// start of the line after its last; an `'end-line` equal to the content line
/// count ends at the text's end.
#[test]
fn set_conceals_stores_the_reveal_as_line_start_offsets() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\nd\n");
    let bid = ed.focused_buffer_id();
    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "arm-conceals" "" (lambda (bid)
             (set-conceals! bid "src"
               (list (hashmap (make-default-comparator) 'start-char 0 'end-char 1 'reveal (hashmap (make-default-comparator) 'start-line 1 'end-line 3))
                     (hashmap (make-default-comparator) 'start-char 2 'end-char 3 'reveal (hashmap (make-default-comparator) 'start-line 2 'end-line 4))))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":arm-conceals");

    let spans: Vec<_> = ed
        .state
        .config
        .decorations
        .conceals_for("src", bid)
        .iter()
        .map(|e| e.reveal.map(|r| (r.start.index(), r.end.index())))
        .collect();
    assert_eq!(spans, [Some((2, 6)), Some((4, 8))]);
}
