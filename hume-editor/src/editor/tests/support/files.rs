//! Files, folders and repositories on disk.

use std::path::PathBuf;

use hume_platform::path::AbsolutePath;

use super::numbered_lines;

/// Write `content` to a temp file and return its path (kept alive by the
/// returned `TempPath`).
///
/// Returns `TempPath` rather than keeping the `NamedTempFile` open: on
/// Windows an open handle on the destination blocks the `MoveFileEx` replace
/// behind `write_file_atomic`, so any temp file the editor might write to
/// must not keep one held.
pub(in crate::editor::tests) fn temp_file(
    content: &str,
) -> (std::path::PathBuf, tempfile::TempPath) {
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), content).unwrap();
    let path = f.path().to_path_buf();
    (path, f.into_temp_path())
}

/// Fixture: 200 short lines, well past a 24-row terminal and each far under
/// 80 columns, so nothing soft-wraps whatever the buffer's wrap-mode default
/// and buffer lines map 1:1 to display lines.
pub(in crate::editor::tests) fn tall_file() -> (std::path::PathBuf, tempfile::TempPath) {
    temp_file(&numbered_lines(200))
}

/// A temp dir holding `foo.txt` (`disk`) and its crash dump (`dump`), each
/// only when given. Returns the dir and the path of `foo.txt`.
pub(crate) fn file_with_dump(
    disk: Option<&str>,
    dump: Option<&str>,
) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("foo.txt");
    if let Some(disk) = disk {
        std::fs::write(&path, disk).unwrap();
    }
    if let Some(dump) = dump {
        std::fs::write(crate::editor::buffer::dump_path_for(&path), dump).unwrap();
    }
    (dir, path)
}

/// `path`, which exists, with its symlinks resolved, as a buffer's path is.
pub(in crate::editor::tests) fn canonical(path: &std::path::Path) -> AbsolutePath {
    AbsolutePath::canonicalize(path).unwrap()
}

/// `base/relative`, created with its missing parents, as the canonical path
/// a buffer's folder is.
pub(in crate::editor) fn made_folder(base: &std::path::Path, relative: &str) -> AbsolutePath {
    let folder = base.join(relative);
    std::fs::create_dir_all(&folder).unwrap();
    canonical(&folder)
}

/// Makes `folder` the root of a git repository, creating it when absent.
pub(in crate::editor) fn make_repository(folder: &std::path::Path) {
    std::fs::create_dir_all(folder.join(".git")).unwrap();
}

/// Runs `git <args>` in `dir`, asserting success.
pub(in crate::editor::tests) fn git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} in {dir:?} failed");
}

/// `git init -q` plus a local commit identity: a fresh sandbox has neither,
/// and `git commit` fails without one.
pub(in crate::editor::tests) fn git_init(dir: &std::path::Path) {
    git(dir, &["init", "-q"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
}
