//! The filesystem procedures both script hosts offer.

use std::collections::HashMap;
use std::fmt;
use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use hume_core::Severity;
use hume_platform::path::AbsolutePath;

use super::RunContext;

/// What a filesystem function refuses with.
#[derive(Debug)]
pub(crate) enum FsError {
    /// A filesystem operation failed.
    File(String),
    /// Any other refusal.
    Other(String),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::File(message) | Self::Other(message)) = self;
        f.write_str(message)
    }
}

/// `path`, taken as written, made absolute against `cwd` as
/// [`AbsolutePath::from_path`] makes it, its error naming `parameter`.
pub(crate) fn under_cwd(
    path: &Path,
    cwd: &AbsolutePath,
    parameter: &str,
) -> Result<AbsolutePath, String> {
    AbsolutePath::from_path(path, cwd).map_err(|e| format!("{parameter}: {}: {e}", path.display()))
}

/// The segments joined with the OS-native separator, as the text of
/// `PathBuf::push`'s result: an absolute segment replaces everything to its
/// left. No filesystem access.
pub(crate) fn path_join<'s>(segments: impl IntoIterator<Item = &'s str>) -> String {
    let mut joined = PathBuf::new();
    for segment in segments {
        joined.push(segment);
    }
    joined.to_string_lossy().into_owned()
}

/// `path` as a script shows it: relative to `base` when inside it. Otherwise,
/// or with no `base`, the display form: a Windows `\\?\` prefix stripped,
/// the home directory collapsed to `~`. The two are compared as written, so
/// a symlink is not followed.
pub(crate) fn path_to_display(path: &AbsolutePath, base: Option<&AbsolutePath>) -> String {
    base.and_then(|base| hume_platform::path::relative_to(path, base))
        .map_or_else(
            || hume_platform::path::display_form(path),
            |inside| inside.display().to_string(),
        )
}

/// Deletes the directory tree at `dir`, a missing one included.
pub(crate) fn remove_dir_tree_if_present(dir: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Moves the directory `src` to `dest`, replacing whatever directory `dest`
/// held and creating `dest`'s parent when absent. Either `src` ends up at
/// `dest`, or the call is refused with `dest` as it was. The whole call runs
/// with the budget stopped, so a script that runs out of budget cannot leave
/// `dest` deleted and `src` unmoved. `dest`'s old contents move aside to a
/// sibling `<name>.replaced` and are deleted last; a backup a crash left
/// there is cleared first. A backup that cannot be deleted is logged as a
/// warning and the call still succeeds, since `src` is in place by then.
pub(crate) fn replace_dir(
    ctx: &mut impl RunContext,
    src: &AbsolutePath,
    dest: &AbsolutePath,
) -> Result<(), FsError> {
    let (Some(parent), Some(name)) = (dest.parent(), dest.file_name()) else {
        return Err(FsError::Other(format!(
            "{} names no directory to replace",
            dest.display()
        )));
    };
    let mut backup_name = name.to_os_string();
    backup_name.push(".replaced");
    let backup = parent.join(backup_name);
    let backup_error = ctx
        .while_waiting(|| -> io::Result<Option<io::Error>> {
            std::fs::create_dir_all(parent)?;
            swap_dir_in(src, dest, &backup)?;
            Ok(remove_dir_tree_if_present(&backup).err())
        })
        .map_err(|e| FsError::File(format!("{} -> {}: {e}", src.display(), dest.display())))?;
    if let Some(e) = backup_error {
        ctx.log(
            Severity::Warning,
            format!(
                "replace-dir!: {} was replaced, but its old contents in {} were not deleted: {e}",
                dest.display(),
                backup.display()
            ),
        );
    }
    Ok(())
}

/// Moves `src` to `dest`, parking what `dest` held at `backup`, which stays
/// there for the caller to delete. A `backup` already present is deleted
/// first. When `src` cannot move, `dest` is put back; if that fails too, the
/// error names both failures and where the old contents are.
fn swap_dir_in(src: &Path, dest: &Path, backup: &Path) -> io::Result<()> {
    remove_dir_tree_if_present(backup)?;
    let had_dest = match std::fs::rename(dest, backup) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let Err(e) = std::fs::rename(src, dest) else {
        return Ok(());
    };
    if had_dest && let Err(restore) = std::fs::rename(backup, dest) {
        return Err(io::Error::new(
            e.kind(),
            format!(
                "{e}; putting {} back from {} failed too: {restore}",
                dest.display(),
                backup.display()
            ),
        ));
    }
    Err(e)
}

/// The first of `paths` that, with every symlink resolved, lies outside
/// `dir`, resolved the same way, returned as it was passed; `None` when none
/// does. `dir` itself counts as inside, and a relative path joins onto the
/// editor's working directory. A dangling symlink resolves to the path a
/// write through it would create ([`AbsolutePath::resolve`]), so one naming
/// a missing path outside `dir` is outside. `Err`, naming the path, when
/// one cannot be resolved, such as for a symlink cycle. The walk runs with
/// the budget stopped.
pub(crate) fn first_path_outside(
    ctx: &mut impl RunContext,
    dir: &AbsolutePath,
    paths: Vec<String>,
) -> Result<Option<String>, String> {
    let cwd = ctx.editor().buffers().cwd();
    let resolve = |p: &AbsolutePath| p.resolve().map_err(|e| format!("{}: {e}", p.display()));
    ctx.while_waiting(|| {
        let dir = resolve(dir)?;
        for as_given in paths {
            let path = under_cwd(Path::new(&as_given), &cwd, "paths")?;
            if !resolve(&path)?.starts_with(dir.as_path()) {
                return Ok(Some(as_given));
            }
        }
        Ok(None)
    })
}

/// The exclusive OS locks one run holds, by resolved path.
#[derive(Default)]
pub(crate) struct FileLocks(HashMap<PathBuf, HeldLock>);

impl FileLocks {
    /// Takes the exclusive OS lock on the file `path`, creating the file when
    /// absent: `true` when taken, `false` when another holder has it. The
    /// lock lasts until [`FileLocks::unlock`] or [`FileLocks::clear`], and
    /// the OS drops it when the process exits, so no lock is ever left over.
    /// Taking a lock already held is refused.
    pub(crate) fn try_lock(&mut self, path: &AbsolutePath) -> Result<bool, FsError> {
        if self.0.contains_key(path.as_path()) {
            return Err(FsError::Other(format!(
                "this session already holds {}",
                path.display()
            )));
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(|e| FsError::File(format!("{}: {e}", path.display())))?;
        match file.try_lock() {
            Ok(()) => {
                self.0.insert(path.to_path_buf(), HeldLock(file));
                Ok(true)
            }
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(e)) => Err(FsError::Other(format!("{}: {e}", path.display()))),
        }
    }

    /// Releases the lock held on `path`, refused when none is.
    pub(crate) fn unlock(&mut self, path: &AbsolutePath) -> Result<(), String> {
        self.0
            .remove(path.as_path())
            .map(|_| ())
            .ok_or_else(|| format!("this session does not hold {}", path.display()))
    }

    /// Releases every lock held.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// A file whose OS lock this process holds, released when dropped.
///
/// The lock belongs to the open file, which a child forked from any thread
/// shares until it starts its program, so closing this handle alone could
/// leave the lock held that long. Unlocking first releases it at once.
struct HeldLock(File);

impl Drop for HeldLock {
    fn drop(&mut self) {
        // Holding the lock means the unlock cannot fail, and the close that
        // follows releases it anyway.
        let _ = self.0.unlock();
    }
}
