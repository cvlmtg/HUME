//! Which folders code may run from: HUME's own, and those an answer covers.

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};

use hume_core::{BufferId, Severity};
use hume_engine::pipeline::EngineView;
use hume_platform::dirs::{CodeAt, Dirs};
use hume_platform::path::{AbsolutePath, Reach, display_form};
use hume_scripting::host::{RunSubject, UntrustedFolder};
use rustc_hash::FxHashMap;

use crate::editor::EditorState;
use crate::editor::error::named;
use crate::editor::tutor::LessonFolder;

/// A workspace root the user trusts, which is what a server is started at.
/// Only [`EditorState::trusted_root`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) struct TrustedRoot(PathBuf);

impl TrustedRoot {
    pub(in crate::editor) fn path(&self) -> &Path {
        &self.0
    }
}

/// The folders HUME runs its own code from outside its directories, and what
/// was found about each folder asked about.
#[derive(Default)]
pub(super) struct Judge {
    /// The folder of the config file in use, canonical: the user's own code
    /// down to a git repository, wherever `--config` put it.
    config_folder: Option<AbsolutePath>,
    /// The folder `:tutor` made for its lesson, canonical: it holds only
    /// what HUME put in it.
    lesson_folder: Option<AbsolutePath>,
    /// What [`EditorState::untrusted_around`] found for each folder it was
    /// asked about, kept until an answer may have changed.
    verdicts: RefCell<FxHashMap<AbsolutePath, Option<UntrustedFolder>>>,
}

impl Judge {
    /// Names the folder of the config file in use, `None` for one that is
    /// not HUME's own or does not resolve.
    pub(super) fn own_config_folder(&mut self, folder: Option<AbsolutePath>) {
        self.config_folder = folder;
        self.forget_verdicts();
    }

    /// Names the folder `:tutor` made for `lesson`, when it made one.
    pub(super) fn own_lesson_folder(&mut self, lesson: &LessonFolder) {
        if let Some(folder) = lesson.own_dir() {
            self.lesson_folder = Some(folder.clone());
            self.forget_verdicts();
        }
    }

    /// The folders HUME runs its own code from outside its directories,
    /// each canonical.
    fn own(&self) -> impl Iterator<Item = &AbsolutePath> {
        [&self.config_folder, &self.lesson_folder]
            .into_iter()
            .flatten()
    }

    /// [`Self::own`], as a script run takes them.
    pub(super) fn own_folders(&self) -> Vec<AbsolutePath> {
        self.own().cloned().collect()
    }

    /// Whether `folder`, a canonical path, is one of [`Self::own`].
    fn owns(&self, folder: &AbsolutePath) -> bool {
        self.own().any(|own| own == folder)
    }

    /// Drops what was found about each folder: an answer may have changed.
    pub(super) fn forget_verdicts(&mut self) {
        self.verdicts.get_mut().clear();
    }

    /// Whether what was found about `folder` is kept.
    #[cfg(test)]
    pub(super) fn judged(&self, folder: &AbsolutePath) -> bool {
        self.verdicts.borrow().contains_key(folder)
    }
}

/// The folder to ask about for `place`, a canonical path: the first whose
/// answer counts for it ([`HomeDir::answering`]).
pub(super) fn project_of(home: &HomeDir, place: &AbsolutePath) -> AbsolutePath {
    home.answering(&Reach::above(place.clone()))[0].clone()
}

/// The home directory with its symlinks resolved, as the folders it is
/// compared with are. Read from disk the first time it is asked about.
pub(in crate::editor) struct HomeDir<'a> {
    dirs: &'a Dirs,
    canonical: OnceCell<Option<AbsolutePath>>,
}

impl<'a> HomeDir<'a> {
    pub(super) fn of(dirs: &'a Dirs) -> Self {
        Self {
            dirs,
            canonical: OnceCell::new(),
        }
    }

    /// Whether `folder` is the home directory or a folder above it.
    fn is_in(&self, folder: &AbsolutePath) -> bool {
        let canonical = self.canonical.get_or_init(|| {
            let home = self.dirs.home.as_deref()?;
            AbsolutePath::canonicalize(home).ok()
        });
        canonical
            .as_ref()
            .is_some_and(|home| home.starts_with(folder))
    }

    /// Whether no answer can be given about `folder`: it holds the home
    /// directory or has no folder above it. Everything the user has is
    /// below such a folder.
    pub(in crate::editor) fn takes_no_answer(&self, folder: &AbsolutePath) -> bool {
        self.is_in(folder) || folder.as_path().parent().is_none()
    }

    /// The folders whose answer counts for `reach`, never none: the
    /// repository's root alone, so its servers and git share one answer,
    /// and every folder of the reach outside one. A repository that holds
    /// the home directory counts as none: trusting it would trust
    /// everything the user has.
    fn answering<'r>(&self, reach: &'r Reach) -> &'r [AbsolutePath] {
        match reach.repository() {
            Some(root) if !self.is_in(root) => std::slice::from_ref(root),
            _ => reach.folders(),
        }
    }
}

impl EditorState {
    /// `root` as a root servers may start at for `bid`, when code may run
    /// from both it and the folder `bid`'s file is in. `bid` asks for an
    /// answer about the first it may not run from.
    pub(in crate::editor) fn trusted_root(
        &mut self,
        bid: BufferId,
        root: &AbsolutePath,
    ) -> Option<TrustedRoot> {
        if self.untrusted_for(bid, Some(root)).is_some() {
            self.trust.notices.ask(bid);
            return None;
        }
        Some(TrustedRoot(root.to_path_buf()))
    }

    /// The folder to trust for `bid`'s servers to start at `root`: the
    /// first of `root` and its file's folder that code may not run from.
    pub(super) fn untrusted_for(
        &self,
        bid: BufferId,
        root: Option<&AbsolutePath>,
    ) -> Option<UntrustedFolder> {
        let folder = self.buffers.get(bid).folder();
        [root, folder.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|place| self.untrusted_around(place))
    }

    /// The home directory, for what asks about several folders.
    pub(in crate::editor) fn home(&self) -> HomeDir<'_> {
        HomeDir::of(&self.dirs)
    }

    /// Whether no answer can be given about `folder` (see
    /// [`HomeDir::takes_no_answer`]).
    pub(in crate::editor) fn takes_no_answer(&self, folder: &AbsolutePath) -> bool {
        self.home().takes_no_answer(folder)
    }

    /// Names the config file in use: its folder is one HUME runs its own
    /// code from, down to a git repository, wherever `--config` put it. Not
    /// a folder no answer can be given about, which holds everything the
    /// user has: the user is told.
    pub(in crate::editor) fn own_config_file(&mut self, file: &Path) {
        let folder = file
            .parent()
            .and_then(|folder| AbsolutePath::canonicalize(folder).ok());
        let own = match folder {
            Some(folder) if self.takes_no_answer(&folder) => {
                self.report(
                    Severity::Warning,
                    format!(
                        "{} holds everything you have, so the code beside the config file is not HUME's own: keep the config file in a folder of its own",
                        display_form(&folder)
                    ),
                );
                None
            }
            folder => folder,
        };
        self.trust.judge.own_config_folder(own);
    }

    /// Whether code may run from `folder`: it is one HUME runs its own code
    /// from ([`Dirs::code_at`]), or the user trusts its project: the
    /// repository around it, whose configuration can name programs too, else
    /// the folder. A repository that holds the home directory is the user's
    /// own and is not asked about.
    pub(in crate::editor) fn runs_code_from(&self, folder: &AbsolutePath) -> bool {
        self.untrusted_around(folder).is_none()
    }

    /// The folder to trust for code to run from `folder`, `None` when it
    /// already may.
    fn untrusted_around(&self, folder: &AbsolutePath) -> Option<UntrustedFolder> {
        if let Some(known) = self.trust.judge.verdicts.borrow().get(folder) {
            return known.clone();
        }
        let verdict = self.judge(folder);
        self.trust
            .judge
            .verdicts
            .borrow_mut()
            .insert(folder.clone(), verdict.clone());
        verdict
    }

    /// [`Self::untrusted_around`], read from the answers. A folder that does
    /// not resolve is its own untrusted folder, and an answer that cannot be
    /// read leaves its folder untrusted. The user is told of either.
    fn judge(&self, folder: &AbsolutePath) -> Option<UntrustedFolder> {
        let reach = match self.dirs.code_at(|at| self.trust.judge.owns(at), folder) {
            Ok(CodeAt::Own) => return None,
            Ok(CodeAt::Elsewhere(reach)) => reach,
            Err(error) => {
                self.trust.notices.found_unreadable(named(folder, error));
                return Some(UntrustedFolder::new(folder.clone()));
            }
        };
        let home = self.home();
        let answering = home.answering(&reach);
        let state = self.dirs.state.as_deref();
        let trusted = self
            .trust
            .answers
            .trusts(state, answering)
            .unwrap_or_else(|error| {
                self.trust.notices.found_unreadable(error);
                false
            });
        (!trusted).then(|| UntrustedFolder::new(answering[0].clone()))
    }

    /// Reads again what was found about each folder in use, and says
    /// whether any of it changed: another HUME may have trusted or untrusted
    /// a folder. What was found about every other folder is dropped, to be
    /// read when it is next asked about.
    pub(in crate::editor) fn answers_changed_elsewhere(&mut self) -> bool {
        let known = std::mem::take(self.trust.judge.verdicts.get_mut());
        known
            .iter()
            .filter(|(folder, _)| self.works_in(folder))
            .any(|(folder, verdict)| self.untrusted_around(folder) != *verdict)
    }

    /// Whether the working directory or a buffer's file is in `folder` or
    /// below it: what servers start for and what git runs on.
    fn works_in(&self, folder: &AbsolutePath) -> bool {
        self.cwd.starts_with(folder)
            || self
                .buffers
                .iter()
                .any(|(_, buffer)| buffer.path().is_some_and(|file| file.starts_with(folder)))
    }

    /// The untrusted folder that restricts a script run starting now: the
    /// one the focused buffer's file is in, else the one of the file `about`
    /// names. A buffer with no file restricts nothing.
    pub(in crate::editor) fn restricting_folder(
        &self,
        view: &EngineView,
        about: Option<&RunSubject>,
    ) -> Option<UntrustedFolder> {
        let folder_of = |bid| self.buffers.try_get(bid)?.folder();
        let focused = folder_of(view.panes[view.focused_pane()].buffer_id());
        let about = about.and_then(|about| match about {
            RunSubject::Buffer(bid) => folder_of(*bid),
            RunSubject::Folder(folder) => Some(folder.clone()),
        });
        [focused, about]
            .into_iter()
            .flatten()
            .find_map(|folder| self.untrusted_around(&folder))
    }
}
