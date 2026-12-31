//! The files of the `:tutor` lesson: an editable copy in a folder of its
//! own, so `:w` never changes the installed lesson.

use std::path::Path;

use hume_platform::path::AbsolutePath;

use super::error::CommandError;

/// The folder the lesson is copied into. Only [`lesson_folder`] makes one.
pub(in crate::editor) struct LessonFolder {
    dir: AbsolutePath,
    made: bool,
}

impl LessonFolder {
    /// Its canonical path, as the buffer store keeps a path (`/private/var`
    /// for `/var` on macOS).
    pub(in crate::editor) fn dir(&self) -> &AbsolutePath {
        &self.dir
    }

    /// The folder when [`lesson_folder`] made it, for this user alone: it
    /// holds only what HUME puts in it. `None` for one that was already
    /// there, which holds what an earlier program left.
    pub(in crate::editor) fn own_dir(&self) -> Option<&AbsolutePath> {
        self.made.then_some(&self.dir)
    }
}

/// Makes the lesson's folder under `tmp_base`, one per process, or takes the
/// one already there when it is the user's alone.
pub(in crate::editor) fn lesson_folder(tmp_base: &Path) -> Result<LessonFolder, CommandError> {
    let tmp_dir = tmp_base.join(format!("hume-{}", std::process::id()));
    let failed = |e| CommandError::new(format!("could not create tutor tmp dir: {e}"));
    std::fs::create_dir_all(tmp_base).map_err(failed)?;
    // In a shared temp directory someone else can make the folder first and
    // put a link in it for the lesson's copy to follow.
    let made = match hume_platform::io::create_private_dir(&tmp_dir) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !hume_platform::io::is_own_folder(&tmp_dir).map_err(failed)? {
                return Err(CommandError::new(format!(
                    "{} is already there and is not yours alone: remove it",
                    tmp_dir.display()
                )));
            }
            false
        }
        Err(e) => return Err(failed(e)),
    };
    let dir = AbsolutePath::canonicalize(&tmp_dir)
        .map_err(|e| CommandError::new(format!("could not canonicalize tutor tmp dir: {e}")))?;
    Ok(LessonFolder { dir, made })
}

/// Copies the installed lesson at `source` to `copy`, over a copy an
/// earlier `:tutor` left there.
pub(in crate::editor) fn copy_lesson(
    source: &Path,
    copy: &AbsolutePath,
) -> Result<(), CommandError> {
    std::fs::copy(source, copy)
        .map(drop)
        .map_err(|e| CommandError::new(format!("could not copy tutor.rst to tmp: {e}")))
}
