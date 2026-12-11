use std::sync::Arc;

use hume_core::{DiagSeverity, ServerName, Side};
use hume_rope::line::ContentLine;
use hume_rope::position_encoding::PositionEncoding;
use hume_rope::spanned::SpannedText;
use serde_json::json;

use super::buffer_text::editor_with_text;
use super::editor::editor_host;
use super::*;
use crate::ServerRef;
use crate::host::{DiagnosticCounts, DiagnosticEntry, DiagnosticRange, MarkedLines};
use crate::testing::recording_host::{Call, RecordingHost};
use crate::types::{ConcealOverlaps, ConcealSpec, ConcealSpecSpan, ConcealSpecText, ScopedSpans};

/// The host and editor of a test over a buffer of four lines, with
/// `(hume text)` for `json-ref`.
fn host_decorating() -> (SchemeHost, RecordingHost) {
    let mut host = editor_host();
    let mut editor = editor_with_text("ab\ncd\nef\ngh\n");
    run_on(&mut host, &mut editor, "(import (hume text))");
    (host, editor)
}

/// `(hashmap (make-default-comparator) <pairs>)`.
fn hash(pairs: &str) -> String {
    format!("(hashmap (make-default-comparator) {pairs})")
}

fn line(index: usize) -> ContentLine {
    ContentLine::new(index)
}

fn one(index: usize) -> MarkedLines {
    MarkedLines::run(line(index), line(index + 1)).expect("a line is a run")
}

fn run_of(first: usize, end: usize) -> MarkedLines {
    MarkedLines::run(line(first), line(end)).expect("the run is not empty")
}

fn text(text: &str, scope: Option<&str>) -> ConcealSpecText {
    ConcealSpecText {
        text: text.to_owned(),
        scope: scope.map(str::to_owned),
    }
}

#[test]
fn set_inlay_hints_gives_the_host_each_hint_with_its_side() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(set-inlay-hints! (open-pane) \"lsp\" (list {} {}))",
            hash("'char-offset 3 'text \"x\" 'side 'before"),
            hash("'side 'after 'text \"yz\" 'char-offset 7"),
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::SetInlayHints {
            source: "lsp".to_owned(),
            buffer: editor.first_buffer(),
            hints: vec![
                (3, "x".to_owned(), Side::Before),
                (7, "yz".to_owned(), Side::After)
            ],
        }]
    );
}

#[test]
fn a_sign_source_is_registered_at_a_signed_priority_and_unregistered() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        r#"(register-sign-source! (open-pane) "lsp" 10)
           (register-sign-source! (open-pane) "git" -3)
           (unregister-sign-source! (open-pane) "lsp")"#,
    );
    let buffer = editor.first_buffer();
    assert_eq!(
        editor.calls,
        [
            Call::RegisterSignSource {
                source: "lsp".to_owned(),
                buffer,
                priority: 10,
            },
            Call::RegisterSignSource {
                source: "git".to_owned(),
                buffer,
                priority: -3,
            },
            Call::UnregisterSignSource {
                source: "lsp".to_owned(),
                buffer,
            },
        ]
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(register-sign-source! (open-pane) "lsp" 1.5)"#
        ),
        "priority: expected an exact integer 1.5"
    );
}

#[test]
fn a_blank_source_is_refused_by_every_call_that_names_one() {
    let (mut host, mut editor) = host_decorating();
    for call in [
        r#"(set-inlay-hints! (open-pane) " " '())"#,
        r#"(register-sign-source! (open-pane) " " 1)"#,
        r#"(unregister-sign-source! (open-pane) " ")"#,
        r#"(set-signs! (open-pane) " " '())"#,
        r#"(set-virtual-lines! (open-pane) " " '())"#,
        r#"(set-eol-text! (open-pane) " " '())"#,
        r#"(set-extra-highlights! (open-pane) " " '())"#,
        r#"(set-conceals! (open-pane) " " '())"#,
        r#"(set-line-backgrounds! (open-pane) " " '())"#,
        r#"(set-statusline-text! (open-pane) " " "")"#,
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, call),
            r#"source: expected a string that is not blank " ""#,
            "{call}"
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn set_signs_gives_the_host_the_lines_each_sign_marks() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(set-signs! (open-pane) \"diag\" (list {} {}))",
            hash("'line 0 'end-line 2 'text \"E\" 'scope \"diag.error\""),
            hash("'scope \"diag.warn\" 'text \"W\" 'line 3"),
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::SetSigns {
            source: "diag".to_owned(),
            buffer: editor.first_buffer(),
            signs: vec![
                (run_of(0, 2), "E".to_owned(), "diag.error".to_owned()),
                (one(3), "W".to_owned(), "diag.warn".to_owned()),
            ],
        }]
    );
}

#[test]
fn set_virtual_lines_fits_the_segments_to_the_text_and_defaults_side_and_scope() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(set-virtual-lines! (open-pane) \"diag\" (list {} {}))",
            hash(&format!(
                "'line 1 'text \"hello\" 'side 'before 'scope \"ui.virtual\" 'segments (list {})",
                hash("'start-char-col 0 'end-char-col 2 'scope \"s1\"")
            )),
            hash("'line 2 'text \"ab\""),
        ),
    );
    let spec = |content, side, scope: Option<&str>| crate::types::VirtualLineSpec {
        content,
        side,
        scope: scope.map(str::to_owned),
    };
    assert_eq!(
        editor.calls,
        [Call::SetVirtualLines {
            source: "diag".to_owned(),
            buffer: editor.first_buffer(),
            lines: vec![
                (
                    line(1),
                    spec(
                        SpannedText::new("hello".to_owned(), vec![(0, 2, "s1".to_owned())])
                            .expect("the segment fits"),
                        Side::Before,
                        Some("ui.virtual"),
                    )
                ),
                (
                    line(2),
                    spec(
                        SpannedText::new("ab".to_owned(), vec![]).expect("no segment to fit"),
                        Side::After,
                        None,
                    )
                ),
            ],
        }]
    );
}

/// A virtual line's display lines come from wrapping, never from its text,
/// so a line break in it is refused. A tab and any other control character
/// reach the host as they are: the engine expands the one and draws the
/// other as its codepoint.
#[test]
fn set_virtual_lines_refuses_a_line_break_and_keeps_a_tab_and_a_control_character() {
    let (mut host, mut editor) = host_decorating();
    let call = |text: &str| {
        format!(
            "(set-virtual-lines! (open-pane) \"diag\" (list {}))",
            hash(&format!("'line 0 'text {text}"))
        )
    };
    for text in [r#""- a\n- b""#, r#""a\rb""#] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call(text)),
            "'text must not contain a newline (virtual lines render as a single line)",
            "{text}"
        );
    }
    assert!(editor.calls.is_empty());
    run_on(&mut host, &mut editor, &call(r#""\tx\ay""#));
    let [Call::SetVirtualLines { lines, .. }] = &editor.calls[..] else {
        panic!("one call: {:?}", editor.calls);
    };
    assert_eq!(lines[0].1.content.text(), "\tx\u{7}y");
}

#[test]
fn set_virtual_lines_refuses_a_side_and_a_segment_it_cannot_read_by_its_place() {
    let (mut host, mut editor) = host_decorating();
    let fine = hash("'line 0 'text \"abc\"");
    let with_segments = |segments: &str| {
        format!(
            "(set-virtual-lines! (open-pane) \"diag\" (list {fine} {}))",
            hash(&format!(
                "'line 1 'text \"abc\" 'segments (list {} {segments})",
                hash("'start-char-col 1 'end-char-col 2 'scope \"a\"")
            ))
        )
    };
    for (call, expected) in [
        (
            with_segments(&hash("'start-char-col 0 'end-char-col 1 'scope 5")),
            "lines 1 'segments 1 'scope: expected a string 5",
        ),
        (
            with_segments(&hash("'start-char 0 'end-char-col 1 'scope \"x\"")),
            "lines 1 'segments 1: unknown key 'start-char, expected one of 'start-char-col \
             'end-char-col 'scope",
        ),
        (
            with_segments(&hash("'start-char-col 0 'end-char-col 1")),
            "lines 1 'segments 1: missing 'scope",
        ),
        (
            format!(
                "(set-virtual-lines! (open-pane) \"diag\" (list {}))",
                hash("'line 0 'text \"x\" 'side 'above")
            ),
            "lines 0 'side: expected 'before or 'after above",
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call),
            expected,
            "{call}"
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn set_virtual_lines_names_a_segment_that_does_not_fit_by_its_place() {
    let (mut host, mut editor) = host_decorating();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!(
                "(set-virtual-lines! (open-pane) \"diag\" (list {}))",
                hash(&format!(
                    "'line 1 'text \"ab\" 'segments (list {})",
                    hash("'start-char-col 0 'end-char-col 9 'scope \"s1\"")
                ))
            )
        ),
        "lines 0 'segments 0: end 9 is past the text's char length 2"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn set_eol_text_hides_on_the_insert_line_only_when_asked() {
    let (mut host, mut editor) = host_decorating();
    let lines = format!("(list {})", hash("'line 1 'text \"err\" 'scope \"diag\""));
    run_on(
        &mut host,
        &mut editor,
        &format!("(set-eol-text! (open-pane) \"diag\" {lines})"),
    );
    run_on(
        &mut host,
        &mut editor,
        &format!("(set-eol-text! (open-pane) \"diag\" {lines} #:hide-on-insert-line #t)"),
    );
    let call = |hide_on_insert_line| Call::SetEolText {
        source: "diag".to_owned(),
        buffer: editor.first_buffer(),
        lines: vec![(line(1), "err".to_owned(), "diag".to_owned())],
        hide_on_insert_line,
    };
    assert_eq!(editor.calls, [call(false), call(true)]);
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!("(set-eol-text! (open-pane) \"diag\" {lines} #:hide-on-insert-line 1)")
        ),
        "#:hide-on-insert-line: expected a boolean 1"
    );
}

#[test]
fn set_extra_highlights_names_each_scope_once() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(set-extra-highlights! (open-pane) \"match\" (list {} {} {}))",
            hash("'start-char 0 'end-char 1 'scope \"a\""),
            hash("'scope \"b\" 'end-char 3 'start-char 2"),
            hash("'start-char 4 'end-char 5 'scope \"a\""),
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::SetExtraHighlights {
            source: "match".to_owned(),
            buffer: editor.first_buffer(),
            spans: ScopedSpans {
                scopes: vec!["a".to_owned(), "b".to_owned()],
                spans: vec![(0, 1, 0), (2, 3, 1), (4, 5, 0)],
            },
        }]
    );
}

#[test]
fn set_extra_highlights_refuses_a_scope_that_is_no_string_under_its_label() {
    let (mut host, mut editor) = host_decorating();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!(
                "(set-extra-highlights! (open-pane) \"match\" (list {} {}))",
                hash("'start-char 0 'end-char 1 'scope \"a\""),
                hash("'start-char 2 'end-char 3 'scope 5")
            )
        ),
        "spans 1 'scope: expected a string 5"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn set_conceals_picks_each_entrys_variant_and_defaults_overlaps_to_error() {
    let (mut host, mut editor) = host_decorating();
    let entries = format!(
        "(list {} {} {})",
        hash("'start-char 0 'end-char 2"),
        hash(
            "'start-char 3 'end-char 5 'text \"..\" 'scope \"conceal\" \
             'reveal (hashmap (make-default-comparator) 'start-line 0 'end-line 2)"
        ),
        hash("'start-char 6 'end-char 6 'text \"+\" 'reveal #f"),
    );
    run_on(
        &mut host,
        &mut editor,
        &format!("(set-conceals! (open-pane) \"md\" {entries})"),
    );
    run_on(
        &mut host,
        &mut editor,
        &format!("(set-conceals! (open-pane) \"md\" {entries} #:overlaps 'drop)"),
    );
    let specs = vec![
        ConcealSpec {
            span: ConcealSpecSpan::Hidden {
                start: 0,
                end: 2,
                text: None,
            },
            reveal: None,
        },
        ConcealSpec {
            span: ConcealSpecSpan::Hidden {
                start: 3,
                end: 5,
                text: Some(text("..", Some("conceal"))),
            },
            reveal: Some(run_of(0, 2)),
        },
        ConcealSpec {
            span: ConcealSpecSpan::Inserted {
                at: 6,
                text: text("+", None),
            },
            reveal: None,
        },
    ];
    let call = |overlaps| Call::SetConceals {
        source: "md".to_owned(),
        buffer: editor.first_buffer(),
        entries: specs.clone(),
        overlaps,
    };
    assert_eq!(
        editor.calls,
        [
            call(ConcealOverlaps::Refuse),
            call(ConcealOverlaps::DropLater)
        ]
    );
    let refusal = refusal_on(
        &mut host,
        &mut editor,
        "(set-conceals! (open-pane) \"md\" '() #:overlaps 'bogus)",
    );
    assert_eq!(refusal, "#:overlaps: expected 'error or 'drop bogus");
}

#[test]
fn set_conceals_checks_each_entry_against_the_others_and_the_text() {
    let (mut host, mut editor) = host_decorating();
    for (entry, expected) in [
        (
            "'start-char 3 'end-char 1",
            "entries 0 'end-char: 1 is before 'start-char 3",
        ),
        (
            "'start-char 1 'end-char 1",
            "entries 0 'text: is required for an empty range",
        ),
        (
            "'start-char 1 'end-char 2 'scope \"s\"",
            "entries 0 'scope: needs 'text",
        ),
        (
            "'start-char 1 'end-char 2 'text \"\"",
            "entries 0 'text: must not be empty",
        ),
        (
            "'start-char 1 'end-char 2 'text \"a\\nb\"",
            "entries 0 'text: must not contain a line break or control character, got \"a\\nb\"",
        ),
        (
            "'start-char 1 'end-char 2 'text \"a\\tb\"",
            "entries 0 'text: must not contain a line break or control character, got \"a\\tb\"",
        ),
        (
            "'start-char 1 'end-char 2 'reveal (hashmap (make-default-comparator) 'start-line 1 'end-line 1)",
            "entries 0 'reveal: 'end-line 1 is not after 'start-line 1",
        ),
        (
            "'start-char 1 'end-char 2 'reveal (hashmap (make-default-comparator) 'start-line 8 'end-line 11)",
            "entries 0 'reveal: range 8..11 out of bounds for a 4-line buffer",
        ),
        (
            "'start-char 1 'end-char 2 'reveal 3",
            "entries 0 'reveal: expected a hashmap with keys from 'start-line 'end-line 3",
        ),
    ] {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("(set-conceals! (open-pane) \"md\" (list {}))", hash(entry))
            ),
            expected
        );
    }
    assert!(editor.calls.is_empty());
}

/// Only a control character is refused: a glyph of several codepoints
/// reaches the gutter as it is.
#[test]
fn set_signs_accepts_a_glyph_of_several_codepoints() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(set-signs! (open-pane) \"lint\" (list {}))",
            hash("'line 0 'text \"e\\x301;\" 'scope \"ui.sign\"")
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::SetSigns {
            source: "lint".to_owned(),
            buffer: editor.first_buffer(),
            signs: vec![(one(0), "e\u{301}".to_owned(), "ui.sign".to_owned())],
        }]
    );
}

/// A sign is drawn in one fixed-width cell run of the gutter, where a tab
/// or any other control character would measure as it does not draw.
#[test]
fn set_signs_refuses_a_glyph_holding_a_control_character() {
    let (mut host, mut editor) = host_decorating();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!(
                "(set-signs! (open-pane) \"lint\" (list {}))",
                hash("'line 0 'text \"\\tS\" 'scope \"ui.sign\"")
            )
        ),
        "signs 0 'text: must not contain a line break or control character, got \"\\tS\""
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn set_line_backgrounds_gives_the_host_the_lines_each_tint_marks() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(set-line-backgrounds! (open-pane) \"diff\" (list {} {}))",
            hash("'line 1 'end-line 3 'scope \"diff.plus\""),
            hash("'scope \"diff.minus\" 'line 0"),
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::SetLineBackgrounds {
            source: "diff".to_owned(),
            buffer: editor.first_buffer(),
            entries: vec![
                (run_of(1, 3), "diff.plus".to_owned()),
                (one(0), "diff.minus".to_owned()),
            ],
        }]
    );
}

#[test]
fn set_statusline_text_gives_the_host_the_text() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        r#"(set-statusline-text! (open-pane) "lsp" "ready")"#,
    );
    assert_eq!(
        editor.calls,
        [Call::SetStatuslineText {
            source: "lsp".to_owned(),
            buffer: editor.first_buffer(),
            text: "ready".to_owned(),
        }]
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(set-statusline-text! (open-pane) "lsp" 5)"#
        ),
        "text: expected a string 5"
    );
}

/// A setter that takes a list of hashmaps, and what refuses one of its
/// entries.
struct Setter {
    name: &'static str,
    /// What an error calls the list.
    label: &'static str,
    /// An entry with every key it requires.
    valid: &'static str,
    /// The keys of an entry, as an error lists them.
    keys: &'static str,
    /// A key that is required, which `valid` holds.
    required: &'static str,
    /// A pair of the entry with a value of the wrong kind, and the refusal
    /// of it.
    wrong: (&'static str, &'static str),
}

const SETTERS: &[Setter] = &[
    Setter {
        name: "set-inlay-hints!",
        label: "hints",
        valid: "'char-offset 0 'text \"x\" 'side 'before",
        keys: "'char-offset 'text 'side",
        required: "'side 'before",
        wrong: (
            "'char-offset 0 'text 5 'side 'before",
            "hints 0 'text: expected a string 5",
        ),
    },
    Setter {
        name: "set-signs!",
        label: "signs",
        valid: "'line 0 'text \"x\" 'scope \"s\"",
        keys: "'line 'end-line 'text 'scope",
        required: "'scope \"s\"",
        wrong: (
            "'line -1 'text \"x\" 'scope \"s\"",
            "signs 0 'line: expected a non-negative exact integer -1",
        ),
    },
    Setter {
        name: "set-virtual-lines!",
        label: "lines",
        valid: "'line 0 'text \"x\"",
        keys: "'line 'text 'side 'scope 'segments",
        required: "'text \"x\"",
        wrong: (
            "'line 0 'text \"x\" 'scope 5",
            "lines 0 'scope: expected a string 5",
        ),
    },
    Setter {
        name: "set-eol-text!",
        label: "lines",
        valid: "'line 0 'text \"x\" 'scope \"s\"",
        keys: "'line 'text 'scope",
        required: "'scope \"s\"",
        wrong: (
            "'line 0 'text \"x\" 'scope 5",
            "lines 0 'scope: expected a string 5",
        ),
    },
    Setter {
        name: "set-extra-highlights!",
        label: "spans",
        valid: "'start-char 0 'end-char 1 'scope \"s\"",
        keys: "'start-char 'end-char 'scope",
        required: "'scope \"s\"",
        wrong: (
            "'start-char \"a\" 'end-char 1 'scope \"s\"",
            "spans 0 'start-char: expected a non-negative exact integer \"a\"",
        ),
    },
    Setter {
        name: "set-conceals!",
        label: "entries",
        valid: "'start-char 0 'end-char 1",
        keys: "'start-char 'end-char 'text 'scope 'reveal",
        required: "'end-char 1",
        wrong: (
            "'start-char 0 'end-char 1 'text 5",
            "entries 0 'text: expected a string 5",
        ),
    },
    Setter {
        name: "set-line-backgrounds!",
        label: "entries",
        valid: "'line 0 'scope \"s\"",
        keys: "'line 'end-line 'scope",
        required: "'scope \"s\"",
        wrong: (
            "'line 0 'end-line \"x\" 'scope \"s\"",
            "entries 0 'end-line: expected a non-negative exact integer \"x\"",
        ),
    },
];

#[test]
fn an_entry_with_an_unknown_key_a_missing_key_or_a_value_of_the_wrong_kind_is_refused_under_its_label()
 {
    let (mut host, mut editor) = host_decorating();
    for setter in SETTERS {
        let call =
            |entry: &str| format!("({} (open-pane) \"s\" (list {}))", setter.name, hash(entry));
        let unknown = format!("{} 'bogus 1", setter.valid);
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call(&unknown)),
            format!(
                "{} 0: unknown key 'bogus, expected one of {}",
                setter.label, setter.keys
            ),
            "{}",
            setter.name
        );
        let missing = setter.valid.replace(setter.required, "");
        let missing_key = setter
            .required
            .split_whitespace()
            .next()
            .expect("a required pair has a key");
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call(&missing)),
            format!("{} 0: missing {missing_key}", setter.label),
            "{}",
            setter.name
        );
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call(setter.wrong.0)),
            setter.wrong.1,
            "{}",
            setter.name
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn an_entry_that_is_no_hashmap_and_a_list_that_is_improper_are_refused() {
    let (mut host, mut editor) = host_decorating();
    for setter in SETTERS {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("({} (open-pane) \"s\" (cons 1 2))", setter.name)
            ),
            format!("{}: expected a proper list (1 . 2)", setter.label),
            "{}",
            setter.name
        );
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("({} (open-pane) \"s\" '(5))", setter.name)
            ),
            format!(
                "{} 0: expected a hashmap with keys from {} 5",
                setter.label, setter.keys
            ),
            "{}",
            setter.name
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn a_setter_reads_the_entries_of_a_hashmap_of_any_comparator() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        r#"(set-signs! (open-pane) "diag"
             (list (hashmap (make-comparator (lambda (x) #t) equal? #f (lambda (x) 0))
                            'line 1 'text "E" 'scope "s")))"#,
    );
    assert_eq!(
        editor.calls,
        [Call::SetSigns {
            source: "diag".to_owned(),
            buffer: editor.first_buffer(),
            signs: vec![(one(1), "E".to_owned(), "s".to_owned())],
        }]
    );
}

#[test]
fn the_keywords_a_setter_does_not_declare_are_refused_by_the_binder() {
    let (mut host, mut editor) = host_decorating();
    for call in [
        "(set-eol-text! (open-pane) \"s\" '() #:nope 1)",
        "(set-conceals! (open-pane) \"s\" '() #:nope 1)",
        "(diagnostics-for-buffer (open-pane) #:nope 1)",
        "(diagnostic-counts (open-pane) #:nope 1)",
    ] {
        assert!(
            refusal_on(&mut host, &mut editor, call).contains("unknown keyword"),
            "{call}"
        );
    }
}

/// A diagnostic of the buffer, from the server the tests' `(open-server)`
/// names.
fn diagnostic(severity: DiagSeverity, message: &str) -> DiagnosticEntry {
    DiagnosticEntry {
        start_char: 4,
        end_char: 7,
        start_line: line(1),
        end_line: line(2),
        grapheme_col: 2,
        severity,
        message: message.to_owned(),
        code: Some("E0308".to_owned()),
        source: None,
        raw: Arc::new(json!({"message": message, "data": 7})),
        server: ServerRef {
            id: hume_lsp::backend::ServerId(4),
            name: ServerName::parse("ra-lint").expect("a valid server name"),
        },
        encoding: PositionEncoding::Utf16,
    }
}

#[test]
fn diagnostics_for_buffer_asks_for_the_option_floor_and_the_whole_buffer_unless_told() {
    let (mut host, mut editor) = host_decorating();
    run_on(
        &mut host,
        &mut editor,
        "(diagnostics-for-buffer (open-pane))",
    );
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(diagnostics-for-buffer (open-pane) #:severity 'warning #:range {})",
            hash("'start-char 1 'end-char 4")
        ),
    );
    run_on(
        &mut host,
        &mut editor,
        "(diagnostics-for-buffer (open-pane) #:range (open-range))",
    );
    let buffer = editor.first_buffer();
    let text = &editor.buffers[0].text;
    let request = crate::DocRange::new(buffer, text, super::chars_1_to_3(text));
    assert_eq!(
        *editor.reads.borrow(),
        [
            Call::DiagnosticsForBuffer {
                buffer,
                floor: None,
                range: None,
            },
            Call::DiagnosticsForBuffer {
                buffer,
                floor: Some(DiagSeverity::Warning),
                range: Some(DiagnosticRange::Chars { start: 1, end: 4 }),
            },
            Call::DiagnosticsForBuffer {
                buffer,
                floor: None,
                range: Some(DiagnosticRange::Request(request)),
            },
        ]
    );
}

#[test]
fn diagnostics_for_buffer_answers_hashmaps_with_symbol_keys() {
    let (mut host, mut editor) = host_decorating();
    editor.diagnostics = vec![
        diagnostic(DiagSeverity::Warning, "boom"),
        diagnostic(DiagSeverity::Hint, "tip"),
    ];
    holds_on(
        &mut host,
        &mut editor,
        r#"(let* ((all (diagnostics-for-buffer (open-pane)))
                  (d (car all)))
             (and (= (length all) 2)
                  (= (hashmap-ref d 'start-char) 4)
                  (= (hashmap-ref d 'end-char) 7)
                  (= (hashmap-ref d 'start-line) 1)
                  (= (hashmap-ref d 'end-line) 2)
                  (= (hashmap-ref d 'grapheme-col) 2)
                  (eq? (hashmap-ref d 'severity) 'warning)
                  (= (hashmap-ref d 'severity-rank) 1)
                  (equal? (hashmap-ref d 'message) "boom")
                  (equal? (hashmap-ref d 'code) "E0308")
                  (eq? (hashmap-ref d 'source) 'null)
                  (equal? (json-ref (hashmap-ref d 'raw) "message") "boom")
                  (= (json-ref (hashmap-ref d 'raw) "data") 7)
                  (equal? (hashmap-ref d 'server) (open-server))
                  (eq? (hashmap-ref (cadr all) 'severity) 'hint)))"#,
    );
}

#[test]
fn diagnostic_counts_answers_a_count_per_severity_for_the_floor() {
    let (mut host, mut editor) = host_decorating();
    editor.counts = DiagnosticCounts {
        error: 2,
        warning: 1,
        info: 0,
        hint: 5,
    };
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((counts (diagnostic-counts (open-pane))))
             (and (= (hashmap-ref counts 'error) 2)
                  (= (hashmap-ref counts 'warning) 1)
                  (= (hashmap-ref counts 'info) 0)
                  (= (hashmap-ref counts 'hint) 5)))"#,
    );
    run_on(
        &mut host,
        &mut editor,
        "(diagnostic-counts (open-pane) #:severity 'info)",
    );
    let buffer = editor.first_buffer();
    assert_eq!(
        *editor.counted.borrow(),
        [(buffer, None), (buffer, Some(DiagSeverity::Info))]
    );
}

#[test]
fn the_diagnostic_reads_answer_for_a_closed_buffer_with_no_diagnostics() {
    let (mut host, mut editor) = host_decorating();
    editor.diagnostics = vec![diagnostic(DiagSeverity::Error, "boom")];
    editor.counts = DiagnosticCounts {
        error: 1,
        ..DiagnosticCounts::default()
    };
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (null? (diagnostics-for-buffer (closed-pane)))
                (let ((counts (diagnostic-counts (closed-pane))))
                  (and (= (hashmap-ref counts 'error) 0)
                       (= (hashmap-ref counts 'warning) 0)
                       (= (hashmap-ref counts 'info) 0)
                       (= (hashmap-ref counts 'hint) 0))))"#,
    );
}

#[test]
fn the_diagnostic_reads_refuse_a_severity_that_is_no_severity_and_a_range_that_is_no_range() {
    let (mut host, mut editor) = host_decorating();
    for (call, expected) in [
        (
            "(diagnostics-for-buffer (open-pane) #:severity 'loud)",
            "#:severity: expected 'error, 'warning, 'info, or 'hint loud",
        ),
        (
            "(diagnostic-counts (open-pane) #:severity 5)",
            "#:severity: expected 'error, 'warning, 'info, or 'hint 5",
        ),
        (
            "(diagnostics-for-buffer (open-pane) #:range 5)",
            "#:range: expected a hashmap with keys from 'start-char 'end-char 5",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), expected, "{call}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn diagnostic_glyph_is_the_mark_of_each_severity() {
    let (mut host, mut editor) = host_decorating();
    let glyphs: Vec<String> = ["error", "warning", "info", "hint"]
        .into_iter()
        .map(|severity| {
            text_on(
                &mut host,
                &mut editor,
                &format!("(diagnostic-glyph '{severity})"),
            )
            .expect("a glyph is a string")
        })
        .collect();
    insta::assert_snapshot!(glyphs.join(" "), @"✘ ⚠ ℹ ·");
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(diagnostic-glyph 'loud)"),
        "severity: expected 'error, 'warning, 'info, or 'hint loud"
    );
}
