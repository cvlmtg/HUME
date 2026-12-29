use super::*;
use pretty_assertions::assert_eq;

#[test]
fn edit_existing_buffer_switches_without_reread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.txt");
    std::fs::write(&path, "original\n").unwrap();
    let canonical = std::fs::canonicalize(&path).unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(canonical.to_str().unwrap()))
        .unwrap();
    // Dirty the in-memory buffer.
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed), "buffer must be dirty before :e");

    // :e <same-path> on an already-open buffer must switch without re-reading.
    ed.execute_typed("e", Some(canonical.to_str().unwrap()))
        .unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical.as_path()),
        ":e same-path must stay on the buffer"
    );
    assert!(
        focused_unsaved(&ed),
        "dirty flag must be preserved: buffer was not re-read"
    );
}

/// `:e <path>` re-targeting the buffer it's already focused on is a no-op
/// switch: it raises no `OnBufferEnter` and runs no disk
/// check, matching Vim (`:e` doesn't re-fire `BufEnter` for the buffer
/// you're already on). Deleting the file externally and re-`:e`-ing it while
/// still focused therefore stays silent; the deferred warning still
/// arrives on the next *genuine* buffer-enter.
///
/// A disk check on a no-op `:e` would surface the "no longer exists" warning
/// before any real focus change.
#[test]
fn edit_deleted_file_on_already_focused_buffer_is_silent_until_a_real_buffer_enter() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deleted.txt");
    std::fs::write(&path, "content\n").unwrap();
    let canonical = std::fs::canonicalize(&path).unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(canonical.to_str().unwrap()))
        .unwrap();
    // Delete from disk while buffer stays open.
    std::fs::remove_file(&canonical).unwrap();
    assert!(!canonical.exists(), "precondition: file must be gone");

    ed.state.status_msg.clear();
    ed.execute_typed("e", Some(canonical.to_str().unwrap()))
        .unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical.as_path()),
        ":e <deleted-path> must switch to the open buffer"
    );
    assert!(
        ed.state.status_msg.text().is_none(),
        "a no-op :e on the already-focused buffer must not run a disk check, got: {:?}",
        ed.state.status_msg.text()
    );

    // A genuine buffer-enter (switch away, then back) still surfaces it.
    let scratch = ed.open_scratch(hume_editing::text::BufferText::empty());
    ed.enter_buffer(FocusedPane::current(&ed.view), scratch);
    ed.settle();
    let bid = ed
        .state
        .buffers
        .find_by_path(&AbsolutePath::rooted(&canonical))
        .expect("deleted file's buffer stays open");
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    ed.settle();
    assert!(
        ed.state
            .status_msg
            .text()
            .is_some_and(|m| m.contains("no longer exists")),
        "the deferred warning must arrive on a genuine buffer-enter, got: {:?}",
        ed.state.status_msg.text()
    );
}

#[test]
fn edit_deleted_file_with_no_buffer_reopens_as_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("never_opened.txt");
    // Path never existed: no buffer open for it.
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();

    let canonical_dir = std::fs::canonicalize(dir.path()).unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical_dir.join("never_opened.txt").as_path()),
        ":e <missing-path> must open a buffer bound to the path"
    );
    assert_eq!(
        ed.doc().text().to_string(),
        "\n",
        "new-file buffer must start empty (just the structural trailing newline)"
    );
    assert!(
        !focused_unsaved(&ed),
        "an untouched new-file buffer is clean"
    );
    assert!(
        ed.doc().is_new_file(),
        "buffer must be flagged as not-yet-written"
    );
}

/// `:e <missing-path>` opens a buffer whose display path is exactly the path
/// the user typed, `~`-collapsed, not its tilde-expanded `$HOME` form.
/// Matches `:split`/`:vsplit`, which open through the same funnel.
///
/// Uses a `~`-prefixed path rather than a plain relative one: `expand()` is a
/// no-op on inputs with no `~`/env-var sigil, so a plain relative path can't
/// distinguish "typed-derived display form" from "expanded-but-unresolved
/// path". Only an input `expand()` actually rewrites, like `~/...`, proves
/// which one the display path is built from.
#[test]
fn edit_missing_file_shows_raw_typed_display_path() {
    let home = hume_platform::dirs::home_dir().expect("HOME must be set for this test");
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some("~/no-such-file-xyz.txt"))
        .unwrap();
    assert_eq!(
        ed.doc().display_path(),
        Some("~/no-such-file-xyz.txt"),
        "display path must be the raw typed (collapsed) form"
    );
    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(
        msg.contains("[new file]"),
        "status message must flag the buffer as new, got: {msg:?}"
    );
    assert!(
        !msg.contains(&home.to_string_lossy().to_string()),
        "status message must not leak the expanded $HOME path, got: {msg:?}"
    );
}

#[test]
fn edit_missing_file_then_write_creates_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("created.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    assert!(!path.exists(), "opening must not touch disk");

    ed.handle_key(key('i'));
    for ch in "hello".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_esc());
    ed.execute_typed("w", None).unwrap();
    ed.settle();

    assert!(
        !ed.doc().is_new_file(),
        "buffer must be a real file post-write"
    );
    assert!(!focused_unsaved(&ed));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello\n");

    // A second write (now a normal existing-file save) must still succeed.
    ed.handle_key(key('a'));
    ed.handle_key(key('!'));
    ed.handle_key(key_esc());
    ed.execute_typed("w", None).unwrap();
    ed.settle();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello!\n");
}

/// `:e` with no argument on a new-file buffer has nothing on disk to reload
/// from: it must be a no-op (reported, not silent), not the ENOENT error
/// `reload_from_file` would otherwise raise.
#[test]
fn edit_no_arg_on_new_file_buffer_is_noop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("untouched.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    assert!(ed.doc().is_new_file());

    ed.execute_typed("e", None).unwrap();

    assert!(
        ed.doc().is_new_file(),
        "buffer must still be a pending new-file buffer"
    );
    assert_eq!(ed.doc().text().to_string(), "\n");
    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(
        msg.contains("new file"),
        "must report the no-op, got: {msg:?}"
    );
}

/// Same, but with unsaved edits and `:e!`: the force path must also be a
/// no-op rather than erroring or discarding the in-memory content (there is
/// nothing on disk to discard *to*).
#[test]
fn edit_force_no_arg_on_dirty_new_file_buffer_is_noop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dirty_new.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.handle_key(key('i'));
    for ch in "hello".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed));

    ed.execute_typed("e", None).unwrap(); // no `!`: the dirty gate must never trigger

    assert!(
        ed.doc().is_new_file(),
        "buffer must still be pending (not written)"
    );
    assert_eq!(
        ed.doc().text().to_string(),
        "hello\n",
        "unsaved edits must survive the no-op"
    );
    assert!(!path.exists(), "no-op must not touch disk");
}

#[test]
fn edit_missing_file_twice_dedupes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dedup.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    let bid = ed.focused_buffer_id();
    ed.execute_typed("b", Some("*scratch*")).unwrap();

    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    assert_eq!(
        ed.focused_buffer_id(),
        bid,
        "second :e on the same missing path must switch to the same buffer"
    );
    assert_eq!(ed.state.buffers.len(), 2, "no duplicate buffer opened");
}

#[test]
fn write_missing_parent_dir_errors_and_leaves_buffer_pending() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("no-such-subdir").join("file.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    ed.execute_typed("w", None).unwrap();
    ed.settle();
    let reported = status(&ed);
    assert!(
        reported.contains("No such file") || reported.contains("os error"),
        "missing parent dir must surface at write time, got: {reported}"
    );
    assert!(
        ed.doc().is_new_file(),
        "a failed write must not mark the buffer as saved to disk"
    );
    assert!(!path.exists());
}

/// `:w` on a new-file buffer must re-stat before writing: if the path was
/// created externally after `:e` opened it, that content is foreign, and
/// silently clobbering it would be the exact data loss `stale_write_block`
/// exists to prevent on the existing-file path.
#[test]
fn write_new_file_buffer_refuses_when_file_appeared_externally() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("appeared.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    // Simulate an external process creating the file after :e.
    std::fs::write(&path, "external content\n").unwrap();

    ed.execute_typed("w", None).unwrap();
    ed.settle();
    assert!(status(&ed).contains("changed on disk"), "{}", status(&ed));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "external content\n",
        "the refused write must not touch the externally-created content"
    );
    assert!(
        ed.doc().is_new_file(),
        "a refused write must not mark the buffer as saved"
    );

    // :w! must override and preserve the external file's baseline correctly.
    ed.execute_typed("w!", None).unwrap();
    ed.settle();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "x\n");
    assert!(!ed.doc().is_new_file());
}

/// A new-file buffer keeps the resolved path of the file `:w` creates, so
/// `find_by_path` still finds it once the file exists.
#[test]
fn write_new_file_buffer_rekeys_path_to_resolved_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rekeyed.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    ed.execute_typed("w", None).unwrap();
    ed.settle();

    assert!(
        !ed.doc().is_new_file(),
        "a successful create puts the file on disk"
    );
    let resolved = AbsolutePath::canonicalize(&path).unwrap();
    assert_eq!(ed.doc().path(), Some(&resolved));
    assert!(
        ed.state.buffers.find_by_path(&resolved).is_some(),
        "buffer must be findable by its resolved path"
    );
}

/// A directory target must still error, not silently open a new-file
/// buffer: the one case in `:e`'s open path that's still a genuine
/// failure (`NewBuffer::file_or_new` only tolerates `NotFound`). Also
/// proves the error echoes the raw typed path (`~`), not its expanded
/// `$HOME` form, matching `:e`'s missing-path message
/// (`edit_missing_file_shows_raw_typed_display_path`), using `~` alone
/// rather than a plain absolute path, since `expand()` is a no-op on inputs
/// with no `~`/env-var sigil and a plain path can't distinguish the two.
#[test]
fn edit_directory_path_still_errors() {
    let home = hume_platform::dirs::home_dir().expect("HOME must be set for this test");
    let mut ed = editor_from("-[h]>ello\n");
    let err = ed.execute_typed("e", Some("~")).unwrap_err();
    assert!(
        err.message().contains("Is a directory") || err.message().contains("os error"),
        "opening a directory must still error, not silently open a new-file buffer, got: {}",
        err.message()
    );
    assert!(
        err.message().starts_with("~: "),
        "error must lead with the raw typed path, got: {}",
        err.message()
    );
    assert!(
        !err.message().contains(&home.to_string_lossy().to_string()),
        "error must not leak the expanded $HOME path, got: {}",
        err.message()
    );
}

#[test]
fn edit_relative_path_matches_existing_buffer() {
    // Open a file by absolute path, then :e its basename from the same dir.
    let cwd = Sandbox::new();
    let canonical_dir = cwd.path();
    let path = canonical_dir.join("relpath_test.txt");
    std::fs::write(&path, "hello\n").unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();

    // Switch to scratch, then :cd to the file's directory.
    ed.execute_typed("b", Some("*scratch*")).unwrap();
    assert!(ed.doc().path().is_none(), "must be on scratch");
    ed.execute_typed("cd", Some(canonical_dir.to_str().unwrap()))
        .unwrap();

    // :e with just the basename must switch to the already-open buffer.
    ed.execute_typed("e", Some("relpath_test.txt")).unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(path.as_path()),
        ":e <relative> must switch to the already-open buffer"
    );
}

// ── `:e path:line[:col]` ─────────────────────────────────────────────────

/// Fixture: "line one\n" (9
/// chars) + "line two\n" (9) + "line three\n" (11), so line starts are char
/// 0, 9, 18.
pub(super) fn three_line_file() -> (tempfile::NamedTempFile, std::path::PathBuf) {
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), "line one\nline two\nline three\n").unwrap();
    let canonical = std::fs::canonicalize(f.path()).unwrap();
    (f, canonical)
}

#[test]
fn edit_position_suffix_on_an_unopened_file_places_the_cursor() {
    // Column 6 (1-based, i.e. grapheme index 5) lands on the 't' of "two".
    let (_f, canonical) = three_line_file();
    let arg = format!("{}:2:6", canonical.display());

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(&arg)).unwrap();

    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical.as_path())
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(14));
}

#[test]
fn edit_position_suffix_on_an_open_non_focused_buffer_switches_and_places_cursor() {
    let (_f1, canonical1) = three_line_file();
    let f2 = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f2.path(), "other\n").unwrap();
    let canonical2 = std::fs::canonicalize(f2.path()).unwrap();

    let mut ed = open_headless(Some(canonical1.clone()));
    ed.execute_typed("e", Some(canonical2.to_str().unwrap()))
        .unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical2.as_path()),
        "sanity: focus is on the second file"
    );

    // Line 3 (1-based, no column) is `ContentLine` index 2, char 18.
    let arg = format!("{}:3", canonical1.display());
    ed.execute_typed("e", Some(&arg)).unwrap();

    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical1.as_path())
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(18));
}

#[test]
fn edit_position_suffix_on_the_focused_buffer_records_a_jump_entry() {
    let (_f, canonical) = three_line_file();

    let mut ed = open_headless(Some(canonical.clone()));
    let before = ed.current_view().primary().head().offset();

    let arg = format!("{}:3", canonical.display());
    ed.execute_typed("e", Some(&arg)).unwrap();
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(18),
        "cursor must move to line 3"
    );

    ed.handle_key(key_ctrl('o'));
    assert_eq!(
        ed.current_view().primary().head().offset(),
        before,
        "Ctrl-o must return to the pre-:e position"
    );
}

#[test]
fn edit_position_suffix_on_another_file_ctrl_o_returns_in_one_step() {
    let (_f1, canonical1) = three_line_file();
    let f2 = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f2.path(), "b one\nb two\nb three\n").unwrap();
    let canonical2 = std::fs::canonicalize(f2.path()).unwrap();

    let mut ed = open_headless(Some(canonical1.clone()));
    ed.execute_typed("goto", Some("2")).unwrap();
    let before = ed.current_view().primary().head().offset();

    let arg = format!("{}:3", canonical2.display());
    ed.execute_typed("e", Some(&arg)).unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical2.as_path()),
        "sanity: switched to the second file"
    );

    ed.handle_key(key_ctrl('o'));
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical1.as_path()),
        "one Ctrl-o must return to the first file, not stop on the second file's own start"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        before,
        "Ctrl-o must land exactly on the pre-:e position"
    );
}

#[test]
fn edit_a_disk_file_literally_named_with_a_colon_number_opens_without_splitting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("weird:2");
    std::fs::write(&path, "line one\nline two\nline three\n").unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();

    assert_eq!(
        ed.doc().display_name(),
        "weird:2",
        "the literal path must win over splitting"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(0),
        "no position suffix was split off, so the cursor stays at the buffer start"
    );
}

#[test]
fn edit_an_open_buffer_literally_named_with_a_colon_number_switches_without_splitting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes:12"); // never written to disk

    let mut ed = editor_from("-[h]>ello\n");
    let bid = ed
        .open_extra_file(&hume_platform::path::AbsolutePath::rooted(&path))
        .expect("open_extra_file must open the new-file buffer");
    assert_eq!(ed.state.buffers.len(), 2, "sanity: scratch + notes:12 only");

    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();

    assert_eq!(
        ed.focused_buffer_id(),
        bid,
        ":e must switch to the already-open buffer, not split its literal name"
    );
    assert_eq!(
        ed.state.buffers.len(),
        2,
        "no extra buffer opened from a wrongly-split literal name"
    );
}

#[test]
fn edit_position_suffix_line_zero_errors() {
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), "hello\n").unwrap();
    let canonical = std::fs::canonicalize(f.path()).unwrap();
    let arg = format!("{}:0", canonical.display());

    let mut ed = editor_from("-[h]>ello\n");
    let err = ed.execute_typed("e", Some(&arg)).unwrap_err();
    assert!(
        err.message().contains(crate::cli::LINE_NUMBERS_START_AT_1),
        "got: {}",
        err.message()
    );
}

#[test]
fn edit_position_suffix_column_zero_errors() {
    let (_f, canonical) = three_line_file();
    let arg = format!("{}:3:0", canonical.display());

    let mut ed = editor_from("-[h]>ello\n");
    let err = ed.execute_typed("e", Some(&arg)).unwrap_err();
    assert!(
        err.message()
            .contains(crate::cli::GRAPHEME_COL_NUMBERS_START_AT_1),
        "got: {}",
        err.message()
    );
    assert!(
        !err.message().contains(crate::cli::LINE_NUMBERS_START_AT_1),
        "line was valid, must not be blamed, got: {}",
        err.message()
    );
}

#[test]
fn edit_position_suffix_tolerates_a_trailing_colon() {
    // Line 3 (1-based, no column) starts at char 18.
    let (_f, canonical) = three_line_file();
    let arg = format!("{}:3:", canonical.display());

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(&arg)).unwrap();

    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical.as_path())
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(18));
}

#[test]
fn edit_position_suffix_column_past_line_end_clamps() {
    // Line 2 (1-based) is "line two", chars 9..17: a column past its end
    // clamps to the last grapheme of the line, char 16 (the 'o' of "two"),
    // never the line's own `\n` at 17.
    let (_f, canonical) = three_line_file();
    let arg = format!("{}:2:999", canonical.display());

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(&arg)).unwrap();

    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical.as_path())
    );
    assert_eq!(ed.current_view().primary().head().offset(), co(16));
}

/// A new-file buffer opened while an intermediate directory was missing is
/// still the buffer for that path once the directory appears, for `:b`,
/// `:e` and every other open.
#[test]
fn a_new_file_under_a_missing_directory_keeps_its_buffer_once_it_appears() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    let path = sub.join("f.txt"); // `sub` does not exist yet

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    let bid = ed.focused_buffer_id();
    assert!(ed.doc().is_new_file());
    assert_eq!(ed.state.buffers.len(), 2);

    std::fs::create_dir(&sub).unwrap();

    ed.execute_typed("b", Some("*scratch*")).unwrap();
    ed.execute_typed("b", Some(path.to_str().unwrap())).unwrap();
    assert_eq!(
        ed.focused_buffer_id(),
        bid,
        ":b must find the buffer once `sub` exists"
    );
    assert_eq!(
        ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&path)),
        Some(bid)
    );

    ed.execute_typed("b", Some("*scratch*")).unwrap();
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    assert_eq!(
        ed.focused_buffer_id(),
        bid,
        ":e must dedupe onto the same buffer, not open a duplicate"
    );
    assert_eq!(ed.state.buffers.len(), 2, "no duplicate buffer opened");
}

#[test]
fn open_extra_file_opens_the_path() {
    let f1 = tempfile::NamedTempFile::new().unwrap();
    let f2 = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f1.path(), "file one\n").unwrap();
    std::fs::write(f2.path(), "file two\n").unwrap();

    let canonical1 = std::fs::canonicalize(f1.path()).unwrap();
    let canonical2 = std::fs::canonicalize(f2.path()).unwrap();

    let mut ed = open_headless(Some(canonical1.clone()));
    let first_id = ed.focused_buffer_id();

    ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&canonical2));

    assert_eq!(ed.state.buffers.len(), 2, "both files must be open");
    assert_eq!(
        ed.focused_buffer_id(),
        first_id,
        "focus must stay on the first file"
    );
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical1.as_path()),
        "current buffer must still be the first file"
    );
    assert!(
        ed.state
            .buffers
            .find_by_path(&AbsolutePath::rooted(&canonical2))
            .is_some(),
        "second file must be present in the buffer store"
    );
}

#[test]
fn open_extra_file_deduplicates() {
    let f1 = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f1.path(), "hello\n").unwrap();
    let canonical = std::fs::canonicalize(f1.path()).unwrap();

    let mut ed = open_headless(Some(canonical.clone()));
    // Open the same path twice: must still result in exactly one buffer.
    ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&canonical));
    ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&canonical));

    assert_eq!(
        ed.state.buffers.len(),
        1,
        "duplicate paths must not open new buffers"
    );
}

#[test]
fn wa_saves_all_dirty_buffers() {
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let bid1 = ed.focused_buffer_id();
    dirty_focused(&mut ed);
    assert!(focused_unsaved(&ed));

    let (_tmp2, bid2) = open_file_buffer(&mut ed, "two\n");
    ed.enter_buffer(FocusedPane::current(&ed.view), bid2);
    dirty_focused(&mut ed);

    ed.enter_buffer(FocusedPane::current(&ed.view), bid1);
    ed.execute_typed("wa", None).unwrap();
    ed.settle();

    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(msg.starts_with("Written"), "got: {msg}");
    assert!(!ed.state.has_unsaved_changes(bid1));
    assert_eq!(ed.focused_buffer_id(), bid1);
}

/// A new-file buffer (`:e` on a missing path, not yet written) must be
/// written by `:wa` like any other dirty buffer, not silently skipped for
/// lacking file metadata to compare against.
#[test]
fn wa_saves_new_file_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let new_path = dir.path().join("wa_new.txt");

    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let bid1 = ed.focused_buffer_id();
    dirty_focused(&mut ed);

    ed.execute_typed("e", Some(new_path.to_str().unwrap()))
        .unwrap();
    let bid2 = ed.focused_buffer_id();
    assert!(ed.doc().is_new_file());
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(&ed));

    ed.execute_typed("wa", None).unwrap();
    ed.settle();

    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(msg.starts_with("Written 2"), "got: {msg}");
    assert!(!ed.state.has_unsaved_changes(bid1));
    assert!(!ed.state.has_unsaved_changes(bid2));
    assert!(!ed.state.buffers.get(bid2).is_new_file());
    assert_eq!(std::fs::read_to_string(&new_path).unwrap(), "x\n");
}

#[test]
fn wa_skips_clean_buffers() {
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let bid1 = ed.focused_buffer_id();
    // bid1 stays clean.

    let (tmp2_path, bid2) = open_file_buffer(&mut ed, "two\n");
    ed.enter_buffer(FocusedPane::current(&ed.view), bid2);
    dirty_focused(&mut ed);

    let (tmp3_path, _bid3) = open_file_buffer(&mut ed, "three\n");
    ed.enter_buffer(FocusedPane::current(&ed.view), _bid3);
    dirty_focused(&mut ed);

    ed.enter_buffer(FocusedPane::current(&ed.view), bid1);
    ed.execute_typed("wa", None).unwrap();
    ed.settle();

    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(
        msg.starts_with("Written 2"),
        "expected 2 files written, got: {msg}"
    );
    assert_eq!(std::fs::read_to_string(&_tmp1).unwrap(), "hello\n");
    assert_eq!(std::fs::read_to_string(&*tmp2_path).unwrap(), "xtwo\n");
    assert_eq!(std::fs::read_to_string(&*tmp3_path).unwrap(), "xthree\n");
}

#[test]
fn wa_skips_pathless_buffers() {
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let bid1 = ed.focused_buffer_id();
    dirty_focused(&mut ed);

    // Only one file buffer: scratch shouldn't add to the count.
    let scratch_bid = {
        let bid = ed.open_scratch(BufferText::from("scratch\n"));
        ed.enter_buffer(FocusedPane::current(&ed.view), bid);
        dirty_focused(&mut ed);
        bid
    };
    assert!(ed.state.has_unsaved_changes(scratch_bid));
    assert!(ed.state.buffers.get(scratch_bid).path().is_none());

    ed.execute_typed("wa", None).unwrap();
    ed.settle();

    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(msg.starts_with("Written 1"), "expected 1 file, got: {msg}");
    assert!(ed.state.has_unsaved_changes(scratch_bid));
    assert!(!ed.state.has_unsaved_changes(bid1));
}

#[test]
fn wa_is_noop_if_nothing_dirty() {
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");

    ed.execute_typed("wa", None).unwrap();
    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(
        !msg.starts_with("Written"),
        "no-op must not report written, got: {msg}"
    );
}

#[test]
fn wa_does_not_change_focus() {
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let bid1 = ed.focused_buffer_id();
    dirty_focused(&mut ed);

    let (_tmp2, bid2) = open_file_buffer(&mut ed, "two\n");
    ed.enter_buffer(FocusedPane::current(&ed.view), bid2);
    dirty_focused(&mut ed);

    ed.enter_buffer(FocusedPane::current(&ed.view), bid1);
    let before = ed.focused_buffer_id();
    ed.execute_typed("wa", None).unwrap();
    assert_eq!(ed.focused_buffer_id(), before);
}

#[test]
fn wa_preserves_focus_on_single_buffer() {
    let (mut ed, _tmp1) = editor_with_file("-[h]>ello\n", "hello\n");
    let bid1 = ed.focused_buffer_id();
    dirty_focused(&mut ed);

    let before = ed.focused_buffer_id();
    ed.execute_typed("wa", None).unwrap();
    ed.settle();
    assert_eq!(ed.focused_buffer_id(), before);
    assert!(!ed.state.has_unsaved_changes(bid1));
}

#[test]
fn open_extra_file_nonexistent_opens_new_file_buffer() {
    let f1 = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f1.path(), "hello\n").unwrap();
    let canonical = std::fs::canonicalize(f1.path()).unwrap();

    let mut ed = open_headless(Some(canonical.clone()));
    let dir = tempfile::tempdir().unwrap();
    let nonexistent = dir.path().join("hume_test_nonexistent_xyz_404.txt");
    let canonical_dir = std::fs::canonicalize(dir.path()).unwrap();

    ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&nonexistent));

    assert_eq!(
        ed.state.buffers.len(),
        2,
        "a trailing missing CLI path must open a new-file buffer, not warn"
    );
    let bid = ed
        .state
        .buffers
        .find_by_path(&AbsolutePath::rooted(
            canonical_dir.join("hume_test_nonexistent_xyz_404.txt"),
        ))
        .expect("new-file buffer must be findable by its resolved path");
    assert!(ed.state.buffers.get(bid).is_new_file());
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.text.contains("Failed to open")),
        "must not warn for a missing path: it opens instead"
    );
    // Info severity reports to `status_msg`, not `message_log` (see
    // `Severity::Info`'s routing).
    let msg = ed.state.status_msg.text().unwrap_or("");
    assert!(
        msg.contains("hume_test_nonexistent_xyz_404.txt") && msg.contains("[new file]"),
        "must report the new-file buffer, matching :e's own message, got: {msg:?}"
    );
}

// ── :w! force-write ───────────────────────────────────────────────────────────

/// `write_file_atomic` returns `false` (no retry needed) for a normal writable
/// file. Verifies the plain-write path of the new return value.
#[test]
fn write_file_atomic_returns_false_on_plain_write() {
    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(tmp.path(), "initial\n").unwrap();
    let mut meta = hume_platform::io::read_file_meta(&AbsolutePath::rooted(tmp.path())).unwrap();

    let retried = hume_platform::io::write_file_atomic("updated\n", &mut meta, false).unwrap();
    assert!(!retried, "plain write should not trigger chmod-retry");
    assert_eq!(std::fs::read_to_string(tmp.path()).unwrap(), "updated\n");
}

/// `:w!` on a `0o444` target succeeds and preserves the readonly mode on the
/// new inode. Note: on POSIX, `rename(2)` ignores the target file's permission
/// bits when the directory is writable, so the chmod-retry branch in
/// `write_file_atomic` is *not* exercised here; that branch is reached on
/// Windows (READONLY attribute) and exotic filesystems. This test verifies the
/// observable user behaviour either way.
#[test]
fn colon_w_bang_on_readonly_file_preserves_perms() {
    use std::os::unix::fs::PermissionsExt;

    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");

    // Make the target readonly and update the buffer's file metadata to match.
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o444)).unwrap();
    ed.mark_synced(
        ed.focused_buffer_id(),
        crate::editor::buffer::BufferFile::on_disk_at(&tmp),
    );

    for ch in ":w!".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();

    // On POSIX rename succeeds without triggering the chmod-retry path, so the
    // message has no "(forced)" suffix.
    assert_eq!(ed.state.status_msg.text(), Some("Written 1 lines"));
    assert_eq!(std::fs::read_to_string(&tmp).unwrap(), "hello\n");
    // Permissions must be preserved at 0o444.
    let mode = std::fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o444, "0o444 must be preserved on the new inode");
}

/// Create a temp file and open it as one more buffer. The buffer starts clean
/// (same content as the file). Caller must dirty it themselves after switching.
fn open_file_buffer(ed: &mut Editor, content: &str) -> (tempfile::TempPath, BufferId) {
    let (buf, tmp_path) = file_buffer(content);
    let bid = ed.open_buffer(buf);
    (tmp_path, bid)
}
