use super::*;

/// The usage line of `name`, the first line of its help on the `:` line.
fn usage_line(ed: &Editor, name: &str) -> String {
    let tc = ed
        .state
        .config
        .registry
        .get_typed(name)
        .unwrap_or_else(|| panic!("`:{name}` must be registered"));
    tc.takes()
        .unwrap_or_else(|| panic!("`:{name}` must not be a lazy stub"))
        .usage_line(&tc.name)
}

#[test]
fn every_builtin_typed_command_has_a_usage_line() {
    let ed = editor_from("-[h]>ello\n");
    let mut names = native_typed_names(&ed);
    names.sort_unstable();
    let lines: Vec<String> = names.iter().map(|name| usage_line(&ed, name)).collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    :bnext
    :bprev
    :buffer <name|#|index>
    :buffer-delete[!]
    :change-directory [<dir>]
    :checktime
    :earlier [<n>|<age>]
    :edit [<path>] | :edit!
    :edit-config
    :get global|buffer|pane key
    :goto <line>
    :later [<n>|<age>]
    :list-buffers
    :messages
    :new
    :plugin-status
    :print-working-directory
    :quit[!]
    :quit-all[!]
    :read-only
    :reflow [<width>]
    :reload-config
    :save-session
    :set global|buffer|pane key=value
    :sort [-r] [-i]
    :split [<path>]
    :tabclose[!]
    :tabmove <N|+N|-N|^|$>
    :tabnew [<path>]
    :tabnext
    :tabprev
    :theme [<name>]
    :theme-debug
    :toggle-soft-wrap
    :trust [<dir>]
    :trusted-folders
    :tutor
    :untrust [<dir>]
    :version
    :vsplit [<path>]
    :write[!] [<path>]
    :write-all[!]
    :write-quit[!] [<path>]
    ");
}

/// A script command takes `!` when its procedure has a third parameter, and
/// its usage names what follows the name only when `#:usage` gives it.
#[test]
fn a_script_typed_commands_usage_line_follows_its_procedure_and_usage() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "u-none" "" (lambda () #t))
           (define-typed-command! "u-pane" "" (lambda (pane) #t))
           (define-typed-command! "u-arg" "" (lambda (pane arg) #t))
           (define-typed-command! "u-arg-usage" "" (lambda (pane arg) #t) #:usage "<thing>")
           (define-typed-command! "u-force" "" (lambda (pane arg force) #t) #:usage "[<thing>]")
           (define-typed-command! "u-rest" "" (lambda (pane . rest) #t) #:usage "[<x>]")"#,
    );
    let names = [
        "u-none",
        "u-pane",
        "u-arg",
        "u-arg-usage",
        "u-force",
        "u-rest",
    ];
    let lines: Vec<String> = names.iter().map(|name| usage_line(&ed, name)).collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    :u-none
    :u-pane
    :u-arg
    :u-arg-usage <thing>
    :u-force[!] [<thing>]
    :u-rest[!] [<x>]
    ");
}

/// A usage names an argument, so a procedure with no parameter for one
/// cannot declare it.
#[test]
fn a_usage_on_a_procedure_without_an_argument_is_refused() {
    let mut ed = editor_from("-[h]>ello\n");
    let err = eval_err(
        &mut ed,
        r#"(define-typed-command! "u-pane" "" (lambda (pane) #t) #:usage "<x>")"#,
    );
    assert!(
        err.contains("`#:usage`") && err.contains("u-pane"),
        "got: {err}"
    );
    assert!(
        ed.state.config.registry.get_typed("u-pane").is_none(),
        "a refused definition registers nothing"
    );
}

/// A completer completes an argument, so a procedure with no parameter for
/// one cannot declare it.
#[test]
fn a_completer_on_a_procedure_without_an_argument_is_refused() {
    let mut ed = editor_from("-[h]>ello\n");
    let err = eval_err(
        &mut ed,
        r#"(define-typed-command! "c-pane" "" (lambda (pane) #t) #:complete "path")"#,
    );
    assert!(
        err.contains("`#:complete`") && err.contains("c-pane"),
        "got: {err}"
    );
    assert!(
        ed.state.config.registry.get_typed("c-pane").is_none(),
        "a refused definition registers nothing"
    );
}

/// A blank usage names no argument, so it is refused like a missing one.
#[test]
fn a_blank_usage_is_refused() {
    for usage in ["", "  "] {
        let mut ed = editor_from("-[h]>ello\n");
        let err = eval_err(
            &mut ed,
            &format!(
                r#"(define-typed-command! "u-blank" "" (lambda (pane arg) #t) #:usage "{usage}")"#
            ),
        );
        assert!(
            err.contains("`#:usage`") && err.contains("u-blank"),
            "got: {err}"
        );
        assert!(ed.state.config.registry.get_typed("u-blank").is_none());
    }
}
