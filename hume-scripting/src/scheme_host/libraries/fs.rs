//! `(hume fs)`: the directories, paths and locks of a script, over the
//! natives of `(hume %fs)`.
//!
//! `(hume %fs)` holds every procedure that is a native. `(hume fs)` is a
//! source library that re-exports them and defines what is Scheme: the
//! declarations are in `fs.scm`, and the export list is built from the
//! native table, so the two cannot name different procedures.

use hume_platform::path::{completion_entries, is_safe_segment};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use super::{raise, raise_fs};
use crate::ScriptValue;
use crate::procedures::fs::{first_path_outside, path_join, path_to_display, replace_dir};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

/// The library of natives `(hume fs)` re-exports.
pub(super) const NAME: &[&str] = &["hume", "%fs"];

const RELATIVE: NamedParameter = NamedParameter {
    name: "relative",
    required: false,
};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("data-dir", Arity::Exactly(0), data_dir),
    Native::<ScriptEmbedding>::new("runtime-dir", Arity::Exactly(0), runtime_dir),
    Native::<ScriptEmbedding>::new("home-dir", Arity::Exactly(0), home_dir),
    Native::<ScriptEmbedding>::new("cwd", Arity::Exactly(0), cwd),
    Native::<ScriptEmbedding>::new("set-cwd!", Arity::Exactly(1), set_cwd),
    Native::<ScriptEmbedding>::new("path-join", Arity::AtLeast(1), join),
    Native::<ScriptEmbedding>::with_parameters(
        "path->display",
        Parameters {
            required: 1,
            optional: 0,
            named: &[RELATIVE],
            rest: false,
        },
        to_display,
    ),
    Native::<ScriptEmbedding>::new("safe-path-segment?", Arity::Exactly(1), safe_path_segment),
    Native::<ScriptEmbedding>::new("replace-dir!", Arity::Exactly(2), replace_dir_native),
    Native::<ScriptEmbedding>::new(
        "first-path-outside",
        Arity::Exactly(2),
        first_path_outside_native,
    ),
    Native::<ScriptEmbedding>::new("path-entries", Arity::Exactly(2), path_entries),
    Native::<ScriptEmbedding>::new("try-lock-file!", Arity::Exactly(1), try_lock_file),
    Native::<ScriptEmbedding>::new("unlock-file!", Arity::Exactly(1), unlock_file),
];

/// The source of `(hume fs)`: the natives of `(hume %fs)` re-exported, then
/// the declarations of `fs.scm`.
pub(in crate::scheme_host) fn source() -> String {
    let exports = NATIVES
        .iter()
        .map(Native::name)
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "(define-library (hume fs)\n(import (hume %fs))\n(export {exports})\n{})",
        include_str!("fs.scm")
    )
}

/// The text of `path`, or `#f` for none.
fn text_or_absent(heap: &mut Heap, path: Option<&std::path::Path>) -> Value {
    convert::script_value(
        heap,
        path.map_or(ScriptValue::ABSENT, |path| {
            ScriptValue::String(path.to_string_lossy().into_owned())
        }),
    )
}

/// `(data-dir)`: HUME's data directory, or `#f` when none is set.
fn data_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(text_or_absent(heap, ctx.dirs.data_dir_display.as_deref()))
}

/// `(runtime-dir)`: HUME's runtime directory, or `#f` when there is none.
fn runtime_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(text_or_absent(
        heap,
        ctx.dirs.runtime_dir_display.as_deref(),
    ))
}

/// `(home-dir)`: the user's home directory, or `#f` when the environment
/// names none.
fn home_dir(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(text_or_absent(
        heap,
        hume_platform::dirs::home_dir().as_deref(),
    ))
}

/// `(cwd)`: the editor's working directory.
fn cwd(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let cwd = ctx.host.buffers().cwd();
    Ok(text_or_absent(heap, Some(cwd.as_path())))
}

/// `(set-cwd! path)`: moves the editor's working directory, as `:cd` does.
fn set_cwd(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    ctx.host.buffers().set_cwd(&path).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(path-join segment ...)`: see [`path_join`].
fn join(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let segments = arguments
        .iter()
        .map(|&segment| decode::string(heap, segment, "segment"))
        .collect::<Result<Vec<_>, _>>()?;
    let joined = path_join(segments.iter().map(|segment| &**segment));
    Ok(Value::String(heap.alloc_string(joined)))
}

/// `(path->display path #:relative base)`: see [`path_to_display`].
fn to_display(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let base = decode::optional(arguments[1], |base| ctx.path_arg(heap, base, "#:relative"))?;
    let shown = path_to_display(&path, base.as_ref());
    Ok(Value::String(heap.alloc_string(shown)))
}

/// `(safe-path-segment? value)`: `#t` for a string that is safe as one path
/// segment, `#f` for anything else.
fn safe_path_segment(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(
        decode::string(heap, arguments[0], "value").is_ok_and(|name| is_safe_segment(&name)),
    ))
}

/// `(replace-dir! src dest)`: see [`replace_dir`].
fn replace_dir_native(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let src = ctx.path_arg(heap, arguments[0], "src")?;
    let dest = ctx.path_arg(heap, arguments[1], "dest")?;
    replace_dir(ctx, &src, &dest).map_err(raise_fs)?;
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
    Ok(convert::script_value(
        heap,
        outside.map_or(ScriptValue::ABSENT, ScriptValue::String),
    ))
}

/// `(path-entries dir prefix)`: the names in `dir` that a typed path ending
/// in `prefix` completes to, as `:e` lists them.
fn path_entries(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let prefix = decode::string(heap, arguments[1], "prefix")?;
    let entries = completion_entries(&dir, &prefix, false);
    Ok(convert::script_value(
        heap,
        ScriptValue::List(entries.into_iter().map(ScriptValue::String).collect()),
    ))
}

/// `(try-lock-file! path)`: see
/// [`FileLocks::try_lock`](crate::procedures::fs::FileLocks::try_lock).
fn try_lock_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    ctx.locks.try_lock(&path).map(Value::Bool).map_err(raise_fs)
}

/// `(unlock-file! path)`: releases the lock this run took on `path`.
fn unlock_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    ctx.locks.unlock(&path).map_err(raise)?;
    Ok(Value::Unspecified)
}
