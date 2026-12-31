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

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};

use super::buffer::{EditorView, ViewLabel};
use super::commands::FocusedPane;
use super::error::{CommandError, named};
use super::event::EditorEvent;
use super::stamped_file::{self, Stamp};
use super::tutor::LessonFolder;
use super::{Editor, EditorState};
use hume_core::{BufferId, Severity};
use hume_engine::pipeline::EngineView;
use hume_platform::dirs::Dirs;
use hume_platform::path::{
    AbsolutePath, display_form, holds_repository, mirrored_under, repository_reach,
};
use hume_scripting::host::{RunSubject, UntrustedFolder};
use rustc_hash::{FxHashMap, FxHashSet};

const STAMP: Stamp = Stamp {
    magic: b"HUMETRST",
    format: 2,
    kind: "a folder trust file",
};

/// One trusted folder, and whether its answer is saved or lasts this session
/// only.
#[derive(Debug, PartialEq, Eq)]
struct Listed {
    folder: AbsolutePath,
    saved: bool,
}

/// How long a recorded answer lasts.
#[derive(Debug, PartialEq, Eq)]
enum Kept {
    Saved,
    /// Only for this session, and why.
    ThisSession(String),
}

/// A workspace root the user trusts, which is what a server is started at.
/// Only [`EditorState::trusted_root`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::editor) struct TrustedRoot(PathBuf);

impl TrustedRoot {
    pub(in crate::editor) fn path(&self) -> &Path {
        &self.0
    }
}

/// The folders trusted this session and the buffers asking for an answer.
#[derive(Default)]
pub(in crate::editor) struct FolderTrust {
    session: FxHashSet<AbsolutePath>,
    /// The buffers whose servers or git asked for an answer the user has
    /// yet to be told is missing. The folder each waits about is read from
    /// its file once it is focused ([`EditorState::waits_for`]).
    asking: FxHashSet<BufferId>,
    /// The folders the user was told have no answer.
    named: FxHashSet<AbsolutePath>,
    /// Every error found reading an answer or resolving a folder, each
    /// reported once.
    unreadable: RefCell<FxHashSet<String>>,
    /// Those of them the user has not been told about.
    unreported: RefCell<Vec<String>>,
    /// What [`EditorState::untrusted_around`] found for each folder it was
    /// asked about, kept until an answer may have changed.
    verdicts: RefCell<FxHashMap<AbsolutePath, Option<UntrustedFolder>>>,
    /// The folder of the config file in use, canonical: the user's own code
    /// down to a git repository, wherever `--config` put it.
    config_folder: Option<AbsolutePath>,
    /// The folder `:tutor` made for its lesson, canonical: it holds only
    /// what HUME put in it.
    lesson_folder: Option<AbsolutePath>,
    /// Whether every folder is trusted, whatever was answered.
    #[cfg(test)]
    everything: bool,
}

impl FolderTrust {
    /// Names the folder of the config file in use, `None` for one that is
    /// not HUME's own or does not resolve.
    fn own_config_folder(&mut self, folder: Option<AbsolutePath>) {
        self.config_folder = folder;
        self.forget_verdicts();
    }

    /// Names the folder `:tutor` made for `lesson`, when it made one.
    pub(in crate::editor) fn own_lesson_folder(&mut self, lesson: &LessonFolder) {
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
    pub(in crate::editor) fn own_folders(&self) -> Vec<AbsolutePath> {
        self.own().cloned().collect()
    }

    /// Whether `folder`, a canonical path, is one of [`Self::own`].
    fn owns(&self, folder: &AbsolutePath) -> bool {
        self.own().any(|own| own == folder)
    }

    /// Drops what was found about each folder: an answer may have changed.
    fn forget_verdicts(&mut self) {
        self.verdicts.get_mut().clear();
    }

    /// The first of `folders` that is trusted. An answer that cannot be read
    /// is an error, not a reason to read the next one.
    fn answered<'a>(
        &self,
        state: Option<&Path>,
        folders: &'a [AbsolutePath],
    ) -> Result<Option<&'a AbsolutePath>, String> {
        for folder in folders {
            let saved = match state.and_then(|state| answer_path(state, folder)) {
                Some(file) => load(&file)?,
                None => false,
            };
            if saved || self.session.contains(folder) {
                return Ok(Some(folder));
            }
        }
        Ok(None)
    }

    /// Notes `error`, of an answer that cannot be read or a folder that
    /// does not resolve, for the user to be told once.
    fn found_unreadable(&self, error: String) {
        if self.unreadable.borrow_mut().insert(error.clone()) {
            self.unreported.borrow_mut().push(error);
        }
    }

    /// Whether one of `folders`, each canonical, is trusted.
    fn trusts(&self, state: Option<&Path>, folders: &[AbsolutePath]) -> Result<bool, String> {
        #[cfg(test)]
        if self.everything {
            return Ok(true);
        }
        Ok(self.answered(state, folders)?.is_some())
    }

    /// Trusts `folder`, a canonical path: saved, or kept for this session
    /// when it cannot be, or when another user could put a folder of their
    /// own at the same path. Refused for a folder that holds the home
    /// directory, for one with none above it, and for one inside a
    /// repository, whose root is where an answer counts.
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
        let saved = match dirs.state.as_deref() {
            None => Err("there is no state directory".to_owned()),
            Some(state) => match hume_platform::io::writable_by_others(folder) {
                Ok(None) => save(state, folder),
                Ok(Some(shared)) => Err(format!(
                    "other users can write to {}",
                    display_form(&shared)
                )),
                Err(e) => Err(named(folder, e)),
            },
        };
        Ok(match saved {
            Ok(()) => {
                self.forget_verdicts();
                self.session.remove(folder);
                Kept::Saved
            }
            Err(why) => {
                self.trust_for_session(folder.clone());
                Kept::ThisSession(why)
            }
        })
    }

    fn trust_for_session(&mut self, folder: AbsolutePath) {
        self.forget_verdicts();
        self.session.insert(folder);
    }

    /// Drops the answers at `folder`, a canonical path, and below it, which
    /// leaves them all untrusted. Refused for a folder trusted through one
    /// above it, which only untrusting that one changes.
    fn untrust(&mut self, state: Option<&Path>, folder: &AbsolutePath) -> Result<(), String> {
        let reach = Reach::above(folder.clone());
        if let Some(above) = self.answered(state, reach.above_first())? {
            return Err(format!(
                "{} is trusted through {}: untrust that folder",
                display_form(folder),
                display_form(&above)
            ));
        }
        if let Some(state) = state {
            if let Some(file) = answer_path(state, folder) {
                removed(&file, std::fs::remove_file(&file))?;
            }
            if let Some(below) = answers_below(state, folder) {
                removed(&below, std::fs::remove_dir_all(&below))?;
            }
        }
        self.session.retain(|trusted| !trusted.starts_with(folder));
        self.forget_verdicts();
        Ok(())
    }

    /// Every trusted folder, by path.
    fn answers(&self, state: Option<&Path>) -> Result<Vec<Listed>, String> {
        let mut listed: Vec<Listed> = self
            .session
            .iter()
            .map(|folder| Listed {
                folder: folder.clone(),
                saved: false,
            })
            .collect();
        for folder in state.map(saved_answers).transpose()?.unwrap_or_default() {
            if !self.session.contains(&folder) {
                listed.push(Listed {
                    folder,
                    saved: true,
                });
            }
        }
        listed.sort_by(|a, b| a.folder.as_path().cmp(b.folder.as_path()));
        Ok(listed)
    }

    pub(in crate::editor) fn forget_buffer(&mut self, bid: BufferId) {
        self.asking.remove(&bid);
    }

    /// Whether `bid` asked for an answer the user has yet to be told is
    /// missing.
    #[cfg(test)]
    pub(in crate::editor) fn asks(&self, bid: BufferId) -> bool {
        self.asking.contains(&bid)
    }

    /// Whether what was found about `folder` is kept.
    #[cfg(test)]
    pub(in crate::editor) fn judged(&self, folder: &AbsolutePath) -> bool {
        self.verdicts.borrow().contains_key(folder)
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
            everything: true,
            ..Self::default()
        }
    }
}

/// What the name of a folder's answer file ends with.
const ANSWER_SUFFIX: &str = ".trust";

/// Where the answers are saved under `state`.
fn answers_dir(state: &Path) -> PathBuf {
    state.join("trust")
}

/// Where the answer about `folder` is saved, `None` for a folder with no
/// place there, such as the filesystem root.
fn answer_path(state: &Path, folder: &AbsolutePath) -> Option<PathBuf> {
    mirrored_under(&answers_dir(state), folder, ANSWER_SUFFIX)
}

/// Where the answers about the folders below `folder` are saved, `None` for
/// a folder with no place there.
fn answers_below(state: &Path, folder: &AbsolutePath) -> Option<PathBuf> {
    match folder.parent_dir() {
        Some(_) => mirrored_under(&answers_dir(state), folder, ""),
        None => Some(answers_dir(state)),
    }
}

/// What removing `path` came to. One already gone is the wanted end state.
fn removed(path: &Path, outcome: std::io::Result<()>) -> Result<(), String> {
    hume_platform::io::removed_or_absent(outcome).map_err(|e| named(path, e))
}

/// Every folder with an answer saved under `state`, in no order. An answer
/// that cannot be read is an error.
fn saved_answers(state: &Path) -> Result<Vec<AbsolutePath>, String> {
    let base = answers_dir(state);
    let mut found = Vec::new();
    let mut folders = vec![base.clone()];
    while let Some(dir) = folders.pop() {
        let unread = |e: std::io::Error| named(&dir, e);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(unread(e)),
        };
        for entry in entries {
            let entry = entry.map_err(unread)?;
            let path = entry.path();
            if entry.file_type().map_err(unread)?.is_dir() {
                folders.push(path);
            } else if let Some(folder) = AbsolutePath::mirrored_at(&base, &path, ANSWER_SUFFIX)
                && load(&path)?
            {
                found.push(folder);
            }
        }
    }
    Ok(found)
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

/// Whether `file` is a saved answer. One of another format version is none.
fn load(file: &Path) -> Result<bool, String> {
    STAMP.load(file, |_| Ok(())).map(|answer| answer.is_some())
}

fn save(state: &Path, folder: &AbsolutePath) -> Result<(), String> {
    let file = answer_path(state, folder)
        .ok_or_else(|| format!("{} has no place in the state directory", folder.display()))?;
    stamped_file::write(&file, &STAMP.header())
}

/// Saves a trusted answer for `folder` under `state`, for a test that
/// starts an editor in a folder trusted before `init.scm` runs. `:trust`
/// cannot stand in: it saves nothing below a folder others can write to,
/// which is where Linux puts a test's temp dir.
#[cfg(test)]
pub(in crate::editor) fn save_trusted(state: &Path, folder: &AbsolutePath) {
    save(state, folder).expect("the answer saves");
}

/// Leaves an answer about `folder` under `state` that cannot be read.
#[cfg(test)]
pub(in crate::editor) fn save_unreadable(state: &Path, folder: &AbsolutePath) {
    let file = answer_path(state, folder).expect("the folder has a place under state");
    std::fs::create_dir_all(file.parent().expect("an answer is in a folder"))
        .expect("the answer's folder is made");
    std::fs::write(&file, b"not an answer").expect("the answer is written");
}

/// The folder to ask about for `place`, a canonical path: the first whose
/// answer counts for it ([`Reach::answering`]).
fn project_of(home: &HomeDir, place: &AbsolutePath) -> AbsolutePath {
    Reach::above(place.clone()).answering(home)[0].clone()
}

/// The home directory with its symlinks resolved, as the folders it is
/// compared with are. Read from disk the first time it is asked about.
pub(in crate::editor) struct HomeDir<'a> {
    dirs: &'a Dirs,
    canonical: OnceCell<Option<AbsolutePath>>,
}

impl<'a> HomeDir<'a> {
    fn of(dirs: &'a Dirs) -> Self {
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
}

/// A folder and the folders above it up to the root of the git repository
/// it is in, nearest first: the folders that are one author's code with it.
struct Reach(Vec<AbsolutePath>);

impl Reach {
    /// The reach of `folder` with its symlinks resolved. `Err`, naming it,
    /// when it does not resolve.
    fn of(folder: &AbsolutePath) -> Result<Self, String> {
        let resolved = folder.resolve().map_err(|e| named(folder, e))?;
        Ok(Self::above(resolved))
    }

    /// The reach of `folder`, a canonical path.
    fn above(folder: AbsolutePath) -> Self {
        Self(repository_reach(folder).collect())
    }

    /// The folder the reach starts at.
    fn folder(&self) -> &AbsolutePath {
        &self.0[0]
    }

    fn folders(&self) -> &[AbsolutePath] {
        &self.0
    }

    /// The folders above the one the reach starts at.
    fn above_first(&self) -> &[AbsolutePath] {
        &self.0[1..]
    }

    /// The root of the repository the reach ends at, `None` outside one.
    fn repository(&self) -> Option<&AbsolutePath> {
        self.0.last().filter(|top| holds_repository(top))
    }

    /// The folders whose answer counts for the reach, never none: the
    /// repository's root alone, so its servers and git share one answer,
    /// and every folder of the reach outside one. A repository that holds
    /// the home directory counts as none: trusting it would trust
    /// everything the user has.
    fn answering(&self, home: &HomeDir) -> &[AbsolutePath] {
        match self.repository() {
            Some(root) if !home.is_in(root) => std::slice::from_ref(root),
            _ => &self.0,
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
            self.trust.asking.insert(bid);
            return None;
        }
        Some(TrustedRoot(root.to_path_buf()))
    }

    /// The folder to trust for `bid`'s servers to start at `root`: the
    /// first of `root` and its file's folder that code may not run from.
    fn untrusted_for(&self, bid: BufferId, root: Option<&AbsolutePath>) -> Option<UntrustedFolder> {
        let folder = self.buffers.get(bid).folder();
        [root, folder.as_ref()]
            .into_iter()
            .flatten()
            .find_map(|place| self.untrusted_around(place))
    }

    /// The folder `bid` waits for an answer about, as
    /// [`Self::untrusted_for`] finds it for the root its servers start at.
    /// `None` when code may run from both, or `bid` has no file.
    fn waits_for(&self, bid: BufferId) -> Option<AbsolutePath> {
        self.untrusted_for(bid, self.lsp_root_of(bid).as_ref())
            .map(|untrusted| untrusted.folder().clone())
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
        self.trust.own_config_folder(own);
    }

    /// Whether code may run from `folder`: it is one HUME runs its own code
    /// from ([`Dirs::holds_own_code`](hume_platform::dirs::Dirs::holds_own_code)),
    /// or the user trusts its project: the repository around it, whose
    /// configuration can name programs too, else the folder. A repository
    /// that holds the home directory is the user's own and is not asked
    /// about.
    pub(in crate::editor) fn runs_code_from(&self, folder: &AbsolutePath) -> bool {
        self.untrusted_around(folder).is_none()
    }

    /// The folder to trust for code to run from `folder`, `None` when it
    /// already may.
    fn untrusted_around(&self, folder: &AbsolutePath) -> Option<UntrustedFolder> {
        if let Some(known) = self.trust.verdicts.borrow().get(folder) {
            return known.clone();
        }
        let verdict = self.judge(folder);
        self.trust
            .verdicts
            .borrow_mut()
            .insert(folder.clone(), verdict.clone());
        verdict
    }

    /// [`Self::untrusted_around`], read from the answers. A folder that does
    /// not resolve is its own untrusted folder, and an answer that cannot be
    /// read leaves its folder untrusted. The user is told of either.
    fn judge(&self, folder: &AbsolutePath) -> Option<UntrustedFolder> {
        let reach = match Reach::of(folder) {
            Ok(reach) => reach,
            Err(error) => {
                self.trust.found_unreadable(error);
                return Some(UntrustedFolder::new(folder.clone()));
            }
        };
        let own =
            self.dirs.holds(reach.folder()) || reach.folders().iter().any(|at| self.trust.owns(at));
        if own {
            return None;
        }
        let answering = reach.answering(&self.home());
        let state = self.dirs.state.as_deref();
        let trusted = self.trust.trusts(state, answering).unwrap_or_else(|error| {
            self.trust.found_unreadable(error);
            false
        });
        (!trusted).then(|| UntrustedFolder::new(answering[0].clone()))
    }

    /// Reads again what was found about each folder in use, and says
    /// whether any of it changed: another HUME may have trusted or untrusted
    /// a folder. What was found about every other folder is dropped, to be
    /// read when it is next asked about.
    pub(in crate::editor) fn answers_changed_elsewhere(&mut self) -> bool {
        let known = std::mem::take(self.trust.verdicts.get_mut());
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

    /// Makes `bid` ask for an answer about the git repository its file is
    /// in, when there is one and it is not trusted.
    pub(in crate::editor) fn ask_trust(&mut self, bid: BufferId) {
        let Some(folder) = self.buffers.get(bid).folder() else {
            return;
        };
        if !self.runs_code_from(&folder) && Reach::above(folder).repository().is_some() {
            self.trust.asking.insert(bid);
        }
    }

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
    /// Reports each error found reading the answers, then names the folder the
    /// focused buffer waits for, once a session, in a warning that gives the
    /// command that answers, or says that none does for a folder that takes
    /// no answer. No key answers: one typed for the buffer could then trust
    /// a folder.
    pub(in crate::editor) fn name_untrusted_folder(&mut self) {
        for error in self.state.trust.unreported.take() {
            self.report(Severity::Warning, format!("folder trust: {error}"));
        }
        let bid = self.focused_buffer_id();
        if !self.state.trust.asking.remove(&bid) {
            return;
        }
        let Some(folder) = self.state.waits_for(bid) else {
            return;
        };
        if !self.state.trust.named.insert(folder.clone()) {
            return;
        }
        let shown = display_form(&folder);
        self.report_behind_message(if self.state.takes_no_answer(&folder) {
            format!(
                "no language server or git runs for a file right in {shown}: trusting {shown} would trust the folders below it, your downloads included. Move the file to a folder of its own"
            )
        } else {
            format!("run :trust to let language servers and git run code from {shown}")
        });
    }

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
    ed.state.trust.named.insert(folder.clone());
    ed.trust_changed(format!("not trusted: {}", display_form(&folder)));
    Ok(())
}

/// `:trusted-folders`: show every trusted folder in a read-only view.
pub(in crate::editor) fn typed_trusted_folders(
    ed: &mut Editor,
    fp: FocusedPane,
) -> Result<(), CommandError> {
    let listed = ed
        .state
        .trust
        .answers(ed.state.dirs.state.as_deref())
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
