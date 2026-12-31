//! `call!` and `register-hook!`/`fire_hook` tests.

use super::*;
use hume_scripting::Audience;

/// A mock whose native commands are `names`, so a `call!` to one is
/// recorded in `dispatched_native`.
fn mock_with_natives(names: &[&str]) -> MockHost {
    let mut mock = MockHost::new();
    mock.native_names = names.iter().copied().collect();
    mock
}

/// The native commands `mock` was asked to run, in order.
fn dispatched(mock: &MockHost) -> Vec<&str> {
    mock.dispatched_native
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect()
}

/// The native commands `mock` was asked to run, each with the buffer of the
/// pane it ran through, in order.
fn dispatched_through(mock: &MockHost) -> Vec<(&str, BufferId)> {
    mock.dispatched_native
        .iter()
        .map(|(name, pane, _)| (name.as_str(), pane.buffer()))
        .collect()
}

/// A buffer `mock` answers as open, distinct from the buffer of its focused
/// pane.
fn open_buffer(mock: &mut MockHost) -> BufferId {
    let [bid] = hume_core::fresh_ids();
    mock.live_buffer_ids.insert(bid);
    bid
}

// ── call! ─────────────────────────────────────────────────────────────────

/// `call_script_cmd` forwards positional args by value into the invoked
/// lambda. The expected dispatch
/// name is derived from the input arg, not from re-reading the
/// implementation.
#[test]
fn call_bang_passes_args_to_command() {
    let mut h = host();
    let mut mock = mock_with_natives(&["hello"]);

    // Define a command that takes one arg x and calls (call! x).
    // The lambda receives x positionally, then dispatches x as a command name.
    h.eval_source(
        r#"(define-command! "echo-arg" "" (lambda (x) (call! x (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();

    h.call_script_cmd_by_name(
        "echo-arg",
        vec![ScriptValue::String("hello".to_owned())],
        &mut mock,
    )
    .expect("call should succeed");

    assert_eq!(
        dispatched(&mock),
        ["hello"],
        "call! must dispatch arg value as command name"
    );
}

/// `call!` finds a native command in any case, and dispatches it under the
/// name as written.
#[test]
fn call_bang_finds_a_native_command_in_another_case() {
    let mut h = host();
    let mut mock = MockHost::new();
    h.eval_source(
        r#"(define-command! "yank-loud" "" (lambda () (call! "YANK" (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();
    mock.native_names = ["yank"].into_iter().collect();

    h.call_script_cmd_by_name("yank-loud", vec![], &mut mock)
        .unwrap();

    let names: Vec<&str> = mock
        .dispatched_native
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    assert_eq!(names, ["YANK"]);
}

#[test]
fn call_bang_forwards_multiple_args_to_lambda() {
    // Tests multi-arg forwarding beyond the first positional arg.
    // Each dispatched command name equals the corresponding input arg.
    let mut h = host();
    let mut mock = mock_with_natives(&["x", "y", "z"]);

    h.eval_source(
        r#"(define-command! "route-three" "" (lambda (a b c)
             (call! a (focused-pane)) (call! b (focused-pane)) (call! c (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();

    h.call_script_cmd_by_name(
        "route-three",
        vec![
            ScriptValue::String("x".to_owned()),
            ScriptValue::String("y".to_owned()),
            ScriptValue::String("z".to_owned()),
        ],
        &mut mock,
    )
    .expect("call should succeed");

    assert_eq!(
        dispatched(&mock),
        ["x", "y", "z"],
        "each arg must reach the corresponding lambda parameter"
    );
}

#[test]
fn call_bang_arity_mismatch_surfaces_script_error() {
    // Passing fewer args than the lambda declares is an arity error.
    // Verifies call_script_cmd propagates it rather than silently misbehaving.
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "needs-two" "" (lambda (a b) (call! "move-right")))"#,
        &mut mock,
    )
    .unwrap();

    let err = h
        .call_script_cmd_by_name(
            "needs-two",
            vec![ScriptValue::String("only-one".to_owned())],
            &mut mock,
        )
        .unwrap_err();

    assert!(
        !err.message.is_empty(),
        "expected a script arity error, got empty string"
    );
}

// ── register-hook! / fire_hook ────────────────────────────────────────────

use hume_scripting::ScriptValue;

#[test]
fn register_hook_fires_on_buffer_open() {
    let mut h = host();
    let mut mock = mock_with_natives(&["move-right"]);

    h.eval_source(
        r#"(register-hook! 'on-buffer-open
              (lambda (buffer) (call! "move-right" (car (buffer-panes buffer)))))"#,
        &mut mock,
    )
    .unwrap();
    let bid = open_buffer(&mut mock);
    let val = ScriptValue::Buffer(bid);
    h.fire_hook(
        "on-buffer-open",
        None,
        Audience::Everyone,
        vec![val],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched_through(&mock),
        [("move-right", bid)],
        "the handler dispatches move-right through a pane of the buffer it was handed"
    );
}

#[test]
fn register_hook_fires_on_buffer_close() {
    let mut h = host();
    let mut mock = mock_with_natives(&["move-left"]);

    h.eval_source(
        r#"(register-hook! 'on-buffer-close
              (lambda (buffer) (call! "move-left" (car (buffer-panes buffer)))))"#,
        &mut mock,
    )
    .unwrap();
    let bid = open_buffer(&mut mock);
    let val = ScriptValue::Buffer(bid);
    h.fire_hook(
        "on-buffer-close",
        None,
        Audience::Everyone,
        vec![val],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched_through(&mock),
        [("move-left", bid)],
        "the handler dispatches move-left through a pane of the buffer it was handed"
    );
}

#[test]
fn register_hook_fires_on_buffer_save() {
    let mut h = host();
    let mut mock = mock_with_natives(&["move-right"]);

    h.eval_source(
        r#"(register-hook! 'on-buffer-save
              (lambda (buffer) (call! "move-right" (car (buffer-panes buffer)))))"#,
        &mut mock,
    )
    .unwrap();
    let bid = open_buffer(&mut mock);
    let val = ScriptValue::Buffer(bid);
    h.fire_hook(
        "on-buffer-save",
        None,
        Audience::Everyone,
        vec![val],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched_through(&mock),
        [("move-right", bid)],
        "the handler dispatches move-right through a pane of the buffer it was handed"
    );
}

#[test]
fn register_hook_fires_on_mode_changed() {
    let mut h = host();
    let mut mock = mock_with_natives(&["move-right"]);

    h.eval_source(
        r#"(register-hook! 'on-mode-changed
              (lambda (old new)
                (when (eq? new 'insert) (call! "move-right" (focused-pane)))))"#,
        &mut mock,
    )
    .unwrap();
    let old_val = ScriptValue::Symbol("normal");
    let new_val = ScriptValue::Symbol("insert");
    h.fire_hook(
        "on-mode-changed",
        None,
        Audience::Everyone,
        vec![old_val, new_val],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched(&mock),
        ["move-right"],
        "hook handler must have dispatched move-right"
    );
}

#[test]
fn register_hook_no_fire_if_no_handlers() {
    let mut h = host();
    let mut mock = MockHost::new();

    // No handlers registered: fire_hook must succeed without dispatching anything.
    h.fire_hook(
        "on-buffer-open",
        None,
        Audience::Everyone,
        vec![],
        None,
        &mut mock,
    )
    .unwrap();

    // Proves no native dispatch occurred (would have been recorded in dispatched_native).
    assert!(
        mock.dispatched_native.is_empty(),
        "no handlers → fire_hook must not dispatch any native commands"
    );
}

#[test]
fn register_hook_multiple_handlers_all_fire() {
    let mut h = host();
    let mut mock = mock_with_natives(&["move-right", "move-left"]);

    h.eval_source(
        r#"
(register-hook! 'on-buffer-save (lambda (buffer) (call! "move-right" (car (buffer-panes buffer)))))
(register-hook! 'on-buffer-save (lambda (buffer) (call! "move-left" (car (buffer-panes buffer)))))
"#,
        &mut mock,
    )
    .unwrap();
    let bid = open_buffer(&mut mock);
    let val = ScriptValue::Buffer(bid);
    h.fire_hook(
        "on-buffer-save",
        None,
        Audience::Everyone,
        vec![val],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched_through(&mock),
        [("move-right", bid), ("move-left", bid)],
        "each handler dispatches through a pane of the buffer it was handed"
    );
}

#[test]
fn register_hook_errors_in_command_mode() {
    let mut h = host();
    let mut mock = MockHost::new();

    // Define a command that tries to register a hook (not allowed in command mode).
    h.eval_source(
        r#"(define-command! "bad-cmd" "" (lambda ()
             (register-hook! 'on-buffer-open (lambda (buffer) #f))))"#,
        &mut mock,
    )
    .unwrap();
    let err = h
        .call_script_cmd_by_name("bad-cmd", vec![], &mut mock)
        .unwrap_err();
    assert!(
        err.message
            .contains("only valid during init.scm or plugin load"),
        "got: {err}"
    );
}

#[test]
fn register_hook_unknown_name_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    let err = h
        .eval_source(
            r#"(register-hook! 'on-nonexistent (lambda () #f))"#,
            &mut mock,
        )
        .unwrap_err();
    assert!(err.contains("unknown event"), "got: {err}");
}

#[test]
fn fire_hook_globals_cleared_between_fires() {
    // Each fire must see exactly its own args; stale values from a prior
    // fire (e.g. Arc references to a closed buffer) must never leak into a
    // subsequent fire with different args.
    let mut h = host();
    let mut mock = mock_with_natives(&["insert", "normal"]);

    // Handler reads arg 1 (new mode) and dispatches it as a command name.
    h.eval_source(
        r#"(register-hook! 'on-mode-changed (lambda (old new) (call! (symbol->string new) (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();
    let old_val = ScriptValue::Symbol("normal");
    let new_val = ScriptValue::Symbol("insert");
    h.fire_hook(
        "on-mode-changed",
        None,
        Audience::Everyone,
        vec![old_val.clone(), new_val],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched(&mock),
        ["insert"],
        "first fire must dispatch 'insert'"
    );

    // Second fire with different args: any stale first-fire arg would give a wrong result.
    let new_val2 = ScriptValue::Symbol("normal");
    h.fire_hook(
        "on-mode-changed",
        None,
        Audience::Everyone,
        vec![old_val, new_val2],
        None,
        &mut mock,
    )
    .unwrap();
    assert_eq!(
        dispatched(&mock),
        ["insert", "normal"],
        "second fire must dispatch 'normal', not a stale 'insert' from the first"
    );
}
