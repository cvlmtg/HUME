//! The folders that are one author's code.

use std::io;

use super::AbsolutePath;

/// A folder and the folders above it up to the root of the git repository
/// it is in, or to the filesystem root outside one, nearest first: the
/// folders that are one author's code with it.
#[derive(Debug)]
pub struct Reach(Vec<AbsolutePath>);

impl Reach {
    /// The reach of `place`, a folder or a file, with its symlinks resolved
    /// as [`AbsolutePath::resolve`] does, failing as it does.
    pub fn of(place: &AbsolutePath) -> io::Result<Self> {
        place.resolve().map(Self::above)
    }

    /// The reach of `place`, a canonical path.
    pub fn above(place: AbsolutePath) -> Self {
        let up = |at: &AbsolutePath| {
            if holds_repository(at) {
                None
            } else {
                at.parent_dir()
            }
        };
        Self(std::iter::successors(Some(place), up).collect())
    }

    /// Every folder of the reach, never none.
    pub fn folders(&self) -> &[AbsolutePath] {
        &self.0
    }

    /// The folders above the place the reach starts at.
    pub fn above_first(&self) -> &[AbsolutePath] {
        &self.0[1..]
    }

    /// The place the reach starts at, with its symlinks resolved.
    pub fn place(&self) -> &AbsolutePath {
        &self.0[0]
    }

    /// The root of the repository the reach ends at, `None` outside one.
    pub fn repository(&self) -> Option<&AbsolutePath> {
        self.0.last().filter(|top| holds_repository(top))
    }
}

/// Whether `folder` is the root of a git repository.
fn holds_repository(folder: &AbsolutePath) -> bool {
    folder.join(".git").exists()
}
