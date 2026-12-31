//! The filesystem procedures.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use hume_core::Severity;
use hume_platform::path::AbsolutePath;

use crate::run_state::{OutsidePermit, RunState};

/// What a filesystem function refuses with.
#[derive(Debug)]
pub(crate) enum FsError {
    /// A filesystem operation failed.
    File(String),
    /// Any other refusal.
    Other(String),
}

impl FsError {
    /// `error`, which failed an operation on `path`, as `<path>: <error>`.
    pub(crate) fn at(path: &Path, error: &io::Error) -> Self {
        Self::File(format!("{}: {error}", path.display()))
    }

    /// `error`, which failed an operation moving `from` to `to`, as
    /// `<from> -> <to>: <error>`.
    pub(crate) fn between(from: &Path, to: &Path, error: &io::Error) -> Self {
        Self::File(format!("{} -> {}: {error}", from.display(), to.display()))
    }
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

/// Moves the editor's working directory to `path`, as `:cd` does.
pub(crate) fn set_cwd(
    run: &mut RunState<'_>,
    permit: &OutsidePermit,
    path: &AbsolutePath,
) -> Result<(), String> {
    run.host.write()?.workspace().set_cwd(permit, path)?;
    Ok(())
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
    ctx: &mut RunState<'_>,
    permit: &OutsidePermit,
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
            permit.make_dir(parent)?;
            swap_dir_in(permit, src, dest, &backup)?;
            Ok(permit.remove_dir_tree_if_present(&backup).err())
        })
        .map_err(|e| FsError::between(src, dest, &e))?;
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
fn swap_dir_in(permit: &OutsidePermit, src: &Path, dest: &Path, backup: &Path) -> io::Result<()> {
    permit.remove_dir_tree_if_present(backup)?;
    let had_dest = match permit.rename(dest, backup) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let Err(e) = permit.rename(src, dest) else {
        return Ok(());
    };
    if had_dest && let Err(restore) = permit.rename(backup, dest) {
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

/// The suffix of a data file's name.
const DATA_FILE_SUFFIX: &str = ".scm";

/// The names of the entries of `dir`, as lossy text, in no particular order.
fn entry_names(dir: &Path) -> io::Result<Vec<String>> {
    std::fs::read_dir(dir)?
        .map(|entry| {
            entry.map(|entry| {
                entry
                    .file_name()
                    .into_string()
                    .unwrap_or_else(|name| name.to_string_lossy().into_owned())
            })
        })
        .collect()
}

/// The names of the entries of `dir`, none for a `dir` that is missing.
fn entry_names_if_present(dir: &AbsolutePath) -> Result<Vec<String>, FsError> {
    match entry_names(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        names => names.map_err(|e| FsError::at(dir, &e)),
    }
}

/// The names of the entries of `dir`, sorted by byte order. Refused when
/// `dir` cannot be read, a missing one included.
pub(crate) fn dir_entries(dir: &AbsolutePath) -> Result<Vec<String>, FsError> {
    let mut names = entry_names(dir).map_err(|e| FsError::at(dir, &e))?;
    names.sort_unstable();
    Ok(names)
}

/// The names of the entries of `dir` that end in `suffix` and are longer than
/// it, with `suffix` cut off, sorted after the cut: sorting the full names
/// would put `"a-b.x"` ahead of `"a.x"` (`'-'` sorts before `'.'`). A missing
/// `dir` has none. Refused when `dir` exists and cannot be read.
pub(crate) fn stems_with_suffix(dir: &AbsolutePath, suffix: &str) -> Result<Vec<String>, FsError> {
    let mut stems: Vec<String> = entry_names_if_present(dir)?
        .into_iter()
        .filter_map(|mut name| {
            let stem_len = name.strip_suffix(suffix)?.len();
            (stem_len > 0).then(|| {
                name.truncate(stem_len);
                name
            })
        })
        .collect();
    stems.sort_unstable();
    Ok(stems)
}

/// The stems of the data files (`<stem>.scm`) in `dir`: see
/// [`stems_with_suffix`].
pub(crate) fn data_file_names(dir: &AbsolutePath) -> Result<Vec<String>, FsError> {
    stems_with_suffix(dir, DATA_FILE_SUFFIX)
}

/// The path of the data file `<name>.scm` in `dir`, the `dir` as the script
/// wrote it joined with the file's name, or `None` when `dir` holds no such
/// file or is missing. A relative `dir` joins onto the editor's working
/// directory. The file is found only when its name is spelled the same as
/// an entry in the directory's listing. That keeps a lookup inside the
/// directory (a `name` of `"../x"` finds nothing) and gives the same answer
/// on a case-insensitive filesystem as on a case-sensitive one. Refused when
/// `dir` cannot be resolved, or exists and cannot be read.
pub(crate) fn data_file(
    ctx: &mut RunState<'_>,
    dir: &str,
    name: &str,
) -> Result<Option<String>, FsError> {
    let cwd = ctx.host.read().workspace().cwd();
    let absolute = under_cwd(Path::new(dir), &cwd, "dir").map_err(FsError::Other)?;
    let file = format!("{name}{DATA_FILE_SUFFIX}");
    let listed = lists_entry(&absolute, file.as_ref()).map_err(|e| FsError::at(&absolute, &e))?;
    Ok(listed.then(|| path_join([dir, &file])))
}

/// Whether the listing of `dir` holds an entry spelled the same as `name`,
/// case included, `false` when `dir` is missing. A plain stat would match a
/// differently-cased name on a case-insensitive filesystem and not on
/// others, and would follow a `..` in `name` out of `dir`.
pub(crate) fn lists_entry(dir: &Path, name: &OsStr) -> io::Result<bool> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        entries => entries?,
    };
    for entry in entries {
        if entry?.file_name() == name {
            return Ok(true);
        }
    }
    Ok(false)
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
    ctx: &mut RunState<'_>,
    dir: &AbsolutePath,
    paths: Vec<String>,
) -> Result<Option<String>, String> {
    let cwd = ctx.host.read().workspace().cwd();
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
    pub(crate) fn try_lock(
        &mut self,
        permit: &OutsidePermit,
        path: &AbsolutePath,
    ) -> Result<bool, FsError> {
        if self.0.contains_key(path.as_path()) {
            return Err(FsError::Other(format!(
                "this session already holds {}",
                path.display()
            )));
        }
        let file = permit
            .open_lock_file(path)
            .map_err(|e| FsError::at(path, &e))?;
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
