//! `(hume fs)`: the directories, paths and files of a script, over the
//! natives of `(hume %fs)`.
//!
//! `(hume %fs)` holds every procedure that is a native. `(hume fs)` is a
//! source library that re-exports them and defines what is Scheme: the
//! declarations are in `fs.scm`, whose own `export` names what it defines.
//! The re-exports are built from the native table, so the two cannot name
//! different procedures.
//!
//! `fs.scm` defines `read-data-file`, which answers the one datum a file
//! holds, read with `read`. It raises an error that names the file when the
//! file cannot be opened, when its text does not read, and when it holds
//! no datum or more than one.

use std::path::Path;

use hume_core::is_safe_segment;
use hume_platform::path::{Reach, completion_entries, expand_home, split_position};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use super::{keyword, raise, raise_fs, string_list, string_or_absent, text_or_absent};
use crate::procedures::fs::{
    FsError, data_file, data_file_names, dir_entries, path_join, path_to_display,
};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::{ScriptCtx, convert, decode};

/// The name of the source library `(hume fs)`.
pub(in crate::scheme_host) const SOURCE_NAME: &[&str] = &["hume", "fs"];

/// The library of natives `(hume fs)` re-exports.
pub(super) const NAME: &[&str] = &["hume", "%fs"];

const RELATIVE: NamedParameter = keyword("relative");

const TO_DISPLAY: Keyed<1, 1> = Keyed {
    named: &[RELATIVE],
    function: to_display,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("data-dir", Arity::Exactly(0), data_dir),
    HostNative::new("runtime-dir", Arity::Exactly(0), runtime_dir),
    HostNative::new("home-dir", Arity::Exactly(0), home_dir),
    HostNative::new("cwd", Arity::Exactly(0), cwd),
    HostNative::new("set-cwd!", Arity::Exactly(1), set_cwd),
    HostNative::new("trust-folder?", Arity::Exactly(1), trust_folder),
    HostNative::new("trust-code?", Arity::Exactly(0), trust_code),
    HostNative::new("trust-program?", Arity::Exactly(1), trust_program),
    HostNative::new("path-join", Arity::AtLeast(1), join),
    HostNative::with_parameters("path->display", &TO_DISPLAY),
    HostNative::new("safe-path-segment?", Arity::Exactly(1), safe_path_segment),
    HostNative::new("expand-home", Arity::Exactly(1), expand_home_native),
    HostNative::new(
        "split-path-position",
        Arity::Exactly(1),
        split_path_position,
    ),
    HostNative::new("repository-root", Arity::Exactly(1), repository_root),
    HostNative::new("path-entries", Arity::Exactly(2), path_entries),
    HostNative::new("dir?", Arity::Exactly(1), is_dir),
    HostNative::new("file?", Arity::Exactly(1), is_file),
    HostNative::new("symlink?", Arity::Exactly(1), is_symlink),
    HostNative::new("dir-entries", Arity::Exactly(1), dir_entries_native),
    HostNative::new("make-dir!", Arity::Exactly(1), make_dir),
    HostNative::new("remove-dir!", Arity::Exactly(1), remove_dir),
    HostNative::new("remove-file!", Arity::Exactly(1), remove_file),
    HostNative::new("rename-file!", Arity::Exactly(2), rename_file),
    HostNative::new("read-file", Arity::Exactly(1), read_file),
    HostNative::new("write-file!", Arity::Exactly(2), write_file),
    HostNative::new("path-parent", Arity::Exactly(1), path_parent),
    HostNative::new("path-file-name", Arity::Exactly(1), path_file_name),
    HostNative::new("path-absolute?", Arity::Exactly(1), path_absolute),
    HostNative::new("path-separator", Arity::Exactly(0), path_separator),
    HostNative::new("data-file-names", Arity::Exactly(1), data_file_stems),
    HostNative::new("data-file", Arity::Exactly(2), data_file_path),
];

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
    let cwd = ctx.host.read().workspace().cwd();
    Ok(text_or_absent(heap, Some(cwd.as_path())))
}

/// `(set-cwd! path)`: see [`crate::procedures::fs::set_cwd`].
fn set_cwd(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let permit = ctx.permit_outside("set-cwd!").map_err(raise)?;
    crate::procedures::fs::set_cwd(ctx, &permit, &path).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(trust-folder? path)`: whether the user lets HUME run code from the
/// folder at `path`.
fn trust_folder(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let trusted = ctx.host.read().workspace().folder_trusted(&path);
    Ok(Value::Bool(trusted))
}

/// `(trust-code?)`: whether the code running may reach outside the editor,
/// as [`SessionHost::standing`] answers. Where it may not, every
/// program and file change it tries is refused, whatever folder it names.
///
/// [`SessionHost::standing`]: crate::session_host::SessionHost::standing
fn trust_code(ctx: &mut ScriptCtx<'_>, _: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(ctx.host.standing().outside().is_ok()))
}

/// `(trust-program? dir)`: whether the code running may start a program in
/// `dir`, as [`Standing::program_in`](crate::Standing::program_in) answers
/// and a program start there would be let or refused. It refuses nothing
/// itself, so it logs nothing.
fn trust_program(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.path_arg(heap, arguments[0], "dir")?;
    let standing = ctx.standing();
    let workspace = ctx.host.read().workspace();
    let may = standing.program_in(&dir, |dir| workspace.folder_trusted(dir));
    Ok(Value::Bool(may.is_ok()))
}

/// `(path-join segment ...)`: see [`path_join`].
fn join(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let segments = arguments
        .iter()
        .map(|&segment| decode::text(heap, segment, "segment"))
        .collect::<Result<Vec<_>, _>>()?;
    let joined = path_join(segments.iter().map(|segment| &**segment));
    Ok(convert::string(heap, joined))
}

/// `(path->display path #:relative base)`: see [`path_to_display`].
fn to_display(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [path],
        named: [base],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, path, "path")?;
    let base = ctx.optional_path_arg(heap, or_false(base), "#:relative")?;
    let shown = path_to_display(&path, base.as_ref());
    Ok(convert::string(heap, shown))
}

/// `(safe-path-segment? value)`: `#t` for a string that is safe as one path
/// segment, `#f` for anything else.
fn safe_path_segment(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(
        decode::text(heap, arguments[0], "value").is_ok_and(|name| is_safe_segment(&name)),
    ))
}

/// `(expand-home text)`: see [`expand_home`].
fn expand_home_native(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = decode::text(heap, arguments[0], "text")?.into_owned();
    Ok(convert::string(heap, expand_home(&text).into_owned()))
}

/// `(split-path-position text)`: the list of the path, the line and, when
/// written, the column [`split_position`] finds in `text`, or `#f`.
fn split_path_position(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = decode::text(heap, arguments[0], "text")?.into_owned();
    let Some(at) = split_position(&text) else {
        return Ok(convert::ABSENT);
    };
    let path = convert::string(heap, at.path.to_owned());
    let mut parts = vec![path, convert::integer(at.line)];
    parts.extend(at.col.map(convert::integer));
    Ok(heap.alloc_list(&parts))
}

/// `(repository-root path)`: the root of the git repository the file or
/// folder at `path` is in, symlinks resolved (see [`Reach`]), or `#f` outside
/// one and where `path` cannot be looked up.
fn repository_root(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.queried_path_arg(heap, arguments[0], "path")?;
    let reach = path.and_then(|path| Reach::of(&path).ok());
    let root = reach.as_ref().and_then(Reach::repository);
    Ok(text_or_absent(heap, root.map(|root| root.as_path())))
}

/// `(path-entries dir prefix)`: the names in `dir` that a typed path ending
/// in `prefix` completes to, as `:e` lists them.
fn path_entries(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let dir = ctx.queried_path_arg(heap, arguments[0], "dir")?;
    let prefix = decode::string(heap, arguments[1], "prefix")?;
    let entries = dir.map_or_else(Vec::new, |dir| completion_entries(&dir, &prefix, false));
    Ok(string_list(heap, entries))
}

/// `(dir? path)`: whether `path`, links followed, is a directory.
fn is_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = ctx.queried_path_arg(heap, arguments[0], "path")?;
    Ok(Value::Bool(path.is_some_and(|path| path.is_dir())))
}

/// `(file? path)`: whether `path`, links followed, is a regular file.
fn is_file(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = ctx.queried_path_arg(heap, arguments[0], "path")?;
    Ok(Value::Bool(path.is_some_and(|path| path.is_file())))
}

/// `(symlink? path)`: whether `path` itself is a symbolic link.
fn is_symlink(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.queried_path_arg(heap, arguments[0], "path")?;
    Ok(Value::Bool(path.is_some_and(|path| path.is_symlink())))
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
    let permit = ctx.permit_outside("make-dir!").map_err(raise)?;
    permit.make_dir(&dir).map_err(|e| file_error(&dir, &e))?;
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
    let permit = ctx.permit_outside("remove-dir!").map_err(raise)?;
    ctx.while_waiting(|| permit.remove_dir_tree_if_present(&dir))
        .map_err(|e| {
            let shown = convert::string(heap, dir.display().to_string());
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
    let permit = ctx.permit_outside("remove-file!").map_err(raise)?;
    permit
        .remove_file_if_present(&path)
        .map_err(|e| file_error(&path, &e))?;
    Ok(Value::Unspecified)
}

/// `(rename-file! from to)`: renames as the operating system does.
fn rename_file(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let from = ctx.path_arg(heap, arguments[0], "from")?;
    let to = ctx.path_arg(heap, arguments[1], "to")?;
    let permit = ctx.permit_outside("rename-file!").map_err(raise)?;
    permit
        .rename(&from, &to)
        .map_err(|e| raise_fs(FsError::between(&from, &to, &e)))?;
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
    Ok(convert::string(heap, text))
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
    let permit = ctx.permit_outside("write-file!").map_err(raise)?;
    permit
        .write_file(&path, &text)
        .map_err(|e| file_error(&path, &e))?;
    Ok(Value::Unspecified)
}

/// `(path-parent path)`: the parent `Path::parent` gives the path as written,
/// or `#f`.
fn path_parent(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = decode::text(heap, arguments[0], "path")?.into_owned();
    Ok(text_or_absent(heap, Path::new(&path).parent()))
}

/// `(path-file-name path)`: the last segment `Path::file_name` gives the path
/// as written, or `#f`.
fn path_file_name(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = decode::text(heap, arguments[0], "path")?.into_owned();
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
    let path = decode::text(heap, arguments[0], "path")?;
    Ok(Value::Bool(Path::new(&*path).is_absolute()))
}

/// `(path-separator)`: the operating system's separator.
fn path_separator(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::String(
        heap.alloc_string(std::path::MAIN_SEPARATOR_STR.to_owned()),
    ))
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
    Ok(string_or_absent(heap, found))
}

/// The error of the failed operation `error` on `path`.
fn file_error(path: &Path, error: &std::io::Error) -> Error {
    raise_fs(FsError::at(path, error))
}
