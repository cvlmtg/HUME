use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use hume_platform::path::test_support::write_script;

use super::*;

mod commands;

// ── core:pickers — end-to-end plugin tests ────────────────────────────────────
//
// Loads the *real* runtime/plugins/core/pickers/plugin.scm (via
// `include_str!`) into an isolated runtime dir, then evaluates an
// init.scm that eagerly loads it, exercising the actual shipped file.
// The files picker's non-git branches run with an editor search path that
// holds no `git`, so the test decides which programs exist.

const PICKERS_PLUGIN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../runtime/plugins/core/pickers/plugin.scm"
));

/// Load the real `core:pickers` plugin, plus `extra_source` appended to the
/// same init.scm (evaluated after the plugin).
fn setup(guard: &RuntimeDirs, tmp: &Path, input: &str, extra_source: &str) -> Editor {
    setup_with_config(guard, tmp, input, None, extra_source)
}

/// Like `setup`, but passes `config_expr` (a Scheme expression, a hashmap
/// of `'untracked`) as `core:pickers`'s `#:config`.
fn setup_with_config(
    guard: &RuntimeDirs,
    tmp: &Path,
    input: &str,
    config_expr: Option<&str>,
    extra_source: &str,
) -> Editor {
    write_core_plugin(guard, "pickers", PICKERS_PLUGIN);
    // core:pickers' config validation depends on core:stdlib (see
    // plugin.scm's header); stage and load it first, same as core:git-diff.
    write_core_plugin(guard, "stdlib", STDLIB_PLUGIN);
    let mut ed = editor_from(input);
    ed.state.dirs = guard.dirs();
    let mut host = new_host(&ed);
    let load_pickers = match config_expr {
        Some(cfg) => format!("(load-plugin! \"core:pickers\" #:config {cfg})"),
        None => "(load-plugin! \"core:pickers\")".to_string(),
    };
    let source = format!("(load-plugin! \"core:stdlib\")\n{load_pickers}\n{extra_source}");
    eval_with_real_host(&mut ed, &mut host, &source, tmp);
    ed.scripting = Some(host);
    ed
}

// ── Files picker — git branch (full integration) ──────────────────────────────

#[test]
fn files_picker_in_git_repo_uses_git_index_and_opens_selection() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git(sandbox.raw(), &["init", "-q"]);
    std::fs::write(sandbox.raw().join("alpha.txt"), "").unwrap();
    std::fs::write(sandbox.raw().join("beta.txt"), "").unwrap();
    std::fs::write(sandbox.raw().join("cached.txt"), "").unwrap();
    git(sandbox.raw(), &["add", "cached.txt"]);
    std::fs::remove_file(sandbox.raw().join("cached.txt")).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('f'));
    drain_until_picker_total(&mut ed, 3);

    let picker = ed.state.input.picker().expect("picker open");
    assert_eq!(picker.prompt(), "files: ");
    let rows: Vec<&str> = picker.window(10).collect();
    assert!(
        rows.contains(&"cached.txt"),
        "only `git ls-files --cached` can list a file deleted from disk; \
         proves the git branch (not fd) ran; got {rows:?}"
    );

    for ch in "beta".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    let bid = ed.focused_buffer_id();
    let path = ed.state.buffers.get(bid).path().expect("buffer has a path");
    assert!(
        path.ends_with("beta.txt"),
        "Enter must open the selected file; got {path:?}"
    );
}

/// End-to-end proof that `(call! "stdlib/picker-keymap" ...)` reaches a real
/// picker through the full script round-trip (`picker-show!` →
/// `picker_keymap` decode → `PickerSession::binding_for` → the binding's
/// `picker-close!`). The Rust-level unit tests in `tests/picker.rs` cover
/// the dispatch mechanism itself with a synthetic session; this proves
/// `core:pickers`' actual shipped wiring, `stdlib/with-tab`'s `open-tab!`,
/// and the keymap's bindings all compose.
#[test]
fn files_picker_ctrl_t_opens_selection_in_a_new_tab() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git(sandbox.raw(), &["init", "-q"]);
    std::fs::write(sandbox.raw().join("alpha.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    let source_bid = ed.focused_buffer_id();
    let tabs_before = ed.state.tabs.len();

    ed.feed_key(key('z'));
    ed.feed_key(key('f'));
    drain_until_picker_total(&mut ed, 1);

    for ch in "alpha".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_ctrl('t'));
    ed.settle();

    assert!(
        ed.state.input.picker().is_none(),
        "Ctrl-t must close the picker"
    );
    assert_eq!(
        ed.state.tabs.len(),
        tabs_before + 1,
        "Ctrl-t must open a new tab"
    );
    let new_bid = ed.focused_buffer_id();
    assert_ne!(new_bid, source_bid, "the new tab views a different buffer");
    let path = ed
        .state
        .buffers
        .get(new_bid)
        .path()
        .expect("buffer has a path");
    assert!(
        path.ends_with("alpha.txt"),
        "Ctrl-t must open the selected file in the new tab; got {path:?}"
    );
    assert_eq!(
        ed.state.buffers.get(source_bid).text().to_string(),
        "hello\n",
        "the source tab's buffer must be untouched"
    );
}

/// A query matching nothing leaves the picker's payload false:
/// the handler places nothing for that case, so no stray tab opens.
#[test]
fn files_picker_ctrl_t_on_no_match_does_not_open_a_tab() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git(sandbox.raw(), &["init", "-q"]);
    std::fs::write(sandbox.raw().join("alpha.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    let tabs_before = ed.state.tabs.len();

    ed.feed_key(key('z'));
    ed.feed_key(key('f'));
    drain_until_picker_total(&mut ed, 1);
    // While the listing still runs, Ctrl-t waits for its rows.
    drain_until(&mut ed, source_detached);

    for ch in "zzz_no_such_file".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_ctrl('t'));
    ed.settle();

    assert!(
        ed.state.input.picker().is_none(),
        "Ctrl-t is still a terminal action even on no match"
    );
    assert_eq!(
        ed.state.tabs.len(),
        tabs_before,
        "a false payload must not open a tab"
    );
}

/// A pane too small to split refuses the split, and the pane that stayed
/// put keeps its buffer.
#[test]
fn files_picker_ctrl_v_in_a_too_narrow_pane_does_nothing() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git(sandbox.raw(), &["init", "-q"]);
    std::fs::write(sandbox.raw().join("alpha.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    let source_bid = ed.focused_buffer_id();
    let panes_before = ed.view.panes.len();

    frame(&mut ed, 20, 25); // width 20 < 2*MIN_PANE_WIDTH(10)+1 = 21

    ed.feed_key(key('z'));
    ed.feed_key(key('f'));
    drain_until_picker_total(&mut ed, 1);

    for ch in "alpha".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_ctrl('v'));
    ed.settle();

    assert!(
        ed.state.input.picker().is_none(),
        "Ctrl-v is still a terminal action even when the split is refused"
    );
    assert_eq!(
        ed.view.panes.len(),
        panes_before,
        "a refused split must not create a pane"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        source_bid,
        "the refused split's payload must not be opened in the pane that stayed put"
    );
    assert_eq!(
        ed.state.buffers.get(source_bid).text().to_string(),
        "hello\n",
        "the source pane's buffer must be untouched"
    );
}

/// The success-side counterpart of `files_picker_ctrl_v_in_a_too_narrow_pane_does_nothing`:
/// in a pane wide enough to split, Ctrl-v creates the new pane and opens the
/// selection there, leaving the source pane's buffer untouched.
#[test]
fn files_picker_ctrl_v_opens_selection_in_a_new_pane() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git(sandbox.raw(), &["init", "-q"]);
    std::fs::write(sandbox.raw().join("alpha.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    let source_bid = ed.focused_buffer_id();
    let panes_before = ed.view.panes.len();

    frame(&mut ed, 80, 25);

    ed.feed_key(key('z'));
    ed.feed_key(key('f'));
    drain_until_picker_total(&mut ed, 1);

    for ch in "alpha".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_ctrl('v'));
    ed.settle();

    assert!(
        ed.state.input.picker().is_none(),
        "Ctrl-v must close the picker"
    );
    assert_eq!(
        ed.view.panes.len(),
        panes_before + 1,
        "Ctrl-v must create exactly one new pane"
    );
    let new_bid = ed.focused_buffer_id();
    assert_ne!(new_bid, source_bid, "the new pane views a different buffer");
    let path = ed
        .state
        .buffers
        .get(new_bid)
        .path()
        .expect("buffer has a path");
    assert!(
        path.ends_with("alpha.txt"),
        "Ctrl-v must open the selected file in the new pane; got {path:?}"
    );
    assert_eq!(
        ed.state.buffers.get(source_bid).text().to_string(),
        "hello\n",
        "the source pane's buffer must be untouched"
    );
}

#[test]
fn files_picker_esc_dismisses_cleanly() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git(sandbox.raw(), &["init", "-q"]);
    std::fs::write(sandbox.raw().join("alpha.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    let starting_bid = ed.focused_buffer_id();

    ed.feed_key(key('z'));
    ed.feed_key(key('f'));
    drain_until(&mut ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) >= 1
    });

    ed.feed_key(key_esc());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    assert_eq!(
        ed.focused_buffer_id(),
        starting_bid,
        "Esc must not switch buffers"
    );

    // Keep interacting past the terminal action.
    ed.feed_key(key('i'));
    ed.feed_key(key('Z'));
    ed.feed_key(key_esc());
    let text = ed.state.buffers.get(starting_bid).text().to_string();
    assert!(
        text.contains('Z'),
        "keys after Esc must behave as plain input"
    );
}

// ── Files picker — non-git branches (no `git` on the search path) ─────────────

#[test]
fn files_picker_without_git_lists_fd_output() {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();

    let bin = tempfile::tempdir().unwrap();
    let fake_fd = bin.path().join("fd");
    std::fs::write(&fake_fd, "#!/bin/sh\nprintf 'one.txt\\0two.txt'\n").unwrap();
    std::fs::set_permissions(&fake_fd, std::fs::Permissions::from_mode(0o755)).unwrap();

    let sandbox = Sandbox::new();
    std::fs::write(sandbox.raw().join("one.txt"), "").unwrap();
    std::fs::write(sandbox.raw().join("two.txt"), "").unwrap();

    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state.dirs.search_path = Some(bin.path().into());
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    call(&mut ed, "pickers/files");
    drain_until_picker_total(&mut ed, 2);
    let picker = ed.state.input.picker().expect("picker open");
    assert_eq!(
        picker.window(10).collect::<Vec<_>>(),
        vec!["one.txt", "two.txt"]
    );

    ed.feed_key(key_enter());
    ed.settle();
    let bid = ed.focused_buffer_id();
    let path = ed.state.buffers.get(bid).path().expect("buffer has a path");
    assert!(path.ends_with("one.txt"), "got {path:?}");
}

#[test]
fn files_picker_without_git_or_fd_names_fd() {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let empty_bin = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state.dirs.search_path = Some(empty_bin.path().into());

    ed.state.status_msg.clear();
    call(&mut ed, "pickers/files");

    let msg = ed
        .state
        .status_msg
        .text()
        .map(str::to_owned)
        .expect("error must surface as a status message");
    assert!(msg.contains("fd"), "error must name fd; got: {msg}");
    assert!(ed.state.input.picker().is_none());
}

// ── Git-modified-files picker ──────────────────────────────────────────────────

#[test]
fn git_modified_picker_lists_changed_files_with_status_codes() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "a.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);
    // Unstaged modification to a committed, tracked file.
    std::fs::write(sandbox.raw().join("a.txt"), "hello\nworld\n").unwrap();
    // Staged, never-committed addition.
    std::fs::write(sandbox.raw().join("b.txt"), "").unwrap();
    git(sandbox.raw(), &["add", "b.txt"]);
    // Untracked.
    std::fs::write(sandbox.raw().join("c.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 3);

    let picker = ed.state.input.picker().expect("picker open");
    assert_eq!(picker.prompt(), "git: ");
    assert_eq!(picker.total_len(), 3);
    let rows: Vec<&str> = picker.window(10).collect();
    assert!(
        rows.contains(&" M a.txt"),
        "unstaged modification must show ' M'; got {rows:?}"
    );
    assert!(
        rows.contains(&"A  b.txt"),
        "staged addition must show 'A '; got {rows:?}"
    );
    assert!(
        rows.contains(&"?? c.txt"),
        "untracked file must show '??'; got {rows:?}"
    );
}

#[test]
fn git_modified_rows_keep_and_color_their_status() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "a.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);
    std::fs::write(sandbox.raw().join("a.txt"), "hello\nworld\n").unwrap();
    let long = "deeply/nested/directory/with/a/long/name.txt";
    std::fs::create_dir_all(sandbox.raw().join("deeply/nested/directory/with/a/long")).unwrap();
    std::fs::write(sandbox.raw().join(long), "").unwrap();
    git(sandbox.raw(), &["add", long]);

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 2);
    frame(&mut ed, 33, 12);

    let rows: Vec<String> = picker_view_rows(&ed)
        .into_iter()
        .map(|row| row.expect("rendered"))
        .collect();
    insta::assert_snapshot!(rows.join("\n"), @r"
     M a.txt
    A  …th/a/long/name.txt
    ");
    assert_picker_styles(
        &mut ed,
        &[
            (None, &[(1, 2, "diff.delta", None)][..]),
            (None, &[(0, 1, "diff.plus", None)][..]),
        ],
    );
}

/// A path cut at the front never keeps part of a character: the flag two
/// cells wide just past the cut is dropped whole.
#[test]
fn git_modified_rows_never_split_a_character_at_the_cut() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    let path = "dir/\u{1F1EE}\u{1F1F9}0123456789abc.txt";
    std::fs::create_dir_all(sandbox.raw().join("dir")).unwrap();
    std::fs::write(sandbox.raw().join(path), "").unwrap();
    git(sandbox.raw(), &["add", path]);

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);
    frame(&mut ed, 33, 12);

    let row = picker_view_rows(&ed)[0].clone().expect("rendered");
    insta::assert_snapshot!(row, @"A  …0123456789abc.txt");
}

/// A row three cells wide has no room for the status and a marked path,
/// so the picker's own head cut takes over and marks what it drops.
#[test]
fn git_modified_rows_below_four_cells_take_the_pickers_own_cut() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "").unwrap();
    git(sandbox.raw(), &["add", "a.txt"]);

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);
    frame(&mut ed, 9, 12);

    let guard = ed.state.views.picker.read();
    let state = guard.as_ref().expect("picker showing");
    assert_eq!(
        state.rect.inset(1, 1).width,
        5,
        "setup: a row gets three cells after the marker"
    );
    let row = state.rows[0].as_ref().expect("rendered").text().to_owned();
    insta::assert_snapshot!(row, @"…xt");
}

#[test]
fn git_modified_picker_is_pending_until_git_status_returns() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "hello\n").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    assert!(
        ed.state.input.picker().expect("picker open").is_pending(),
        "must be pending the instant it opens, before `git status` has had a \
         chance to run"
    );

    drain_until(&mut ed, |ed| {
        ed.state
            .input
            .picker()
            .map(|p| !p.is_pending())
            .unwrap_or(false)
    });

    assert_eq!(
        ed.state.input.picker().expect("picker open").total_len(),
        1,
        "the result that arrived must actually be there once pending clears"
    );
}

#[test]
fn git_modified_picker_accept_resolves_relative_to_repo_root_from_subdirectory() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("root.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "root.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);
    std::fs::write(sandbox.raw().join("root.txt"), "hello\nworld\n").unwrap();
    std::fs::create_dir_all(sandbox.raw().join("sub")).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    // :pwd is a subdirectory, not the repo root: git prints the entry as
    // "root.txt" (repo-root-relative); accept must not open it relative to
    // :pwd (which has no such file).
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(
            sandbox.path().join("sub"),
        ))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);
    assert_eq!(ed.state.input.picker().expect("picker open").total_len(), 1);

    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    let bid = ed.focused_buffer_id();
    let path = ed.state.buffers.get(bid).path().expect("buffer has a path");
    assert_eq!(
        path.as_path(),
        sandbox.path().join("root.txt"),
        "accept must resolve the repo-root-relative path against the repo root, \
         not against :pwd (a subdirectory)"
    );
}

#[test]
fn git_modified_picker_row_and_accept_handle_path_with_space() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("has space.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "has space.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);
    std::fs::write(sandbox.raw().join("has space.txt"), "hello\nworld\n").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);

    let picker = ed.state.input.picker().expect("picker open");
    let rows: Vec<&str> = picker.window(10).collect();
    assert_eq!(
        rows,
        vec![" M has space.txt"],
        "-z must yield the path verbatim, not git's default C-quoted form; got {rows:?}"
    );

    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    let bid = ed.focused_buffer_id();
    let path = ed.state.buffers.get(bid).path().expect("buffer has a path");
    assert_eq!(
        path.as_path(),
        sandbox.path().join("has space.txt"),
        "accept must open the exact path parsed from the -z entry"
    );
}

#[test]
fn git_modified_picker_accept_resolves_nested_relative_path() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::create_dir_all(sandbox.raw().join("sub")).unwrap();
    std::fs::write(sandbox.raw().join("sub/file.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "sub/file.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);
    std::fs::write(sandbox.raw().join("sub/file.txt"), "hello\nworld\n").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    // :pwd *is* the repo root here. The subdirectory case is covered by
    // `git_modified_picker_accept_resolves_relative_to_repo_root_from_subdirectory`
    // above; this test isolates `path-join`'s handling of a multi-segment
    // relative path instead.
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);
    assert_eq!(ed.state.input.picker().expect("picker open").total_len(), 1);

    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    let bid = ed.focused_buffer_id();
    let path = ed.state.buffers.get(bid).path().expect("buffer has a path");
    assert_eq!(
        path.as_path(),
        sandbox.path().join("sub/file.txt"),
        "accept must join a multi-segment repo-relative path against the root correctly"
    );
}

#[test]
fn git_modified_picker_untracked_false_config_hides_untracked_files() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "a.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);
    std::fs::write(sandbox.raw().join("a.txt"), "hello\nworld\n").unwrap();
    std::fs::write(sandbox.raw().join("untracked.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup_with_config(
        &guard,
        tmp.path(),
        "-[h]>ello\n",
        Some("(hashmap (make-default-comparator) 'untracked #f)"),
        "",
    );
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);

    let picker = ed.state.input.picker().expect("picker open");
    let rows: Vec<&str> = picker.window(10).collect();
    assert_eq!(
        rows,
        vec![" M a.txt"],
        "#f must hide the untracked file while keeping the modified one; got {rows:?}"
    );
}

#[test]
fn git_modified_picker_untracked_default_lists_files_inside_untracked_directory() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::create_dir_all(sandbox.raw().join("newdir")).unwrap();
    std::fs::write(sandbox.raw().join("newdir/file.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    drain_until_picker_total(&mut ed, 1);
    let rows: Vec<&str> = ed
        .state
        .input
        .picker()
        .expect("picker open")
        .window(10)
        .collect();
    assert_eq!(
        rows,
        vec!["?? newdir/file.txt"],
        "default (untracked on) must expand into the individual file, not a bare \
         directory row a file picker can't open; got {rows:?}"
    );
}

#[test]
fn git_modified_picker_invalid_untracked_config_fails_load() {
    let guard = RuntimeDirs::new();
    write_core_plugin(&guard, "pickers", PICKERS_PLUGIN);
    write_core_plugin(&guard, "stdlib", STDLIB_PLUGIN);
    assert_core_plugin_load_fails(
        guard.dirs(),
        "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:pickers\" #:config (hashmap (make-default-comparator) 'untracked 'bogus))",
        "pickers",
        &["untracked"],
    );
}

/// Loading `core:pickers` without `core:stdlib` must fail to load
/// (contained, not aborting `eval_init`): its `pickers/untracked` config
/// read's `call!` raises, naming the stdlib function.
#[test]
fn missing_stdlib_errors_at_load() {
    let guard = RuntimeDirs::new();
    write_core_plugin(&guard, "pickers", PICKERS_PLUGIN);
    // No `write_core_plugin(&guard, "stdlib", ...)`: the test covers its absence.
    assert_core_plugin_load_fails(
        guard.dirs(),
        "(load-plugin! \"core:pickers\")",
        "pickers",
        &["unknown command: stdlib/config-boolean"],
    );
}

#[test]
fn git_modified_picker_clean_tree_opens_empty_picker() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "hello\n").unwrap();
    git(sandbox.raw(), &["add", "a.txt"]);
    git(sandbox.raw(), &["commit", "-q", "-m", "init"]);

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    // total_len() stays 0 whether `git status` has finished or not, so wait
    // for the source to detach: the assertion below then proves it ran and
    // produced zero rows.
    drain_until(&mut ed, source_detached);

    let picker = ed
        .state
        .input
        .picker()
        .expect("a clean tree still opens the picker, just with no rows");
    assert_eq!(picker.total_len(), 0);
}

#[test]
fn git_modified_picker_not_a_repo_names_git() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.state.status_msg.clear();
    call(&mut ed, "pickers/git-modified");

    let msg = ed
        .state
        .status_msg
        .text()
        .map(str::to_owned)
        .expect("error must surface as a status message");
    assert!(msg.contains("git"), "error must name git; got: {msg}");
    assert!(ed.state.input.picker().is_none());
}

/// A repository the user has not trusted as the working directory, with a
/// `git` that notes its calls and an `fd` beside it that notes its own.
/// `extra_source` is evaluated after the plugins load.
fn untrusted_repository(
    guard: &RuntimeDirs,
    tmp: &Path,
    extra_source: &str,
) -> (Editor, Sandbox, RecordedGit) {
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("one.txt"), "").unwrap();
    let recorded = RecordedGit::new();
    write_script(
        recorded.bin(),
        "fd",
        &format!(
            "echo fd >> '{}'\nprintf 'one.txt'\n",
            recorded.calls.display()
        ),
        0o755,
    );
    let mut ed = setup(guard, tmp, "-[h]>ello\n", extra_source);
    ed.state.trust = crate::editor::trust::FolderTrust::default();
    ed.state.dirs.search_path = Some(recorded.search_path());
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    (ed, sandbox, recorded)
}

/// In a repository the user has not trusted, neither picker opens, each
/// names `:trust`, and no program runs. Once trusted, the files picker
/// lists with git.
#[test]
fn an_untrusted_repository_is_listed_by_no_program_until_it_is_trusted() {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, sandbox, recorded) = untrusted_repository(&guard, tmp.path(), "");

    for picker in ["pickers/git-modified", "pickers/files"] {
        ed.state.status_msg.clear();
        call(&mut ed, picker);
        let msg = ed.state.status_msg.text().map(str::to_owned).unwrap();
        assert!(msg.contains(":trust"), "{picker}: {msg}");
        assert!(ed.state.input.picker().is_none(), "{picker}");
    }
    assert_eq!(recorded.calls(), Vec::<String>::new());

    let root = hume_platform::path::AbsolutePath::rooted(sandbox.path());
    ed.state.trust.trust_in_test(&root);
    call(&mut ed, "pickers/files");
    drain_until_picker_total(&mut ed, 1);
    assert_eq!(recorded.calls(), vec!["rev-parse", "ls-files"]);
}

/// While a file in an untrusted folder is in view no program starts, in a
/// trusted working directory too: the probes answer `#f` there without
/// trying, so nothing is refused or logged.
#[test]
fn the_git_probes_answer_quietly_while_an_untrusted_file_is_in_view() {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let probe = r#"(define-command! "probe" "Report whether this is a repository."
      (lambda (pane) (log! 'info (if (call! "stdlib/git-repo?") "repo=yes" "repo=no"))))"#;
    let (mut ed, sandbox, recorded) = untrusted_repository(&guard, tmp.path(), probe);
    let root = hume_platform::path::AbsolutePath::rooted(sandbox.path());
    ed.state.trust.trust_in_test(&root);
    let elsewhere = tempfile::tempdir().unwrap();
    let untrusted = elsewhere.path().join("a.txt");
    std::fs::write(&untrusted, "text\n").unwrap();
    ed.execute_typed("e", Some(untrusted.to_str().unwrap()))
        .unwrap();
    ed.settle();

    call(&mut ed, "probe");

    assert_eq!(ed.state.status_msg.text(), Some("repo=no"));
    assert_eq!(recorded.calls(), Vec::<String>::new());
    assert_eq!(refusals(&ed), Vec::<String>::new());
}

/// `core:stdlib`'s git probes answer `#f` without running git until the
/// user trusts the working directory.
#[test]
fn the_git_probes_run_git_only_in_a_trusted_folder() {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let probe = r#"(define-command! "probe" "Report the git probes."
      (lambda (pane)
        (log! 'info (string-append
                      "repo=" (if (call! "stdlib/git-repo?") "yes" "no")
                      " top=" (or (call! "stdlib/git-toplevel") "none")))))"#;
    let (mut ed, sandbox, recorded) = untrusted_repository(&guard, tmp.path(), probe);

    call(&mut ed, "probe");
    assert_eq!(ed.state.status_msg.text(), Some("repo=no top=none"));
    assert_eq!(recorded.calls(), Vec::<String>::new());

    let root = hume_platform::path::AbsolutePath::rooted(sandbox.path());
    ed.state.trust.trust_in_test(&root);
    call(&mut ed, "probe");
    let top = sandbox.path();
    assert_eq!(
        ed.state.status_msg.text(),
        Some(format!("repo=yes top={}", top.display()).as_str())
    );
    assert_eq!(recorded.calls(), vec!["rev-parse", "rev-parse"]);
}

#[test]
fn git_modified_picker_git_status_failure_reports_gits_error() {
    let guard = RuntimeDirs::new();
    // A corrupt index: `git rev-parse` still finds the repo root, and
    // `git status` fails reading the index.
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join(".git/index"), "not an index").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();

    ed.state.status_msg.clear();
    call(&mut ed, "pickers/git-modified");
    drain_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    let msg = ed
        .state
        .status_msg
        .text()
        .map(str::to_owned)
        .expect("error must surface as a status message");
    assert!(
        msg.contains("fatal"),
        "the message must carry git's own diagnostic (stderr), not just a \
         generic failure line; got: {msg}"
    );
    let picker = ed
        .state
        .input
        .picker()
        .expect("a failed source leaves the picker open");
    assert_eq!(picker.total_len(), 0);
}

#[test]
fn git_modified_picker_esc_dismisses_cleanly() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    git_init(sandbox.raw());
    std::fs::write(sandbox.raw().join("a.txt"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    let starting_bid = ed.focused_buffer_id();

    ed.feed_key(key('z'));
    ed.feed_key(key('m'));
    assert!(
        ed.state.input.picker().expect("picker open").has_source(),
        "`git status` must be attached to the picker while it is open"
    );

    ed.feed_key(key_esc());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    assert!(
        ed.state.status_msg.text().is_none(),
        "closing the picker must not report the stopped `git status` as a failure"
    );
    assert_eq!(
        ed.focused_buffer_id(),
        starting_bid,
        "Esc must not switch buffers"
    );

    // Keep interacting past the terminal action.
    ed.feed_key(key('i'));
    ed.feed_key(key('Z'));
    ed.feed_key(key_esc());
    let text = ed.state.buffers.get(starting_bid).text().to_string();
    assert!(
        text.contains('Z'),
        "keys after Esc must behave as plain input"
    );
}

// ── Buffers picker ────────────────────────────────────────────────────────────

#[test]
fn buffers_picker_lists_switches_and_disambiguates() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    std::fs::create_dir_all(sandbox.raw().join("a")).unwrap();
    std::fs::create_dir_all(sandbox.raw().join("b")).unwrap();
    std::fs::write(sandbox.raw().join("a/mod.rs"), "").unwrap();
    std::fs::write(sandbox.raw().join("b/mod.rs"), "").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    type_cmd(&mut ed, ":e a/mod.rs");
    type_cmd(&mut ed, ":e b/mod.rs");

    ed.feed_key(key('z'));
    ed.feed_key(key('b'));
    let picker = ed.state.input.picker().expect("picker open");
    assert_eq!(picker.total_len(), 3);
    let rows: Vec<&str> = picker.window(10).collect();
    assert!(rows.iter().any(|r| r.ends_with("a/mod.rs")));
    assert!(rows.iter().any(|r| r.ends_with("b/mod.rs")));
    assert_eq!(
        rows.iter().filter(|r| r.ends_with("mod.rs")).count(),
        2,
        "both mod.rs buffers must be distinct rows, not collapsed to a bare basename; got {rows:?}"
    );

    for ch in "a/mod".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    let bid = ed.focused_buffer_id();
    let path = ed.state.buffers.get(bid).path().expect("buffer has a path");
    assert!(path.ends_with("a/mod.rs"), "got {path:?}");
}

/// Rows take `:ls`'s scopes: `warning` for an unsaved buffer, and otherwise
/// `info` for the current buffer.
#[test]
fn buffers_picker_rows_scope_the_current_buffer_as_info_and_unsaved_buffers_as_warning() {
    const UNSAVED: Option<&str> = Some("warning");
    const CURRENT: Option<&str> = Some("info");
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    std::fs::write(sandbox.raw().join("one.txt"), "one\n").unwrap();
    std::fs::write(sandbox.raw().join("two.txt"), "two\n").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    ed.feed_key(key('i'));
    ed.feed_key(key('x'));
    ed.feed_key(key_esc());
    type_cmd(&mut ed, ":e one.txt");
    type_cmd(&mut ed, ":e two.txt");

    ed.feed_key(key('z'));
    ed.feed_key(key('b'));
    frame(&mut ed, 240, 12);
    assert_picker_styles(&mut ed, &[(UNSAVED, &[]), (None, &[]), (CURRENT, &[])]);

    ed.feed_key(key_esc());
    ed.settle();
    ed.feed_key(key('i'));
    ed.feed_key(key('x'));
    ed.feed_key(key_esc());
    ed.feed_key(key('z'));
    ed.feed_key(key('b'));
    frame(&mut ed, 240, 12);
    assert_picker_styles(&mut ed, &[(UNSAVED, &[]), (None, &[]), (UNSAVED, &[])]);
}

/// A buffer closed while the picker is open keeps its row, which still
/// renders when it comes into view.
#[test]
fn buffers_picker_renders_the_row_of_a_buffer_closed_while_it_is_open() {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    std::fs::write(sandbox.raw().join("one.txt"), "one\n").unwrap();
    std::fs::write(sandbox.raw().join("two.txt"), "two\n").unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(
        &guard,
        tmp.path(),
        "-[h]>ello\n",
        r#"(define (close-one!)
  (for-each (lambda (b) (when (equal? (buffer-name b) "one.txt") (close-buffer! b)))
            (buffers)))
(define-typed-command! "close-one-later" "" (lambda (pane) (after! 0 close-one!)))"#,
    );
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    type_cmd(&mut ed, ":e one.txt");
    type_cmd(&mut ed, ":e two.txt");
    type_cmd(&mut ed, ":close-one-later");
    ed.feed_key(key('z'));
    ed.feed_key(key('b'));
    settle_until_idle(&mut ed);
    assert!(
        !ed.state
            .buffers
            .iter()
            .any(|(_, buf)| buf.display_name() == "one.txt"),
        "setup: one.txt closed while the picker is open"
    );

    frame(&mut ed, 240, 12);

    assert!(
        ed.state.input.picker().is_some(),
        "errors: {:?}",
        error_log(&ed)
    );
    let guard = ed.state.views.picker.read();
    let rows = &guard.as_ref().expect("picker showing").rows;
    assert!(rows.iter().all(Option::is_some), "every row rendered");
}

/// Picks the read-only buffer `[report]` in the buffers picker with
/// `placement`, the key that opens it in a new split or tab, from a pane
/// showing a file.
fn pick_report_with(placement: CanonicalKey) -> (Editor, BufferId) {
    let guard = RuntimeDirs::new();
    let sandbox = Sandbox::new();
    std::fs::write(sandbox.raw().join("one.txt"), "one\n").unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(
        &guard,
        tmp.path(),
        "-[h]>ello\n",
        r#"(define-typed-command! "report" "" (lambda (pane) (read-only-buffer! "report" "one\n")))"#,
    );
    ed.state
        .set_cwd(&hume_platform::path::AbsolutePath::rooted(sandbox.path()))
        .unwrap();
    type_cmd(&mut ed, ":e one.txt");
    let file = ed.focused_buffer_id();
    assert!(ed.state.buffers.get(file).path().is_some(), "setup");
    frame(&mut ed, 80, 24);
    type_cmd(&mut ed, ":report");

    ed.feed_key(key('z'));
    ed.feed_key(key('b'));
    for ch in "report".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(placement);
    ed.settle();
    assert_eq!(
        ed.state.buffers.get(ed.focused_buffer_id()).display_name(),
        "[report]",
        "setup: {:?}",
        error_log(&ed)
    );
    (ed, file)
}

/// `:q` in a split `Ctrl-s` opened on a read-only buffer closes the split:
/// the new pane has shown no other buffer.
#[test]
fn buffers_picker_ctrl_s_split_on_a_read_only_buffer_closes_on_quit() {
    let (mut ed, file) = pick_report_with(key_ctrl('s'));
    assert_eq!(ed.view.shown_pane_ids().len(), 2, "setup");

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.view.shown_pane_ids().len(), 1, "{:?}", error_log(&ed));
    assert_eq!(ed.focused_buffer_id(), file);
}

/// `:q` in a tab `Ctrl-t` opened on a read-only buffer closes the tab.
#[test]
fn buffers_picker_ctrl_t_tab_on_a_read_only_buffer_closes_on_quit() {
    let (mut ed, file) = pick_report_with(key_ctrl('t'));
    assert_eq!(ed.state.tabs.len(), 2, "setup");

    type_cmd(&mut ed, ":q");

    assert_eq!(ed.state.tabs.len(), 1, "{:?}", error_log(&ed));
    assert_eq!(ed.focused_buffer_id(), file);
}

#[test]
fn buffers_picker_esc_is_a_no_op() {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup(&guard, tmp.path(), "-[h]>ello\n", "");
    let starting_bid = ed.focused_buffer_id();

    ed.feed_key(key('z'));
    ed.feed_key(key('b'));
    assert!(ed.state.input.picker().is_some());

    ed.feed_key(key_esc());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    assert_eq!(ed.focused_buffer_id(), starting_bid);

    // Keep interacting past the terminal action.
    ed.feed_key(key('i'));
    ed.feed_key(key('Z'));
    ed.feed_key(key_esc());
    let text = ed.state.buffers.get(starting_bid).text().to_string();
    assert!(
        text.contains('Z'),
        "keys after Esc must behave as plain input"
    );
}
