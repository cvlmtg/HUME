use hume_core::OnUnsaved;
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

use super::editor::editor_host;
use super::*;
use crate::host::{PaneSplit, UndoNode};
use crate::testing::recording_host::{Call, RecordingHost};

const OTHER_COMPARATOR: &str = "(make-comparator (lambda (x) #t) equal? #f (lambda (x) 0))";

/// A host with the buffers `*scratch*`, holding `text` and shown by the
/// focused pane and a second one, and `lib.rs`, shown by a third.
pub(super) fn editor_with_text(text: &str) -> RecordingHost {
    let mut editor = RecordingHost::new();
    let scratch = editor.first_buffer();
    editor.buffers[0].text = BufferText::from(text);
    editor.open_pane(scratch);
    let lib = editor.open_buffer_named("lib.rs");
    editor.open_pane(lib);
    editor
}

/// The host and editor of a test that reads `text`, with `(hume text)` for
/// `regex`.
fn host_reading(text: &str) -> (SchemeHost, RecordingHost) {
    let mut host = editor_host();
    let mut editor = editor_with_text(text);
    run_on(&mut host, &mut editor, "(import (hume text))");
    (host, editor)
}

fn lines(first: usize, end: usize) -> ExclusiveRange<ContentLine> {
    ExclusiveRange::new(ContentLine::new(first), ContentLine::new(end))
}

#[test]
fn buffer_text_is_the_whole_text_without_a_range_and_the_chars_of_the_range_with_one() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    for comparator in ["(make-default-comparator)", OTHER_COMPARATOR] {
        holds_on(
            &mut host,
            &mut editor,
            &format!(
                r#"(let ((p (open-pane))
                        (range (hashmap {comparator} 'start-char 3 'end-char 5)))
                     (and (equal? (buffer-text p) "ab\ncd\nef\n")
                          (equal? (buffer-text p #:range #f) "ab\ncd\nef\n")
                          (equal? (buffer-text p #:range range) "cd")
                          (equal? (buffer-text (cadr (buffers))) "\n")))"#
            ),
        );
    }
}

#[test]
fn buffer_text_refuses_a_range_the_text_does_not_hold() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    for (range, text) in [
        (
            "'start-char 3 'end-char 99",
            "#:range end: offset 99 is past the end of the buffer (9 chars)",
        ),
        (
            "'start-char 99 'end-char 3",
            "#:range start: offset 99 is past the end of the buffer (9 chars)",
        ),
        (
            "'start-char 5 'end-char 3",
            "#:range 5..3 ends before it starts",
        ),
        ("'start-char 3", "#:range: missing 'end-char"),
        (
            "'start-char 3 'end-char -1",
            "#:range 'end-char: expected a non-negative exact integer -1",
        ),
        (
            "'start-line 3 'end-char 4",
            "#:range: unknown key 'start-line, expected one of 'start-char 'end-char",
        ),
    ] {
        let call = format!(
            "(buffer-text (open-pane) #:range (hashmap (make-default-comparator) {range}))"
        );
        assert_eq!(refusal_on(&mut host, &mut editor, &call), text, "{call}");
    }
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-text (open-pane) #:range 5)"
        ),
        "#:range: expected a hashmap with keys from 'start-char 'end-char 5"
    );
}

#[test]
fn buffer_lines_are_every_line_without_a_range_and_the_lines_of_the_range_with_one() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    for comparator in ["(make-default-comparator)", OTHER_COMPARATOR] {
        holds_on(
            &mut host,
            &mut editor,
            &format!(
                r#"(let ((p (open-pane)))
                     (define (range from to)
                       (hashmap {comparator} 'start-line from 'end-line to))
                     (and (equal? (buffer-lines p) '("ab" "cd" "ef"))
                          (equal? (buffer-lines p #:range #f) '("ab" "cd" "ef"))
                          (equal? (buffer-lines p #:range (range 1 3)) '("cd" "ef"))
                          (equal? (buffer-lines p #:range (range 1 1)) '())
                          (equal? (buffer-lines p #:range (range 0 3)) '("ab" "cd" "ef"))))"#
            ),
        );
    }
}

#[test]
fn buffer_lines_refuses_a_range_the_text_does_not_hold() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    for (range, text) in [
        (
            "'start-line 0 'end-line 4",
            "#:range: range 0..4 out of bounds for a 3-line buffer",
        ),
        (
            "'start-line 2 'end-line 1",
            "#:range: range 2..1 out of bounds for a 3-line buffer",
        ),
        ("'end-line 1", "#:range: missing 'start-line"),
        (
            "'start-line 1.5 'end-line 2",
            "#:range 'start-line: expected a non-negative exact integer 1.5",
        ),
    ] {
        let call = format!(
            "(buffer-lines (open-pane) #:range (hashmap (make-default-comparator) {range}))"
        );
        assert_eq!(refusal_on(&mut host, &mut editor, &call), text, "{call}");
    }
}

#[test]
fn the_counts_are_the_text_the_host_holds() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane)) (other (cadr (buffers))))
             (and (= (buffer-line-count p) 3)
                  (= (buffer-char-count p) 9)
                  (= (buffer-line-count other) 1)
                  (= (buffer-char-count other) 1)))"#,
    );
}

#[test]
fn a_char_offset_and_a_line_convert_to_each_other_in_the_live_text() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane)))
             (and (= (char-offset->line p 0) 0)
                  (= (char-offset->line p 2) 0)
                  (= (char-offset->line p 3) 1)
                  (= (char-offset->line p 8) 2)
                  (= (char-offset->line p 9) 2)
                  (= (line->char-offset p 0) 0)
                  (= (line->char-offset p 1) 3)
                  (= (line->char-offset p 2) 6)))"#,
    );
    for (call, text) in [
        (
            "(char-offset->line (open-pane) 10)",
            "offset 10 is past the end of the buffer (9 chars)",
        ),
        (
            "(line->char-offset (open-pane) 3)",
            "line 3 is out of range (buffer has 3 content lines)",
        ),
        (
            "(char-offset->line (open-pane) -1)",
            "idx: expected a non-negative exact integer -1",
        ),
        (
            "(line->char-offset (open-pane) 'one)",
            "line: expected a non-negative exact integer one",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), text, "{call}");
    }
}

#[test]
fn the_cursor_line_and_the_symbol_are_what_the_host_reads_for_a_shown_pane() {
    let (mut host, mut editor) = host_reading("ab\ncd\nef\n");
    editor.cursor_line = ContentLine::new(2);
    editor.symbol = Some("ef".to_owned());
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane)))
             (and (= (pane-cursor-line p) 2)
                  (equal? (symbol-under-cursor p) "ef")))"#,
    );
}

#[test]
fn the_symbol_is_false_when_the_host_reads_none_under_the_cursor() {
    let (mut host, mut editor) = host_reading("ab\n");
    editor.symbol = None;
    holds_on(
        &mut host,
        &mut editor,
        "(eq? (symbol-under-cursor (open-pane)) #f)",
    );
}

#[test]
fn pane_viewport_range_is_a_line_range_hashmap() {
    let (mut host, mut editor) = host_reading("ab\n");
    editor.viewport = lines(3, 9);
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((range (pane-viewport-range (open-pane))))
             (and (= (hashmap-ref range 'start-line) 3)
                  (= (hashmap-ref range 'end-line) 9)))"#,
    );
}

#[test]
fn buffer_viewport_ranges_are_the_ranges_and_the_headers_as_line_ranges() {
    let (mut host, mut editor) = host_reading("ab\n");
    editor.viewports = (vec![lines(2, 5), lines(7, 9)], vec![lines(0, 1)]);
    holds_on(
        &mut host,
        &mut editor,
        r#"(let* ((shown (buffer-viewport-ranges (open-pane)))
                  (starts (lambda (ranges)
                            (map (lambda (r) (hashmap-ref r 'start-line)) ranges)))
                  (ends (lambda (ranges)
                          (map (lambda (r) (hashmap-ref r 'end-line)) ranges))))
             (and (equal? (starts (hashmap-ref shown 'ranges)) '(2 7))
                  (equal? (ends (hashmap-ref shown 'ranges)) '(5 9))
                  (equal? (starts (hashmap-ref shown 'headers)) '(0))
                  (equal? (ends (hashmap-ref shown 'headers)) '(1))))"#,
    );
    editor.viewports = (Vec::new(), Vec::new());
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((shown (buffer-viewport-ranges (open-pane))))
             (and (null? (hashmap-ref shown 'ranges))
                  (null? (hashmap-ref shown 'headers))))"#,
    );
}

#[test]
fn a_buffer_generation_is_equal_to_itself_until_the_buffer_is_edited() {
    let (mut host, mut editor) = host_reading("ab\n");
    run_on(
        &mut host,
        &mut editor,
        "(define g (buffer-generation (open-pane)))",
    );
    holds_on(
        &mut host,
        &mut editor,
        "(equal? g (buffer-generation (open-pane)))",
    );
    editor.edit(editor.first_buffer(), "cd\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (not (equal? g (buffer-generation (open-pane))))
                (equal? (buffer-generation (open-pane)) (buffer-generation (open-pane))))"#,
    );
}

#[test]
fn a_buffer_generation_of_one_buffer_differs_from_that_of_another() {
    let (mut host, mut editor) = host_reading("ab\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((scratch (car (buffers))) (lib (cadr (buffers))))
             (not (equal? (buffer-generation scratch) (buffer-generation lib))))"#,
    );
}

#[test]
fn buffer_search_is_the_first_match_as_a_char_range_and_false_for_none() {
    let (mut host, mut editor) = host_reading("ab\ncd\nab\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane))
                 (found (buffer-search (open-pane) (regex "cd"))))
             (and (= (hashmap-ref found 'start-char) 3)
                  (= (hashmap-ref found 'end-char) 5)
                  (= (hashmap-ref (buffer-search p (regex "b")) 'start-char) 1)
                  (eq? (buffer-search p (regex "zz")) #f)))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(buffer-search (open-pane) 1)"),
        "re: expected a regex 1"
    );
}

#[test]
fn word_search_pattern_is_the_hosts_pattern_for_the_word() {
    let (mut host, mut editor) = host_reading("ab\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? (word-search-pattern (open-pane) "foo") "\\bfoo\\b")"#,
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(word-search-pattern (open-pane) "")"#
        ),
        "word is empty"
    );
}

#[test]
fn the_undo_tree_is_a_hashmap_per_revision() {
    let (mut host, mut editor) = host_reading("ab\n");
    editor.buffers[0].undo_tree = vec![
        UndoNode {
            id: 0,
            parent: None,
            age_secs: 5,
            current: false,
            saved: true,
        },
        UndoNode {
            id: 1,
            parent: Some(0),
            age_secs: 2,
            current: true,
            saved: false,
        },
    ];
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((tree (buffer-undo-tree (open-pane))))
             (and (= (length tree) 2)
                  (let ((root (car tree)) (leaf (cadr tree)))
                    (and (= (hashmap-ref root 'id) 0)
                         (eq? (hashmap-ref root 'parent) #f)
                         (= (hashmap-ref root 'age-secs) 5)
                         (eq? (hashmap-ref root 'current?) #f)
                         (eq? (hashmap-ref root 'saved?) #t)
                         (= (hashmap-ref leaf 'id) 1)
                         (= (hashmap-ref leaf 'parent) 0)
                         (= (hashmap-ref leaf 'age-secs) 2)
                         (eq? (hashmap-ref leaf 'current?) #t)
                         (eq? (hashmap-ref leaf 'saved?) #f)))))"#,
    );
}

#[test]
fn open_buffer_opens_the_path_and_answers_its_buffer_value() {
    let (mut host, mut editor) = host_reading("ab\n");
    let path = AbsolutePath::rooted("/work/new.rs");
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(let ((opened (open-buffer! {path})))
                 (and (buffer? opened)
                      (equal? (buffer-path opened) {path})
                      (equal? (buffer-name opened) "new.rs")
                      (eq? (buffer-live? opened) #t)
                      (equal? (open-buffer! {path}) opened)))"#,
            path = script_path_literal(&path)
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::OpenBuffer(path.clone()), Call::OpenBuffer(path)]
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(open-buffer! 1)"),
        "path: expected a string path 1"
    );
}

#[test]
fn ask_trust_names_the_buffer() {
    let (mut host, mut editor) = host_reading("ab\n");
    let lib = editor.buffers[1].id;
    run_on(&mut host, &mut editor, "(trust-ask! (cadr (buffers)))");
    assert_eq!(editor.calls, [Call::AskTrust { buffer: lib }]);
}

#[test]
fn close_buffer_refuses_unsaved_changes_unless_told_to_discard_them() {
    let (mut host, mut editor) = host_reading("ab\n");
    let lib = editor.buffers[1].id;
    run_on(
        &mut host,
        &mut editor,
        r#"(let ((lib (cadr (buffers))))
             (close-buffer! lib)
             (close-buffer! lib #:discard-unsaved #f)
             (close-buffer! lib #:discard-unsaved #t))"#,
    );
    assert_eq!(
        editor.calls,
        [
            Call::CloseBuffer {
                buffer: lib,
                on_unsaved: OnUnsaved::Refuse
            },
            Call::CloseBuffer {
                buffer: lib,
                on_unsaved: OnUnsaved::Refuse
            },
            Call::CloseBuffer {
                buffer: lib,
                on_unsaved: OnUnsaved::Discard
            },
        ]
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(close-buffer! (open-pane) #:discard-unsaved 1)"
        ),
        "#:discard-unsaved: expected a boolean 1"
    );
    let text = refusal_on(&mut host, &mut editor, "(close-buffer! (closed-pane))");
    assert!(text.starts_with("buffer: invalid buffer id "), "{text}");
}

#[test]
fn switch_to_buffer_points_the_pane_at_the_target_and_answers_the_pane() {
    let (mut host, mut editor) = host_reading("ab\n");
    let lib = editor.buffers[1].id;
    holds_on(
        &mut host,
        &mut editor,
        "(equal? (switch-to-buffer! (open-pane) (cadr (buffers))) (open-pane))",
    );
    assert_eq!(
        editor.calls,
        [Call::SwitchToBuffer {
            pane: editor.pane(),
            target: lib
        }]
    );
    let text = refusal_on(
        &mut host,
        &mut editor,
        "(switch-to-buffer! (open-pane) (closed-pane))",
    );
    assert!(text.starts_with("target: invalid buffer id "), "{text}");
    let text = refusal_on(
        &mut host,
        &mut editor,
        "(switch-to-buffer! (closed-pane) (open-pane))",
    );
    assert!(text.starts_with("pane: invalid buffer id "), "{text}");
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(switch-to-buffer! (open-pane) 1)"),
        "target: expected a buffer or a pane 1"
    );
}

#[test]
fn read_only_buffer_gives_the_host_the_name_and_the_text_and_answers_the_buffer() {
    let (mut host, mut editor) = host_reading("ab\n");
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? (buffer-name (read-only-buffer! "notes" "a\nb")) "notes")"#,
    );
    assert_eq!(
        editor.calls,
        [Call::ReadOnlyBuffer {
            name: "notes".to_owned(),
            text: "a\nb".to_owned()
        }]
    );
}

#[test]
fn split_pane_gives_the_host_the_pane_the_target_and_the_side() {
    let (mut host, mut editor) = host_reading("ab\n");
    let lib = editor.buffers[1].id;
    holds_on(
        &mut host,
        &mut editor,
        "(and (not (split-pane! (open-pane) (cadr (buffers))))
              (not (split-pane! (open-pane) (cadr (buffers)) #:vertical #t)))",
    );
    assert_eq!(
        editor.calls,
        [
            Call::SplitPane {
                pane: editor.pane(),
                target: lib,
                split: PaneSplit::Stacked
            },
            Call::SplitPane {
                pane: editor.pane(),
                target: lib,
                split: PaneSplit::SideBySide
            }
        ]
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(split-pane! (open-pane) (open-pane) #:vertical 1)"
        ),
        "#:vertical: expected a boolean 1"
    );
}

#[test]
fn open_tab_gives_the_host_the_target() {
    let (mut host, mut editor) = host_reading("ab\n");
    let lib = editor.buffers[1].id;
    holds_on(
        &mut host,
        &mut editor,
        "(equal? (pane-buffer (open-tab! (cadr (buffers)))) (cadr (buffers)))",
    );
    assert_eq!(editor.calls, [Call::OpenTab { target: lib }]);
}

#[test]
fn focus_pane_gives_the_host_the_pane() {
    let (mut host, mut editor) = host_reading("ab\n");
    run_on(&mut host, &mut editor, "(focus-pane! (open-pane))");
    assert_eq!(
        editor.calls,
        [Call::FocusPane {
            pane: editor.pane()
        }]
    );
}

/// Whether `hunks`, a list of hunks, is the one that replaces the line `b`
/// of the old text with `c`.
const ONE_HUNK: &str = r#"(lambda (hunks)
     (and (= (length hunks) 1)
          (let ((hunk (car hunks)))
            (and (= (hashmap-ref hunk 'old-start-line) 1)
                 (= (hashmap-ref hunk 'old-end-line) 2)
                 (= (hashmap-ref hunk 'new-start-line) 1)
                 (= (hashmap-ref hunk 'new-end-line) 2)
                 (equal? (hashmap-ref hunk 'old-lines) '("b"))
                 (equal? (hashmap-ref hunk 'new-lines) '("c"))))))"#;

#[test]
fn diff_buffer_lines_is_the_diff_from_the_reference_text_to_the_live_text() {
    let (mut host, mut editor) = host_reading("a\nc\n");
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(and ({ONE_HUNK} (diff-buffer-lines (open-pane) "a\nb\n"))
                    (null? (diff-buffer-lines (open-pane) "a\nc\n")))"#
        ),
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(diff-buffer-lines (open-pane) 1)"),
        "ref-text: expected a string 1"
    );
}

#[test]
fn buffer_revision_diff_is_the_diff_from_the_revision_to_the_live_text() {
    let (mut host, mut editor) = host_reading("a\nb\n");
    editor.edit(editor.first_buffer(), "a\nc\n");
    holds_on(
        &mut host,
        &mut editor,
        &format!("({ONE_HUNK} (buffer-revision-diff (open-pane) 0))"),
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-revision-diff (open-pane) 4)"
        ),
        "revision 4 is not in the history"
    );
}

#[test]
fn buffer_changes_since_is_the_diff_from_the_generation_to_the_live_text() {
    let (mut host, mut editor) = host_reading("a\nb\n");
    run_on(
        &mut host,
        &mut editor,
        "(define before (buffer-generation (open-pane)))",
    );
    editor.edit(editor.first_buffer(), "a\nc\n");
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(and ({ONE_HUNK} (buffer-changes-since (open-pane) before))
                    (null? (buffer-changes-since (open-pane) (buffer-generation (open-pane)))))"#
        ),
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-changes-since (open-pane) (buffer-generation (cadr (buffers))))"
        ),
        "generation: a generation of another buffer"
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-changes-since (open-pane) 3)"
        ),
        "generation: expected a buffer generation 3"
    );
}

#[test]
fn a_keyword_a_call_does_not_declare_is_refused() {
    let (mut host, mut editor) = host_reading("ab\n");
    for (name, call) in [
        ("buffer-text", "(buffer-text (open-pane) #:bad #t)"),
        ("buffer-lines", "(buffer-lines (open-pane) #:bad #t)"),
        ("close-buffer!", "(close-buffer! (open-pane) #:bad #t)"),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, call),
            format!("unknown keyword argument #<procedure {name}> #:bad"),
            "{call}"
        );
    }
}
