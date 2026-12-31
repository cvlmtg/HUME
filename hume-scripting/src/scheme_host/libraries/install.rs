//! `(hume install)`: what a plugin that installs files into HUME's
//! directories needs beyond `(hume fs)`: replacing a directory whole,
//! checking that links stay inside one, listing the names an installer wrote,
//! and locking a file against another install. A script imports the library
//! by name.

use hume_scheme::{Arity, Error, Heap, Value};

use super::{raise, raise_fs, string_list, string_or_absent};
use crate::procedures::fs::{first_path_outside, replace_dir, stems_with_suffix};
use crate::scheme_host::HostNative;
use crate::scheme_host::{ScriptCtx, decode};

/// The name of the library.
pub(super) const NAME: &[&str] = &["hume", "install"];

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("replace-dir!", Arity::Exactly(2), replace_dir_native),
    HostNative::new(
        "first-path-outside",
        Arity::Exactly(2),
        first_path_outside_native,
    ),
    HostNative::new("try-lock-file!", Arity::Exactly(1), try_lock_file),
    HostNative::new("unlock-file!", Arity::Exactly(1), unlock_file),
    HostNative::new("stems-with-suffix", Arity::Exactly(2), stems),
];

/// `(replace-dir! src dest)`: see [`replace_dir`].
fn replace_dir_native(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let src = ctx.path_arg(heap, arguments[0], "src")?;
    let dest = ctx.path_arg(heap, arguments[1], "dest")?;
    let permit = ctx.permit_outside("replace-dir!").map_err(raise)?;
    replace_dir(ctx, &permit, &src, &dest).map_err(raise_fs)?;
    Ok(Value::Unspecified)
}

/// `(first-path-outside dir paths)`: see [`first_path_outside`]. The path as
/// it was passed, or `#f`.
fn first_path_outside_native(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let paths = decode::strings(heap, arguments[1], "paths")?;
    let outside = first_path_outside(ctx, &dir, paths).map_err(raise)?;
    Ok(string_or_absent(heap, outside))
}

/// `(try-lock-file! path)`: see
/// [`FileLocks::try_lock`](crate::procedures::fs::FileLocks::try_lock).
fn try_lock_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let permit = ctx.permit_outside("try-lock-file!").map_err(raise)?;
    ctx.file_locks
        .try_lock(&permit, &path)
        .map(Value::Bool)
        .map_err(raise_fs)
}

/// `(unlock-file! path)`: releases the lock this run took on `path`.
fn unlock_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    ctx.file_locks.unlock(&path).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(stems-with-suffix dir suffix)`: see [`stems_with_suffix`].
fn stems(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let suffix = decode::string(heap, arguments[1], "suffix")?;
    let names = stems_with_suffix(&dir, &suffix).map_err(raise_fs)?;
    Ok(string_list(heap, names))
}
