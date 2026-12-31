//! The `git-branch` statusline element that `core:git-diff` provides.

use std::path::Path;

use super::git_diff_plugin::{commit_and_checkout, open, settle_until_fetch_in_flight, setup};
use super::*;

/// Same as `setup`, but also places `"custom:git-branch"` in the statusline
/// config: `branch.scm`'s fetch is gated on the element being placed (see
/// README's "Branch tracking"), so every branch-tracking test below needs
/// this.
pub(super) fn setup_with_git_branch(tmp: &Path) -> (Editor, RealRuntimeDirs) {
    setup_with_git_branch_config(tmp, None)
}

/// [`setup_with_git_branch`] with a `#:config` expression for `core:git-diff`.
fn setup_with_git_branch_config(
    tmp: &Path,
    config_expr: Option<&str>,
) -> (Editor, RealRuntimeDirs) {
    let (mut ed, guard) = setup(tmp, config_expr);
    let mut host = ed.scripting.take().expect("setup() installs a host");
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("custom:git-branch") 'center '() 'right '()))"#,
        tmp,
    );
    ed.scripting = Some(host);
    (ed, guard)
}

#[test]
fn git_branch_element_shows_current_branch_for_the_focused_buffer() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);

    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(feature-x)");
}

#[test]
fn git_branch_element_uses_the_icon_style_when_configured() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch_config(
        tmp.path(),
        Some("(hashmap (make-default-comparator) 'branch-style 'icon)"),
    );

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);

    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "⎇ feature-x");
}

#[test]
fn bad_branch_style_fails_plugin_load_with_prefixed_error() {
    let guard = RealRuntimeDirs::new();
    assert_core_plugin_load_fails(
        guard.dirs(),
        &format!(
            "(load-plugin! \"core:stdlib\")\n{}",
            eager_load_source(
                "core:git-diff",
                Some("(hashmap (make-default-comparator) 'branch-style 'bogus)")
            )
        ),
        "git-diff",
        &["branch-style", "must be one of 'parens, 'icon"],
    );
}

#[test]
fn git_branch_element_is_empty_outside_a_repo() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("f.txt"), "one\ntwo\nthree\n").unwrap();
    open(&mut ed, &dir.path().join("f.txt"));

    settle_until_idle(&mut ed);
    assert_eq!(custom_text(&ed, "git-branch"), "");
}

#[test]
fn git_branch_element_switches_with_the_focused_buffer() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (_repo_a, path_a) = commit_and_checkout("a.txt", "one\n", "alpha");
    let (_repo_b, path_b) = commit_and_checkout("b.txt", "one\n", "beta");

    open(&mut ed, &path_a);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(alpha)");

    open(&mut ed, &path_b);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(beta)");

    // `:e` on an already-open path re-focuses it rather than duplicating.
    // Proves on-buffer-enter re-fetches on every focus change, not just
    // the first.
    open(&mut ed, &path_a);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(alpha)");
}

#[test]
fn git_branch_element_refreshes_on_save() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "orig");
    open(&mut ed, &path);
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(orig)");

    // HEAD moves without any focus change; the plugin has no way to know
    // until the next hook fire. Same commit, so the working tree (and the
    // file's on-disk mtime) is untouched: a plain `:w` isn't blocked by
    // the "file changed on disk" guard.
    git(repo.path(), &["checkout", "-q", "-b", "moved"]);
    ed.execute_typed("w", None).unwrap();

    // The `drain_until` alone proves `on-buffer-save` re-checks the branch,
    // not just `on-buffer-enter`: it cannot have gone stale-"orig" and then
    // happened to match "moved" by coincidence.
    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(moved)");
}

#[test]
fn closing_the_buffer_during_a_branch_fetch_leaves_no_stray_error() {
    // `setup_with_git_branch()`'s claim must be held before any `git` spawn below.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup_with_git_branch(tmp.path());

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);

    // Close once on-buffer-enter's debounced refresh-branch! has fired and
    // its background `git rev-parse` callback is pending.
    // `buffer-path`/`set-statusline-text!` both hard-error on a stale bid,
    // so neither may fire against this now-closed one without first
    // checking `git-diff/buffer-entry`, which `remove-buffer!` clears
    // synchronously below, before either callback can run.
    settle_until_fetch_in_flight(&mut ed);
    ed.execute_typed("bd", None).unwrap();
    settle_until_idle(&mut ed);

    let errors = error_log(&ed);
    assert!(
        errors.is_empty(),
        "a stray post-close branch callback must not error; got {errors:?}"
    );
}

#[test]
fn git_branch_element_never_fetches_while_unplaced() {
    // Plain `setup()`: `"custom:git-branch"` is never placed here.
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    let bid = open(&mut ed, &path);
    settle_until_idle(&mut ed);

    // No entry at all for `bid`, not merely an empty string, which would
    // also be produced by a fetch that ran and failed. Distinguishes "no
    // fetch ran" from "a fetch ran and found nothing".
    assert!(
        !ed.state.config.statusline_text.contains_key(&bid),
        "an unplaced element must not spawn `git rev-parse` at all: {:?}",
        ed.state.config.statusline_text
    );
}

#[test]
fn git_branch_element_activates_when_placed_after_open() {
    // Plain `setup()`: the buffer opens and settles before the element is
    // ever placed, so the initial `on-buffer-enter` fetch must have been
    // skipped (see the sibling `_never_fetches_while_unplaced` test).
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, _guard) = setup(tmp.path(), None);

    let (_repo, path) = commit_and_checkout("f.txt", "one\ntwo\nthree\n", "feature-x");
    open(&mut ed, &path);
    settle_until_idle(&mut ed);

    let mut host = ed.scripting.take().expect("setup() installs a host");
    eval_with_real_host(
        &mut ed,
        &mut host,
        r#"(set-option! "statusline" (hashmap (make-default-comparator) 'left '("custom:git-branch") 'center '() 'right '()))"#,
        tmp.path(),
    );
    ed.scripting = Some(host);

    drain_until(&mut ed, |ed| custom_text(ed, "git-branch") == "(feature-x)");
}
