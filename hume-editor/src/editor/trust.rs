//! Which folders the user lets HUME run code from.
//!
//! A language server runs its project's build scripts, `git` runs the
//! programs a repository's configuration names, and a script can hand a
//! file's text to a program. So until the user has trusted a file's folder
//! no server starts for it, and a script running for it, or while it is in
//! view, reaches nothing outside the editor. The answer is about a path,
//! not about what the folder holds: a later change to it is trusted too.
//!
//! Trusting a folder trusts the folders below it, down to a git repository:
//! a repository is one author's code, so it takes an answer of its own, on
//! its root. The home directory and the folders above it take none, since
//! everything the user has is below them. The answer is saved in the state
//! directory, one file per trusted folder, never in the folder itself, whose
//! content could then answer for it.

mod answers;
mod judge;
mod notices;

use std::path::Path;

use hume_core::{BufferId, Severity};
use hume_platform::dirs::Dirs;
use hume_platform::path::{AbsolutePath, Reach, display_form};

use super::buffer::{EditorView, ViewLabel};
use super::commands::FocusedPane;
use super::error::CommandError;
use super::event::EditorEvent;
use super::tutor::LessonFolder;
use super::{Editor, EditorState};
use answers::{Answers, Kept, Listed};
use judge::{HomeDir, Judge, project_of};
use notices::Notices;

#[cfg(test)]
pub(in crate::editor) use answers::{save_trusted, save_unreadable};
pub(in crate::editor) use judge::TrustedRoot;

/// What the editor knows about trust in folders.
#[derive(Default)]
pub(in crate::editor) struct FolderTrust {
    answers: Answers,
    judge: Judge,
    notices: Notices,
}

impl FolderTrust {
    /// Names the folder `:tutor` made for `lesson`, when it made one.
    pub(in crate::editor) fn own_lesson_folder(&mut self, lesson: &LessonFolder) {
        self.judge.own_lesson_folder(lesson);
    }

    /// The folders HUME runs its own code from outside its directories, as
    /// a script run takes them.
    pub(in crate::editor) fn own_folders(&self) -> Vec<AbsolutePath> {
        self.judge.own_folders()
    }

    pub(in crate::editor) fn forget_buffer(&mut self, bid: BufferId) {
        self.notices.forget_buffer(bid);
    }

    /// Trusts `folder`, a canonical path, as [`Answers::trust`] keeps it.
    /// Refused for a folder that holds the home directory, for one with
    /// none above it, and for one inside a repository, whose root is where
    /// an answer counts.
    fn record(&mut self, dirs: &Dirs, folder: &AbsolutePath) -> Result<Kept, String> {
        let home = HomeDir::of(dirs);
        if home.takes_no_answer(folder) {
            return Err(format!(
                "{} holds everything you have, your downloads included: trust a folder inside it, or :cd to a trusted one",
                display_form(folder)
            ));
        }
        let project = project_of(&home, folder);
        if project != *folder {
            return Err(format!(
                "{} is inside the repository {}: trust the repository itself",
                display_form(folder),
                display_form(&project)
            ));
        }
        let kept = self.answers.trust(dirs, folder);
        self.judge.forget_verdicts();
        Ok(kept)
    }

    /// Takes the answers back as [`Answers::untrust`] does.
    fn untrust(&mut self, state: Option<&Path>, folder: &AbsolutePath) -> Result<(), String> {
        self.answers.untrust(state, folder)?;
        self.judge.forget_verdicts();
        Ok(())
    }

    /// Whether `bid` asked for an answer the user has yet to be told is
    /// missing.
    #[cfg(test)]
    pub(in crate::editor) fn asks(&self, bid: BufferId) -> bool {
        self.notices.asks(bid)
    }

    /// Whether what was found about `folder` is kept.
    #[cfg(test)]
    pub(in crate::editor) fn judged(&self, folder: &AbsolutePath) -> bool {
        self.judge.judged(folder)
    }

    /// Trusts `folder` for this session, as `:trust` does where it cannot
    /// save, for a test that starts with an answer given.
    #[cfg(test)]
    pub(in crate::editor) fn trust_in_test(&mut self, folder: &AbsolutePath) {
        let kept = self.record(&Dirs::none(), folder);
        assert!(matches!(kept, Ok(Kept::ThisSession(_))), "{kept:?}");
    }

    /// Trusts every folder, for a test whose subject is not trust.
    #[cfg(test)]
    pub(in crate::editor) fn of_everything() -> Self {
        Self {
            answers: Answers::of_everything(),
            ..Self::default()
        }
    }
}

impl EditorState {
    /// The folder `:trust` and `:untrust` act on for `bid`: the one it waits
    /// for an answer about, else its file's project, else the working
    /// directory's.
    fn trust_target(&self, bid: BufferId) -> AbsolutePath {
        self.waits_for(bid).unwrap_or_else(|| {
            let place = self
                .lsp_root_of(bid)
                .or_else(|| self.buffers.get(bid).folder())
                .unwrap_or_else(|| self.cwd.clone());
            project_of(&self.home(), &place)
        })
    }
}

impl Editor {
    /// Reports `change`, what `:trust` or `:untrust` just did, as a warning,
    /// then starts or stops what it decides.
    fn trust_changed(&mut self, change: String) {
        self.report(Severity::Warning, change);
        self.answers_changed();
    }

    /// Starts or stops what the answers decide, after one changed.
    pub(in crate::editor) fn answers_changed(&mut self) {
        if let Some(scripting) = self.scripting.as_mut() {
            scripting.forget_refusals();
        }
        self.state.lsp_reconcile_all(&self.view);
        self.state.queue_event(EditorEvent::OnTrustChanged);
    }

    /// The folder `arg` names for `:trust` or `:untrust`, made canonical by
    /// `canonical`, or the one [`EditorState::trust_target`] gives for none.
    fn typed_folder(
        &self,
        fp: FocusedPane,
        arg: Option<&str>,
        canonical: impl FnOnce(&AbsolutePath) -> std::io::Result<AbsolutePath>,
    ) -> Result<AbsolutePath, CommandError> {
        match arg.map(str::trim).filter(|s| !s.is_empty()) {
            Some(typed) => AbsolutePath::from_typed(typed, &self.state.cwd)
                .and_then(|folder| canonical(&folder))
                .map_err(|e| CommandError::new(format!("{typed}: {e}"))),
            None => Ok(self.state.trust_target(fp.bid(&self.view))),
        }
    }
}

/// `:trust [dir]`: let language servers and git run code from a folder and
/// the folders below it.
pub(in crate::editor) fn typed_trust(
    ed: &mut Editor,
    fp: FocusedPane,
    arg: Option<&str>,
) -> Result<(), CommandError> {
    let folder = ed.typed_folder(fp, arg, |typed| AbsolutePath::canonical_dir(typed))?;
    let kept = ed
        .state
        .trust
        .record(&ed.state.dirs, &folder)
        .map_err(CommandError::new)?;
    let shown = display_form(&folder);
    let scope = if Reach::above(folder.clone()).repository().is_none() {
        ", not the repositories below it"
    } else {
        ""
    };
    let change = match kept {
        Kept::Saved => format!("trusted: {shown}{scope}"),
        Kept::ThisSession(why) => {
            format!("trusted for this session only ({why}): {shown}{scope}")
        }
    };
    ed.trust_changed(change);
    Ok(())
}

/// `:untrust [dir]`: take the answer back for a folder and the ones below it.
/// The folder may be gone: its answer still covers whatever comes to be at
/// that path.
pub(in crate::editor) fn typed_untrust(
    ed: &mut Editor,
    fp: FocusedPane,
    arg: Option<&str>,
) -> Result<(), CommandError> {
    let folder = ed.typed_folder(fp, arg, AbsolutePath::resolve)?;
    let state = ed.state.dirs.state.as_deref();
    ed.state
        .trust
        .untrust(state, &folder)
        .map_err(CommandError::new)?;
    ed.state.trust.notices.name(folder.clone());
    ed.trust_changed(format!("not trusted: {}", display_form(&folder)));
    Ok(())
}

/// The `[trusted-folders]` view's text.
fn answers_text(listed: &[Listed]) -> String {
    let rows: String = listed
        .iter()
        .map(|listed| {
            let kept = if listed.saved {
                ""
            } else {
                "  (until HUME quits)"
            };
            format!("  {}{kept}\n", display_form(&listed.folder))
        })
        .collect();
    format!(
        "Trusted: language servers, git and plugins work on the files in these folders and the ones below. A repository below one needs its own :trust.\n{rows}"
    )
}

/// `:trusted-folders`: show every trusted folder in a read-only view.
pub(in crate::editor) fn typed_trusted_folders(
    ed: &mut Editor,
    fp: FocusedPane,
) -> Result<(), CommandError> {
    let listed = ed
        .state
        .trust
        .answers
        .list(ed.state.dirs.state.as_deref())
        .map_err(CommandError::new)?;
    if listed.is_empty() {
        ed.report(Severity::Info, "No folder is trusted: run :trust");
        return Ok(());
    }
    ed.open_read_only_view(
        fp,
        &ViewLabel::editor(EditorView::TrustedFolders),
        &answers_text(&listed),
        Some(hume_rope::line::ContentLine::new(0)),
    );
    Ok(())
}

#[cfg(test)]
mod tests;
