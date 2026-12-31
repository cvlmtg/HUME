use super::*;

// `:tutor` copies the lesson into `Dirs::tmp`, so every test gives its editor
// a tempdir of its own there.

/// An isolated runtime directory holding the tutor source, plus a `tmp`
/// directory of its own for the copy `:tutor` writes.
struct TutorGuard {
    runtime: tempfile::TempDir,
    tmp: tempfile::TempDir,
}

impl TutorGuard {
    fn new() -> Self {
        Self {
            runtime: tempfile::tempdir().unwrap(),
            tmp: tempfile::tempdir().unwrap(),
        }
    }

    fn runtime(&self) -> &std::path::Path {
        self.runtime.path()
    }

    /// `editor_from(marked)` pointed at this guard's runtime directory.
    fn editor(&self, marked: &str) -> Editor {
        let mut ed = editor_from(marked);
        ed.state.dirs = Dirs {
            runtime: Some(self.runtime.path().to_path_buf()),
            tmp: Some(self.tmp.path().to_path_buf()),
            ..Dirs::none()
        };
        ed
    }
}

const MARKER: &str = "=== HUME Tutor Test ===";
const STUB: &str = "=== HUME Tutor Test ===\nLesson 1\n";

/// Write STUB into `dir/tutor.rst` and return the canonical path of that file.
fn write_stub_tutor(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("tutor.rst");
    std::fs::write(&path, STUB).unwrap();
    std::fs::canonicalize(&path).unwrap()
}

// ── :tutor opens the lesson file as a tmp copy ────────────────────────────────

#[test]
fn tutor_opens_buffer_with_lesson_content() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());

    let mut ed = guard.editor("-[h]>ello\n");
    ed.execute_typed("tutor", None).unwrap();

    let text = ed.doc().text().rope().to_string();
    assert!(
        text.contains(MARKER),
        "tutor buffer must contain the lesson marker, got: {text:?}"
    );

    // Buffer path must be inside the injected tmp dir, not the runtime source dir.
    let buf_path = ed.doc().path().expect("tutor buffer must have a path set");
    assert!(
        buf_path.starts_with(std::fs::canonicalize(guard.tmp.path()).unwrap()),
        "tutor buffer path must be inside the injected tmp dir, got: {buf_path:?}"
    );
}

// ── :tutor is idempotent ──────────────────────────────────────────────────────

#[test]
fn tutor_is_idempotent() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());

    let mut ed = guard.editor("-[h]>ello\n");
    let count_before = ed.state.buffers.iter().count();

    ed.execute_typed("tutor", None).unwrap();
    let bid_first = ed.focused_buffer_id();
    let count_after_first = ed.state.buffers.iter().count();

    ed.execute_typed("tutor", None).unwrap();
    let bid_second = ed.focused_buffer_id();
    let count_after_second = ed.state.buffers.iter().count();

    assert_eq!(
        count_after_first,
        count_before + 1,
        "first :tutor must open exactly one new buffer"
    );
    assert_eq!(
        count_after_second, count_after_first,
        "second :tutor must not open another buffer"
    );
    assert_eq!(
        bid_first, bid_second,
        "second :tutor must switch to the same buffer, not open a duplicate"
    );
}

/// Both of `:tutor`'s switches, to a fresh copy and to the copy already
/// open, record a jump back.
#[test]
fn tutor_records_a_jump() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());

    let mut ed = guard.editor("-[h]>ello\n");
    let first = ed.focused_buffer_id();
    ed.execute_typed("tutor", None).unwrap();
    let tutor = ed.focused_buffer_id();
    ed.handle_key(key_ctrl('o'));
    assert_eq!(ed.focused_buffer_id(), first, "Ctrl-o after a fresh :tutor");

    ed.execute_typed("tutor", None).unwrap();
    assert_eq!(ed.focused_buffer_id(), tutor);
    ed.handle_key(key_ctrl('o'));
    assert_eq!(
        ed.focused_buffer_id(),
        first,
        "Ctrl-o after :tutor reopens it"
    );
}

// ── after :bd!, :tutor opens a fresh buffer ───────────────────────────────────

#[test]
fn tutor_after_bd_opens_fresh() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());

    let mut ed = guard.editor("-[h]>ello\n");
    ed.execute_typed("tutor", None).unwrap();
    let bid_first = ed.focused_buffer_id();

    // Force-close the tutor buffer.
    ed.execute_typed("bd!", None).unwrap();

    ed.execute_typed("tutor", None).unwrap();
    let bid_second = ed.focused_buffer_id();

    assert_ne!(
        bid_first, bid_second,
        ":tutor after :bd! must open a new buffer (different BufferId)"
    );
    assert!(
        ed.doc().text().rope().to_string().contains(MARKER),
        "fresh tutor buffer must still contain the lesson content"
    );
}

// ── after save-as, :tutor opens a fresh buffer at the tmp path ────────────────

#[test]
fn tutor_after_save_as_opens_fresh() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());

    let mut ed = guard.editor("-[h]>ello\n");
    ed.execute_typed("tutor", None).unwrap();
    let bid_first = ed.focused_buffer_id();
    let count_after_first = ed.state.buffers.iter().count();

    // Simulate save-as: change the tutor buffer's path to a different location.
    let elsewhere = guard.tmp.path().join("elsewhere.txt");
    std::fs::write(&elsewhere, STUB).unwrap();
    let elsewhere_canonical = std::fs::canonicalize(&elsewhere).unwrap();
    ed.mark_synced(
        ed.focused_buffer_id(),
        crate::editor::buffer::BufferFile::at(elsewhere_canonical),
    );

    // :tutor should now find nothing at the canonical tmp path and open a new buffer.
    ed.execute_typed("tutor", None).unwrap();
    let bid_second = ed.focused_buffer_id();

    assert_ne!(
        bid_first, bid_second,
        ":tutor after save-as must open a new buffer at the canonical tmp path"
    );
    assert_eq!(
        ed.state.buffers.iter().count(),
        count_after_first + 1,
        "a second tutor buffer must have been opened"
    );
    assert!(
        ed.doc().text().rope().to_string().contains(MARKER),
        "new tutor buffer must contain lesson content"
    );
}

// ── tutor buffer is editable ──────────────────────────────────────────────────

#[test]
fn tutor_buffer_is_editable() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());

    let mut ed = guard.editor("-[h]>ello\n");
    ed.execute_typed("tutor", None).unwrap();

    let before = ed.doc().text().rope().to_string();

    // Enter insert mode, type a character, exit.
    ed.handle_key(key('i'));
    ed.handle_key(key('Z'));
    ed.handle_key(key_esc());

    let after = ed.doc().text().rope().to_string();

    assert_ne!(
        before, after,
        "tutor buffer must be editable; text must change after insert"
    );
    assert!(
        after.contains('Z'),
        "inserted character 'Z' must appear in the buffer"
    );
}

// ── missing tutor.rst produces a clear error ──────────────────────────────────

#[test]
fn tutor_missing_file_returns_error() {
    // Do NOT write tutor.rst: the runtime directory is empty.
    let guard = TutorGuard::new();

    let mut ed = guard.editor("-[h]>ello\n");
    let count_before = ed.state.buffers.iter().count();

    let result = ed.execute_typed("tutor", None);

    assert!(
        result.is_err(),
        ":tutor on a missing file must return an error"
    );
    let msg = result.unwrap_err().message().to_owned();
    assert!(
        msg.contains("tutor.rst not found"),
        "error message must mention 'tutor.rst not found', got: {msg:?}"
    );
    assert_eq!(
        ed.state.buffers.iter().count(),
        count_before,
        "no new buffer must be created when tutor.rst is missing"
    );
}

// ── :w writes to tmp, not to the install source ───────────────────────────────

#[test]
fn tutor_save_does_not_overwrite_source() {
    let guard = TutorGuard::new();
    let source_path = guard.runtime().join("tutor.rst");
    std::fs::write(&source_path, STUB).unwrap();

    let mut ed = guard.editor("-[h]>ello\n");
    ed.execute_typed("tutor", None).unwrap();

    // Edit the tutor buffer.
    ed.handle_key(key('i'));
    ed.handle_key(key('Z'));
    ed.handle_key(key_esc());

    // Save via :w (no-arg write to the buffer's own path, which is the tmp copy).
    ed.execute_typed("w", None).unwrap();
    ed.settle();

    // The install source must be unchanged.
    let source_on_disk = std::fs::read_to_string(&source_path).unwrap();
    assert_eq!(
        source_on_disk, STUB,
        ":w must not modify the install source; source still has original content"
    );
    assert!(
        !source_on_disk.contains('Z'),
        "the edited character must not appear in the install source"
    );

    // The tmp copy must have the edit.
    let tmp_path = ed.doc().path().expect("tutor buffer must have a path");
    let tmp_on_disk = std::fs::read_to_string(tmp_path).unwrap();
    assert!(
        tmp_on_disk.contains('Z'),
        "the edited character must appear in the tmp copy after :w"
    );
}

// ── the lesson's folder and trust ─────────────────────────────────────────────

/// The folder `:tutor` copies the lesson into.
fn lesson_folder(ed: &Editor) -> AbsolutePath {
    ed.doc().path().unwrap().parent_dir().unwrap()
}

/// The lesson has the user install a grammar, which a plugin does by
/// running programs and writing files. The folder is one HUME has just made
/// for itself alone, so it is one of HUME's own while HUME runs, and no
/// answer of the user's.
#[test]
fn the_folder_tutor_makes_for_the_lesson_runs_code_with_no_answer() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());
    let mut ed = guard.editor("-[h]>ello\n");
    ed.state.trust = crate::editor::trust::FolderTrust::default();

    ed.execute_typed("tutor", None).unwrap();
    let lesson = ed.focused_buffer_id();

    assert!(ed.state.runs_code_from(&lesson_folder(&ed)));
    ed.execute_typed("trusted-folders", None).unwrap();
    assert_eq!(ed.focused_buffer_id(), lesson, "no folder is listed");
}

/// A folder of that name with `mode`, there before `:tutor` runs.
fn planted_lesson_folder(guard: &TutorGuard, mode: u32) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let planted = guard
        .tmp
        .path()
        .join(format!("hume-{}", std::process::id()));
    std::fs::create_dir(&planted).unwrap();
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(mode)).unwrap();
    planted
}

/// A folder already there, the user's alone, is one an earlier HUME left.
/// It holds what that one put in it, so it is used and not trusted.
#[test]
fn a_lesson_folder_tutor_did_not_make_is_not_trusted() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());
    planted_lesson_folder(&guard, 0o700);
    let mut ed = guard.editor("-[h]>ello\n");
    ed.state.trust = crate::editor::trust::FolderTrust::default();

    ed.execute_typed("tutor", None).unwrap();

    assert!(!ed.state.runs_code_from(&lesson_folder(&ed)));
}

/// In a shared temp directory someone else can make the folder first and
/// put a link in it for the lesson's copy to follow.
#[test]
fn tutor_writes_nothing_into_a_lesson_folder_others_can_write_to() {
    let guard = TutorGuard::new();
    write_stub_tutor(guard.runtime());
    let planted = planted_lesson_folder(&guard, 0o777);
    let victim = guard.tmp.path().join("victim.txt");
    std::fs::write(&victim, "mine\n").unwrap();
    std::os::unix::fs::symlink(&victim, planted.join("tutor.rst")).unwrap();
    let mut ed = guard.editor("-[h]>ello\n");

    let refused = ed
        .execute_typed("tutor", None)
        .expect_err("the folder is not the user's alone");

    let refused = format!("{refused:?}");
    assert!(refused.contains("hume-"), "{refused}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "mine\n");
}
