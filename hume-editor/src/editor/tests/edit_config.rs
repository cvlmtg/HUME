//! `:edit-config`: which file it opens, and saving a config file whose
//! directory does not exist yet.

use std::path::{Path, PathBuf};

use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;

use super::*;
use crate::cli::ConfigSource;

/// An editor whose config directory is `<root>/config/hume`, and that
/// directory, which is not created.
fn editor_with_config_dir(root: &Path) -> (Editor, PathBuf) {
    let dir = root.join("config").join("hume");
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = Dirs {
        config: Some(dir.clone()),
        ..Dirs::none()
    };
    (ed, dir)
}

/// Asserts that the focused buffer is bound to the file at `path`.
fn assert_editing(ed: &Editor, path: &Path) {
    let expected = AbsolutePath::rooted(path).resolve().unwrap();
    assert_eq!(ed.doc().path(), Some(&expected));
}

#[test]
fn opens_the_existing_init_scm() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, dir) = editor_with_config_dir(tmp.path());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("init.scm"), "(define a 1)\n").unwrap();

    type_cmd(&mut ed, ":edit-config");

    assert_editing(&ed, &dir.join("init.scm"));
    assert_eq!(ed.doc().text().to_string(), "(define a 1)\n");
}

/// Nothing reaches the disk until the save, which makes the missing config
/// directory along with the file.
#[test]
fn a_missing_init_scm_opens_empty_and_is_created_by_the_save() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, dir) = editor_with_config_dir(tmp.path());

    type_cmd(&mut ed, ":edit-config");

    assert_editing(&ed, &dir.join("init.scm"));
    assert_eq!(ed.doc().text().to_string(), "\n");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);

    type_text(&mut ed, "hello");
    type_cmd(&mut ed, ":w");
    ed.settle();

    assert_eq!(
        std::fs::read_to_string(dir.join("init.scm")).unwrap(),
        "hello\n"
    );
}

/// Only the config file gets its directory made: a mistyped path elsewhere,
/// or beside `init.scm`, is an error.
#[test]
fn a_save_elsewhere_makes_no_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, dir) = editor_with_config_dir(tmp.path());

    let paths = [tmp.path().join("typo").join("a.txt"), dir.join("other.scm")];
    for (path, failed) in paths.iter().zip(1u64..) {
        ed.execute_typed("write", Some(path.to_str().unwrap()))
            .expect("the write is requested");
        ed.settle();
        let errors = ed.state.message_log.totals().0;
        assert_eq!(errors, failed, "{}", path.display());
    }

    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn opens_the_file_config_names() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _) = editor_with_config_dir(tmp.path());
    let named = tmp.path().join("mine.scm");
    std::fs::write(&named, "(define b 2)\n").unwrap();
    ed.set_config_source(ConfigSource::File(named.clone()));

    type_cmd(&mut ed, ":edit-config");

    assert_editing(&ed, &named);
    assert_eq!(ed.doc().text().to_string(), "(define b 2)\n");
}

#[test]
fn opens_the_default_init_scm_under_no_config() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, dir) = editor_with_config_dir(tmp.path());
    ed.set_config_source(ConfigSource::Skip);

    type_cmd(&mut ed, ":edit-config");

    assert_editing(&ed, &dir.join("init.scm"));
}

#[test]
fn is_an_error_without_a_config_directory() {
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = Dirs::none();
    let before = ed.focused_buffer_id();

    type_cmd(&mut ed, ":edit-config");

    assert!(has_error(&ed, "no config directory"));
    assert_eq!(ed.focused_buffer_id(), before);
}
