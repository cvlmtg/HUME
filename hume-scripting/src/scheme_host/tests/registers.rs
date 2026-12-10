use super::editor::editor_host;
use super::*;
use crate::testing::recording_host::{Call, RecordingHost};

#[test]
fn read_register_returns_the_contents_as_a_list_and_false_for_an_empty_register() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor
        .registers
        .insert('k', vec!["one".to_owned(), "two".to_owned()]);
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (equal? (read-register "k") '("one" "two"))
                (eq? (read-register "3") #f))"#,
    );
    assert_eq!(
        *editor.reads.borrow(),
        [Call::ReadRegister('k'), Call::ReadRegister('3')]
    );
}

#[test]
fn write_register_hands_the_strings_to_the_host() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        r#"(write-register! "k" (list "a" "b"))"#,
    );
    assert_eq!(
        editor.calls,
        [Call::WriteRegister(
            'k',
            vec!["a".to_owned(), "b".to_owned()]
        )]
    );
}

#[test]
fn read_register_and_write_register_refuse_a_name_no_register_has() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (call, text) in [
        (
            r#"(read-register "z")"#,
            "invalid register 'z'; valid: 0-9, k, c, b",
        ),
        (
            r#"(write-register! "ab" (list "a"))"#,
            r#"expected a single-character register name, got "ab""#,
        ),
        (
            r#"(write-register! "k" (list 5))"#,
            "values: expected a string 5",
        ),
        (
            r#"(write-register! "k" "a")"#,
            r#"values: expected a proper list "a""#,
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), text, "{call}");
    }
    assert!(editor.calls.is_empty());
}

#[test]
fn register_name_is_true_for_the_names_read_register_takes() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for name in ["0", "5", "9", "k", "c", "b"] {
        holds_on(
            &mut host,
            &mut editor,
            &format!("(eq? (register-name? {name:?}) #t)"),
        );
    }
    for name in ["a", "z", "kk", "", "10", " "] {
        holds_on(
            &mut host,
            &mut editor,
            &format!("(eq? (register-name? {name:?}) #f)"),
        );
    }
}
