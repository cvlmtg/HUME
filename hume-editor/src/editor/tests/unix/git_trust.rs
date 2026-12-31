//! `core:git-diff` and `core:pickers` in a folder the user has not trusted.

use std::path::{Path, PathBuf};
use std::time::Duration;

use hume_platform::path::{AbsolutePath, display_form};

use super::git_branch_element::setup_with_git_branch;
use super::git_diff_plugin::{commit_and_checkout, open, signs};
use super::*;
use crate::editor::event::EditorEvent;
use crate::editor::trust::FolderTrust;

/// An editor with `core:git-diff` and its branch element loaded, whose user
/// has answered nothing, and a repository to open a changed file of.
struct Untrusted {
    ed: Editor,
    path: PathBuf,
    repo: tempfile::TempDir,
    git: RecordedGit,
    _guard: RealRuntimeDirs,
}

fn untrusted(tmp: &Path) -> Untrusted {
    let (mut ed, guard) = setup_with_git_branch(tmp);
    let (repo, path) = commit_and_checkout("f.txt", "one\ntwo\n", "topic");
    std::fs::write(&path, "one\nchanged\n").unwrap();

    let git = RecordedGit::new();
    ed.state.dirs.search_path = Some(git.search_path());
    ed.state.trust = FolderTrust::default();
    ed.state.clock.hold();
    Untrusted {
        ed,
        path,
        repo,
        git,
        _guard: guard,
    }
}

impl Untrusted {
    fn open(&mut self) -> BufferId {
        let bid = open(&mut self.ed, &self.path);
        self.pass_debounces();
        bid
    }

    /// Runs every refresh already scheduled.
    fn pass_debounces(&mut self) {
        self.ed.settle();
        self.ed.state.clock.advance(Duration::from_millis(200));
        self.ed.settle();
    }

    /// Trusts the repository, then waits for its signs and its branch.
    fn trust_and_fetch(&mut self, bid: BufferId) {
        type_cmd_event(&mut self.ed, ":trust");
        self.pass_debounces();
        drain_until(&mut self.ed, |ed| {
            !signs(ed, bid).is_empty() && custom_text(ed, "git-branch") == "(topic)"
        });
    }

    fn root(&self) -> AbsolutePath {
        canonical(self.repo.path())
    }

    fn assert_git_never_ran(&self) {
        assert!(
            self.ed.state.config.async_jobs.is_empty(),
            "a program is running"
        );
        assert_eq!(self.git.calls(), Vec::<String>::new());
    }
}

#[test]
fn opening_a_file_names_its_repository_and_runs_no_git() {
    let tmp = tempfile::tempdir().unwrap();
    let mut t = untrusted(tmp.path());
    t.open();
    t.assert_git_never_ran();
    let root = display_form(&t.root());
    let warnings = warning_log(&t.ed);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(":trust") && w.ends_with(&root)),
        "{warnings:?}"
    );
}

#[test]
fn trusting_the_repository_fetches_and_untrusting_it_clears() {
    let tmp = tempfile::tempdir().unwrap();
    let mut t = untrusted(tmp.path());
    let bid = t.open();

    t.trust_and_fetch(bid);
    let ran = t.git.calls();
    assert!(ran.contains(&"cat-file".to_string()), "{ran:?}");

    type_cmd_event(&mut t.ed, ":untrust");
    t.pass_debounces();
    assert_eq!(signs(&t.ed, bid), Vec::new());
    assert_eq!(custom_text(&t.ed, "git-branch"), "");
    assert_eq!(t.git.calls(), ran);
}

/// A refresh of a trusted file that runs while an untrusted file is in
/// view can start no program. It keeps what git gave the buffer and tries
/// nothing, so nothing is refused.
#[test]
fn a_trusted_files_diff_stays_through_a_refresh_while_an_untrusted_file_is_in_view() {
    let tmp = tempfile::tempdir().unwrap();
    let mut t = untrusted(tmp.path());
    let bid = t.open();
    t.trust_and_fetch(bid);
    let shown = signs(&t.ed, bid);

    let elsewhere = tempfile::tempdir().unwrap();
    let other = elsewhere.path().join("notes.txt");
    std::fs::write(&other, "notes\n").unwrap();
    vsplit_focused(&mut t.ed);
    open(&mut t.ed, &other);
    t.pass_debounces();
    drain_until(&mut t.ed, |ed| ed.state.config.async_jobs.is_empty());
    let ran = t.git.calls();
    let refused = warning_log(&t.ed).len();

    t.ed.state.queue_event(EditorEvent::OnFocusGained);
    t.pass_debounces();

    assert!(t.ed.state.config.async_jobs.is_empty());
    assert_eq!(t.git.calls(), ran);
    assert_eq!(signs(&t.ed, bid), shown);
    assert_eq!(error_log(&t.ed), Vec::<String>::new());
    assert_eq!(warning_log(&t.ed).len(), refused);
}

#[test]
fn a_toggle_in_an_untrusted_folder_names_the_command_that_allows_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut t = untrusted(tmp.path());
    t.open();
    let named = warning_log(&t.ed).len();

    type_cmd_event(&mut t.ed, ":toggle-inline-diff HEAD");
    t.pass_debounces();

    let warnings = &warning_log(&t.ed)[named..];
    assert!(
        warnings.iter().any(|w| w.contains(":trust")),
        "{warnings:?}"
    );
    t.assert_git_never_ran();
}

#[test]
fn completing_a_ref_in_an_untrusted_folder_runs_no_git() {
    let tmp = tempfile::tempdir().unwrap();
    let mut t = untrusted(tmp.path());
    t.open();
    press(&mut t.ed, ":toggle-inline-diff t");
    t.ed.feed_event(key_tab());
    t.pass_debounces();
    t.assert_git_never_ran();
}

#[test]
fn trusting_only_a_subfolder_does_not_trust_the_repository_around_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut t = untrusted(tmp.path());
    let sub = t.repo.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    t.path = sub.join("g.txt");
    std::fs::write(&t.path, "one\n").unwrap();
    // The answer about `sub` is older than the repository around it.
    let (git, aside) = (t.repo.path().join(".git"), t.repo.path().join("git-aside"));
    std::fs::rename(&git, &aside).unwrap();
    t.ed.execute_typed("trust", Some(sub.to_str().unwrap()))
        .unwrap();
    std::fs::rename(&aside, &git).unwrap();

    t.open();

    t.assert_git_never_ran();
    let root = display_form(&t.root());
    let warnings = warning_log(&t.ed);
    assert!(warnings.iter().any(|w| w.ends_with(&root)), "{warnings:?}");
}
