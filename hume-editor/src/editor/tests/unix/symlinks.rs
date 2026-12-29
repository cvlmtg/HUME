//! Writing, reloading and opening through symlinks, and the file metadata a write keeps.

use super::*;
use pretty_assertions::assert_eq;

#[test]
fn write_preserves_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let (mut ed, tmp) = editor_with_file("-[h]>ello\n", "hello\n");

    // Set a non-default permission that differs from the tempfile default (0600).
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
    // Re-read metadata so the buffer's file captures the new permissions.
    ed.mark_synced(
        ed.focused_buffer_id(),
        crate::editor::buffer::BufferFile::on_disk_at(&tmp),
    );

    for ch in ":w".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();

    assert!(
        ed.state
            .status_msg
            .text()
            .unwrap_or("")
            .starts_with("Written")
    );
    let mode = std::fs::metadata(&tmp).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode, 0o644,
        "permissions must be preserved across atomic write"
    );
}

#[test]
fn write_follows_symlink() {
    use std::os::unix::fs::symlink;

    // Create the real file and a symlink pointing to it.
    let real = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(real.path(), "hello\n").unwrap();

    let link_dir = tempfile::tempdir().unwrap();
    let link_path = link_dir.path().join("link.txt");
    symlink(real.path(), &link_path).unwrap();

    // Open via the symlink: io::read_file should resolve it.
    let (_, meta) = hume_platform::io::read_file(&AbsolutePath::rooted(&link_path)).unwrap();
    assert_eq!(
        meta.resolved_path().to_path_buf(),
        std::fs::canonicalize(real.path()).unwrap()
    );

    let (text, sels) = parse_state("-[h]>ello\n");
    let mut ed = Editor::for_testing_file(
        test_fixtures::testing::state(text, sels),
        crate::editor::buffer::BufferFile::on_disk(meta, AbsolutePath::rooted(&link_path)).unwrap(),
    );

    for ch in ":w".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    ed.settle();

    assert!(
        ed.state
            .status_msg
            .text()
            .unwrap_or("")
            .starts_with("Written")
    );
    // The symlink must still exist and still be a symlink.
    assert!(
        link_path
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    // Content was written to the real file.
    assert_eq!(std::fs::read_to_string(real.path()).unwrap(), "hello\n");
}

/// A file opened through a symlink is detected by the name it was opened
/// as, while its identity is the file the link resolves to.
#[test]
fn edit_through_a_symlink_detects_the_language_by_the_typed_name() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    std::fs::write(&target, "fn main() {}\n").unwrap();
    let link = dir.path().join("link.rs");
    symlink(&target, &link).unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    crate::editor::tests::language::attach_host(&mut ed, "");
    ed.state
        .config
        .languages
        .register_identity("rust", &["rs"], &[], &[])
        .expect("a test identity registers");
    ed.execute_typed("e", Some(link.to_str().unwrap())).unwrap();
    ed.settle();

    let canonical = target.canonicalize().unwrap();
    assert_eq!(
        ed.doc().path().map(AbsolutePath::as_path),
        Some(canonical.as_path())
    );
    assert_eq!(
        ed.doc().file().map(|paths| paths.typed().as_path()),
        Some(link.as_path())
    );
    assert_eq!(ed.doc().language, ed.state.config.languages.id_of("rust"));
}

/// A file opened through a symlink is named by the path it was opened as,
/// so `:b` finds it by that name.
#[test]
fn a_symlinked_file_is_named_by_its_typed_path() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("bar.txt");
    std::fs::write(&target, "bar\n").unwrap();
    let link = dir.path().join("foo.txt");
    symlink(&target, &link).unwrap();
    let other = dir.path().join("other.txt");
    std::fs::write(&other, "other\n").unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(link.to_str().unwrap())).unwrap();
    let linked = ed.focused_buffer_id();
    assert_eq!(ed.doc().display_name(), "foo.txt");

    ed.execute_typed("e", Some(other.to_str().unwrap()))
        .unwrap();
    ed.execute_typed("b", Some("foo.txt")).unwrap();
    assert_eq!(ed.focused_buffer_id(), linked);
}

/// `:e` and `:e!` reload the buffer in place: the selections follow the
/// reloaded text, and the jump list gets no entry for the text before it.
#[test]
fn reload_records_no_jump() {
    let (mut ed, file) = editor_with_file("a\n-[b]>\n-{c}>\n", "a\nb\nc\n");
    let pid = ed.view.focused_pane();
    let jumps = ed.state.panes.entries[pid].jumps.len();

    std::fs::write(&file, "a\nB\nc\n").unwrap();
    ed.execute_typed("e", None).unwrap();
    assert_eq!(ed.doc().text().to_string(), "a\nB\nc\n");
    assert_eq!(ed.state.panes.entries[pid].jumps.len(), jumps, ":e");

    dirty_focused(&mut ed);
    std::fs::write(&file, "a\nbb\nc\n").unwrap();
    ed.execute_typed("e!", None).unwrap();
    assert_eq!(ed.doc().text().to_string(), "a\nbb\nc\n");
    assert_eq!(ed.state.panes.entries[pid].jumps.len(), jumps, ":e!");
}

/// A reload reads the file the buffer's path resolves to now: once that
/// file is a symlink, the buffer's identity is the link's target.
#[test]
fn reload_follows_a_file_replaced_by_a_symlink() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    std::fs::write(&a, "one\n").unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(a.to_str().unwrap())).unwrap();

    std::fs::rename(&a, &b).unwrap();
    symlink(&b, &a).unwrap();
    std::fs::write(&b, "two\n").unwrap();
    ed.execute_typed("e!", None).unwrap();

    assert_eq!(ed.doc().text().to_string(), "two\n");
    assert_eq!(
        ed.doc().path(),
        Some(&AbsolutePath::canonicalize(&b).unwrap())
    );
}

/// A reload that gives the buffer a new identity is a rename to its
/// language servers: the old URI is closed and the new one opened.
#[test]
fn reload_of_a_file_replaced_by_a_symlink_reopens_it_under_the_new_uri() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let mut rig = crate::editor::tests::lsp::rig::LspRig::rust(
        tmp.path(),
        "-[f]>n main() {}\n",
        serde_json::json!({ "capabilities": {} }),
    );
    let sid = rig.sid("rust-analyzer");
    let old_uri = rig.uri();
    let main = rig.root.join("src/main.rs");
    let real = rig.root.join("src/real.rs");
    std::fs::rename(&main, &real).unwrap();
    symlink(&real, &main).unwrap();

    rig.ed.execute_typed("e!", None).unwrap();

    let new_uri = rig.uri();
    assert_ne!(old_uri, new_uri);
    let closed = rig.sent(sid, "textDocument/didClose");
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["textDocument"]["uri"], old_uri.as_str());
    let opened: Vec<_> = rig
        .sent(sid, "textDocument/didOpen")
        .iter()
        .map(|p| p["textDocument"]["uri"].clone())
        .collect();
    assert_eq!(opened, vec![old_uri.as_str(), new_uri.as_str()]);
}

/// A buffer opened through `dir/link`, a symlink to `dir/a.txt` ("a"), whose
/// link then names `dir/b.txt` ("b") instead.
fn editor_on_a_retargeted_link() -> (Editor, tempfile::TempDir) {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
    std::fs::write(dir.path().join("b.txt"), "b\n").unwrap();
    let link = dir.path().join("link");
    symlink(dir.path().join("a.txt"), &link).unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(link.to_str().unwrap())).unwrap();
    std::fs::remove_file(&link).unwrap();
    symlink(dir.path().join("b.txt"), &link).unwrap();
    (ed, dir)
}

/// `:w` refuses once the buffer's link names another file, which the buffer
/// never read.
#[test]
fn write_refuses_after_the_link_is_retargeted() {
    let (mut ed, dir) = editor_on_a_retargeted_link();
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    ed.execute_typed("w", None).unwrap();
    ed.settle();

    assert!(status(&ed).contains("changed on disk"), "{}", status(&ed));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "a\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "b\n"
    );
}

/// `:w!` writes the file the link names now, and the buffer becomes it.
#[test]
fn forced_write_after_the_link_is_retargeted_writes_its_new_target() {
    let (mut ed, dir) = editor_on_a_retargeted_link();
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    ed.execute_typed("w!", None).unwrap();
    ed.settle();

    let b = dir.path().join("b.txt");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "xa\n");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
        "a\n"
    );
    assert_eq!(
        ed.doc().path(),
        Some(&AbsolutePath::canonicalize(&b).unwrap())
    );
}

/// `:checktime` asks about a buffer whose link names another file.
#[test]
fn checktime_asks_about_a_retargeted_link() {
    let (mut ed, _dir) = editor_on_a_retargeted_link();

    ed.execute_typed("checktime", None).unwrap();

    assert!(ed.state.input.confirm().is_some());
}

/// `:e!` reads the file the buffer's link names now.
#[test]
fn reload_reads_the_new_target_of_a_retargeted_link() {
    let (mut ed, dir) = editor_on_a_retargeted_link();

    ed.execute_typed("e!", None).unwrap();

    assert_eq!(ed.doc().text().to_string(), "b\n");
    assert_eq!(
        ed.doc().path(),
        Some(&AbsolutePath::canonicalize(&dir.path().join("b.txt")).unwrap())
    );
}

/// A forced write that gives the buffer a new identity is a rename to its
/// language servers: the old URI is closed and the new one opened.
#[test]
fn forced_write_through_a_file_replaced_by_a_symlink_reopens_it_under_the_new_uri() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let mut rig = crate::editor::tests::lsp::rig::LspRig::rust(
        tmp.path(),
        "-[f]>n main() {}\n",
        serde_json::json!({ "capabilities": {} }),
    );
    let sid = rig.sid("rust-analyzer");
    let old_uri = rig.uri();
    let main = rig.root.join("src/main.rs");
    let real = rig.root.join("src/real.rs");
    std::fs::rename(&main, &real).unwrap();
    symlink(&real, &main).unwrap();

    rig.ed.execute_typed("w!", None).unwrap();
    rig.ed.settle();

    assert!(std::fs::symlink_metadata(&main).unwrap().is_symlink());
    let new_uri = rig.uri();
    assert_ne!(old_uri, new_uri);
    let closed = rig.sent(sid, "textDocument/didClose");
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["textDocument"]["uri"], old_uri.as_str());
    let opened: Vec<_> = rig
        .sent(sid, "textDocument/didOpen")
        .iter()
        .map(|p| p["textDocument"]["uri"].clone())
        .collect();
    assert_eq!(opened, vec![old_uri.as_str(), new_uri.as_str()]);
}

/// A dangling symlink names the file a write through it creates, so it and
/// that file share one buffer.
#[test]
fn a_dangling_symlink_and_its_target_open_one_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.txt");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("e", Some(link.to_str().unwrap())).unwrap();
    let bid = ed.focused_buffer_id();

    ed.execute_typed("e", Some(target.to_str().unwrap()))
        .unwrap();
    assert_eq!(ed.focused_buffer_id(), bid);
    assert_eq!(
        ed.open_extra_file(&hume_platform::path::AbsolutePath::rooted(&target)),
        Some(bid)
    );
}

/// `:e` steps out of a symlink's target on `..`, as the OS does.
#[test]
fn open_steps_out_of_a_symlink_target_on_dot_dot() {
    let dir = dir_with_a_link_into_a_sibling();
    std::fs::write(dir.path().join("a/f.txt"), "in a\n").unwrap();
    std::fs::write(dir.path().join("b/f.txt"), "in b\n").unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    let typed = dir.path().join("a/link/../f.txt");
    ed.execute_typed("e", Some(typed.to_str().unwrap()))
        .unwrap();

    assert_eq!(ed.doc().text().to_string(), "in b\n");
}

/// `:w <path>` writes the file `:e <path>` would open: a `..` after a
/// symlink steps out of its target, so the buffer's name and the file its
/// writes reach agree.
#[test]
fn save_as_steps_out_of_a_symlink_target_on_dot_dot() {
    let dir = dir_with_a_link_into_a_sibling();
    let typed = dir.path().join("a/link/../f.txt");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("w", Some(typed.to_str().unwrap()))
        .unwrap();
    ed.settle();

    let written = dir.path().join("b/f.txt");
    assert_eq!(std::fs::read_to_string(&written).unwrap(), "hello\n");
    assert!(!dir.path().join("a/f.txt").exists());
    assert_eq!(
        ed.doc().path(),
        Some(&AbsolutePath::canonicalize(&written).unwrap())
    );
}

/// An export resolves its path the way a save-as does.
#[test]
fn export_steps_out_of_a_symlink_target_on_dot_dot() {
    let dir = dir_with_a_link_into_a_sibling();
    let typed = dir.path().join("a/link/../g.txt");

    let mut ed = editor_with_read_only_view("hello\n", "view");
    ed.execute_typed("w", Some(typed.to_str().unwrap()))
        .unwrap();
    ed.settle();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("b/g.txt")).unwrap(),
        "hello\n"
    );
    assert!(!dir.path().join("a/g.txt").exists());
}

/// `:w <path>` through a symlinked directory gives the buffer the resolved
/// file as its identity and the typed path as its name, together.
#[test]
fn save_as_through_a_symlinked_directory_rekeys_both_paths() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    symlink(&real, dir.path().join("linkdir")).unwrap();
    let typed = dir.path().join("linkdir").join("new.rs");

    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("w", Some(typed.to_str().unwrap()))
        .unwrap();
    ed.settle();

    let resolved = real.canonicalize().unwrap().join("new.rs");
    let buf = ed.doc();
    assert_eq!(
        buf.path().map(AbsolutePath::as_path),
        Some(resolved.as_path())
    );
    assert!(!buf.is_new_file());
    assert_eq!(
        buf.file().map(|paths| paths.typed().as_path()),
        Some(typed.as_path())
    );
    assert_eq!(
        buf.display_path(),
        Some(hume_platform::path::display_form(&typed).as_str())
    );
}
