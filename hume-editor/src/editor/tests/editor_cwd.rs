// Portable half of the editor-cwd tests; the tests that spawn programs by
// name live in `unix/editor_cwd.rs`.

use std::path::Path;

use super::*;

/// An editor whose `state.cwd` is `dir` while the process cwd stays where the
/// test binary started.
pub(in crate::editor::tests) fn editor_in(dir: &Path) -> Editor {
    let mut ed = editor_from("-[a]>bc\n");
    ed.state.cwd = canonical(dir);
    ed
}

pub(in crate::editor::tests) fn relative_display_path(ed: &mut Editor, tmp: &Path) -> String {
    log_probe(ed, tmp, "(buffer-display-path pane #:relative (cwd))")
}

#[test]
fn typed_cd_resolves_a_relative_argument_against_the_editor_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    let mut ed = editor_in(tmp.path());

    type_cmd(&mut ed, ":cd sub");

    assert_eq!(ed.state.cwd, canonical(&tmp.path().join("sub")));
}

#[test]
fn set_cwd_builtin_moves_the_editor_cwd_like_cd() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    let mut ed = editor_in(tmp.path());
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "go" "" (lambda () (set-cwd! (path-join (cwd) "sub"))))"#,
    );

    call(&mut ed, "go");

    assert_eq!(ed.state.cwd, canonical(&tmp.path().join("sub")));
}

#[test]
fn set_cwd_works_from_init() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    let mut ed = editor_in(tmp.path());

    run(&mut ed, tmp.path(), r#"(set-cwd! "sub")"#);

    assert_eq!(ed.state.cwd, canonical(&tmp.path().join("sub")));
}

#[test]
fn a_lock_on_a_relative_path_is_released_after_its_procedure_moves_the_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    let mut ed = editor_in(tmp.path());

    run(&mut ed, tmp.path(), "(import (hume install))");
    let out = log_probe(
        &mut ed,
        tmp.path(),
        r#"(begin
             (call-with-file-lock "lock" (lambda () (set-cwd! "sub")))
             (call-with-file-lock "../lock" (lambda () "released")))"#,
    );

    assert_eq!(out, "released");
}

#[test]
fn remove_dir_resolves_a_relative_path_against_the_editor_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("doomed")).unwrap();
    let mut ed = editor_in(tmp.path());

    let out = log_probe(
        &mut ed,
        tmp.path(),
        r#"(begin (remove-dir! "doomed") "deleted")"#,
    );

    assert_eq!(out, "deleted");
    assert!(!tmp.path().join("doomed").exists());
}

#[test]
fn relative_display_path_is_relative_to_the_editor_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    std::fs::write(tmp.path().join("sub").join("f.rs"), "x\n").unwrap();
    let mut ed = editor_in(tmp.path());
    type_cmd(&mut ed, ":e sub/f.rs");

    let shown = relative_display_path(&mut ed, tmp.path());

    assert_eq!(shown, Path::new("sub").join("f.rs").display().to_string());
}

#[test]
fn a_relative_base_is_taken_against_the_editor_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("sub")).unwrap();
    std::fs::write(tmp.path().join("sub").join("f.rs"), "x\n").unwrap();
    let mut ed = editor_in(tmp.path());
    type_cmd(&mut ed, ":e sub/f.rs");

    let shown = log_probe(
        &mut ed,
        tmp.path(),
        r#"(buffer-display-path pane #:relative "sub")"#,
    );

    assert_eq!(shown, "f.rs");
}

#[test]
fn relative_display_path_outside_the_cwd_is_the_display_path() {
    let cwd = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("f.rs");
    std::fs::write(&file, "x\n").unwrap();
    let mut ed = editor_in(cwd.path());
    type_cmd(&mut ed, &format!(":e {}", file.display()));
    let display = ed.doc().display_path().expect("a file buffer").to_string();

    let shown = relative_display_path(&mut ed, cwd.path());

    assert_eq!(shown, display);
}

#[test]
fn display_path_without_the_keyword_stays_absolute() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("f.rs"), "x\n").unwrap();
    let mut ed = editor_in(tmp.path());
    type_cmd(&mut ed, ":e f.rs");
    let display = ed.doc().display_path().expect("a file buffer").to_string();

    let shown = log_probe(&mut ed, tmp.path(), "(buffer-display-path pane)");

    assert_eq!(shown, display);
    assert_ne!(shown, "f.rs");
}

#[test]
fn relative_display_path_of_a_scratch_buffer_is_false() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_in(tmp.path());

    let shown = log_probe(
        &mut ed,
        tmp.path(),
        r#"(if (buffer-display-path pane #:relative (cwd)) "a path" "none")"#,
    );

    assert_eq!(shown, "none");
}
