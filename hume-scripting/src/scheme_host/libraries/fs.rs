//! `(hume fs)`: the directories, paths, files and locks of a script, over the
//! natives of `(hume %fs)`.
//!
//! `(hume %fs)` holds every procedure that is a native. `(hume fs)` is a
//! source library that re-exports them and defines what is Scheme: the
//! declarations are in `fs.scm`, and the export list is built from the
//! native table, so the two cannot name different procedures.

use std::path::Path;

use hume_platform::path::{completion_entries, is_safe_segment};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use super::{raise, raise_fs};
use crate::ScriptValue;
use crate::procedures::RunContext;
use crate::procedures::fs::{
    FsError, data_file, data_file_names, dir_entries, first_path_outside, path_join,
    path_to_display, remove_dir_tree_if_present, replace_dir, stems_with_suffix,
};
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
    Native::<ScriptEmbedding>::new("dir?", Arity::Exactly(1), is_dir),
    Native::<ScriptEmbedding>::new("file?", Arity::Exactly(1), is_file),
    Native::<ScriptEmbedding>::new("symlink?", Arity::Exactly(1), is_symlink),
    Native::<ScriptEmbedding>::new("dir-entries", Arity::Exactly(1), dir_entries_native),
    Native::<ScriptEmbedding>::new("make-dir!", Arity::Exactly(1), make_dir),
    Native::<ScriptEmbedding>::new("remove-dir!", Arity::Exactly(1), remove_dir),
    Native::<ScriptEmbedding>::new("remove-file!", Arity::Exactly(1), remove_file),
    Native::<ScriptEmbedding>::new("rename-file!", Arity::Exactly(2), rename_file),
    Native::<ScriptEmbedding>::new("read-file", Arity::Exactly(1), read_file),
    Native::<ScriptEmbedding>::new("write-file!", Arity::Exactly(2), write_file),
    Native::<ScriptEmbedding>::new("path-parent", Arity::Exactly(1), path_parent),
    Native::<ScriptEmbedding>::new("path-file-name", Arity::Exactly(1), path_file_name),
    Native::<ScriptEmbedding>::new("path-absolute?", Arity::Exactly(1), path_absolute),
    Native::<ScriptEmbedding>::new("path-separator", Arity::Exactly(0), path_separator),
    Native::<ScriptEmbedding>::new("stems-with-suffix", Arity::Exactly(2), stems),
    Native::<ScriptEmbedding>::new("data-file-names", Arity::Exactly(1), data_file_stems),
    Native::<ScriptEmbedding>::new("data-file", Arity::Exactly(2), data_file_path),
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

/// A list of `strings`.
fn string_list(heap: &mut Heap, strings: Vec<String>) -> Value {
    convert::script_value(
        heap,
        ScriptValue::List(strings.into_iter().map(ScriptValue::String).collect()),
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
    Ok(string_list(heap, completion_entries(&dir, &prefix, false)))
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

/// `(dir? path)`: whether `path`, links followed, is a directory.
fn is_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    Ok(Value::Bool(path.is_dir()))
}

/// `(file? path)`: whether `path`, links followed, is a regular file.
fn is_file(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    Ok(Value::Bool(path.is_file()))
}

/// `(symlink? path)`: whether `path` itself is a symbolic link.
fn is_symlink(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    Ok(Value::Bool(
        std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink()),
    ))
}

/// `(dir-entries dir)`: see [`dir_entries`].
fn dir_entries_native(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let names = dir_entries(&dir).map_err(raise_fs)?;
    Ok(string_list(heap, names))
}

/// `(make-dir! dir)`: creates `dir` and its missing parents.
fn make_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    std::fs::create_dir_all(&dir).map_err(|e| file_error(&dir, &e))?;
    Ok(Value::Unspecified)
}

/// `(remove-dir! dir)`: deletes `dir` and everything in it, a missing one
/// included, with the budget stopped while the OS works. A failure names
/// `dir` as its irritant.
fn remove_dir(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    ctx.while_waiting(|| remove_dir_tree_if_present(&dir))
        .map_err(|e| {
            let shown = Value::String(heap.alloc_string(dir.display().to_string()));
            Error::file(e.to_string(), [shown])
        })?;
    Ok(Value::Unspecified)
}

/// `(remove-file! path)`: deletes the file, a missing one included.
fn remove_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(file_error(&path, &e)),
        _ => Ok(Value::Unspecified),
    }
}

/// `(rename-file! from to)`: renames as the operating system does.
fn rename_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let from = ctx.path_arg(heap, arguments[0], "from")?;
    let to = ctx.path_arg(heap, arguments[1], "to")?;
    std::fs::rename(&from, &to).map_err(|e| raise_fs(FsError::between(&from, &to, &e)))?;
    Ok(Value::Unspecified)
}

/// `(read-file path)`: the whole text of the file.
fn read_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let text = std::fs::read_to_string(&path).map_err(|e| file_error(&path, &e))?;
    Ok(Value::String(heap.alloc_string(text)))
}

/// `(write-file! path text)`: creates the file with `text`, or replaces its
/// content.
fn write_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let text = decode::string(heap, arguments[1], "text")?;
    std::fs::write(&path, &*text).map_err(|e| file_error(&path, &e))?;
    Ok(Value::Unspecified)
}

/// `(path-parent path)`: the parent `Path::parent` gives the path as written,
/// or `#f`.
fn path_parent(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = decode::string(heap, arguments[0], "path")?.into_owned();
    Ok(text_or_absent(heap, Path::new(&path).parent()))
}

/// `(path-file-name path)`: the last segment `Path::file_name` gives the path
/// as written, or `#f`.
fn path_file_name(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = decode::string(heap, arguments[0], "path")?.into_owned();
    Ok(text_or_absent(
        heap,
        Path::new(&path).file_name().map(Path::new),
    ))
}

/// `(path-absolute? path)`: `Path::is_absolute` of the path as written.
fn path_absolute(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = decode::string(heap, arguments[0], "path")?;
    Ok(Value::Bool(Path::new(&*path).is_absolute()))
}

/// `(path-separator)`: the operating system's separator.
fn path_separator(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::String(
        heap.alloc_string(std::path::MAIN_SEPARATOR_STR.to_owned()),
    ))
}

/// `(stems-with-suffix dir suffix)`: see [`stems_with_suffix`].
fn stems(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let suffix = decode::string(heap, arguments[1], "suffix")?;
    let names = stems_with_suffix(&dir, &suffix).map_err(raise_fs)?;
    Ok(string_list(heap, names))
}

/// `(data-file-names dir)`: see [`data_file_names`].
fn data_file_stems(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let names = data_file_names(&dir).map_err(raise_fs)?;
    Ok(string_list(heap, names))
}

/// `(data-file dir name)`: see [`data_file`].
fn data_file_path(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = decode::string(heap, arguments[0], "dir")?.into_owned();
    let name = decode::string(heap, arguments[1], "name")?;
    let found = data_file(ctx, &dir, &name).map_err(raise_fs)?;
    Ok(convert::script_value(
        heap,
        found.map_or(ScriptValue::ABSENT, ScriptValue::String),
    ))
}

/// The error of the failed operation `error` on `path`.
fn file_error(path: &Path, error: &std::io::Error) -> Error {
    raise_fs(FsError::at(path, error))
}
