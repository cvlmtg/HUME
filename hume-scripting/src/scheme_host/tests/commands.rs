use super::editor::editor_host;
use super::*;
use crate::testing::null_host::CommandStoreHost;

/// Formals of a command's procedure, and how many leading arguments the
/// editor passes a lambda of them: all three to one with a rest parameter,
/// an optional fourth included.
const SHAPES: &[(&str, usize)] = &[
    ("()", 0),
    ("(p)", 1),
    ("(p c)", 2),
    ("(p c e)", 3),
    ("(p . r)", 3),
    ("r", 3),
    ("(p c e . choice)", 3),
];

/// `source` run as init code on `store`.
fn define(host: &mut SchemeHost, store: &mut CommandStoreHost, source: &str) {
    host.eval("test", source, 1000, store)
        .outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
}

/// The first line of the report `source` ends in, run as init code.
fn refused(host: &mut SchemeHost, store: &mut CommandStoreHost, source: &str) -> String {
    let Halted::Error(report) = host
        .eval("test", source, 1000, store)
        .outcome
        .expect_err("the source is refused")
    else {
        panic!("{source} ends in an error");
    };
    report
        .lines()
        .next()
        .expect("a report has a line")
        .to_owned()
}

/// What `define-command!` registered, one `(name, leading params)` for each
/// command.
fn mappable_shapes(store: &CommandStoreHost) -> Vec<(&str, usize)> {
    store
        .registered
        .iter()
        .map(|def| (def.name.as_str(), def.body.params.count()))
        .collect()
}

fn typed_shapes(store: &CommandStoreHost) -> Vec<(&str, usize)> {
    store
        .registered_typed
        .iter()
        .map(|def| (def.names.name.as_str(), def.body.params.count()))
        .collect()
}

#[test]
fn a_command_procedure_registers_the_shape_of_its_formals() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    for (index, (formals, _)) in SHAPES.iter().enumerate() {
        define(
            &mut host,
            &mut store,
            &format!(
                r#"(define-command! "m{index}" "doc" (lambda {formals} 1))
                   (define-typed-command! "t{index}" "doc" (lambda {formals} 1))"#
            ),
        );
    }
    let expected = |prefix: &str| -> Vec<(String, usize)> {
        SHAPES
            .iter()
            .enumerate()
            .map(|(index, &(_, params))| (format!("{prefix}{index}"), params))
            .collect()
    };
    let owned = |shapes: Vec<(&str, usize)>| -> Vec<(String, usize)> {
        shapes
            .into_iter()
            .map(|(name, params)| (name.to_owned(), params))
            .collect()
    };
    assert_eq!(owned(mappable_shapes(&store)), expected("m"));
    assert_eq!(owned(typed_shapes(&store)), expected("t"));
}

#[test]
fn a_procedure_of_two_clauses_is_passed_what_its_shortest_one_takes() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "m" "doc" (case-lambda ((p) 1) ((p c) 2)))
           (define-typed-command! "t" "doc" (case-lambda ((p) 1) ((p c) 2)))"#,
    );
    assert_eq!(mappable_shapes(&store), [("m", 1)]);
    assert_eq!(typed_shapes(&store), [("t", 1)]);
}

#[test]
fn a_procedure_with_an_optional_fourth_argument_is_passed_all_three() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "m" "doc"
             (case-lambda ((p c e) 1) ((p c e choice) 2)))"#,
    );
    assert_eq!(mappable_shapes(&store), [("m", 3)]);
}

#[test]
fn a_value_that_is_no_procedure_is_refused_naming_proc() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    for call in [
        r#"(define-command! "m" "doc" 5)"#,
        r#"(define-typed-command! "t" "doc" 5)"#,
    ] {
        assert_eq!(
            refused(&mut host, &mut store, call),
            "proc: expected a procedure 5"
        );
    }
    assert!(store.registered.is_empty() && store.registered_typed.is_empty());
}

#[test]
fn a_procedure_that_needs_more_than_three_arguments_is_refused_at_definition() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    for (call, text) in [
        (
            r#"(define-command! "m" "doc" (lambda (a b c d) 1))"#,
            "proc: needs 4 arguments, but a command is given at most 3: pane, count, extend",
        ),
        (
            r#"(define-typed-command! "t" "doc" (lambda (a b c d . r) 1))"#,
            "proc: needs 4 arguments, but a typed command is given at most 3: pane, arg, force",
        ),
    ] {
        assert_eq!(refused(&mut host, &mut store, call), text, "{call}");
    }
    assert!(store.registered.is_empty() && store.registered_typed.is_empty());
}

#[test]
fn a_name_and_a_doc_that_are_no_strings_are_refused() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-command! 5 "doc" (lambda () 1))"#
        ),
        "name: expected a string 5"
    );
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-command! "m" 1 (lambda () 1))"#
        ),
        "doc: expected a string 1"
    );
}

#[test]
fn a_name_that_cannot_be_quoted_is_refused_before_the_procedure_is_read() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    for (name, shown) in [(r#"bad\"name"#, r#"bad"name"#), (r"bad\\name", r"bad\name")] {
        for call in ["define-command!", "define-typed-command!"] {
            assert_eq!(
                refused(
                    &mut host,
                    &mut store,
                    &format!(r#"({call} "{name}" "doc" 5)"#)
                ),
                format!("command name '{shown}' must not contain '\"' or '\\'")
            );
        }
    }
    assert!(store.registered.is_empty() && store.registered_typed.is_empty());
}

#[test]
fn the_keywords_default_to_false_and_pass_when_supplied() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "plain" "the doc" (lambda () 1))
           (define-command! "repeats" "d" (lambda () 1) #:repeatable #t)
           (define-command! "inline" "d" (lambda () 1) #:inline-output #t)
           (define-command! "off" "d" (lambda () 1) #:inline-output #f #:repeatable #f)"#,
    );
    let flags: Vec<(&str, &str, bool, bool)> = store
        .registered
        .iter()
        .map(|def| {
            (
                def.name.as_str(),
                def.doc.as_str(),
                def.body.repeatable,
                def.body.inline_output,
            )
        })
        .collect();
    assert_eq!(
        flags,
        [
            ("plain", "the doc", false, false),
            ("repeats", "d", true, false),
            ("inline", "d", false, true),
            ("off", "d", false, false),
        ]
    );
}

#[test]
fn a_typed_command_takes_inline_output_and_the_name_of_its_completer() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-typed-command! "plain" "the doc" (lambda () 1))
           (define-typed-command! "inline" "d" (lambda () 1) #:inline-output #t)
           (define-typed-command! "completes" "d" (lambda (pane arg) 1) #:complete "path")
           (define-typed-command! "no-completer" "d" (lambda (pane arg) 1) #:complete #f)"#,
    );
    let defined: Vec<(&str, &str, bool, Option<&str>)> = store
        .registered_typed
        .iter()
        .map(|def| {
            (
                def.names.name.as_str(),
                def.doc.as_str(),
                def.body.inline_output,
                def.body.completer.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        defined,
        [
            ("plain", "the doc", false, None),
            ("inline", "d", true, None),
            ("completes", "d", false, Some("path")),
            ("no-completer", "d", false, None),
        ]
    );
}

#[test]
fn a_typed_command_takes_the_usage_of_its_argument() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-typed-command! "plain" "d" (lambda (pane arg) 1))
           (define-typed-command! "usage" "d" (lambda (pane arg) 1) #:usage "[<ref>]")
           (define-typed-command! "no-usage" "d" (lambda (pane arg) 1) #:usage #f)"#,
    );
    let defined: Vec<(&str, Option<&str>)> = store
        .registered_typed
        .iter()
        .map(|def| (def.names.name.as_str(), def.body.usage.as_deref()))
        .collect();
    assert_eq!(
        defined,
        [
            ("plain", None),
            ("usage", Some("[<ref>]")),
            ("no-usage", None)
        ]
    );
}

#[test]
fn a_typed_command_takes_its_aliases() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-typed-command! "plain" "d" (lambda () 1))
           (define-typed-command! "greet" "d" (lambda () 1) #:aliases '("g" "gr"))"#,
    );
    let defined: Vec<(&str, Vec<&str>)> = store
        .registered_typed
        .iter()
        .map(|def| {
            (
                def.names.name.as_str(),
                def.names.aliases.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(defined, [("plain", vec![]), ("greet", vec!["g", "gr"])]);
}

#[test]
fn a_keyword_value_of_the_wrong_kind_is_refused() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-command! "m" "d" (lambda () 1) #:repeatable 1)"#
        ),
        "#:repeatable: expected a boolean 1"
    );
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-typed-command! "t" "d" (lambda () 1) #:complete 1)"#
        ),
        "#:complete: expected a string 1"
    );
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-typed-command! "t" "d" (lambda () 1) #:aliases "a")"#
        ),
        "#:aliases: expected a proper list \"a\""
    );
}

#[test]
fn a_command_that_is_repeatable_and_prints_inline_is_refused() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-command! "m" "d" (lambda () 1) #:repeatable #t #:inline-output #t)"#
        ),
        "'#:repeatable #t' and '#:inline-output #t' are mutually exclusive: shell-out \
         commands must not participate in dot-repeat"
    );
    assert!(store.registered.is_empty());
}

#[test]
fn a_keyword_the_command_does_not_declare_is_refused() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    for call in [
        r#"(define-command! "m" "d" (lambda () 1) #:complete "path")"#,
        r#"(define-typed-command! "t" "d" (lambda () 1) #:repeatable #t)"#,
    ] {
        let refusal = refused(&mut host, &mut store, call);
        assert!(refusal.contains("unknown keyword"), "{call}: {refusal}");
    }
    assert!(store.registered.is_empty() && store.registered_typed.is_empty());
}

#[test]
fn the_host_refuses_a_name_that_is_taken() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::with_natives(&["taken"]);
    define(
        &mut host,
        &mut store,
        r#"(define-command! "mine" "d" (lambda () 1))"#,
    );
    for (call, text) in [
        (
            r#"(define-command! "taken" "d" (lambda () 1))"#,
            "'taken' conflicts with a built-in command and cannot be redefined",
        ),
        (
            r#"(define-typed-command! "mine" "d" (lambda () 1))"#,
            "command 'mine' is already defined by 'user'",
        ),
    ] {
        assert_eq!(refused(&mut host, &mut store, call), text, "{call}");
    }
}

#[test]
fn a_script_function_registers_its_doc_and_inline_output_whatever_its_shape() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-function! "my/plain" "the doc" (lambda (a b c d) 1))
           (define-function! "my/inline" "d" (lambda args 1) #:inline-output #t)"#,
    );
    let defined: Vec<(&str, &str, bool)> = store
        .registered_functions
        .iter()
        .map(|def| (def.name.as_str(), def.doc.as_str(), def.body.inline_output))
        .collect();
    assert_eq!(
        defined,
        [("my/plain", "the doc", false), ("my/inline", "d", true)]
    );
    assert!(store.registered.is_empty());
}

#[test]
fn a_script_function_and_a_command_share_one_namespace() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "a-command" "d" (lambda () 1))
           (define-function! "a-function" "d" (lambda () 1))"#,
    );
    for (call, text) in [
        (
            r#"(define-function! "a-command" "d" (lambda () 1))"#,
            "command 'a-command' is already defined by 'user'",
        ),
        (
            r#"(define-command! "a-function" "d" (lambda () 1))"#,
            "script function 'a-function' is already defined by 'user'",
        ),
        (
            r#"(define-function! "my/f" "d" 5)"#,
            "proc: expected a procedure 5",
        ),
    ] {
        assert_eq!(refused(&mut host, &mut store, call), text, "{call}");
    }
}

#[test]
fn a_command_is_owned_by_the_code_that_defines_it() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "by-user" "d" (lambda () 1))
           (define-typed-command! "typed-by-user" "d" (lambda () 1))"#,
    );
    define(
        &mut host,
        &mut store,
        &in_body(
            r#"(define-command! "by-plugin" "d" (lambda () 1))
               (define-typed-command! "typed-by-plugin" "d" (lambda () 1))"#,
        ),
    );
    for (name, owner) in [
        ("by-user", "user"),
        ("typed-by-user", "user"),
        ("by-plugin", "core:test-plugin"),
        ("typed-by-plugin", "core:test-plugin"),
    ] {
        assert_eq!(store.proc(name).owner().to_string(), owner, "{name}");
    }
}

#[test]
fn key_commands_hands_over_each_row_as_a_hashmap() {
    use crate::host::KeyCommand;
    use crate::testing::recording_host::RecordingHost;

    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.key_commands = vec![
        KeyCommand {
            name: "move-left".to_owned(),
            keys: vec!["h".to_owned(), "left".to_owned()],
            doc: "Move left.".to_owned(),
        },
        KeyCommand {
            name: "buffer-goto-alternate".to_owned(),
            keys: Vec::new(),
            doc: "Go to the alternate buffer.".to_owned(),
        },
    ];
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? (map (lambda (row) (list (hashmap-ref row 'name) (hashmap-ref row 'keys)
                                            (hashmap-ref row 'doc)))
                        (key-commands (open-pane)))
                   '(("move-left" ("h" "left") "Move left.")
                     ("buffer-goto-alternate" () "Go to the alternate buffer.")))"#,
    );
}

#[test]
fn run_command_as_key_queues_the_command_for_the_focused_pane() {
    use crate::testing::recording_host::{Call, RecordingHost};

    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let pane = editor.pane();
    run_on(
        &mut host,
        &mut editor,
        r#"(run-command-as-key! (open-pane) "find-forward")"#,
    );
    assert_eq!(
        editor.calls,
        [Call::RunCommandAsKey {
            pane,
            name: "find-forward".to_owned(),
        }]
    );
}
