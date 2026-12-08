use hume_platform::dirs::Dirs;

use crate::testing::null_host::NullHost;
use crate::testing::test_support::default_pane;
use crate::visibility::Audience;
use crate::{Callback, ScriptCall, ScriptValue, ScriptingHost};

#[test]
fn a_failed_queued_call_reports_as_a_callback_error() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let proc = host
        .eval_source_for_value(r#"(lambda () (error "boom"))"#, &mut NullHost)
        .expect("the proc evaluates");
    let call = ScriptCall::new(Callback::of_user(proc), Vec::new());

    let error = host
        .run_script_calls(vec![call], &mut NullHost)
        .expect_err("the call raises");

    assert!(
        error.message.starts_with("callback error: "),
        "{}",
        error.message
    );
    assert!(error.message.contains("boom"), "{}", error.message);
}

#[test]
fn a_failed_hook_handler_reports_as_a_hook_error() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    host.eval_source(
        r#"(register-hook! 'on-lsp-notification (lambda (method pane params) (error "boom")))"#,
        &mut NullHost,
    )
    .expect("the hook registers");
    let pane = ScriptValue::Pane(default_pane());

    let error = host
        .fire_hook(
            "on-lsp-notification",
            None,
            Audience::Everyone,
            vec![
                ScriptValue::String("method".to_owned()),
                pane,
                ScriptValue::Int(2),
            ],
            &mut NullHost,
        )
        .expect_err("the handler raises");

    assert!(
        error.message.starts_with("hook error: "),
        "{}",
        error.message
    );
    assert!(error.message.contains("boom"), "{}", error.message);
}

#[test]
fn a_failed_init_file_reports_under_its_file_name() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let init = dir.path().join("init.scm");
    std::fs::write(&init, r#"(error "boom")"#).expect("the file writes");
    let mut host = ScriptingHost::for_testing(&Dirs::none());

    let error = host
        .eval_init(&init, 10_000, &mut NullHost)
        .expect_err("the file raises");

    assert!(error.message.starts_with("init.scm: "), "{}", error.message);
    assert!(error.message.contains("boom"), "{}", error.message);
}

#[test]
fn a_failed_runtime_file_reports_under_its_runtime_path() {
    let dir = tempfile::tempdir().expect("a temp dir");
    std::fs::write(dir.path().join("x.scm"), r#"(error "boom")"#).expect("the file writes");
    let dirs = Dirs {
        runtime: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    };
    let mut host = ScriptingHost::for_testing(&dirs);

    let error = host
        .eval_runtime("x.scm", 10_000, &mut NullHost)
        .expect_err("the file raises");

    assert!(
        error.message.starts_with("runtime/x.scm: "),
        "{}",
        error.message
    );
    assert!(error.message.contains("boom"), "{}", error.message);
}
