use hume_core::{ConfigOrigin, OptionInput, OptionValue};
use hume_platform::path::AbsolutePath;
use hume_rope::column::{CharCol, GraphemeCol};
use hume_rope::offset::ExclusiveRange;
use hume_rope::position_encoding::{PositionEncoding, WirePos};
use serde_json::json;
use termina::event::{KeyCode, Modifiers};

use super::editor::editor_host;
use super::plugins::plugin_host;
use super::*;
use crate::host::{CharTextEdit, TargetCol, WireTextEdit};
use crate::testing::null_host::CommandStoreHost;
use crate::testing::recording_host::{Call, ParkedPaste, RecordingHost};

/// The call that makes a handle onto `value` as a server's response.
pub(super) fn server(value: &serde_json::Value) -> String {
    format!("(server-json {:?})", value.to_string())
}

/// A wire `TextEdit` replacing `character..character + 1` of line 0.
fn wire_edit(character: usize, new_text: &str) -> serde_json::Value {
    json!({
        "range": {
            "start": {"line": 0, "character": character},
            "end": {"line": 0, "character": character + 1},
        },
        "newText": new_text,
    })
}

/// What the host is given of [`wire_edit`].
fn wire_text_edit(character: usize, new_text: &str) -> WireTextEdit {
    WireTextEdit {
        range: ExclusiveRange::new(
            WirePos { line: 0, character },
            WirePos {
                line: 0,
                character: character + 1,
            },
        ),
        new_text: new_text.to_owned(),
        encoding: PositionEncoding::Utf16,
    }
}

#[test]
fn apply_text_edits_gives_the_host_each_edit_with_the_encoding_of_its_server() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        &format!(
            "(apply-text-edits! (open-pane) (list {} {}))",
            server(&wire_edit(0, "a")),
            server(&wire_edit(3, "b"))
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::ApplyTextEdits {
            target: editor.pane().into(),
            edits: vec![wire_text_edit(0, "a"), wire_text_edit(3, "b")],
            expect_generation: None,
        }]
    );
}

#[test]
fn apply_text_edits_refuses_an_edit_that_is_no_server_handle_or_has_no_text() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(apply-text-edits! (open-pane) (list 5))"
        ),
        "edits: expected a JSON handle 5"
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(import (hume text)) (apply-text-edits! (open-pane) (list (json-parse \"{}\")))"
        ),
        "edits: not a value from an LSP server response: no encoding to decode a wire \
         position with"
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!(
                "(apply-text-edits! (open-pane) (list {}))",
                server(&json!({"newText": "x"}))
            )
        ),
        "edits: text edit handle has no 'range' field"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn each_edit_call_passes_no_generation_unless_given_one_and_checks_it_is_of_the_buffer() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let generation = editor.buffers[0].text.generation();
    let workspace = server(&json!({"changes": {}}));
    for call in [
        "(apply-text-edits! (open-pane) '()".to_owned(),
        format!("(apply-workspace-edit! (open-pane) {workspace}"),
        "(edit-text! (open-pane) '()".to_owned(),
    ] {
        run_on(&mut host, &mut editor, &format!("{call})"));
        run_on(
            &mut host,
            &mut editor,
            &format!("{call} #:expect-generation (buffer-generation (open-pane)))"),
        );
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("{call} #:expect-generation 5)")
            ),
            "#:expect-generation: expected a buffer generation 5",
            "{call}"
        );
    }
    let supplied: Vec<Option<u64>> = editor
        .calls
        .iter()
        .map(|call| match call {
            Call::ApplyTextEdits {
                expect_generation, ..
            }
            | Call::ApplyWorkspaceEdit {
                expect_generation, ..
            }
            | Call::EditText {
                expect_generation, ..
            } => *expect_generation,
            other => panic!("{other:?} is no edit"),
        })
        .collect();
    assert_eq!(
        supplied,
        [
            None,
            Some(generation),
            None,
            Some(generation),
            None,
            Some(generation)
        ]
    );
}

#[test]
fn a_generation_of_another_buffer_is_refused_where_the_keyword_is_named() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let other = editor.open_buffer_named("other");
    editor.open_pane(other);
    let workspace = server(&json!({}));
    for call in [
        "(apply-text-edits! (open-pane) '()".to_owned(),
        format!("(apply-workspace-edit! (open-pane) {workspace}"),
        "(edit-text! (open-pane) '()".to_owned(),
    ] {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("{call} #:expect-generation (buffer-generation (list-ref (panes) 1)))")
            ),
            "#:expect-generation: a generation of another buffer",
            "{call}"
        );
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn the_keywords_an_edit_call_does_not_declare_are_refused_by_the_binder() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let workspace = server(&json!({}));
    for source in [
        "(apply-text-edits! (open-pane) '() #:nope 1)".to_owned(),
        format!("(apply-workspace-edit! (open-pane) {workspace} #:nope 1)"),
        "(edit-text! (open-pane) '() #:nope 1)".to_owned(),
    ] {
        assert!(
            refusal_on(&mut host, &mut editor, &source).contains("unknown keyword"),
            "{source}"
        );
    }
}

#[test]
fn apply_workspace_edit_gives_the_host_the_edit_and_its_encoding_and_answers_the_count() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.buffers_modified = 2;
    let edit = json!({"changes": {"file:///a": [wire_edit(0, "a")]}});
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(= (apply-workspace-edit! (open-pane) {}) 2)",
            server(&edit)
        ),
    );
    assert_eq!(
        editor.calls,
        [Call::ApplyWorkspaceEdit {
            target: editor.pane().into(),
            edit,
            encoding: PositionEncoding::Utf16,
            expect_generation: None,
        }]
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(import (hume text)) (apply-workspace-edit! (open-pane) (json-parse \"{}\"))"
        ),
        "wsedit: not a value from an LSP server response: no encoding to decode a wire \
         position with"
    );
}

#[test]
fn edit_text_gives_the_host_char_ranges_and_text() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        r#"(edit-text! (open-pane)
             (list (hashmap (make-default-comparator) 'start-char 0 'end-char 2 'text "ab")
                   (hashmap (make-default-comparator) 'text "" 'end-char 7 'start-char 5)))"#,
    );
    assert_eq!(
        editor.calls,
        [Call::EditText {
            target: editor.pane().into(),
            edits: vec![
                CharTextEdit {
                    start: 0,
                    end: 2,
                    text: "ab".to_owned(),
                },
                CharTextEdit {
                    start: 5,
                    end: 7,
                    text: String::new(),
                },
            ],
            expect_generation: None,
        }]
    );
}

#[test]
fn edit_text_refuses_an_entry_with_an_unknown_key_or_a_field_that_is_not_what_it_is() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (entry, text) in [
        (
            "'start-char 0 'end-char 1 'text \"x\" 'bogus 1",
            "edits 0: unknown key 'bogus, expected one of 'start-char 'end-char 'text",
        ),
        ("'start-char 0 'text \"x\"", "edits 0: missing 'end-char"),
        (
            "'start-char -1 'end-char 1 'text \"x\"",
            "edits 0 'start-char: expected a non-negative exact integer -1",
        ),
        (
            "'start-char 0 'end-char 1 'text 5",
            "edits 0 'text: expected a string 5",
        ),
    ] {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!(
                    "(edit-text! (open-pane) (list (hashmap (make-default-comparator) {entry})))"
                )
            ),
            text
        );
    }
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(edit-text! (open-pane) 5)"),
        "edits: expected a proper list 5"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn goto_location_takes_a_path_a_pane_or_a_server_location() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let path = AbsolutePath::rooted("/work/lib.rs");
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(equal? (goto-location! (open-pane)
                         (hashmap (make-default-comparator)
                                  'target {} 'line 2 'char-col 3))
                       (open-pane))"#,
            script_path_literal(&path)
        ),
    );
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(equal? (goto-location! (open-pane)
                         (hashmap (make-default-comparator)
                                  'target {} 'line 2 'grapheme-col 3))
                       (open-pane))"#,
            script_path_literal(&path)
        ),
    );
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? (goto-location! (open-pane)
                     (hashmap (make-default-comparator)
                              'target (open-pane) 'char-offset 4))
                   (open-pane))"#,
    );
    let location = json!({
        "uri": "file:///work/lib.rs",
        "range": {
            "start": {"line": 1, "character": 2},
            "end": {"line": 1, "character": 3},
        },
    });
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(equal? (goto-location! (open-pane) {}) (open-pane))",
            server(&location)
        ),
    );
    let pane = editor.pane();
    assert_eq!(
        editor.calls,
        [
            Call::GotoLocationPath {
                pane,
                path: path.clone(),
                line: 2,
                col: TargetCol::Char(CharCol::new(3)),
            },
            Call::GotoLocationPath {
                pane,
                path,
                line: 2,
                col: TargetCol::Grapheme(GraphemeCol::new(3)),
            },
            Call::GotoLocationBuffer {
                pane,
                target: pane.buffer(),
                char_offset: 4,
            },
            Call::GotoLocationValue {
                pane,
                loc: location,
                encoding: PositionEncoding::Utf16,
            },
        ]
    );
}

#[test]
fn goto_location_answers_false_where_the_place_is_gone() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.place_gone = true;
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(eq? (goto-location! (open-pane) {}) #f)",
            server(&json!({"uri": "file:///gone"}))
        ),
    );
}

#[test]
fn goto_location_refuses_a_target_of_the_other_shape_and_a_value_that_is_no_location() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (loc, text) in [
        (
            "(hashmap (make-default-comparator) 'target (open-pane) 'char-offset 0 'line 1)",
            "a buffer target takes 'char-offset, not 'line",
        ),
        (
            "(hashmap (make-default-comparator) 'target (open-pane) 'char-offset 0 'char-col 1)",
            "a buffer target takes 'char-offset, not 'char-col",
        ),
        (
            "(hashmap (make-default-comparator) 'target (open-pane) 'char-offset 0 'grapheme-col 1)",
            "a buffer target takes 'char-offset, not 'grapheme-col",
        ),
        (
            "(hashmap (make-default-comparator) 'target \"a\" 'line 0 'char-col 0 'char-offset 1)",
            "a path target takes 'line and 'grapheme-col or 'char-col, not 'char-offset",
        ),
        (
            "(hashmap (make-default-comparator) 'target \"a\" 'line 0 'char-col 0 'grapheme-col 0)",
            "a path target takes one of 'grapheme-col and 'char-col",
        ),
        (
            "(hashmap (make-default-comparator) 'target \"file:///x\" 'line 0 'char-col 0)",
            "target must be a buffer, a pane or a path, not the URI file:///x",
        ),
        (
            "(hashmap (make-default-comparator) 'target \"a\" 'line 0)",
            "a path target takes one of 'grapheme-col and 'char-col",
        ),
        (
            "(hashmap (make-default-comparator) 'target 5 'line 0 'char-col 0)",
            "target: expected a string 5",
        ),
    ] {
        assert_eq!(
            refusal_on(
                &mut host,
                &mut editor,
                &format!("(goto-location! (open-pane) {loc})")
            ),
            text
        );
    }
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(goto-location! (open-pane) 5)"),
        "loc: expected a Location handle from a server response or a hashmap with the keys \
         'target 'line 'grapheme-col, 'target 'line 'char-col or 'target 'char-offset 5"
    );
    assert!(editor.calls.is_empty());
}

/// A URI opened as a path would be an empty buffer named after it, so a
/// target with a URI scheme is refused before the host is asked. A drive
/// letter and a colon past the first path segment are no scheme.
#[test]
fn goto_location_refuses_a_target_with_a_uri_scheme_and_takes_a_path_that_holds_a_colon() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let goto = |target: &str| {
        format!(
            "(goto-location! (open-pane) (hashmap (make-default-comparator) 'target {target:?} \
             'line 0 'char-col 0))"
        )
    };
    for uri in [
        "FILE:///tmp/a.txt",
        "jdt://contents/a.class",
        "deno:/https/x.ts",
        "Foo+bar.baz-1:x",
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &goto(uri)),
            format!("target must be a buffer, a pane or a path, not the URI {uri}")
        );
    }
    assert!(editor.calls.is_empty());
    let paths = [
        r"C:\tmp\a.txt",
        "c:/tmp/a.txt",
        "./foo:bar/a.txt",
        "/tmp/a:b.txt",
    ];
    for path in paths {
        run_on(&mut host, &mut editor, &goto(path));
    }
    assert_eq!(editor.calls.len(), paths.len(), "{:?}", editor.calls);
    for call in &editor.calls {
        assert!(
            matches!(
                call,
                Call::GotoLocationPath {
                    line: 0,
                    col: TargetCol::Char(_),
                    ..
                }
            ),
            "{call:?}"
        );
    }
}

/// A location a script built from JSON names no server, so there is no
/// encoding to read its positions in.
#[test]
fn goto_location_refuses_a_json_handle_no_server_gave() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let location = json!({
        "uri": "file:///a.rs",
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}},
    });
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!(
                "(goto-location! (open-pane) (json-parse {:?}))",
                location.to_string()
            )
        ),
        "loc: not a value from an LSP server response: no encoding to decode a wire position with"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn goto_location_takes_the_hashmap_arm_only_for_a_hashmap_that_holds_target() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let text = refusal_on(
        &mut host,
        &mut editor,
        "(goto-location! (open-pane) (hashmap (make-default-comparator) 'line 0 'char-col 0))",
    );
    assert!(
        text.starts_with(
            "loc: expected a Location handle from a server response or a hashmap with the \
             keys 'target 'line 'grapheme-col, 'target 'line 'char-col or 'target 'char-offset"
        ),
        "got: {text}"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn goto_revision_gives_the_host_the_revision() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(&mut host, &mut editor, "(goto-revision! (open-pane) 3)");
    assert_eq!(
        editor.calls,
        [Call::GotoRevision {
            pane: editor.pane(),
            revision: 3,
        }]
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(goto-revision! (open-pane) -1)"),
        "revision: expected a non-negative exact integer -1"
    );
}

#[test]
fn insert_key_gives_the_host_the_one_chord_of_its_spec_to_the_focused_pane() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let scratch = editor.first_buffer();
    editor.open_pane(scratch);
    run_on(
        &mut host,
        &mut editor,
        r#"(insert-key! (open-pane) "ctrl-x")"#,
    );
    assert_eq!(
        editor.calls,
        [Call::InsertKey {
            pane: editor.pane(),
            key: crate::CanonicalKey::new(KeyCode::Char('x'), Modifiers::CONTROL),
        }]
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, r#"(insert-key! (open-pane) "g h")"#),
        "key: key spec 'g h' must name exactly one key, not a sequence"
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(insert-key! (cadr (panes)) "x")"#
        ),
        "the pane is not focused"
    );
}

#[test]
fn paste_text_gives_the_host_one_string_or_each_string_of_a_list() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        r#"(paste-text! (open-pane) "a") (paste-text! (open-pane) (list "b" "c"))"#,
    );
    let pane = editor.pane();
    assert_eq!(
        editor.calls,
        [
            Call::PasteText {
                pane,
                values: vec!["a".to_owned()],
            },
            Call::ApplyPaste(vec![None]),
            Call::PasteText {
                pane,
                values: vec!["b".to_owned(), "c".to_owned()],
            },
            Call::ApplyPaste(vec![None, None]),
        ]
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(paste-text! (open-pane) 5)"),
        "text: expected a string or a list of strings 5"
    );
}

/// `source` run as `init.scm`'s code, which may register hooks.
fn init_on(host: &mut SchemeHost, editor: &mut RecordingHost, source: &str) {
    host.eval("test", source, 1000, editor)
        .outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
}

/// The answers the paste of the last call landed with.
fn answers(editor: &RecordingHost) -> Vec<Option<String>> {
    match editor.calls.last() {
        Some(Call::ApplyPaste(answers)) => answers.clone(),
        other => panic!("the last call is {other:?}, not a landed paste"),
    }
}

#[test]
fn each_handler_is_given_the_text_the_one_before_it_answered_and_false_passes_the_text_on() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    init_on(
        &mut host,
        &mut editor,
        r#"(register-hook! 'on-lsp-notification
             (lambda (pane text replaced) (if (equal? text "a") "b" #f)))
           (register-hook! 'on-lsp-notification
             (lambda (pane text replaced) (if (equal? text "b") "b!" #f)))"#,
    );
    run_on(
        &mut host,
        &mut editor,
        r#"(paste-text! (open-pane) (list "a" "c"))"#,
    );
    assert_eq!(answers(&editor), [Some("b!".to_owned()), None]);
}

#[test]
fn a_handler_is_given_the_pane_the_text_and_the_text_it_replaces() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let pane = editor.pane();
    editor.commands = CommandStoreHost::with_natives(&["paste-native"]);
    editor.pasting.insert(
        "paste-native".to_owned(),
        ParkedPaste {
            pane,
            requests: vec![
                ("x".to_owned(), Some("R".to_owned())),
                ("y".to_owned(), None),
            ],
        },
    );
    init_on(
        &mut host,
        &mut editor,
        r#"(register-hook! 'on-lsp-notification
             (lambda (pane text replaced)
               (and (equal? pane (open-pane)) replaced (string-append text "<" replaced))))"#,
    );
    run_on(
        &mut host,
        &mut editor,
        r#"(call! "paste-native" (open-pane))"#,
    );
    assert_eq!(answers(&editor), [Some("x<R".to_owned()), None]);
}

#[test]
fn a_raising_handler_is_reported_and_counts_as_false() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let handlers = r#"(register-hook! 'on-lsp-notification
             (lambda (pane text replaced) (error "boom" 1)))
           (register-hook! 'on-lsp-notification
             (lambda (pane text replaced) (string-append text "!")))"#;
    init_on(&mut host, &mut editor, handlers);
    run_on(&mut host, &mut editor, r#"(paste-text! (open-pane) "a")"#);
    assert_eq!(answers(&editor), [Some("a!".to_owned())]);
    let raising = handlers
        .lines()
        .nth(1)
        .expect("the handlers have a second line");
    let column = raising.find("(error").expect("the line raises") + 1;
    assert_eq!(
        errors(&mut host),
        [format!(
            "on-paste handler from user: boom 1\ntest:2:{column}\n{raising}"
        )]
    );
}

#[test]
fn a_handler_that_writes_is_refused_and_reported_and_counts_as_false_but_a_write_after_is_accepted()
{
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let handler = r#"(register-hook! 'on-lsp-notification
             (lambda (pane text replaced)
               (set-option! "from-handler" 1)
               "changed"))"#;
    init_on(&mut host, &mut editor, handler);
    run_on(&mut host, &mut editor, r#"(paste-text! (open-pane) "a")"#);
    assert_eq!(answers(&editor), [None]);
    let writing = handler
        .lines()
        .nth(2)
        .expect("the handler has a third line");
    let column = writing.find("(set-option!").expect("the line writes") + 1;
    assert_eq!(
        errors(&mut host),
        [format!(
            "on-paste handler from user: the editor cannot be changed while an on-paste \
             handler runs\ntest:3:{column}\n{writing}"
        )]
    );
    assert!(
        !editor
            .calls
            .iter()
            .any(|call| matches!(call, Call::SetGlobalOption { .. }))
    );
    run_on(&mut host, &mut editor, r#"(set-option! "after" 2)"#);
    assert_eq!(
        editor.calls.last(),
        Some(&Call::SetGlobalOption {
            key: "after".to_owned(),
            value: OptionInput::Value(OptionValue::Int(2)),
            origin: ConfigOrigin::User,
        })
    );
}

#[test]
fn a_handler_that_answers_neither_text_nor_false_is_reported_with_the_answer_as_written() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    init_on(
        &mut host,
        &mut editor,
        "(register-hook! 'on-lsp-notification (lambda (pane text replaced) 5))
         (register-hook! 'on-lsp-notification (lambda (pane text replaced) 'sym))",
    );
    run_on(&mut host, &mut editor, r#"(paste-text! (open-pane) "a")"#);
    assert_eq!(answers(&editor), [None]);
    assert_eq!(
        errors(&mut host),
        [
            "on-paste handler from user: returned 5, not a string or #f",
            "on-paste handler from user: returned sym, not a string or #f",
        ]
    );
}

#[test]
fn a_plugin_entry_declared_on_the_paste_event_activates_before_the_plan_is_read() {
    let (mut host, _dir) = plugin_host(&[(
        "acme/paster/plugin.scm",
        "(register-hook! 'on-lsp-notification (lambda (pane text replaced) (string-append text \"+\")))",
    )]);
    let mut editor = RecordingHost::new();
    init_on(
        &mut host,
        &mut editor,
        r#"(declare-plugin! "acme/paster" #:events '(on-lsp-notification))"#,
    );
    run_on(&mut host, &mut editor, r#"(paste-text! (open-pane) "a")"#);
    assert_eq!(answers(&editor), [Some("a+".to_owned())]);
}

#[test]
fn a_native_command_that_parks_a_paste_has_it_finished_before_call_returns_and_one_that_parks_none_asks_no_handler()
 {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let pane = editor.pane();
    editor.commands = CommandStoreHost::with_natives(&["paste-native", "plain-native"]);
    editor.pasting.insert(
        "paste-native".to_owned(),
        ParkedPaste {
            pane,
            requests: vec![("t".to_owned(), None)],
        },
    );
    init_on(
        &mut host,
        &mut editor,
        r#"(define asked 0)
           (register-hook! 'on-lsp-notification
             (lambda (pane text replaced) (set! asked (+ asked 1)) (string-append text "?")))"#,
    );
    holds_on(
        &mut host,
        &mut editor,
        r#"(eq? (call! "plain-native" (open-pane)) #t)"#,
    );
    assert!(editor.calls.is_empty());
    holds_on(&mut host, &mut editor, "(= asked 0)");
    holds_on(
        &mut host,
        &mut editor,
        r#"(eq? (call! "paste-native" (open-pane)) #t)"#,
    );
    assert_eq!(answers(&editor), [Some("t?".to_owned())]);
    holds_on(&mut host, &mut editor, "(= asked 1)");
}
