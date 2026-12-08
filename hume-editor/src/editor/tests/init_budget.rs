//! `script-init-budget-ms` bounds the evaluation of `init.scm` and the
//! activation of a plugin.

use super::*;

#[test]
fn init_scm_is_stopped_by_the_init_budget() {
    // An empty runtime directory: only the test's own scripts run.
    let runtime = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>b\n");
    ed.state.settings.script_init_budget_ms = 50;

    load_with_init_in_runtime(&mut ed, runtime.path(), data.path(), "(let loop () (loop))");

    assert!(
        has_error(&ed, "interrupted: ran past its 50 ms budget"),
        "expected the budget error for init.scm, got {:?}",
        error_log(&ed)
    );
}

#[test]
fn a_plugin_activation_is_stopped_by_the_init_budget_a_script_set() {
    // An empty runtime directory: only the test's own scripts run.
    let runtime = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let plugin_dir = data.path().join("hume/plugins/user/tp");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("plugin.scm"), "(let loop () (loop))").unwrap();
    let mut ed = editor_from("-[a]>b\n");

    load_with_init_in_runtime(
        &mut ed,
        runtime.path(),
        data.path(),
        r#"(set-option! "script-init-budget-ms" 50)
           (declare-plugin! "user/tp" #:commands '("lazy-loop"))"#,
    );
    assert_eq!(ed.state.settings.script_init_budget_ms, 50, "setup");
    call(&mut ed, "lazy-loop");

    assert!(
        has_error(&ed, "interrupted: ran past its 50 ms budget"),
        "expected the budget error for the plugin"
    );
}
