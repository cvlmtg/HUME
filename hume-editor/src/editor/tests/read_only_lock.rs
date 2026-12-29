use super::*;
use pretty_assertions::assert_eq;

/// `:ro` locks a buffer against edits, and `:ro` again unlocks it.
#[test]
fn ro_toggles_whether_the_buffer_takes_edits() {
    let mut ed = editor_from("-[h]>ello\nworld\n");
    type_cmd(&mut ed, ":ro");
    insta::assert_snapshot!(status(&ed), @"Read-only on");
    assert!(ed.doc().is_read_only());

    ed.handle_key(key('J'));
    assert_eq!(ed.doc().text().to_string(), "hello\nworld\n");
    assert_eq!(status(&ed), read_only_refusal(&ed));

    type_cmd(&mut ed, ":read-only");
    insta::assert_snapshot!(status(&ed), @"Read-only off");
    assert!(!ed.doc().is_read_only());
    ed.handle_key(key('J'));
    assert_eq!(ed.doc().text().to_string(), "hello world\n");
}

/// `:w` and `:w!` on a locked file are refused, `:wq!` keeps it open with
/// its changes, and `:w <path>` neither writes the path nor rebinds the
/// buffer to it.
#[test]
fn every_write_of_a_locked_file_is_refused() {
    let (mut ed, file) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.handle_key(key('d'));
    ed.execute_typed("ro", None).unwrap();
    let path = ed.doc().path().cloned();
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("copy.txt");

    for cmd in ["w", "w!", "wq", "wq!", &format!("w {}", target.display())] {
        let err = ed.execute_typed(cmd, None).expect_err(cmd);
        assert_eq!(err.message(), read_only_refusal(&ed), "{cmd}");
    }
    assert!(!ed.state.should_quit);
    assert!(focused_unsaved(&ed));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "hello\n");
    assert!(!target.exists());
    assert_eq!(ed.doc().path().cloned(), path);
    assert!(ed.doc().is_read_only());
}

/// A locked scratch buffer is not saved under a new name.
#[test]
fn a_locked_scratch_is_not_saved_as_a_file() {
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("ro", None).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("scratch.txt");

    let err = ed
        .execute_typed(&format!("w {}", target.display()), None)
        .expect_err("the save is refused");
    assert_eq!(err.message(), read_only_refusal(&ed));
    assert!(!target.exists());
    assert_eq!(ed.doc().path(), None);
}

/// `:wa` writes every other modified file, leaves a locked one unwritten,
/// and names it as skipped.
#[test]
fn write_all_leaves_a_locked_file_unwritten() {
    let (mut ed, locked) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.handle_key(key('d'));
    ed.execute_typed("ro", None).unwrap();
    let name = ed.doc().display_name();
    let (other, _other_tmp) = temp_file("world\n");
    ed.execute_typed(&format!("e {}", other.display()), None)
        .unwrap();
    ed.handle_key(key('d'));

    ed.execute_typed("wa", None).unwrap();
    ed.settle();

    assert_eq!(std::fs::read_to_string(&locked).unwrap(), "hello\n");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "orld\n");
    assert_eq!(status(&ed), format!("Skipped (read-only): {name}"));
}

/// `:wa` with a locked file as the only modified one still names it.
#[test]
fn write_all_names_a_locked_file_it_skips() {
    let (mut ed, locked) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.handle_key(key('d'));
    ed.execute_typed("ro", None).unwrap();

    ed.execute_typed("wa", None).unwrap();
    ed.settle();

    assert_eq!(std::fs::read_to_string(&locked).unwrap(), "hello\n");
    let name = ed.doc().display_name();
    assert_eq!(status(&ed), format!("Skipped (read-only): {name}"));
}

/// `:e!` reloads a locked file from disk, and the buffer stays locked.
#[test]
fn reloading_a_locked_file_keeps_the_lock() {
    let (mut ed, file) = editor_with_file("-[h]>ello\n", "hello\n");
    ed.execute_typed("ro", None).unwrap();
    std::fs::write(&file, "changed\n").unwrap();

    ed.execute_typed("e!", None).unwrap();

    assert_eq!(ed.doc().text().to_string(), "changed\n");
    assert!(ed.doc().is_read_only());
}

/// A view is always read-only: `:ro` and `:set buffer read-only=off` are
/// refused on it and change nothing.
#[test]
fn a_view_cannot_be_unlocked() {
    let mut ed = read_only_editor_from("-[h]>ello\n");

    type_cmd(&mut ed, ":ro");
    insta::assert_snapshot!(status(&ed), @"[view] is always read-only");
    let err = run_set(&mut ed, "buffer read-only=off").expect_err("the write is refused");
    insta::assert_snapshot!(err.message(), @"[view] is always read-only");
    assert!(ed.doc().is_read_only());
}

/// A view is read-only already, so locking it succeeds and changes nothing.
#[test]
fn a_view_takes_read_only_on() {
    let mut ed = read_only_editor_from("-[h]>ello\n");

    run_set(&mut ed, "buffer read-only=on").expect("the view takes the lock");
    assert!(ed.doc().is_read_only());
}
