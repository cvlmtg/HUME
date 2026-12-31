//! Unix-only headless tests, gated once at the `mod unix;` declaration in the
//! crate root.

use super::*;

/// Windows does not delete a directory a process works in.
#[test]
fn a_file_loads_by_absolute_path_after_the_working_directory_is_deleted() {
    let cwd = tempfile::tempdir().expect("create the working directory");
    let scripts = tempfile::tempdir().expect("create the scripts directory");
    let outer = scripts.path().join("outer.scm");
    std::fs::write(&outer, "(include \"inner.scm\")\n").expect("write the loaded file");
    std::fs::write(scripts.path().join("inner.scm"), "(set! loaded #t)\n")
        .expect("write the included file");
    let config = format!(
        r#"
(define loaded #f)
(define-command! "load-from-nowhere" "Delete the working directory, then load a file."
  (lambda (pane)
    (remove-dir! {:?})
    (load {:?})
    (when loaded (call! "delete-char-forward" pane))))
(bind-key! 'normal "Z" "load-from-nowhere")
"#,
        cwd.path(),
        outer
    );

    let run = run_headless_in(cwd.path(), &config, "Z", "");

    assert!(!cwd.path().exists());
    assert_eq!(run.exit_code, Some(0), "stderr:\n{}", run.stderr);
    assert_eq!(run.output.as_deref(), Some("ello\nworld\n"));
}
