// End-to-end coverage for `(name-exists? name)`.

use super::*;
use hume_platform::dirs::Dirs;

/// Defines the fixtures, then a `:check` command that logs `(name-exists? name)`
/// for each of `names`, and returns the logged values in order.
fn exists(ed: &mut Editor, tmp: &std::path::Path, setup: &str, names: &[&str]) -> Vec<bool> {
    let calls: String = names
        .iter()
        .map(|n| format!(r#"(name-exists? "{n}")"#))
        .collect::<Vec<_>>()
        .join(" ");
    let source = format!(
        r#"{setup}
           (define-typed-command! "check" "" (lambda (pane) (log! 'info (text-of (list {calls})))))"#
    );
    let host = bare_host(&Dirs {
        data: Some(tmp.to_path_buf()),
        ..Dirs::none()
    });
    install_source(ed, host, &source, tmp);
    type_cmd(ed, ":check");
    let msg = ed.state.status_msg.text().unwrap().to_owned();
    msg.trim_matches(|c| c == '(' || c == ')')
        .split_whitespace()
        .map(|w| w == "#t")
        .collect()
}

#[test]
fn native_and_script_commands_exist() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let got = exists(
        &mut ed,
        tmp.path(),
        r#"(define-command! "script-cmd" "doc" (lambda () (+ 1 0)))"#,
        &["move-right", "script-cmd"],
    );
    assert_eq!(got, [true, true]);
}

/// A key-only command is not something `call!` can reach, so the probe
/// answers `#f` for it, as `call!` raises.
#[test]
fn a_key_only_command_does_not_exist_for_call() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let got = exists(
        &mut ed,
        tmp.path(),
        "",
        &["pipe", "repeat-last-action", "move-right"],
    );
    assert_eq!(got, [false, false, true]);
}

#[test]
fn lazy_plugin_command_exists_without_activating_the_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let plugin_dir = tmp.path().join("plugins").join("user").join("tp");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.scm"),
        r#"(define-command! "lazy-cmd" "doc" (lambda () (+ 1 0)))"#,
    )
    .unwrap();
    let got = exists(
        &mut ed,
        tmp.path(),
        r#"(declare-plugin! "user/tp" #:commands '("lazy-cmd"))"#,
        &["lazy-cmd"],
    );
    assert_eq!(got, [true]);
    assert!(
        matches!(
            ed.state.config.registry.holder("lazy-cmd"),
            Some(hume_scripting::host::CommandHolder::Lazy { .. })
        ),
        "probing must leave the lazy stub in place"
    );
}

#[test]
fn builtin_procedures_exist() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let got = exists(
        &mut ed,
        tmp.path(),
        "",
        &["platform-os", "hume-version>=?", "call!"],
    );
    assert_eq!(got, [true, true, true]);
}

#[test]
fn syntax_and_unknown_names_do_not_exist() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let got = exists(&mut ed, tmp.path(), "", &["guard", "no-such-thing-xyz"]);
    assert_eq!(got, [false, false]);
}

#[test]
fn typed_only_command_does_not_exist() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    let got = exists(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "typed-only" "" (lambda (pane) (+ 1 0)))"#,
        &["typed-only"],
    );
    assert_eq!(got, [false]);
}
