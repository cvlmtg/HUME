use hume_core::{CommandArg, Count};

use super::plugins::{load_failure, plugin_host, status};
use super::*;
use crate::host::NativeCall;
use crate::testing::null_host::{CLAIM_REFUSAL, CommandStoreHost};

fn call_of(
    count: Count,
    extend: bool,
    register: Option<char>,
    arg: Option<CommandArg>,
) -> NativeCall {
    NativeCall {
        count,
        extend,
        register,
        arg,
    }
}

#[test]
fn a_script_function_takes_any_arguments_and_gives_the_value_of_the_call() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(define-function! "my/sum" "doc" (lambda (a b c d . more) (apply + a b c d more)))"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the function defines");
    holds_on(
        &mut host,
        &mut store,
        r#"(and (= (call! "my/sum" 1 2 3 4) 10) (= (call! "my/sum" 1 2 3 4 5) 15))"#,
    );
}

#[test]
fn a_lazy_function_activates_its_entry_and_runs() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/lib/manifest.scm",
            r#"(declare-plugin! "acme/lib" #:functions '("lib/scale"))"#,
        ),
        (
            "acme/lib/plugin.scm",
            r#"(define-function! "lib/scale" "doc" (lambda (a b c d) (* a b c d)))"#,
        ),
        (
            "acme/mixed/manifest.scm",
            r#"(declare-plugin! "acme/mixed" #:functions '("mixed/f"))"#,
        ),
        (
            "acme/mixed/plugin.scm",
            r#"(define-command! "mixed/f" "doc" (lambda () 1))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(load-plugin! "acme/lib") (load-plugin! "acme/mixed")"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the manifests load");
    holds_on(
        &mut host,
        &mut store,
        r#"(= (call! "lib/scale" 1 2 3 4) 24)"#,
    );
    assert_eq!(status(&host, "acme/lib"), Some(PluginStatus::Loaded));
    assert_eq!(status(&host, "acme/mixed"), Some(PluginStatus::Declared));
    assert_eq!(
        refusal_on(&mut host, &mut store, r#"(call! "mixed/f")"#),
        "'mixed/f' unavailable: plugin 'acme/mixed' failed to load"
    );
    let messages = host.take_pending_messages();
    assert!(
        messages.iter().any(|(_, text)| text.contains(
            "script function 'mixed/f' is declared by lazy plugin 'acme/mixed' in #:functions"
        )),
        "{messages:?}"
    );
}

#[test]
fn an_inline_output_function_arms_the_bracket() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(define-function! "my/install" "doc" (lambda (name) 7) #:inline-output #t)"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the function defines");
    holds_on(&mut host, &mut store, r#"(= (call! "my/install" "x") 7)"#);
    assert_eq!(store.armed, ["my/install"]);
}

#[test]
fn a_command_defined_while_the_config_loads_is_called_while_it_loads() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    let ran = host.eval(
        "test",
        r#"(define-command! "now" "doc" (lambda () 5)) (call! "now")"#,
        1000,
        &mut store,
    );
    let value = ran.outcome.expect("the call returns");
    assert!(read_rooted(&host, &value, |_, v| matches!(
        v,
        Value::Fixnum(5)
    )));
}

#[test]
fn a_native_command_runs_through_the_host_with_the_count_extend_register_and_operand() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::with_natives(&["native-cmd"]);
    run_on(
        &mut host,
        &mut store,
        r#"(call! "native-cmd" (open-pane))
           (call! "native-cmd" (open-pane) #:count 3)
           (call! "native-cmd" (open-pane) #:count 0 #:extend #t)
           (call! "native-cmd" (open-pane) "text" #:count 2)
           (call! "native-cmd" (open-pane) #\x)
           (call! "native-cmd" (open-pane) #:extend #t #:count 4)"#,
    );
    let calls: Vec<NativeCall> = store
        .native_calls
        .iter()
        .map(|(name, _, call)| {
            assert_eq!(name, "native-cmd");
            call.clone()
        })
        .collect();
    assert_eq!(
        calls,
        [
            call_of(Count::UNTYPED, false, None, None),
            call_of(Count::typed(3), false, None, None),
            call_of(Count::UNTYPED, true, None, None),
            call_of(
                Count::typed(2),
                false,
                None,
                Some(CommandArg::Text("text".to_owned()))
            ),
            call_of(Count::UNTYPED, false, None, Some(CommandArg::Char('x'))),
            call_of(Count::typed(4), true, None, None),
        ]
    );
    holds_on(
        &mut host,
        &mut store,
        r#"(eq? (call! "native-cmd" (open-pane)) #t)"#,
    );
}

#[test]
fn a_script_command_called_by_name_gets_what_a_key_would_pass_then_the_extra_arguments() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(define-command! "three" "doc" (lambda (pane count extend) (list (pane? pane) count extend)))
           (define-command! "two" "doc" (lambda (pane count) count))
           (define-command! "one" "doc" (lambda (pane) 'ran))
           (define-command! "none" "doc" (lambda () 'ran))
           (define-command! "rest" "doc" (lambda (pane count extend . more) (cons count more)))
           (define-function! "verbatim" "doc" (lambda args args))"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the commands define");
    holds_on(
        &mut host,
        &mut store,
        r#"(and (equal? (call! "three" (open-pane)) '(#t 0 #f))
                (equal? (call! "three" (open-pane) #:count 3 #:extend #t) '(#t 3 #t))
                (equal? (call! "three" (open-pane) #:extend #t) '(#t 0 #t))
                (= (call! "two" (open-pane) #:count 7) 7)
                (eq? (call! "one" (open-pane) #:count 5) 'ran)
                (eq? (call! "none") 'ran)
                (eq? (call! "none" (open-pane)) 'ran)
                (equal? (call! "rest" (open-pane) "a" "b" #:count 2) '(2 "a" "b"))
                (equal? (call! "verbatim" 1 #:count 2) '(1 #:count 2)))"#,
    );
    for (source, text) in [
        (
            r#"(call! "three")"#,
            r#"'three' needs a pane: (call! "three" pane [arg] [#:count n] [#:extend bool])"#,
        ),
        (r#"(call! "three" 5)"#, "'three': first arg must be a pane"),
        (
            r#"(call! "three" (pane-buffer (open-pane)))"#,
            "'three': first arg must be a pane",
        ),
        (
            r#"(call! "three" (open-pane) #:count -1)"#,
            "#:count: expected a non-negative exact integer -1",
        ),
        (
            r#"(call! "three" (open-pane) #:nope 1)"#,
            "'three': unknown keyword #:nope; a command takes #:count and #:extend",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut store, source), text, "{source}");
    }
}

#[test]
fn the_register_prefix_belongs_to_the_run_that_set_it() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::with_natives(&["native-cmd"]);
    run_on(
        &mut host,
        &mut store,
        r#"(set-register-prefix! "c") (call! "native-cmd" (open-pane))"#,
    );
    run_on(&mut host, &mut store, r#"(call! "native-cmd" (open-pane))"#);
    let registers: Vec<Option<char>> = store
        .native_calls
        .iter()
        .map(|(_, _, call)| call.register)
        .collect();
    assert_eq!(registers, [Some('c'), None]);
}

#[test]
fn a_native_command_call_that_cannot_run_is_refused_with_the_reason() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::with_natives(&["native-cmd"]);
    host.eval(
        "test",
        r#"(define-typed-command! "typed-only" "doc" (lambda (pane) 1))"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the command defines");
    for (source, text) in [
        (
            r#"(call! "native-cmd")"#,
            r#"'native-cmd' needs a pane: (call! "native-cmd" pane [arg] [#:count n] [#:extend bool])"#,
        ),
        (
            r#"(call! "native-cmd" 5)"#,
            "'native-cmd': first arg must be a pane",
        ),
        (
            r#"(call! "native-cmd" (pane-buffer (open-pane)))"#,
            "'native-cmd': first arg must be a pane",
        ),
        (
            r#"(call! "native-cmd" (open-pane) 3)"#,
            "'native-cmd': a count is written #:count 3",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:count -1)"#,
            "#:count: expected a non-negative exact integer -1",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:extend 1)"#,
            "#:extend: expected a boolean 1",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:count 1 #:count 2)"#,
            "'native-cmd': #:count is given twice",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:extend #t #:extend #f)"#,
            "'native-cmd': #:extend is given twice",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:nope 1)"#,
            "'native-cmd': unknown keyword #:nope; a command takes #:count and #:extend",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:count)"#,
            "'native-cmd': #:count has no value",
        ),
        (
            r#"(call! "native-cmd" (open-pane) #:count 2 "late")"#,
            "'native-cmd': #:count and #:extend come after every other argument",
        ),
        (
            r#"(call! "native-cmd" (open-pane) 'later)"#,
            "'native-cmd' takes a pane, then at most a string or a char; got (later)",
        ),
        (
            r#"(call! "no-such-command")"#,
            "unknown command 'no-such-command'",
        ),
        (
            r#"(call! "typed-only" (open-pane))"#,
            "'typed-only' is a typed command",
        ),
        (r#"(call! 5)"#, "name: expected a string 5"),
    ] {
        assert_eq!(refusal_on(&mut host, &mut store, source), text, "{source}");
    }
    run_on(&mut host, &mut store, "(define p (open-pane))");
    let init = host
        .eval("test", r#"(call! "native-cmd" p)"#, 1000, &mut store)
        .outcome
        .expect_err("a native command does not run while the config loads");
    let Halted::Error(report) = init else {
        panic!("an error ends it");
    };
    assert_eq!(
        report.lines().next(),
        Some(
            "'native-cmd' can't run while loading config: bind it to a key or call it from a hook"
        )
    );
    assert!(store.native_calls.is_empty());
}

/// `#:count` and `#:extend` are decoded as every keyword is: the refused
/// value is the irritant of the error, whichever kind of command is called.
#[test]
fn a_keyword_value_of_another_kind_is_refused_with_the_value_as_irritant() {
    const COUNT: &str = "#:count: expected a non-negative exact integer";
    const EXTEND: &str = "#:extend: expected a boolean";
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::with_natives(&["native-cmd"]);
    host.eval(
        "test",
        r#"(define-command! "three" "doc" (lambda (pane count extend) count))"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the command defines");
    for command in ["native-cmd", "three"] {
        for (keyword, message, irritant) in [
            ("#:count -7", COUNT, "-7"),
            ("#:count #t", COUNT, "#t"),
            (r#"#:count "3""#, COUNT, r#""3""#),
            ("#:extend 1", EXTEND, "1"),
        ] {
            holds_on(
                &mut host,
                &mut store,
                &format!(
                    r#"(guard (e ((error-object? e)
                                  (and (equal? (error-object-message e) "{message}")
                                       (equal? (error-object-irritants e) (list {irritant})))))
                         (call! "{command}" (open-pane) {keyword})
                         #f)"#
                ),
            );
        }
    }
    assert!(store.native_calls.is_empty());
}

/// A command's procedure is passed at most the pane, the count and the
/// extend flag ahead of a call's own arguments.
#[test]
fn the_arguments_of_a_command_are_refused_for_more_than_three_leading_ones() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "import",
        "(import (only (hume %editor) %command-args))",
        1000,
        &mut store,
    )
    .outcome
    .expect("the private native imports");
    assert_eq!(
        refusal_on(
            &mut host,
            &mut store,
            r#"(%command-args "probe" 4 (list (open-pane)))"#
        ),
        "params: a command is passed at most three, not 4"
    );
}

#[test]
fn a_lazy_command_activates_its_entry_and_runs() {
    let (mut host, dir) = plugin_host(&[
        (
            "acme/lazy/manifest.scm",
            r#"(declare-plugin! "acme/lazy" #:commands '("lazy-run"))"#,
        ),
        (
            "acme/lazy/plugin.scm",
            r#"(define-command! "lazy-run" "doc" (lambda (pane count) (* count 2)))"#,
        ),
        (
            "acme/partial/manifest.scm",
            r#"(declare-plugin! "acme/partial" #:commands '("partial-run"))"#,
        ),
        ("acme/partial/plugin.scm", "(define unrelated 1)"),
        (
            "acme/broken/manifest.scm",
            r#"(declare-plugin! "acme/broken" #:commands '("broken-run"))"#,
        ),
        ("acme/broken/plugin.scm", r#"(error "no")"#),
    ]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(load-plugin! "acme/lazy") (load-plugin! "acme/partial") (load-plugin! "acme/broken")"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the manifests load");
    holds_on(
        &mut host,
        &mut store,
        r#"(= (call! "lazy-run" (open-pane) #:count 21) 42)"#,
    );
    assert_eq!(status(&host, "acme/lazy"), Some(PluginStatus::Loaded));
    assert_eq!(status(&host, "acme/partial"), Some(PluginStatus::Declared));
    assert_eq!(
        refusal_on(&mut host, &mut store, r#"(call! "partial-run")"#),
        "'partial-run': plugin 'acme/partial' loaded but did not define it"
    );
    assert_eq!(
        refusal_on(&mut host, &mut store, r#"(call! "broken-run")"#),
        "'broken-run' unavailable: plugin 'acme/broken' failed to load"
    );
    let messages = host.take_pending_messages();
    assert_eq!(
        messages,
        [(
            Severity::Error,
            load_failure(
                &dir,
                "acme/broken",
                "no",
                "acme/broken/plugin.scm",
                (1, 1),
                "(error \"no\")"
            )
        )]
    );
}

#[test]
fn the_manifest_and_the_entries_of_a_plugin_share_one_environment() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/shared/manifest.scm",
            r#"(define from-manifest 5)
               (declare-plugin! "acme/shared" #:commands '("shared-run"))"#,
        ),
        (
            "acme/shared/plugin.scm",
            r#"(define-command! "shared-run" "doc" (lambda () from-manifest))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    host.eval("test", r#"(load-plugin! "acme/shared")"#, 1000, &mut store)
        .outcome
        .expect("the manifest loads");
    holds_on(&mut host, &mut store, r#"(= (call! "shared-run") 5)"#);
}

/// A host whose store holds inline-output commands and records the bracket.
fn bracket_host() -> (SchemeHost, CommandStoreHost, tempfile::TempDir) {
    let (mut host, dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(define-command! "inner" "doc" (lambda () 1) #:inline-output #t)
           (define-command! "outer" "doc" (lambda () (call! "inner") 2) #:inline-output #t)
           (define-command! "fails" "doc" (lambda () (error "x")) #:inline-output #t)
           (define-command! "writes" "doc" (lambda () (display "\n") 3) #:inline-output #t)
           (define-command! "plain" "doc" (lambda () 4))"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the commands define");
    store.truncated.clear();
    (host, store, dir)
}

#[test]
fn an_inline_output_command_arms_the_bracket_and_truncates_back_to_the_depth_it_gave() {
    let (mut host, mut store, _dir) = bracket_host();
    holds_on(&mut host, &mut store, r#"(= (call! "outer") 2)"#);
    assert_eq!(store.armed, ["outer", "inner"]);
    assert_eq!(
        store.truncated,
        [1, 0, 0],
        "inner, outer, the session's end"
    );
}

#[test]
fn the_bracket_truncates_when_the_command_raises_and_the_caller_catches() {
    let (mut host, mut store, _dir) = bracket_host();
    holds_on(
        &mut host,
        &mut store,
        r#"(guard (e (#t #t)) (call! "fails") #f)"#,
    );
    assert_eq!(store.armed, ["fails"]);
    assert_eq!(store.truncated, [0, 0]);
}

#[test]
fn a_command_that_is_not_inline_output_arms_nothing() {
    let (mut host, mut store, _dir) = bracket_host();
    holds_on(&mut host, &mut store, r#"(= (call! "plain") 4)"#);
    assert!(store.armed.is_empty());
    assert_eq!(store.truncated, [0], "the session's end alone");
}

#[test]
fn the_text_a_command_wrote_is_shown_by_a_claim_and_not_reported_as_a_message() {
    let (mut host, mut store, _dir) = bracket_host();
    holds_on(&mut host, &mut store, r#"(= (call! "writes") 3)"#);
    assert_eq!(store.claims, 1);
    assert!(host.take_pending_messages().is_empty());

    let (mut host, mut store, _dir) = bracket_host();
    holds_on(&mut host, &mut store, r#"(= (call! "inner") 1)"#);
    assert_eq!(
        store.claims, 0,
        "a command that wrote nothing claims nothing"
    );
}

#[test]
fn a_refused_terminal_claim_raises_from_the_call_and_the_bracket_still_truncates() {
    let (mut host, mut store, _dir) = bracket_host();
    host.eval(
        "test",
        r#"(define-command! "wraps" "doc" (lambda () (call! "writes")) #:inline-output #t)"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the command defines");
    store.truncated.clear();
    store.refuse_claims = true;
    assert_eq!(
        refusal_on(&mut host, &mut store, r#"(call! "wraps")"#),
        CLAIM_REFUSAL
    );
    assert_eq!(store.armed, ["wraps", "writes"]);
    assert_eq!(
        store.truncated,
        [1, 0, 0],
        "writes, wraps, the session's end"
    );
}
