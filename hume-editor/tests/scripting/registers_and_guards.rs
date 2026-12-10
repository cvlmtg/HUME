//! `set-register-prefix!` and init-mode guards for buffer lifecycle
//! builtins.

use super::*;
use hume_core::Count;

// ── set-register-prefix! ─────────────────────────────────────────────────

#[test]
fn set_register_prefix_passed_to_dispatch() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "paste-ring" ""
             (lambda () (set-register-prefix! "k") (call! "paste-after" (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();
    mock.native_names = ["paste-after"].into_iter().collect();
    h.call_script_cmd_by_name("paste-ring", vec![], &mut mock)
        .unwrap();
    assert_eq!(
        mock.dispatched_native.len(),
        1,
        "paste-after must be dispatched once"
    );
    let (name, _, call) = &mock.dispatched_native[0];
    let reg = &call.register;
    assert_eq!(name, "paste-after");
    assert_eq!(
        *reg,
        Some('k'),
        "set-register-prefix! must pass register 'k' to dispatch"
    );
}

/// `(call! "paste-after" bid 0)` must decode to an untyped count at the
/// `run_command_sync` boundary: `0` is the Scheme spelling of "no count
/// typed" (`parse_native_args`), distinct from a typed count of one even
/// though both apply the command once.
#[test]
fn call_native_zero_count_decodes_to_none() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "paste-zero" ""
             (lambda () (call! "paste-after" (focused-pane) 0)))"#,
        &mut mock,
    )
    .unwrap();
    mock.native_names = ["paste-after"].into_iter().collect();
    h.call_script_cmd_by_name("paste-zero", vec![], &mut mock)
        .unwrap();
    assert_eq!(mock.dispatched_native.len(), 1);
    let (name, _, call) = &mock.dispatched_native[0];
    let count = &call.count;
    assert_eq!(name, "paste-after");
    assert_eq!(
        *count,
        Count::UNTYPED,
        "count 0 from script must decode to an untyped count, not a count of one"
    );
}

#[test]
fn set_register_prefix_sticky_across_multiple_calls() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "multi" ""
             (lambda ()
               (set-register-prefix! "5")
               (call! "yank" (focused-pane))
               (call! "delete" (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();
    mock.native_names = ["yank", "delete"].into_iter().collect();
    h.call_script_cmd_by_name("multi", vec![], &mut mock)
        .unwrap();
    assert_eq!(
        mock.dispatched_native.len(),
        2,
        "yank and delete must each be dispatched"
    );
    let (name0, _, call0) = &mock.dispatched_native[0];
    let reg0 = &call0.register;
    let (name1, _, call1) = &mock.dispatched_native[1];
    let reg1 = &call1.register;
    assert_eq!(name0, "yank");
    assert_eq!(*reg0, Some('5'), "prefix must be '5' for yank");
    assert_eq!(name1, "delete");
    assert_eq!(*reg1, Some('5'), "prefix must persist to delete");
}

#[test]
fn set_register_prefix_change_mid_body() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "switch" ""
             (lambda ()
               (set-register-prefix! "5")
               (call! "yank" (focused-pane))
               (set-register-prefix! "6")
               (call! "paste-after" (focused-pane))))"#,
        &mut mock,
    )
    .unwrap();
    mock.native_names = ["yank", "paste-after"].into_iter().collect();
    h.call_script_cmd_by_name("switch", vec![], &mut mock)
        .unwrap();
    assert_eq!(mock.dispatched_native.len(), 2);
    let (name0, _, call0) = &mock.dispatched_native[0];
    let reg0 = &call0.register;
    let (name1, _, call1) = &mock.dispatched_native[1];
    let reg1 = &call1.register;
    assert_eq!(name0, "yank");
    assert_eq!(*reg0, Some('5'), "first dispatch must use register '5'");
    assert_eq!(name1, "paste-after");
    assert_eq!(
        *reg1,
        Some('6'),
        "second dispatch must use changed register '6'"
    );
}

#[test]
fn set_register_prefix_invalid_name_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "bad-reg" "" (lambda () (set-register-prefix! "z")))"#,
        &mut mock,
    )
    .unwrap();
    let err = h
        .call_script_cmd_by_name("bad-reg", vec![], &mut mock)
        .unwrap_err();
    assert!(
        err.message.contains("invalid register"),
        "expected register-name error, got: {err}"
    );
}

#[test]
fn set_register_prefix_multichar_name_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    h.eval_source(
        r#"(define-command! "bad-multi" "" (lambda () (set-register-prefix! "kk")))"#,
        &mut mock,
    )
    .unwrap();
    let err = h
        .call_script_cmd_by_name("bad-multi", vec![], &mut mock)
        .unwrap_err();
    assert!(
        err.message.contains("single-character"),
        "expected single-char error, got: {err}"
    );
}

#[test]
fn set_register_prefix_at_init_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    let err = h
        .eval_source(r#"(set-register-prefix! "k")"#, &mut mock)
        .unwrap_err();
    assert!(err.contains("not available during init"), "got: {err}");
}

// ── init-mode guards for buffer lifecycle builtins ────────────────────────

/// Binds `p` to a pane value, as a command the editor runs is handed one,
/// so code `init.scm` evaluates afterwards can pass it.
fn bind_pane(h: &mut SchemeHost, mock: &mut MockHost) {
    h.eval_source(
        r#"(define p #f) (define-command! "keep-pane" "" (lambda (pane) (set! p pane)))"#,
        mock,
    )
    .expect("the command defines");
    let pane = ScriptValue::Pane(PaneHandle::buffer_only(BufferId::default()));
    h.call_script_cmd_by_name("keep-pane", vec![pane], mock)
        .expect("the command runs");
}

/// `(close-buffer! …)` called from init.scm raises the init gate's error:
/// there is no buffer to close while the config loads.
#[test]
fn close_buffer_errors_in_init_mode() {
    let mut h = host();
    let mut mock = MockHost::new();
    bind_pane(&mut h, &mut mock);
    let err = h.eval_source("(close-buffer! p)", &mut mock).unwrap_err();
    assert_eq!(
        err,
        "not available during init evaluation\nsource:1:1\n(close-buffer! p)"
    );
}

/// `(switch-to-buffer! …)` from init.scm, as `close_buffer_errors_in_init_mode`.
#[test]
fn switch_to_buffer_errors_in_init_mode() {
    let mut h = host();
    let mut mock = MockHost::new();
    bind_pane(&mut h, &mut mock);
    let err = h
        .eval_source("(switch-to-buffer! p p)", &mut mock)
        .unwrap_err();
    assert_eq!(
        err,
        "not available during init evaluation\nsource:1:1\n(switch-to-buffer! p p)"
    );
}

/// `(get-buffer-option … "language")` / `(set-buffer-option! … "language" …)` on a stale buffer id must
/// raise, not silently return `#f` or push a no-op. `bid` (MockHost's
/// `buffer_exists` returns false unconditionally) is a stale handle from
/// the procedures' point of view, exercising the guard path.
#[test]
fn language_builtins_error_on_stale_buffer_id() {
    let mut h = host();
    let mut mock = MockHost::new();
    let bid = ScriptValue::Pane(PaneHandle::buffer_only(BufferId::default()));

    let source = r#"(define-command! "q-lang" "" (lambda (bid) (get-buffer-option bid "language")))
           (define-command! "set-lang" "" (lambda (bid) (set-buffer-option! bid "language" "rust")))"#;
    h.eval_source(source, &mut mock).unwrap();
    // The report places the refusal at the call that made it.
    let refused_at = |line_number: usize, call: &str| {
        let line = source.lines().nth(line_number - 1).expect("the line");
        let column = line.find(call).expect("the line holds the call") + 1;
        format!("pane: invalid buffer id BufferId(null)\nsource:{line_number}:{column}\n{line}")
    };

    let err = h
        .call_script_cmd_by_name("q-lang", vec![bid.clone()], &mut mock)
        .unwrap_err();
    assert_eq!(err.message, refused_at(1, "(get-buffer-option"));

    let err = h
        .call_script_cmd_by_name("set-lang", vec![bid], &mut mock)
        .unwrap_err();
    assert_eq!(err.message, refused_at(2, "(set-buffer-option!"));
}
