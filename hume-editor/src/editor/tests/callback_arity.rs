// Every callback a script hands HUME is checked, when it is handed over,
// against the number of arguments HUME calls it with.

use super::*;

/// Runs `expr` from a typed command whose `pane` is the focused pane, and
/// returns the editor.
fn run_in_command(expr: &str) -> Editor {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abc\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(r#"(define-typed-command! "go" "" (lambda (pane) {expr}))"#),
    );
    type_cmd(&mut ed, ":go");
    ed.settle();
    ed
}

/// Evaluates `source` at the top level of a config, where registrations run,
/// and returns its error.
fn top_level_error(source: &str) -> String {
    let mut ed = editor_from("-[x]>abc\n");
    let mut host = bare_host(&Dirs::none());
    let mut init_host = crate::editor::host_impl::EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.eval_source(source, &mut init_host).expect_err(source)
}

/// A lambda of the wrong arity raises from the call that takes it, naming
/// the parameter and the count of arguments it is called with.
#[test]
fn a_callback_of_the_wrong_arity_raises_where_it_is_handed_over() {
    let cases = [
        (
            "(on-next-char! (lambda () 1))",
            "expected a procedure that accepts 1 argument",
        ),
        (
            "(after! 1 (lambda (x) 1))",
            "expected a procedure that accepts 0 arguments",
        ),
        (
            r#"(prompt! pane "label" (lambda () 1))"#,
            "expected a procedure that accepts 1 argument",
        ),
        (
            r#"(show-menu! pane (list (cons "a" 1)) (lambda () 1))"#,
            "expected a procedure that accepts 1 argument",
        ),
        (
            r#"(show-drawer-list! pane (list (cons "a" 1)) (lambda (x) 1))"#,
            "expected a procedure that accepts 2 arguments",
        ),
        (
            r#"(show-drawer-list! pane (list 1) (lambda (x t) 1) #:render (lambda (s) 1))"#,
            "#:render: expected a procedure that accepts 2 arguments",
        ),
        (
            r#"(update-drawer-list! #f (list (cons "a" 1)) (lambda (x) 1) 0)"#,
            "expected a procedure that accepts 2 arguments",
        ),
        (
            r#"(picker! pane (list (cons "a" 1)) (hashmap (make-default-comparator) "enter" (lambda (item) 1)))"#,
            "keymap: expected a procedure that accepts 2 arguments",
        ),
        (
            r#"(picker! pane (list (cons "a" 1)) (hashmap (make-default-comparator)) #:on-close (lambda (x) 1))"#,
            "#:on-close: expected a procedure that accepts 0 arguments",
        ),
        (
            r#"(picker! pane (list (cons "a" 1)) (hashmap (make-default-comparator)) #:render (lambda (rows budget) 1))"#,
            "#:render: expected a procedure that accepts 3 arguments",
        ),
        (
            r#"(live-picker! pane (hashmap (make-default-comparator)) #:source (lambda (t q) 1) #:render (lambda (rows budget) 1))"#,
            "#:render: expected a procedure that accepts 3 arguments",
        ),
        (
            r#"(live-picker! pane (hashmap (make-default-comparator) "enter" (lambda (item) 1)) #:source (lambda (t q) 1))"#,
            "keymap: expected a procedure that accepts 2 arguments",
        ),
        (
            "(live-picker! pane (hashmap (make-default-comparator)) #:source (lambda (q) 1))",
            "#:source must be a procedure of two arguments",
        ),
        (
            r#"(spawn-async! "true" (list) (lambda () 1))"#,
            "expected a procedure that accepts 1 argument",
        ),
        (
            r#"(path-programs "x" (list) (lambda (names) 1))"#,
            "expected a procedure that accepts 2 arguments",
        ),
        (
            r#"(lsp-request! pane "m" (hashmap (make-default-comparator)) (lambda (result) 1))"#,
            "expected a procedure that accepts 2 arguments",
        ),
        (
            r#"(lsp-request-all! pane "m" (hashmap (make-default-comparator)) (lambda (results) 1))"#,
            "expected a procedure that accepts 2 arguments",
        ),
    ];
    for (expr, message) in cases {
        let ed = run_in_command(expr);
        assert!(has_error(&ed, message), "{expr}: {:?}", error_log(&ed));
    }

    let top_level = [
        (
            r#"(register-completion-source! "s" (lambda (id pane) 1) #:target 'buffer)"#,
            "expected a procedure that accepts 3 arguments",
        ),
        (
            r#"(register-completion-source! "s" (lambda (id pane prefix) 1) #:target 'buffer
                 #:cancel (lambda () 1))"#,
            "#:cancel: expected a procedure that accepts 1 argument",
        ),
        (
            "(picker-command-source (lambda () 1))",
            "argv-for must be a procedure of one argument",
        ),
    ];
    for (source, message) in top_level {
        let err = top_level_error(source);
        assert!(err.contains(message), "{source}: {err}");
    }
}

/// A lambda with a rest parameter, or a builtin, is handed over whatever its
/// count: the first can take the arguments, the second's count can't be read.
#[test]
fn a_variadic_lambda_or_a_builtin_is_accepted() {
    let ed = run_in_command(
        "(begin (on-next-char! (lambda (c . rest) 1)) (after! 1 (lambda rest 1)) (after! 1 list))",
    );
    assert!(error_log(&ed).is_empty(), "{:?}", error_log(&ed));
}
