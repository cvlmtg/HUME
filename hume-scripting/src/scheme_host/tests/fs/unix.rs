//! Unix-only tests, gated once at the `mod unix;` declaration in the
//! parent: symlinks, directory permissions, root-anchored paths and a `..`
//! after a missing folder.

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use hume_core::Severity;

use super::*;

/// What `(first-path-outside srv (list path))` answers under `tmp`: the
/// path's text, or `None` for `#f`.
fn first_outside(tmp: &tempfile::TempDir, path: &str) -> Result<Option<String>, Halted> {
    let (mut host, mut editor) = (fs_host(), site(tmp));
    let source = format!(
        "(first-path-outside {} (list {}))",
        script_path_literal(&tmp.path().join("srv")),
        script_path_literal(&tmp.path().join(path))
    );
    let ran = run_session_on(&mut host, &mut editor, &source);
    ran.outcome
        .map(|rooted| read_rooted(&host, &rooted, text_or_false))
}

#[test]
fn a_relative_link_that_stays_inside_is_not_outside() {
    let tmp = server_tree();
    symlink("../lib/x", tmp.path().join("srv/bin/x")).unwrap();
    assert_eq!(first_outside(&tmp, "srv/bin/x"), Ok(None));
}

#[test]
fn an_absolute_link_to_a_file_outside_is_outside() {
    let tmp = server_tree();
    symlink(tmp.path().join("outside"), tmp.path().join("srv/bin/x")).unwrap();
    assert_eq!(
        first_outside(&tmp, "srv/bin/x"),
        Ok(Some(
            tmp.path().join("srv/bin/x").to_string_lossy().into_owned()
        ))
    );
}

#[test]
fn a_dangling_link_to_a_path_outside_is_outside() {
    let tmp = server_tree();
    symlink("../../missing", tmp.path().join("srv/bin/x")).unwrap();
    assert_eq!(
        first_outside(&tmp, "srv/bin/x"),
        Ok(Some(
            tmp.path().join("srv/bin/x").to_string_lossy().into_owned()
        ))
    );
}

#[test]
fn a_symlink_cycle_raises_naming_the_path() {
    let tmp = server_tree();
    symlink("b", tmp.path().join("srv/bin/a")).unwrap();
    symlink("a", tmp.path().join("srv/bin/b")).unwrap();
    let Err(Halted::Error(report)) = first_outside(&tmp, "srv/bin/a") else {
        panic!("a cycle resolves to no path");
    };
    let cycle = tmp.path().join("srv/bin/a");
    assert!(
        report.starts_with(&format!("{}: ", cycle.display())),
        "the error names the path: {report}"
    );
}

/// Makes `dir` deletable again when the test ends, so the temp dir cleans up.
struct Unlock(PathBuf);

impl Drop for Unlock {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, PermissionsExt::from_mode(0o755));
    }
}

/// Fills `locked` with a file, then makes it read-only, so removing the
/// directory cannot empty it. `false` when the process can write there
/// anyway (root).
fn lock_dir(locked: &Path) -> bool {
    std::fs::create_dir_all(locked).unwrap();
    std::fs::write(locked.join("file"), "").unwrap();
    std::fs::set_permissions(locked, PermissionsExt::from_mode(0o555)).unwrap();
    std::fs::write(locked.join("probe"), "").is_err()
}

#[test]
fn replace_dir_succeeds_and_warns_when_the_old_contents_cannot_be_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, parent) = (tmp.path().join("stage/repo"), tmp.path().join("plugins"));
    let dest = parent.join("repo");
    dir_with(&src, "new");
    dir_with(&dest, "old");
    let _unlock = Unlock(parent.join("repo.replaced/locked"));
    if !lock_dir(&dest.join("locked")) {
        return;
    }
    let (mut host, mut editor) = (fs_host(), site(&tmp));

    replace_dir(&mut host, &mut editor, &src, &dest);

    assert_eq!(entries(&dest), ["new"]);
    let messages = host.take_pending_messages();
    let [(Severity::Warning, warning)] = &messages[..] else {
        panic!("one warning is logged: {messages:?}");
    };
    assert!(
        warning.contains("repo.replaced"),
        "the warning names the leftover backup: {warning}"
    );
}

#[test]
fn a_dest_that_names_no_directory_is_refused_without_being_a_file_error() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let source = format!(
        "(guard (e ((file-error? e) \"file\") (#t \"other\")) (replace-dir! {} \"/\") \"none\")",
        script_path_literal(&src)
    );
    assert_eq!(
        text_on(&mut host, &mut editor, &source),
        Some("other".to_owned())
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_data_file_is_not_found_by_the_lossy_text_of_a_non_utf8_name() {
    use std::os::unix::ffi::OsStrExt;
    let tmp = data_tree();
    std::fs::write(
        tmp.path()
            .join("data")
            .join(std::ffi::OsStr::from_bytes(b"z\xFF.scm")),
        "",
    )
    .unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    assert_eq!(
        text_on(&mut host, &mut editor, "(data-file \"data\" \"z\\xFFFD;\")"),
        None
    );
}

#[test]
fn symlinks_answer_as_the_link_and_as_what_it_points_at() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("d")).unwrap();
    std::fs::write(tmp.path().join("f"), "").unwrap();
    symlink("d", tmp.path().join("to-dir")).unwrap();
    symlink("f", tmp.path().join("to-file")).unwrap();
    symlink("gone", tmp.path().join("dangling")).unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    for (path, is_dir, is_file, is_symlink) in [
        ("d", true, false, false),
        ("f", false, true, false),
        ("to-dir", true, false, true),
        ("to-file", false, true, true),
        ("dangling", false, false, true),
        ("missing", false, false, false),
    ] {
        for (procedure, expected) in [
            ("dir?", is_dir),
            ("file?", is_file),
            ("symlink?", is_symlink),
        ] {
            holds_on(
                &mut host,
                &mut editor,
                &format!(
                    "(eq? ({procedure} {path:?}) {})",
                    if expected { "#t" } else { "#f" }
                ),
            );
        }
    }
}

/// Windows drops `missing/..` by name and finds `repo`.
#[test]
fn repository_root_is_false_past_a_missing_folder() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("repo/.git")).unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    holds_on(
        &mut host,
        &mut editor,
        "(eq? (repository-root \"missing/../repo\") #f)",
    );
}

#[test]
fn path_join_starts_over_at_a_root_anchored_segment() {
    let mut host = fs_host();
    assert_eq!(
        string_or_false(&mut host, "(path-join \"a\" \"/b\")"),
        Some("/b".to_owned())
    );
}

#[test]
fn a_root_anchored_path_is_absolute() {
    let mut host = fs_host();
    holds(&mut host, "(eq? (path-absolute? \"/a\") #t)");
}
