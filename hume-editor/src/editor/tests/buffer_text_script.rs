// End-to-end Steel coverage for `buffer-text` / `buffer-lines` /
// `buffer-line-count` / `buffer-char-count` / `selections-linewise?` /
// `selections-charwise?`.

use super::*;
use hume_core::Severity;
use hume_platform::dirs::Dirs;
use hume_scripting::ScriptingHost;

/// `buffer-text` returns the buffer's live, unsaved content, not a stale
/// on-open snapshot.
#[test]
fn buffer_text_returns_live_dirty_content() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (buffer-text bid) "Xabcdef\n")"#,
    );
    assert!(
        fired,
        "buffer-text must return the live, edited buffer content"
    );
}

/// `buffer-lines` excludes the phantom trailing line ropey counts past a
/// buffer's structural trailing `\n`: the same line the statusline and
/// `:w` never count either.
#[test]
fn buffer_lines_excludes_the_phantom_trailing_line() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (buffer-lines bid) (list "a" "b" "c"))"#,
    );
    assert!(
        fired,
        "buffer-lines must return exactly the content lines, no phantom trailing entry"
    );
}

/// `buffer-line-count` excludes the same phantom trailing line as
/// `buffer-lines`.
///
/// The expected `3` is read off the fixture by eye (three content lines)
/// rather than derived from `buffer-lines`.
#[test]
fn buffer_line_count_excludes_the_phantom_trailing_line() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(= (buffer-line-count bid) 3)"#,
    );
    assert!(
        fired,
        "buffer-line-count must return the buffer's content line count"
    );
}

/// `buffer-line-count` must agree with the slower `(length (buffer-lines
/// bid))` idiom it replaces (same pattern as `diff-buffer-lines`' agreement
/// check against `diff-lines`).
#[test]
fn buffer_line_count_agrees_with_buffer_lines_length() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\nd\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(= (buffer-line-count bid)
             (length (buffer-lines bid)))"#,
    );
    assert!(
        fired,
        "buffer-line-count and (length (buffer-lines bid)) must agree"
    );
}

/// `buffer-char-count` counts chars, not bytes, structural trailing `\n`
/// included: `"a\nbé\n"` is 5 chars and 6 bytes.
#[test]
fn buffer_char_count_counts_chars_including_the_final_line_break() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\u{e9}\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(= (buffer-char-count bid) 5)"#,
    );
    assert!(
        fired,
        "buffer-char-count must return the buffer's length in chars"
    );
}

/// `buffer-lines`' `#:range` is 0-based and end-exclusive.
#[test]
fn buffer_lines_supports_a_line_range() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (buffer-lines bid #:range (hash 'start-line 1 'end-line 3)) (list "b" "c"))"#,
    );
    assert!(
        fired,
        "buffer-lines must honor #:range as a 0-based, end-exclusive range"
    );
}

/// A line range has both ends: one missing raises naming it rather than
/// being guessed.
#[test]
fn buffer_lines_range_missing_an_end_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "probe" "" (lambda (bid)
             (buffer-lines bid #:range (hash 'start-line 1))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains("buffer-lines: #:range")
            && e.text.contains("missing 'end-line")),
        "a range without 'end-line must raise naming it, got: {entries:?}"
    );
}

/// `buffer-text` always returns `\n` line endings, even for a buffer whose
/// source used `\r\n`: `BufferText::from`'s CRLF normalization, not a second
/// strip pass in the builtin itself.
#[test]
fn buffer_text_normalizes_crlf_to_lf() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = Editor::for_testing(BufferText::from("a\r\nb\r\n"));

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (buffer-text bid) "a\nb\n")"#,
    );
    assert!(
        fired,
        "buffer-text must return LF line endings even for a CRLF-origin buffer"
    );
}

/// An `'end-line` past the buffer's line count raises rather than clamping:
/// fail-fast, matching the project's error-handling convention.
#[test]
fn buffer_lines_out_of_range_end_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "probe" "" (lambda (bid)
             (buffer-lines bid #:range (hash 'start-line 0 'end-line 10))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains("buffer-lines")
            && e.text.contains("out of bounds")),
        "an out-of-range 'end-line must surface as a script error, got: {entries:?}"
    );
}

/// A `'start-line` past `'end-line` raises too: the other half of the
/// `start > end || end > line_count` guard.
#[test]
fn buffer_lines_start_past_end_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "probe" "" (lambda (bid)
             (buffer-lines bid #:range (hash 'start-line 3 'end-line 1))))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains("buffer-lines")
            && e.text.contains("out of bounds")),
        "a 'start-line past 'end-line must surface as a script error, got: {entries:?}"
    );
}

/// `buffer-text`'s `#:range` is a 0-based, end-exclusive char range, line
/// breaks inside it included.
#[test]
fn buffer_text_reads_a_char_range() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\ndef\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (buffer-text bid #:range (hash 'start-char 1 'end-char 5)) "bc\nd")"#,
    );
    assert!(fired, "buffer-text must read the chars #:range names");
}

/// The error-severity message-log entries after `(buffer-text bid #:range
/// range)` runs from a typed command over `abc\n`.
fn buffer_text_range_errors(range: &str) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        &format!(
            r#"(define-typed-command! "probe" "" (lambda (bid)
                 (buffer-text bid #:range {range})))"#
        ),
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == Severity::Error)
        .map(|e| e.text.clone())
        .collect()
}

/// A char range ending past the text raises rather than clamping.
#[test]
fn buffer_text_range_past_the_end_raises() {
    let errors = buffer_text_range_errors("(hash 'start-char 1 'end-char 9)");
    assert!(
        errors.iter().any(|e| e.contains("buffer-text")
            && e.contains("#:range end: offset 9 is past the end of the buffer (4 chars)")),
        "got: {errors:?}"
    );
}

#[test]
fn buffer_text_range_ending_before_it_starts_raises() {
    let errors = buffer_text_range_errors("(hash 'start-char 3 'end-char 1)");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("buffer-text") && e.contains("#:range 3..1 ends before it starts")),
        "got: {errors:?}"
    );
}

#[test]
fn buffer_text_range_missing_an_end_raises() {
    let errors = buffer_text_range_errors("(hash 'start-char 1)");
    assert!(
        errors
            .iter()
            .any(|e| e.contains("buffer-text: #:range") && e.contains("missing 'end-char")),
        "got: {errors:?}"
    );
}

/// The user manual's `(viewport-range bid)` + `buffer-lines` recipe
/// (`user-manual/docs/writing-plugins.md`) must not raise on the common case of a
/// buffer shorter than the pane, where the viewport's `end` sits at one past
/// the buffer's last content line. `viewport-range` returns the very range
/// value `buffer-lines` takes, so it passes straight through.
///
/// If `viewport-range` ended one past the ropey phantom line (two past the
/// last content line), that range would fail `buffer-lines`' bounds
/// check and raise.
#[test]
fn manual_viewport_range_recipe_reads_every_content_line_without_raising() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(let ((vr (viewport-range bid)))
             (equal? (buffer-lines bid #:range vr) (list "a" "b" "c")))"#,
    );
    assert!(
        fired,
        "the documented viewport-range recipe must read every content line without raising"
    );
}

/// `char-offset->line` names a content line: an offset at the buffer's length is
/// on the last content line, not on the empty line a final newline opens.
#[test]
fn char_offset_to_line_at_the_buffer_end_is_the_last_content_line() {
    let tmp = tempfile::tempdir().unwrap();
    // "ab\ncd\n" is 6 chars: offset 6 follows the final newline.
    let mut ed = editor_from("-[a]>b\ncd\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(and (equal? (char-offset->line bid 0) 0)
                 (equal? (char-offset->line bid 3) 1)
                 (equal? (char-offset->line bid 6) 1))"#,
    );
    assert!(
        fired,
        "char-offset->line must give content lines, 6 (the buffer end) included"
    );
}

/// An offset past the buffer's end names no line, so `char-offset->line` raises
/// instead of answering `#f`.
#[test]
fn char_offset_to_line_past_the_buffer_end_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>b\ncd\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "probe" "" (lambda (bid) (char-offset->line bid 7)))"#,
    );

    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains("char-offset->line")
            && e.text.contains("past the end")),
        "offset 7 of a 6-char buffer must raise naming char-offset->line, got: {entries:?}"
    );
}

/// `viewport-range`'s value is `buffer-lines`' `#:range`: with a pane two
/// lines tall over a three-line buffer, the pair reads only what is on screen.
#[test]
fn viewport_range_passes_straight_to_buffer_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");
    ed.resize_terminal(80, 3);

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (buffer-lines bid #:range (viewport-range bid)) (list "a" "b"))"#,
    );
    assert!(fired, "only the two visible lines must be read");
}

/// 100 lines, the cursor at the start, split side by side, the focused pane
/// moved to `line`.
fn split_at(line: usize) -> Editor {
    let mut ed = editor_from(&format!("-[x]>\n{}", "x\n".repeat(99)));
    ed.execute_typed("vsplit", None).unwrap();
    seek_to_line(&mut ed, line);
    ed
}

/// Two panes far apart give two ranges, the one higher in the buffer first,
/// though `buffer-panes` lists the focused, lower one first.
#[test]
fn buffer_viewport_ranges_keeps_panes_far_apart_separate() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = split_at(99);

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(let* ((shown (map viewport-range (buffer-panes bid)))
                  (lower (car shown))
                  (upper (cadr shown)))
             (and (< (hash-ref upper 'end-line) (hash-ref lower 'start-line))
                  (equal? (hash-ref (buffer-viewport-ranges bid) 'ranges) (list upper lower))))"#,
    );
    assert!(fired, "each pane's lines must come back as their own range");
}

/// Two panes showing the same lines give one range.
#[test]
fn buffer_viewport_ranges_joins_panes_showing_the_same_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = split_at(0);

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(equal? (hash-ref (buffer-viewport-ranges bid) 'ranges) (list (viewport-range bid)))"#,
    );
    assert!(fired, "the two panes' lines must come back as one range");
}

/// A stale bid raises "invalid buffer id" for both `buffer-text` and
/// `buffer-lines`, not an empty string/list.
fn assert_stale_bid_raises(builtin_call: &str, builtin_name: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");

    let scratch = tmp.path().join("scratch.txt");
    std::fs::write(&scratch, "x\n").unwrap();
    let scratch_str = script_path(&scratch);

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        &format!(
            r#"(define-typed-command! "probe" "" (lambda ()
                 (define b (open-buffer! {scratch_str}))
                 (close-buffer! b)
                 ({builtin_call} b)))"#
        ),
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains(builtin_name)
            && e.text.contains("invalid buffer id")),
        "a stale bid must surface as a script error naming the builtin, got: {entries:?}"
    );
}

/// Same pattern as `diff-buffer-lines`' stale-bid test.
#[test]
fn buffer_text_on_a_stale_bid_raises_invalid_buffer_id() {
    assert_stale_bid_raises("buffer-text", "buffer-text");
}

/// The same `live_text` read that backs the range check is itself the
/// liveness check.
#[test]
fn buffer_lines_on_a_stale_bid_raises_invalid_buffer_id() {
    assert_stale_bid_raises("buffer-lines", "buffer-lines");
}

/// Same pattern as `buffer-lines`' stale-bid test.
#[test]
fn buffer_line_count_on_a_stale_bid_raises_invalid_buffer_id() {
    assert_stale_bid_raises("buffer-line-count", "buffer-line-count");
}

/// Same pattern as `buffer-line-count`'s stale-bid test.
#[test]
fn buffer_char_count_on_a_stale_bid_raises_invalid_buffer_id() {
    assert_stale_bid_raises("buffer-char-count", "buffer-char-count");
}

/// `line->char-offset` returns the char offset where each content line starts.
///
/// Forgetting the previous lines' `\n` separators would return 1 for line 1
/// instead of 2.
#[test]
fn line_to_char_offset_returns_each_lines_start_char_offset() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nbb\nccc\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(and (= (line->char-offset bid 0) 0)
                 (= (line->char-offset bid 1) 2)
                 (= (line->char-offset bid 2) 5))"#,
    );
    assert!(
        fired,
        "line->char-offset must return each content line's start char offset"
    );
}

/// `line->char-offset` counts in chars, not bytes: a line after a multi-byte
/// character must not be offset by its UTF-8 byte width.
///
/// Line 1 starts at char 2: "é" is 1 char (2 UTF-8 bytes) and the `\n`
/// adds one more. Counting bytes would give 3.
#[test]
fn line_to_char_offset_counts_chars_not_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[é]>\nb\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(= (line->char-offset bid 1) 2)"#,
    );
    assert!(
        fired,
        "line->char-offset must count chars, not UTF-8 bytes, ahead of the target line"
    );
}

/// A `line` at or past the buffer's content line count raises, including
/// the phantom trailing line past the structural `\n`, same convention as
/// `buffer-lines`' `'end-line`.
#[test]
fn line_to_char_offset_out_of_range_line_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\n");

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(define-typed-command! "probe" "" (lambda (bid)
             (line->char-offset bid 2)))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains("line->char-offset")
            && e.text.contains("out of range")),
        "an out-of-range line must surface as a script error, got: {entries:?}"
    );
}

/// Same pattern as `buffer-lines`' stale-bid test, but not reusing
/// `assert_stale_bid_raises`: that helper appends `b` as the call's *last*
/// arg, which fits `buffer-text`/`buffer-lines` (bid is their only/first
/// arg) but not `line->char-offset`, whose second arg (`line`) must come after
/// `b`, not before it.
#[test]
fn line_to_char_offset_on_a_stale_bid_raises_invalid_buffer_id() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\n");

    let scratch = tmp.path().join("scratch.txt");
    std::fs::write(&scratch, "x\n").unwrap();
    let scratch_str = script_path(&scratch);

    let mut host = ScriptingHost::for_testing(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        &format!(
            r#"(define-typed-command! "probe" "" (lambda ()
                 (define b (open-buffer! {scratch_str}))
                 (close-buffer! b)
                 (line->char-offset b 0)))"#
        ),
        tmp.path(),
    );
    ed.scripting = Some(host);
    type_cmd(&mut ed, ":probe");

    let entries: Vec<_> = ed.state.message_log.entries().cloned().collect();
    assert!(
        entries.iter().any(|e| e.severity == Severity::Error
            && e.text.contains("line->char-offset")
            && e.text.contains("invalid buffer id")),
        "a stale bid must surface as a script error naming the builtin, got: {entries:?}"
    );
}

// ── selections-linewise? / selections-charwise? ─────────────────────────────

/// `initial` must make `(<builtin> bid)` equal `expected`; `why` is the
/// assertion message on failure. `builtin` is `"selections-linewise?"` or
/// `"selections-charwise?"`. The two predicates share every fixture below
/// since together they classify the same three-way verdict (all/none/mixed)
/// `:format-source`'s range-format gate needs.
fn assert_selections_predicate(builtin: &str, initial: &str, expected: bool, why: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from(initial);
    let probe = if expected {
        format!("({builtin} bid)")
    } else {
        format!("(not ({builtin} bid))")
    };
    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        &probe,
    );
    assert!(fired, "{why}");
}

#[test]
fn selections_linewise_true_for_a_full_line_selection() {
    assert_selections_predicate(
        "selections-linewise?",
        "-[abc\n]>def\n",
        true,
        "a single full-line selection must be linewise",
    );
}

#[test]
fn selections_charwise_false_for_a_full_line_selection() {
    assert_selections_predicate(
        "selections-charwise?",
        "-[abc\n]>def\n",
        false,
        "an all-linewise selection set must not be charwise",
    );
}

#[test]
fn selections_linewise_false_for_a_partial_selection() {
    assert_selections_predicate(
        "selections-linewise?",
        "-[ab]>cdef\n",
        false,
        "a partial-line selection must not be linewise",
    );
}

#[test]
fn selections_charwise_true_for_a_partial_selection() {
    assert_selections_predicate(
        "selections-charwise?",
        "-[ab]>cdef\n",
        true,
        "a single partial-line selection must be charwise",
    );
}

/// A selection spanning two whole lines, start to trailing newline, must be
/// linewise: the case `lsp/format-source`'s range-format gate (`core:lsp/format.scm`)
/// depends on to offer "one or more complete lines", not just one.
#[test]
fn selections_linewise_true_for_a_multi_line_whole_line_selection() {
    assert_selections_predicate(
        "selections-linewise?",
        "-[abc\ndef\n]>ghi\n",
        true,
        "a selection spanning two whole lines must be linewise",
    );
}

#[test]
fn selections_linewise_true_for_several_linewise_selections() {
    assert_selections_predicate(
        "selections-linewise?",
        "-{abc\n}>-[def\n]>ghi\n",
        true,
        "several selections that are each individually linewise must be linewise",
    );
}

#[test]
fn selections_linewise_false_when_one_of_several_selections_is_partial() {
    assert_selections_predicate(
        "selections-linewise?",
        "-{abc\n}>-[de]>f\n",
        false,
        "one non-linewise selection among several must make the whole set non-linewise",
    );
}

/// The mixed case: neither all-linewise nor all-charwise.
#[test]
fn selections_charwise_false_for_a_mixed_selection_set() {
    assert_selections_predicate(
        "selections-charwise?",
        "-{abc\n}>-[de]>f\n",
        false,
        "one linewise selection among several partial ones must make the whole set not charwise",
    );
}

#[test]
fn selections_charwise_true_for_several_partial_selections() {
    assert_selections_predicate(
        "selections-charwise?",
        "-{ab}>c-[de]>f\n",
        true,
        "several selections that are each individually partial must be charwise",
    );
}

// ── Ambiguous case: a cursor collapsed on a blank line (see
// `linewise_classification`) votes in neither predicate. ───────────────────

#[test]
fn selections_linewise_true_with_a_stray_collapsed_selection_on_a_blank_line() {
    assert_selections_predicate(
        "selections-linewise?",
        "-{abc\n}>-[\n]>def\n",
        true,
        "a real linewise selection plus an unrelated blank-line cursor must still be linewise",
    );
}

#[test]
fn selections_charwise_false_for_a_real_linewise_selection_plus_a_blank_line_selection() {
    assert_selections_predicate(
        "selections-charwise?",
        "-{abc\n}>-[\n]>def\n",
        false,
        "a real linewise selection must not be masked into charwise by an unrelated blank-line cursor",
    );
}

#[test]
fn selections_charwise_true_with_a_stray_collapsed_selection_on_a_blank_line() {
    assert_selections_predicate(
        "selections-charwise?",
        "-{ab}>c\n-[\n]>def\n",
        true,
        "a real partial-line selection plus an unrelated blank-line cursor must still be charwise",
    );
}

#[test]
fn selections_linewise_false_for_a_real_charwise_selection_plus_a_blank_line_selection() {
    assert_selections_predicate(
        "selections-linewise?",
        "-{ab}>c\n-[\n]>def\n",
        false,
        "a real partial-line selection must not be masked into linewise by an unrelated blank-line cursor",
    );
}

#[test]
fn selections_linewise_false_for_a_lone_collapsed_selection_on_a_blank_line() {
    assert_selections_predicate(
        "selections-linewise?",
        "a\n-[\n]>b\n",
        false,
        "a lone collapsed selection on a blank line must default to not-linewise",
    );
}

#[test]
fn selections_charwise_true_for_a_lone_collapsed_selection_on_a_blank_line() {
    assert_selections_predicate(
        "selections-charwise?",
        "a\n-[\n]>b\n",
        true,
        "a lone collapsed selection on a blank line must default to charwise, matching a bare cursor",
    );
}

/// A buffer's linewise selection must still resolve through
/// `selections-linewise?` when the buffer is shown only in a *non-focused*
/// pane, the same pane-resolution policy `symbol-under-cursor` and the
/// `lsp-*-params` builders share (see `EditorState::buffer_panes`).
#[test]
fn selections_linewise_true_for_a_buffer_shown_in_a_non_focused_pane() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[abc\n]>def\n");

    let extra = tmp.path().join("other.rs");
    std::fs::write(&extra, "fn other() {}\n").unwrap();
    ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&extra));
    let other_bid = ed
        .state
        .buffers
        .find_by_path(&AbsolutePath::canonicalize(&extra).unwrap())
        .expect("extra file must be open in the buffer list");
    let other_pid = ed.split_onto(other_bid, hume_engine::pipeline::Direction::Horizontal);
    ed.state.focus.set_for_test(&mut ed.view, other_pid);

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(let* ((hidden (car (filter (lambda (b) (not (equal? (buffer-key b) (buffer-key bid)))) (buffers))))
                  (shown (car (buffer-panes hidden))))
             (selections-linewise? shown))"#,
    );
    assert!(
        fired,
        "selections-linewise? must resolve bid's selections in whichever pane shows it, named via buffer-panes"
    );
}

/// `diff-buffer-lines` against a ref must agree with `diff-lines`
/// called on the ref and a `buffer-text` read: the cheaper, buffer-avoiding
/// path and the general-purpose path must produce identical hunks for the
/// same input.
#[test]
fn diff_buffer_lines_agrees_with_diff_lines_over_buffer_text() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>\nb\nc\n");

    let fired = run_probe(
        &mut ed,
        ScriptingHost::for_testing(&Dirs::none()),
        tmp.path(),
        r#"(let ((ref "a\nB\nc\n"))
             (equal? (diff-buffer-lines bid ref)
                     (diff-lines ref (buffer-text bid))))"#,
    );
    assert!(
        fired,
        "diff-buffer-lines and diff-lines-over-buffer-text must produce identical hunks"
    );
}
