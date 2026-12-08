//! Unix-only steel-stdlib-availability tests, gated once at the
//! `mod unix;` declaration in the parent.

use super::*;
use hume_platform::dirs::Dirs;

/// Pins a real gotcha in Steel's own `steel/process` stdlib: `child-stderr`
/// (and by extension `child-stdin`/`child-stdout`) must be captured
/// *before* calling `wait`: calling it after returns `#f` even though the
/// stream was piped. Also pins the stdin-close-for-EOF pattern needed
/// since stdin is not inherited by default. In-tree Scheme runs programs
/// through `run-capture!`, a native builtin closing the deadlock this shape
/// invites (see its own doc), but the full-trust plugin model leaves
/// `spawn-process` reachable from any user plugin, so the gotcha stays live
/// and worth pinning.
#[test]
fn child_stderr_must_be_captured_before_wait() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let mut null_host = NullHost;
    // Failure path: stdout+stderr+stdin all piped, stdin closed
    // immediately, wait for exit, read stderr on nonzero.
    let src = r#"
        (define builder
          (with-stdin-piped (with-stderr-piped (with-stdout-piped (command "sh" (list "-c" "echo err-marker 1>&2; exit 3"))))))
        (define spawned (spawn-process builder))
        (if (Ok? spawned)
            (let* ([child (Ok->value spawned)]
                   [stderr-port (child-stderr child)])
              (close-output-port (child-stdin child))
              (let ([wait-result (wait child)])
                (if (Ok? wait-result)
                    (let ([code (Ok->value wait-result)])
                      (if (= code 3)
                          (let ([stderr (read-port-to-string stderr-port)])
                            (if (string-contains? stderr "err-marker")
                                (begin)
                                (error (string-append "stderr missing marker: " stderr))))
                          (error (string-append "unexpected exit code: " (to-string code)))))
                    (error (to-string (Err->value wait-result))))))
            (error (to-string (Err->value spawned))))
    "#;
    host.eval_source(src, &mut null_host)
        .expect("spawn-process shape probe failed");
}

/// `run-capture!` covers the three outcomes it promises: success with the
/// captured stdout, a nonzero exit with the captured stderr, and a spawn
/// failure (a binary that does not exist) answering exit `#f`; `#:cwd` sets
/// where the child starts.
#[test]
fn run_capture_covers_success_failure_and_spawn_error() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let mut null_host = NullHost;
    let src = r#"
(let ([r (run-capture! "echo" (list "hello-world"))])
  (unless (and (string-contains? (hash-ref r 'stdout) "hello-world") (equal? (hash-ref r 'exit) 0))
    (error (string-append "success case: " (to-string r)))))

(let ([r (run-capture! "sh" (list "-c" "echo err-msg 1>&2; exit 3"))])
  (unless (and (string-contains? (hash-ref r 'stderr) "err-msg") (equal? (hash-ref r 'exit) 3))
    (error (string-append "nonzero-exit case: " (to-string r)))))

(let ([r (run-capture! "hume-definitely-not-a-real-binary-xyz" '())])
  (unless (not (hash-ref r 'exit))
    (error (string-append "spawn-failure case: " (to-string r)))))

(let ([r (run-capture! "pwd" '() #:cwd "/")])
  (unless (equal? (trim (hash-ref r 'stdout)) "/")
    (error (string-append "cwd case: " (to-string r)))))
"#;
    host.eval_source(src, &mut null_host)
        .expect("run-capture! assertions must pass");
}

/// A native builtin's error re-raised from an inner `with-handler` reaches
/// the outer one, the shape of a cleanup-and-reraise wrapper called from a
/// tolerant caller.
#[test]
#[ignore = "stock Steel 0.8.3 panics on a raise from a nested handler"]
fn native_error_reraised_from_a_handler_reaches_the_enclosing_handler() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let mut inline_host = crate::testing::null_host::RecordingInlineOutputHost::default();
    let src = r#"
        (define (inner-fetch)
          (with-handler
            (lambda (err) (raise-error err))
            (run-inline-output! "false" '())))

        (define (tolerant-outer)
          (with-handler (lambda (err) (error-object-message err)) (inner-fetch)))

        (define message (tolerant-outer))
        (if (string-contains? message "run-inline-output!: false failed")
            (begin)
            (error (string-append "outer handler saw: " message)))
    "#;
    host.eval_source(src, &mut inline_host)
        .expect("the outer handler must receive the re-raised native error");
}

#[test]
fn uncaught_native_error_propagates_one_hop_to_outer_tolerant_handler() {
    // Shape: the native-builtin-raising call (run-inline-output!) is NOT
    // wrapped by an inner with-handler at all; it propagates in one hop
    // straight to the outer tolerant handler.
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let mut inline_host = crate::testing::null_host::RecordingInlineOutputHost::default();
    let src = r#"
        (define (inner-fetch)
          (run-inline-output! "false" '()))

        (define (tolerant-outer)
          (with-handler (lambda (err) #f) (inner-fetch)))

        (tolerant-outer)
    "#;
    host.eval_source(src, &mut inline_host)
        .expect("uncaught native error one-hop propagation to outer handler failed");
}

/// `dynamic-wind`'s after thunk runs when its body raises a native error
/// that an outer `with-handler` catches.
#[test]
fn dynamic_wind_cleanup_runs_when_an_outer_handler_catches_the_bodys_error() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let mut inline_host = crate::testing::null_host::RecordingInlineOutputHost::default();
    let src = r#"
        (define cleanup-ran #f)
        (define (inner-fetch)
          (dynamic-wind
            (lambda () #t)
            (lambda () (run-inline-output! "false" '()))
            (lambda () (set! cleanup-ran #t))))

        (define (tolerant-outer)
          (with-handler (lambda (err) #f) (inner-fetch)))

        (tolerant-outer)
        (if cleanup-ran (begin) (error "cleanup did not run"))
    "#;
    host.eval_source(src, &mut inline_host)
        .expect("dynamic-wind's after thunk must run before the outer handler returns");
}

// ── Steel file-module isolation + prelude macro visibility ────────────────
//
// Two properties of steel-core's module system the plugin loading pipeline
// relies on:
//  1. Private helpers are isolated across modules.
//  2. A define-syntax macro defined globally (as the prelude does) is visible
//     inside a subsequently required module body.
//
// Not on Windows: path separators in Scheme string literals are not escaped.

#[test]
fn file_module_private_helpers_are_isolated() {
    use steel::rvals::SteelVal;
    use steel::steel_vm::engine::Engine;

    let dir = tempfile::tempdir().unwrap();

    // Two modules with the same private helper name, different return values.
    std::fs::write(
        dir.path().join("a.scm"),
        "(define (helper) \"A\")\n(define (a-result) (helper))\n(provide a-result)\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("b.scm"),
        "(define (helper) \"B\")\n(define (b-result) (helper))\n(provide b-result)\n",
    )
    .unwrap();

    let a_abs = dir.path().join("a.scm").canonicalize().unwrap();
    let b_abs = dir.path().join("b.scm").canonicalize().unwrap();

    let mut steel = Engine::new();
    steel
        .compile_and_run_raw_program(format!("(require \"{}\")", a_abs.display()))
        .expect("require a.scm failed");
    // Loading B last: if helpers collide, a-result would return "B".
    steel
        .compile_and_run_raw_program(format!("(require \"{}\")", b_abs.display()))
        .expect("require b.scm failed");

    let a_vals = steel
        .compile_and_run_raw_program("(a-result)".to_owned())
        .expect("a-result failed");
    let b_vals = steel
        .compile_and_run_raw_program("(b-result)".to_owned())
        .expect("b-result failed");

    assert!(
        matches!(a_vals.last(), Some(SteelVal::StringV(s)) if s.as_str() == "A"),
        "a-result should use A's private helper (\"A\"); got {:?}",
        a_vals.last()
    );
    assert!(
        matches!(b_vals.last(), Some(SteelVal::StringV(s)) if s.as_str() == "B"),
        "b-result should use B's private helper (\"B\"); got {:?}",
        b_vals.last()
    );
}

#[test]
fn file_module_relative_require_resolves_from_module_dir() {
    use steel::rvals::SteelVal;
    use steel::steel_vm::engine::Engine;

    let dir = tempfile::tempdir().unwrap();

    std::fs::write(
        dir.path().join("lib.scm"),
        "(define (lib-helper) \"from-lib\")\n(provide lib-helper)\n",
    )
    .unwrap();
    // plugin.scm uses a relative require, which should resolve against its own dir,
    // not the process working directory.
    std::fs::write(
        dir.path().join("plugin.scm"),
        "(require \"lib.scm\")\n(define (plugin-result) (lib-helper))\n(provide plugin-result)\n",
    )
    .unwrap();

    let plugin_abs = dir.path().join("plugin.scm").canonicalize().unwrap();

    // Process CWD is the workspace root, NOT the plugin dir.  The require
    // must still succeed because Steel resolves relative paths from the
    // requiring module's own path, not from CWD.
    let mut steel = Engine::new();
    steel
        .compile_and_run_raw_program(format!("(require \"{}\")", plugin_abs.display()))
        .expect("require plugin.scm failed");

    let vals = steel
        .compile_and_run_raw_program("(plugin-result)".to_owned())
        .expect("plugin-result failed");

    assert!(
        matches!(vals.last(), Some(SteelVal::StringV(s)) if s.as_str() == "from-lib"),
        "plugin-result should return \"from-lib\" via relative sub-require; got {:?}",
        vals.last()
    );
}

/// A `define-syntax` macro defined in a global eval (as the prelude does) must
/// be visible inside a subsequently `(require)`d module: that is how the
/// prelude serves plugin modules as well as `init.scm`.
#[test]
fn global_define_syntax_is_visible_inside_required_module() {
    use steel::rvals::SteelVal;
    use steel::steel_vm::engine::Engine;

    let dir = tempfile::tempdir().unwrap();

    let mut steel = Engine::new();

    // Define a macro globally, simulating what the prelude does.
    // id-macro! is the identity macro: (id-macro! x) => x.
    steel
        .compile_and_run_raw_program(
            "(define-syntax id-macro! (syntax-rules () ((_ x) x)))".to_owned(),
        )
        .expect("global macro definition must succeed");

    // Write a module whose top-level uses the globally-defined macro.
    // result is module-private; get-result wraps it so it can be called globally.
    std::fs::write(
        dir.path().join("mod.scm"),
        "(define result (id-macro! \"macro-expanded\"))\
         \n(define (get-result) result)\
         \n(provide get-result)\n",
    )
    .unwrap();
    let abs = dir.path().join("mod.scm").canonicalize().unwrap();

    steel
        .compile_and_run_raw_program(format!("(require \"{}\")", abs.display()))
        .expect("require failed: id-macro! not visible inside the module");

    let vals = steel
        .compile_and_run_raw_program("(get-result)".to_owned())
        .expect("get-result must be callable after require");

    assert!(
        matches!(vals.last(), Some(SteelVal::StringV(s)) if s.as_str() == "macro-expanded"),
        "id-macro! must have expanded inside the module; got {:?}",
        vals.last()
    );
}
