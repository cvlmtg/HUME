//! The answers the user gave: saved in the state directory, one file per
//! trusted folder, or kept for this session.

use std::path::{Path, PathBuf};

use hume_platform::dirs::Dirs;
use hume_platform::path::{AbsolutePath, Reach, display_form, mirrored_under};
use rustc_hash::FxHashSet;

use crate::editor::error::named;
use crate::editor::stamped_file::{self, Stamp};

pub(super) const STAMP: Stamp = Stamp {
    magic: b"HUMETRST",
    format: 2,
    kind: "a folder trust file",
};

/// One trusted folder, and whether its answer is saved or lasts this session
/// only.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Listed {
    pub(super) folder: AbsolutePath,
    pub(super) saved: bool,
}

/// How long a recorded answer lasts.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kept {
    Saved,
    /// Only for this session, and why.
    ThisSession(String),
}

/// The folders the user trusts.
#[derive(Default)]
pub(super) struct Answers {
    /// Those trusted until HUME quits. The others are read from disk.
    session: FxHashSet<AbsolutePath>,
    /// Whether every folder is trusted, whatever was answered.
    #[cfg(test)]
    everything: bool,
}

impl Answers {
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

    /// Whether one of `folders`, each canonical, is trusted.
    pub(super) fn trusts(
        &self,
        state: Option<&Path>,
        folders: &[AbsolutePath],
    ) -> Result<bool, String> {
        #[cfg(test)]
        if self.everything {
            return Ok(true);
        }
        Ok(self.answered(state, folders)?.is_some())
    }

    /// Trusts `folder`, a canonical path: saved, or kept for this session
    /// when it cannot be, or when another user could put a folder of their
    /// own at the same path.
    pub(super) fn trust(&mut self, dirs: &Dirs, folder: &AbsolutePath) -> Kept {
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
        match saved {
            Ok(()) => {
                self.session.remove(folder);
                Kept::Saved
            }
            Err(why) => {
                self.trust_for_session(folder.clone());
                Kept::ThisSession(why)
            }
        }
    }

    pub(super) fn trust_for_session(&mut self, folder: AbsolutePath) {
        self.session.insert(folder);
    }

    /// Drops the answers at `folder`, a canonical path, and below it, which
    /// leaves them all untrusted. Refused for a folder trusted through one
    /// above it, which only untrusting that one changes.
    pub(super) fn untrust(
        &mut self,
        state: Option<&Path>,
        folder: &AbsolutePath,
    ) -> Result<(), String> {
        let reach = Reach::above(folder.clone());
        if let Some(above) = self.answered(state, reach.above_first())? {
            return Err(format!(
                "{} is trusted through {}: untrust that folder",
                display_form(folder),
                display_form(above)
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
        Ok(())
    }

    /// Every trusted folder, by path.
    pub(super) fn list(&self, state: Option<&Path>) -> Result<Vec<Listed>, String> {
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

    /// Every folder trusted, for a test whose subject is not trust.
    #[cfg(test)]
    pub(super) fn of_everything() -> Self {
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
pub(super) fn answer_path(state: &Path, folder: &AbsolutePath) -> Option<PathBuf> {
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

/// Whether `file` is a saved answer. One of another format version is none.
fn load(file: &Path) -> Result<bool, String> {
    STAMP.load(file, |_| Ok(())).map(|answer| answer.is_some())
}

pub(super) fn save(state: &Path, folder: &AbsolutePath) -> Result<(), String> {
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
