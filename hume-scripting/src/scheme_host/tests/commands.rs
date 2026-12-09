use super::editor::editor_host;
use super::*;
use crate::testing::null_host::CommandStoreHost;

/// Formals of a command's procedure, and the `(arity, is_variadic)` Steel's
/// shape reading gives a lambda of them: its arity counts a rest parameter.
const SHAPES: &[(&str, (u16, bool))] = &[
    ("()", (0, false)),
    ("(p)", (1, false)),
    ("(p c)", (2, false)),
    ("(p c e)", (3, false)),
    ("(p . r)", (2, true)),
    ("r", (1, true)),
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

/// What `define-command!` registered, one `(name, arity, is_variadic)` for
/// each command.
fn mappable_shapes(store: &CommandStoreHost) -> Vec<(&str, u16, bool)> {
    store
        .registered
        .iter()
        .map(|def| (def.name.as_str(), def.body.arity, def.body.is_variadic))
        .collect()
}

fn typed_shapes(store: &CommandStoreHost) -> Vec<(&str, u16, bool)> {
    store
        .registered_typed
        .iter()
        .map(|def| (def.name.as_str(), def.body.arity, def.body.is_variadic))
        .collect()
}

#[test]
fn a_command_procedure_registers_the_shape_steel_reads_from_the_same_formals() {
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
    let expected = |prefix: &str| -> Vec<(String, u16, bool)> {
        SHAPES
            .iter()
            .enumerate()
            .map(|(index, &(_, (arity, variadic)))| (format!("{prefix}{index}"), arity, variadic))
            .collect()
    };
    let owned = |shapes: Vec<(&str, u16, bool)>| -> Vec<(String, u16, bool)> {
        shapes
            .into_iter()
            .map(|(name, arity, variadic)| (name.to_owned(), arity, variadic))
            .collect()
    };
    assert_eq!(owned(mappable_shapes(&store)), expected("m"));
    assert_eq!(owned(typed_shapes(&store)), expected("t"));
}

#[test]
fn a_procedure_of_two_clauses_has_the_shape_of_its_longest_fixed_one() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "m" "doc" (case-lambda ((p) 1) ((p c) 2)))
           (define-typed-command! "t" "doc" (case-lambda ((p) 1) ((p c) 2)))"#,
    );
    assert_eq!(mappable_shapes(&store), [("m", 1, false)]);
    assert_eq!(typed_shapes(&store), [("t", 1, false)]);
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
fn a_name_and_a_doc_that_are_no_strings_are_refused() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused(
            &mut host,
            &mut store,
            r#"(define-command! 'm "doc" (lambda () 1))"#
        ),
        "name: expected a string m"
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
           (define-typed-command! "completes" "d" (lambda () 1) #:complete "path")
           (define-typed-command! "no-completer" "d" (lambda () 1) #:complete #f)"#,
    );
    let defined: Vec<(&str, &str, bool, Option<&str>)> = store
        .registered_typed
        .iter()
        .map(|def| {
            (
                def.name.as_str(),
                def.doc.as_str(),
                def.body.inline_output,
                def.completer.as_deref(),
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
fn a_command_is_owned_by_the_code_that_defines_it() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::default();
    define(
        &mut host,
        &mut store,
        r#"(define-command! "by-user" "d" (lambda () 1))
           (define-typed-command! "typed-by-user" "d" (lambda () 1))"#,
    );
    host.attribution.push_body(entry());
    define(
        &mut host,
        &mut store,
        r#"(define-command! "by-plugin" "d" (lambda () 1))
           (define-typed-command! "typed-by-plugin" "d" (lambda () 1))"#,
    );
    host.attribution.pop_body();
    for (name, owner) in [
        ("by-user", "user"),
        ("typed-by-user", "user"),
        ("by-plugin", "core:test-plugin"),
        ("typed-by-plugin", "core:test-plugin"),
        ("no-such-command", "hume"),
    ] {
        holds_on(
            &mut host,
            &mut store,
            &format!(r#"(equal? (command-plugin "{name}") "{owner}")"#),
        );
    }
    assert_eq!(
        store.proc("by-plugin").owner().to_string(),
        "core:test-plugin"
    );
}

#[test]
fn command_plugin_refuses_a_name_that_is_no_string() {
    let mut host = editor_host();
    assert_eq!(
        refusal(&mut host, "(command-plugin 'm)"),
        "name: expected a string m"
    );
}
