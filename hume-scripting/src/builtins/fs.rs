//! Editor-integration filesystem builtins for HUME's Steel scripting engine.
//!
//! Full-trust plugin model (see `user-manual/docs/writing-plugins.md`'s
//! "Filesystem and processes"): general filesystem access goes through Steel's own
//! `steel/filesystem`/`steel/ports` stdlib, not a HUME builtin. What remains
//! here is editor-integration info Steel can't derive on its own,
//! `path-join`'s Windows UNC-prefix stripping (Steel's own
//! `canonicalize-path` leaks `\\?\`, which external tools reject), and what
//! the session has to own: a tree delete the budget does not count, a
//! directory swap the budget cannot split, file locks released when the
//! session ends, and a program lookup on the editor's search path.
//!
//! The path arguments of `set-cwd!`, `replace-dir!`, `remove-dir!`, the lock
//! pair, `path-entries` and `first-path-outside` are
//! [`ScriptPath`](super::args::ScriptPath)s, and so is each of
//! `first-path-outside`'s `paths`.
//!
//! | Steel name      | Signature                      | Notes                                        |
//! |-----------------|--------------------------------|----------------------------------------------|
//! | `data-dir`      | `() → string \| #f`            | HUME data directory (XDG), or `#f` if unset  |
//! | `runtime-dir`   | `() → string \| #f`            | Runtime dir, or `#f` if absent               |
//! | `cwd`           | `() → string`                  | The editor's working directory               |
//! | `set-cwd!`      | `string → void`                | `:cd`: moves the editor's working directory  |
//! | `replace-dir!`  | `string string → void`         | Moves a directory into another's place, all or nothing |
//! | `remove-dir!`   | `string → void`                | Deletes a directory tree, budget stopped     |
//! | `try-lock-file!` | `string → bool`               | Exclusive OS lock, held until `unlock-file!` or the session ends |
//! | `unlock-file!`  | `string → void`                | Releases a lock this session took            |
//! | `first-path-outside` | `string list → string \| #f` | The first path that, symlinks resolved, lies outside a directory |
//! | `path-join`     | `string… → string`             | OS-native join; no sandbox, no filesystem access |
//! | `path->display` | `string → string`               | Relative to `#:relative` inside it, else UNC-strip + `~`-collapse; reads the filesystem only for a `..` on Unix |
//! | `safe-path-segment?` | `any → bool`              | `#t` for a string safe as one path segment   |
//! | `path-entries`  | `string string → list`         | What a typed path completes to, as `:e` lists it |
//! | `path-programs` | `string list proc → job`       | Lists the search path's programs by name prefix in the background |
//! | `find-program`  | `string → string \| #f`        | Where a program runs from, on the search path |
//! | `home-dir`      | `() → string \| #f`            | The user's home directory                    |
//! | `stems-with-suffix` | `string string → list`     | The stems of a directory's files that end in a suffix |
//! | `data-file-names` | `string → list`              | The stems of a directory's `.scm` files      |
//! | `data-file`     | `string string → string \| #f` | The path of a directory's `<name>.scm`, when it holds one |
//!
//! `path-separator` is *not* registered here: steel-core's `steel/meta`
//! module already provides it as a bare global (`Engine::new()` baseline),
//! and HUME registering its own would silently shadow it.

use std::path::Path;

use hume_platform::path::AbsolutePath;

use steel::rvals::{IntoSteelVal, SteelVal};

use crate::SteelCtx;
use crate::procedures::RunContext;
use crate::procedures::{fs, process};

use super::SteelResult;
use super::args::{ABSENT, list_to_strings, relative_base_arg, string_list};
use super::errors::generic_err;

// ── data-dir / runtime-dir ───────────────────────────────────────────────────

/// Shared body for the builtins returning a path: `dir`'s display-form path
/// as a string, or `#f` if `dir` is `None`.
fn dir_builtin(dir: Option<&Path>) -> SteelResult {
    match dir {
        Some(p) => p
            .to_string_lossy()
            .as_ref()
            .into_steelval()
            .map_err(generic_err),
        None => Ok(ABSENT),
    }
}

/// `(data-dir)`: returns the HUME data directory as a string, or `#f` if
/// HOME/APPDATA is unset.
///
/// The returned path is the display form (no `\\?\` extended-length prefix on
/// Windows) so Scheme plugins can safely join segments with `(path-join …)`
/// or, if necessary, plain string concatenation.
pub(crate) fn data_dir(ctx: &mut SteelCtx) -> SteelResult {
    dir_builtin(ctx.dirs.data_dir_display.as_deref())
}

/// `(runtime-dir)`: returns the HUME runtime directory as a string, or `#f`
/// if no runtime directory was found.
///
/// The returned path is the display form (no `\\?\` extended-length prefix on
/// Windows).
pub(crate) fn runtime_dir(ctx: &mut SteelCtx) -> SteelResult {
    dir_builtin(ctx.dirs.runtime_dir_display.as_deref())
}

/// `(cwd)`: the editor's working directory as a string: the base `:e` and
/// every spawned child resolve against. Display form, like `(data-dir)`.
pub(crate) fn cwd(ctx: &mut SteelCtx) -> SteelResult {
    dir_builtin(Some(ctx.host.buffers().cwd().as_path()))
}

/// `(set-cwd! path)`: moves the editor's working directory and the process
/// one with it, like `:cd path`: a relative `path` joins onto the current
/// one, and the result is canonicalized. Raises when `path` is not a
/// directory.
pub(crate) fn set_cwd(ctx: &mut SteelCtx, path: AbsolutePath) -> SteelResult {
    ctx.host.buffers().set_cwd(&path).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(replace-dir! src dest)`: moves the directory `src` to `dest` (relative
/// paths join onto `(cwd)`), replacing whatever directory `dest` held: see
/// [`fs::replace_dir`].
pub(crate) fn replace_dir(
    ctx: &mut SteelCtx,
    src: AbsolutePath,
    dest: AbsolutePath,
) -> SteelResult {
    fs::replace_dir(ctx, &src, &dest).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(remove-dir! dir)`: deletes the directory `dir` and everything in it
/// (a missing `dir` raises), with the session's budget stopped while the OS
/// works. A relative `dir` joins onto `(cwd)`.
pub(crate) fn remove_dir(ctx: &mut SteelCtx, dir: AbsolutePath) -> SteelResult {
    ctx.while_waiting(|| std::fs::remove_dir_all(&dir))?;
    Ok(SteelVal::Void)
}

/// `(try-lock-file! path)`: takes the exclusive OS lock on the file `path`
/// (a relative one joins onto `(cwd)`), creating the file when absent:
/// `#t` when taken, `#f` when another holder has it. The lock lasts until
/// `unlock-file!` or the end of the session, whichever comes first. Taking
/// a lock this session already holds raises. See [`fs::FileLocks::try_lock`].
pub(crate) fn try_lock_file(ctx: &mut SteelCtx, path: AbsolutePath) -> SteelResult {
    ctx.file_locks
        .try_lock(&path)
        .map(SteelVal::BoolV)
        .map_err(generic_err)
}

/// `(unlock-file! path)`: releases the lock `try-lock-file!` took on `path`
/// this session. Raises when this session does not hold it.
pub(crate) fn unlock_file(ctx: &mut SteelCtx, path: AbsolutePath) -> SteelResult {
    ctx.file_locks
        .unlock(&path)
        .map(|()| SteelVal::Void)
        .map_err(generic_err)
}

// ── Path containment ─────────────────────────────────────────────────────────

/// `(first-path-outside dir paths)`: the first of `paths` that, with every
/// symlink resolved, lies outside `dir`, returned as it was passed; `#f`
/// when none does. See [`fs::first_path_outside`].
pub(crate) fn first_path_outside(
    ctx: &mut SteelCtx,
    dir: AbsolutePath,
    paths: SteelVal,
) -> SteelResult {
    let given = list_to_strings(paths, "paths")?;
    fs::first_path_outside(ctx, &dir, given)
        .map_err(generic_err)?
        .into_steelval()
        .map_err(generic_err)
}

// ── Data files ───────────────────────────────────────────────────────────────

/// `(stems-with-suffix dir suffix)`: see [`fs::stems_with_suffix`]. A
/// relative `dir` joins onto `(cwd)`.
pub(crate) fn stems_with_suffix(
    _ctx: &mut SteelCtx,
    dir: AbsolutePath,
    suffix: String,
) -> SteelResult {
    fs::stems_with_suffix(&dir, &suffix)
        .map(string_list)
        .map_err(generic_err)
}

/// `(data-file-names dir)`: see [`fs::data_file_names`].
pub(crate) fn data_file_names(_ctx: &mut SteelCtx, dir: AbsolutePath) -> SteelResult {
    fs::data_file_names(&dir)
        .map(string_list)
        .map_err(generic_err)
}

/// `(data-file dir name)`: see [`fs::data_file`]. The path is `dir` as it
/// was passed, joined with the file's name.
pub(crate) fn data_file(ctx: &mut SteelCtx, dir: String, name: String) -> SteelResult {
    fs::data_file(ctx, &dir, &name)
        .map_err(generic_err)?
        .into_steelval()
        .map_err(generic_err)
}

// ── Completion listings ──────────────────────────────────────────────────────

/// `(path-entries dir prefix)`: the names in `dir` (relative to `(cwd)`)
/// that a typed path ending in `prefix` completes to, as `:e` lists them:
/// [`hume_platform::path::completion_entries`]'s rule.
pub(crate) fn path_entries(_ctx: &mut SteelCtx, dir: AbsolutePath, prefix: String) -> SteelResult {
    Ok(string_list(hume_platform::path::completion_entries(
        &dir, &prefix, false,
    )))
}

/// `(path-programs prefix extensions on-names)`: lists the programs on the
/// editor's search path whose names start with `prefix` in the background,
/// calling `(on-names names done?)` as they are found
/// ([`AsyncProcessHost::scan_programs`](crate::host::AsyncProcessHost::scan_programs)),
/// and returns the job `cancel-async!` stops it by. `extensions` (`".exe"`,
/// …) are the file extensions that name a program on Windows.
pub(crate) fn path_programs(
    ctx: &mut SteelCtx,
    prefix: String,
    extensions: SteelVal,
    on_names: crate::Callback,
) -> SteelResult {
    let extensions = list_to_strings(extensions, "extensions")?;
    let job = ctx
        .async_process()
        .map_err(generic_err)?
        .scan_programs(prefix, extensions, on_names)
        .map_err(generic_err)?;
    Ok(job.into_steel_val())
}

/// `(find-program name)`: the path of the program `name` runs as, looked up
/// on the editor's search path (the `PATH` HUME started with, which every
/// program HUME starts gets), a relative entry taken from `(cwd)`. `#f` when
/// there is none, or no search path.
pub(crate) fn find_program(ctx: &mut SteelCtx, name: String) -> SteelResult {
    dir_builtin(process::find_program(ctx.editor(), &name).as_deref())
}

/// `(home-dir)`: the user's home directory, or `#f` when the environment
/// names none.
pub(crate) fn home_dir() -> SteelResult {
    dir_builtin(hume_platform::dirs::home_dir().as_deref())
}

// ── path-join ─────────────────────────────────────────────────────────────────

/// `(path-join seg1 seg2 …)`: join path segments using the OS-native
/// separator and return the result as a string, by [`fs::path_join`].
///
/// This lets plugins build paths portably without hard-coding `"/"` or `"\\"`.
/// No sandbox check: it does not access the filesystem.
pub(crate) fn path_join(args: &[SteelVal]) -> SteelResult {
    if args.is_empty() {
        steel::stop!(ArityMismatch => "expects at least 1 arg, got 0");
    }
    let mut segments = Vec::with_capacity(args.len());
    for (i, arg) in args.iter().enumerate() {
        match arg {
            SteelVal::StringV(s) => segments.push(s.as_str()),
            _ => steel::stop!(TypeMismatch =>
                "arg {} must be a string, got {:?}", i, arg),
        }
    }
    fs::path_join(segments).into_steelval().map_err(generic_err)
}

// ── safe-path-segment? ────────────────────────────────────────────────────────

/// `(safe-path-segment? name)`: `#t` iff `name` is a string that is safe to use
/// as one filesystem path segment, per `hume_platform::path::is_safe_segment`.
/// Any other value answers `#f`, so a plugin can hand it an unchecked argument.
///
/// `:` is rejected because on Windows a segment like `c:evil` after a single
/// path component makes `PathBuf::push` treat it as a drive-relative root,
/// replacing the base path instead of joining onto it.
pub(crate) fn safe_path_segment(args: &[SteelVal]) -> SteelResult {
    let [name] = args else {
        steel::stop!(ArityMismatch =>
            "expects 1 arg, got {}", args.len());
    };
    Ok(SteelVal::BoolV(
        matches!(name, SteelVal::StringV(s) if hume_platform::path::is_safe_segment(s.as_str())),
    ))
}

// ── path->display ─────────────────────────────────────────────────────────────

/// `(path->display path #:relative base)`: `path` as a plugin shows it, the
/// same way `buffer-display-path` shows a buffer's file (e.g.
/// `lsp/place-display`'s call on the path `lsp-locations->places` decoded).
/// Both paths are made absolute as every script path is: a relative one is
/// taken against `(cwd)`, and a `..` is resolved as the OS resolves it: on
/// disk on Unix, raising when the directory before it cannot be, and by name
/// on Windows. See [`fs::path_to_display`].
pub(crate) fn path_to_display(
    ctx: &mut SteelCtx,
    path: AbsolutePath,
    relative: SteelVal,
) -> SteelResult {
    let base = relative_base_arg(relative, || ctx.host.buffers().cwd())?;
    fs::path_to_display(&path, base.as_ref())
        .into_steelval()
        .map_err(generic_err)
}

#[cfg(test)]
mod tests;
