use hume_core::{CommandArg, Count};

use super::plugins::{load_failure, plugin_host};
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
fn a_defined_command_takes_the_arguments_and_gives_the_value_of_the_call() {
    let (mut host, _dir) = plugin_host(&[]);
    let mut store = CommandStoreHost::default();
    host.eval(
        "test",
        r#"(define-command! "sum" "doc" (lambda (a b) (+ a b)))
           (define-command! "all" "doc" (lambda args args))"#,
        1000,
        &mut store,
    )
    .outcome
    .expect("the commands define");
    holds_on(
        &mut host,
        &mut store,
        r#"(and (= (call! "sum" 1 2) 3) (equal? (call! "all" 1 2 3) '(1 2 3)) (null? (call! "all")))"#,
    );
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
           (call! "native-cmd" (open-pane) 3)
           (call! "native-cmd" (open-pane) 0 #t)
           (call! "native-cmd" (open-pane) 2 #f "text")
           (call! "native-cmd" (open-pane) #\x)"#,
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
            call_of(Count::typed(1), false, None, None),
            call_of(Count::typed(3), false, None, None),
            call_of(Count::UNTYPED, true, None, None),
            call_of(
                Count::typed(2),
                false,
                None,
                Some(CommandArg::Text("text".to_owned()))
            ),
            call_of(Count::typed(1), false, None, Some(CommandArg::Char('x'))),
        ]
    );
    holds_on(
        &mut host,
        &mut store,
        r#"(eq? (call! "native-cmd" (open-pane)) #t)"#,
    );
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
            r#"'native-cmd' needs a pane: (call! "native-cmd" pane [count [extend]] [arg])"#,
        ),
        (
            r#"(call! "native-cmd" 5)"#,
            "'native-cmd': first arg must be a pane",
        ),
        (
            r#"(call! "native-cmd" (open-pane) -1)"#,
            "count must be 0 or more, got -1",
        ),
        (
            r#"(call! "native-cmd" (open-pane) 'later)"#,
            "native command args must be [count [extend]] then an optional string or char; got (later)",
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
    let init = host
        .eval(
            "test",
            r#"(call! "native-cmd" (open-pane))"#,
            1000,
            &mut store,
        )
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

#[test]
fn a_lazy_command_activates_its_entry_and_runs() {
    let (mut host, dir) = plugin_host(&[
        (
            "acme/lazy/manifest.scm",
            r#"(declare-plugin! "acme/lazy" #:commands '("lazy-run"))"#,
        ),
        (
            "acme/lazy/plugin.scm",
            r#"(define-command! "lazy-run" "doc" (lambda (n) (* n 2)))"#,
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
    holds_on(&mut host, &mut store, r#"(null? (loaded-plugins))"#);
    holds_on(&mut host, &mut store, r#"(= (call! "lazy-run" 21) 42)"#);
    holds_on(
        &mut host,
        &mut store,
        r#"(equal? (loaded-plugins) '("acme/lazy"))"#,
    );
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
