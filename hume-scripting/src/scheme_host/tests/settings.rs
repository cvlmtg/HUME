use hume_core::StatuslineSections;
use hume_core::{ConfigOrigin, OptionInput, OptionType, OptionValue, ScopeStyleInput};

use super::editor::editor_host;
use super::*;
use crate::testing::recording_host::{Call, RecordingHost};

const OTHER_COMPARATOR: &str = "(make-comparator (lambda (x) #t) equal? #f (lambda (x) 0))";

/// The `set_global_option` calls the host received, as key and value.
fn set_options(editor: &RecordingHost) -> Vec<(&str, &OptionInput)> {
    editor
        .calls
        .iter()
        .filter_map(|call| match call {
            Call::SetGlobalOption { key, value, .. } => Some((key.as_str(), value)),
            _ => None,
        })
        .collect()
}

fn sections(left: &[&str], center: &[&str], right: &[&str]) -> OptionInput {
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    OptionInput::Value(OptionValue::Sections(StatuslineSections {
        left: names(left),
        center: names(center),
        right: names(right),
    }))
}

#[test]
fn set_option_reaches_the_host_with_each_kind_of_value_as_the_users_origin() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        r#"(set-option! "a" #t)
           (set-option! "b" 4)
           (set-option! "c" "text")
           (set-option! "d" (list "x" "y"))
           (set-option! "e" '())"#,
    );
    let word = |text: &str| text.to_owned();
    assert_eq!(
        editor.calls,
        [
            ("a", OptionValue::Bool(true)),
            ("b", OptionValue::Int(4)),
            ("c", OptionValue::Str(word("text"))),
            ("d", OptionValue::List(vec![word("x"), word("y")])),
            ("e", OptionValue::List(vec![])),
        ]
        .map(|(key, value)| Call::SetGlobalOption {
            key: word(key),
            value: OptionInput::Value(value),
            origin: ConfigOrigin::User,
        })
    );
}

#[test]
fn the_statusline_takes_a_hashmap_of_any_comparator_and_the_host_gets_the_same_sections() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for comparator in ["(make-default-comparator)", OTHER_COMPARATOR] {
        run_on(
            &mut host,
            &mut editor,
            &format!(
                r#"(set-option! "statusline"
                     (hashmap {comparator} 'left (list "mode") 'center '() 'right (list "pos" "sel")))"#
            ),
        );
    }
    let expected = sections(&["mode"], &[], &["pos", "sel"]);
    assert_eq!(
        set_options(&editor),
        [("statusline", &expected), ("statusline", &expected)]
    );
}

#[test]
fn a_statusline_value_that_does_not_decode_reaches_the_host_as_unreadable() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let c = "(make-default-comparator)";
    for source in [
        format!(r#"(set-option! "statusline" (hashmap {c} 'left (list "a") 'right '()))"#),
        format!(
            r#"(set-option! "statusline" (hashmap {c} "left" (list "a") 'center '() 'right '()))"#
        ),
        format!(r#"(set-option! "statusline" (hashmap {c} 'top '()))"#),
        format!(
            r#"(set-option! "statusline" (hashmap {c} 'left (list 'a) 'center '() 'right '()))"#
        ),
    ] {
        run_on(&mut host, &mut editor, &source);
    }
    let unreadable = |error: &str| OptionInput::Unreadable {
        ty: OptionType::Sections,
        error: error.to_owned(),
    };
    assert_eq!(
        set_options(&editor)
            .into_iter()
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>(),
        [
            unreadable("sections: missing 'center"),
            unreadable(r#"sections: hashmap key must be a symbol "left""#),
            unreadable("sections: unknown key 'top, expected one of 'left 'center 'right"),
            unreadable("sections 'left: expected a string, got the symbol 'a"),
        ]
    );
}

#[test]
fn a_value_of_no_option_type_reaches_the_host_as_foreign() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        r#"(import (srfi 146))
           (set-option! "a" 'soft)
           (set-option! "b" (mapping (make-default-comparator) 'left 1))
           (set-option! "c" 1.5)"#,
    );
    let values: Vec<OptionInput> = set_options(&editor)
        .into_iter()
        .map(|(_, value)| value.clone())
        .collect();
    assert_eq!(
        values[0],
        OptionInput::Foreign("the symbol 'soft".to_owned())
    );
    let OptionInput::Foreign(mapping) = &values[1] else {
        panic!("a (srfi 146) mapping is no hashmap: {:?}", values[1]);
    };
    assert!(mapping.starts_with("#<"), "{mapping}");
    assert_eq!(values[2], OptionInput::Foreign("1.5".to_owned()));
}

#[test]
fn a_list_option_that_does_not_decode_reaches_the_host_as_unreadable() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        r#"(set-option! "shell" (list "a" 'b))
           (set-option! "shell" (cons "a" "b"))"#,
    );
    let unreadable = |error: &str| OptionInput::Unreadable {
        ty: OptionType::List,
        error: error.to_owned(),
    };
    assert_eq!(
        set_options(&editor),
        [
            (
                "shell",
                &unreadable("list item: expected a string, got the symbol 'b")
            ),
            (
                "shell",
                &unreadable(r#"list item: expected a proper list ("a" . "b")"#)
            ),
        ]
    );
}

#[test]
fn set_option_refuses_a_key_that_is_no_string() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(set-option! 5 4)"),
        "key: expected a string 5"
    );
    assert!(editor.calls.is_empty());
}

#[test]
fn get_option_returns_the_value_a_setting_converts_to() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.options.extend([
        ("flag".to_owned(), OptionValue::Bool(true)),
        ("width".to_owned(), OptionValue::Int(4)),
        ("name".to_owned(), OptionValue::Str("sand".to_owned())),
        (
            "shell".to_owned(),
            OptionValue::List(vec!["sh".to_owned(), "-c".to_owned()]),
        ),
        (
            "statusline".to_owned(),
            OptionValue::Sections(StatuslineSections {
                left: vec!["mode".to_owned()],
                center: vec![],
                right: vec!["pos".to_owned()],
            }),
        ),
    ]);
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (eq? (get-option "flag") #t)
                (= (get-option "width") 4)
                (equal? (get-option "name") "sand")
                (equal? (get-option "shell") '("sh" "-c"))
                (let ((sections (get-option "statusline")))
                  (and (equal? (hashmap-ref sections 'left) '("mode"))
                       (null? (hashmap-ref sections 'center))
                       (equal? (hashmap-ref sections 'right) '("pos")))))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, r#"(get-option "nope")"#),
        "unknown option 'nope'"
    );
}

#[test]
fn set_buffer_option_and_get_buffer_option_reach_the_host_with_the_panes_buffer() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let buffer = editor.pane().buffer();
    editor
        .buffer_options
        .insert((buffer, "indent-width".to_owned()), OptionValue::Int(2));
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane)))
             (set-buffer-option! p "indent-width" 8)
             (= (get-buffer-option p "indent-width") 2))"#,
    );
    assert_eq!(
        editor.calls,
        [Call::SetBufferOption {
            key: "indent-width".to_owned(),
            value: OptionInput::Value(OptionValue::Int(8)),
            buffer,
            origin: ConfigOrigin::User,
        }]
    );
}

#[test]
fn a_language_written_to_a_buffer_is_queued_and_read_back_in_the_same_run() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let buffer = editor.pane().buffer();
    let ran = run_session_on(
        &mut host,
        &mut editor,
        r#"(let ((p (open-pane)))
             (set-buffer-option! p "language" "rust")
             (get-buffer-option p "language"))"#,
    );
    let value = ran.outcome.expect("the run returns");
    assert_eq!(
        read_rooted(&host, &value, text_or_false).as_deref(),
        Some("rust")
    );
    let [
        Effect::SetBufferLanguage {
            buffer: written,
            language,
            origin,
        },
    ] = ran.effects.as_slice()
    else {
        panic!("one language effect: {:?}", ran.effects);
    };
    assert_eq!(
        (*written, language.as_deref(), *origin),
        (buffer, Some("rust"), ConfigOrigin::User)
    );
}

#[test]
fn set_scope_styles_reaches_the_host_with_every_key_of_an_entry() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for comparator in ["(make-default-comparator)", OTHER_COMPARATOR] {
        run_on(
            &mut host,
            &mut editor,
            &format!(
                r#"(set-scope-styles!
                    (list (hashmap {comparator} 'scope "keyword" 'fg "red" 'bg "black"
                                   'underline (hashmap {comparator} 'style 'curl 'color "blue")
                                   'modifiers '(bold italic))
                          (hashmap {comparator} 'scope "comment")))"#
            ),
        );
    }
    let styles = vec![
        ScopeStyleInput {
            scope: "keyword".to_owned(),
            fg: Some("red".to_owned()),
            bg: Some("black".to_owned()),
            underline_color: Some("blue".to_owned()),
            underline_style: Some("curl".to_owned()),
            modifiers: vec!["bold".to_owned(), "italic".to_owned()],
        },
        ScopeStyleInput {
            scope: "comment".to_owned(),
            ..ScopeStyleInput::default()
        },
    ];
    let call = |styles| Call::SetScopeStyles {
        styles,
        origin: ConfigOrigin::User,
    };
    assert_eq!(editor.calls, [call(styles.clone()), call(styles)]);
}

#[test]
fn set_scope_styles_refuses_a_bad_entry_whole_with_the_place_of_the_fault() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let c = "(make-default-comparator)";
    for (source, text) in [
        (
            format!("(set-scope-styles! (list (hashmap {c} 'fg \"red\")))"),
            "styles 0: missing 'scope",
        ),
        (
            format!(
                "(set-scope-styles! (list (hashmap {c} 'scope \"a\") (hashmap {c} 'scope \"b\" 'color \"red\")))"
            ),
            "styles 1: unknown key 'color, expected one of 'scope 'fg 'bg 'underline 'modifiers",
        ),
        (
            format!("(set-scope-styles! (list (hashmap {c} 'scope \"\")))"),
            "styles 0 'scope: must not be empty",
        ),
        (
            format!(
                "(set-scope-styles! (list (hashmap {c} 'scope \"a\") (hashmap {c} 'scope \"a\")))"
            ),
            "styles: scope 'a' appears twice",
        ),
        (
            format!("(set-scope-styles! (list (hashmap {c} 'scope \"a\" 'fg 5)))"),
            "styles 0 'fg: expected a string 5",
        ),
        (
            format!("(set-scope-styles! (list (hashmap {c} 'scope \"a\" 'modifiers '(\"bold\"))))"),
            "styles 0 'modifiers: expected a symbol \"bold\"",
        ),
        (
            format!(
                "(set-scope-styles! (list (hashmap {c} 'scope \"a\" 'underline (hashmap {c} 'style \"curl\"))))"
            ),
            "styles 0 'underline 'style: expected a symbol \"curl\"",
        ),
        (
            "(set-scope-styles! 5)".to_owned(),
            "styles: expected a proper list 5",
        ),
        (
            "(set-scope-styles! (list 5))".to_owned(),
            "styles 0: expected a hashmap with keys from 'scope 'fg 'bg 'underline 'modifiers 5",
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &source),
            text,
            "{source}"
        );
    }
    assert!(editor.calls.is_empty());
}

/// A write ranks by the code that makes it: a plugin body's is the
/// plugin's, whatever session runs the body.
#[test]
fn option_and_scope_style_writes_of_a_plugin_body_carry_the_plugins_origin() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    host.attribution.push_body(entry());
    run_on(
        &mut host,
        &mut editor,
        r#"(set-option! "a" 1)
           (set-buffer-option! (open-pane) "indent-width" 8)
           (set-scope-styles! (list (hashmap (make-default-comparator) 'scope "comment")))"#,
    );
    let origins: Vec<ConfigOrigin> = editor
        .calls
        .iter()
        .map(|call| match call {
            Call::SetGlobalOption { origin, .. }
            | Call::SetBufferOption { origin, .. }
            | Call::SetScopeStyles { origin, .. } => *origin,
            other => panic!("{other:?} is no write of the three"),
        })
        .collect();
    assert_eq!(origins, [ConfigOrigin::Plugin; 3]);
}
