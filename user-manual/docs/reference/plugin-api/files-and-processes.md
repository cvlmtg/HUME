# Files & Processes

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Async & subprocesses

| Call | Effect |
|------|--------|
| `spawn-async!` | `(spawn-async! cmd args callback [#:cwd dir])`{.sig} Run `cmd` in the background; `callback`, `(lambda (result) ...)`, fires once, later, with the hashmap `run-capture!` returns. Returns a job for `cancel-async!`, an opaque value you compare with `equal?`. A program that fails to start doesn't raise, and `callback` gets the failure |
| `cancel-async!` | `(cancel-async! job)`{.sig} Kill a still-running `spawn-async!` job, or stop a `path-programs` listing, and drop its callback, even one already due; a no-op for a finished or cancelled job. Raises for anything but a job, a timer included |
| `run-inline-output!` | `(run-inline-output! cmd args [#:cwd dir] [#:env pairs])`{.sig} Run `cmd`, streaming its output to the terminal inside an `#:inline-output` command; `#:env` is a list of `("KEY" . "VALUE")` pairs added to the environment. Raises outside an `#:inline-output` command and on nonzero exit |
| `run-capture!` | `(run-capture! cmd args [#:cwd dir])`{.sig} Run `cmd`, blocking the editor until it exits. Returns the result hashmap below |

The result of `run-capture!` and `spawn-async!` is a hashmap of `'stdout`, `'stderr` and `'exit`:

- `'stdout`: the program's complete output, as a string.
- `'stderr`: its error output; past 8 KiB, the first and last 4 KiB of it.
- `'exit`: its exit code, or `#f` when it couldn't start (`'stderr` says why) or was killed by a signal. Compare it with `equal?`, not `=`.

A program that writes more than 64 MiB to stdout gets the answer of a program that couldn't start.

`spawn-async!`, `run-inline-output!`, `run-capture!` and `picker-source-spawn!` take `cmd`, the program, and `args`, a list of strings, and run the program directly, without a shell. They start it in HUME's working directory, or in `dir` (a relative `dir` is joined onto the working directory), and look it up on the `PATH` HUME started with. They deny git a credential prompt, so a private repository fails instead of waiting for a password.

HUME refuses to start the program in two cases:

- its working directory is in a folder the user hasn't [trusted](../../trusted-folders.md);
- the call is in the code of a command, a hook or a callback, and the file in view is in such a folder.

`run-capture!` and `spawn-async!` then give the result of a program that couldn't start, with the reason in `'stderr`, while `run-inline-output!` and `picker-source-spawn!` raise. See [Untrusted folders](../../writing-plugins/files-and-processes.md#untrusted-folders).

The time a script spends waiting for a program it runs doesn't count toward its [script time budget](../plugin-api.md#script-time-budget).

[Files & Processes](../../writing-plugins/files-and-processes.md) has examples.

## Filesystem & directories

The standard procedures of `(scheme file)` open, test and delete files: `open-input-file`, `call-with-output-file`, `file-exists?`, `delete-file` and the rest. The calls here add what they lack. What an installer needs on top of them (replacing a directory whole, checking where links lead, file locks) is in the [`(hume install)`](../libraries.md#hume-install) library.

A failure to read, write, create, rename or delete a file raises an error that `file-error?` is true for. While the file in view is in a folder the user hasn't [trusted](../../trusted-folders.md), the code of a command, a hook or a callback can't create, write, rename or delete a file: each such call raises.

A path given to any of these calls is taken as written, and a relative path is taken against HUME's working directory. See [Paths](#paths).

[Files & Processes](../../writing-plugins/files-and-processes.md) shows how to read a plugin's own files.

### Directories

| Call | Effect |
|------|--------|
| `data-dir` | `(data-dir)`{.sig} HUME's data directory, or `#f` if unavailable. [File locations](../../configuration.md#file-locations) says where it is |
| `runtime-dir` | `(runtime-dir)`{.sig} HUME's runtime directory, or `#f` if unavailable. [File locations](../../configuration.md#file-locations) says where it is |
| `home-dir` | `(home-dir)`{.sig} The user's home directory, or `#f` when the environment names none |
| `cwd` | `(cwd)`{.sig} HUME's working directory (what `:pwd` prints) |
| `set-cwd!` | `(set-cwd! path)`{.sig} Change HUME's working directory, the one `:cd` moves. `path` is taken as written (see [Paths](#paths)), with a relative path joined onto the current directory. Raises if `path` is not a directory, and while the file in view is in an [untrusted folder](../../writing-plugins/files-and-processes.md#untrusted-folders). Works from `init.scm` too |
| `trust-folder?` | `(trust-folder? path)`{.sig} `#t` if the user [trusts](../../trusted-folders.md) the folder at `path` and the git repository around it. HUME refuses a program in an untrusted folder whether you check or not, so check first to show nothing instead of an error |
| `trust-code?` | `(trust-code?)`{.sig} `#f` while the code running can't reach outside the editor, because a file in an [untrusted folder](../../writing-plugins/files-and-processes.md#untrusted-folders) is in view or is what the code runs for. Every program and file change is refused then, in a trusted folder too |
| `trust-program?` | `(trust-program? dir)`{.sig} `#t` if the code running may start a program in `dir`: `(trust-code?)` holds and `dir` is in a trusted folder. Check first to show nothing instead of an error |
| `make-dir!` | `(make-dir! dir)`{.sig} Create directory `dir` and its missing parents. A directory already there is no error |
| `remove-dir!` | `(remove-dir! dir)`{.sig} Delete directory `dir` and everything in it. A missing `dir` is no error |
| `dir-entries` | `(dir-entries dir)`{.sig} The names of every entry of `dir`, files and directories, sorted. Raises when `dir` can't be read, a missing `dir` included |
| `path-entries` | `(path-entries dir prefix)`{.sig} The names in directory `dir` starting with `prefix` (ignoring letter case on Windows), sorted, as `:e` completes them. A directory's name ends in `/` (a link to a directory included), and hidden entries appear only when `prefix` starts with `.`. `'()` when `dir` can't be read |

### Files

| Call | Effect |
|------|--------|
| `dir?`<br>`file?` | `(dir? path)`{.sig} `(file? path)`{.sig} `#t` if `path`, with symbolic links followed, is a directory, or a regular file |
| `symlink?` | `(symlink? path)`{.sig} `#t` if `path` itself is a symbolic link |
| `read-file` | `(read-file path)`{.sig} The whole text of the file at `path` |
| `write-file!` | `(write-file! path text)`{.sig} Create the file at `path` with `text`, or replace its content |
| `remove-file!` | `(remove-file! path)`{.sig} Delete the file at `path`. A missing file is no error, where `delete-file` raises |
| `rename-file!` | `(rename-file! from to)`{.sig} Rename or move `from` to `to`, as the operating system does |

### Paths

| Call | Effect |
|------|--------|
| `path-join` | `(path-join seg ...)`{.sig} Join path segments with the operating system's separator |
| `path-parent` | `(path-parent path)`{.sig} `path` without its last part, as written: `"a/b"` for `"a/b/c.txt"`, `""` for `"c.txt"`, `#f` for `"/"` |
| `path-file-name` | `(path-file-name path)`{.sig} The last part of `path`, as written, or `#f` when it has none, such as `"/"` or a path ending in `..` |
| `path-absolute?` | `(path-absolute? path)`{.sig} `#t` if `path` names the same place from any working directory. See [Paths](#paths) |
| `path-separator` | `(path-separator)`{.sig} The operating system's directory separator, `"/"` or `"\\"` |
| `safe-path-segment?` | `(safe-path-segment? name)`{.sig} `#t` if `name` is a string safe to use as one path component on every platform: not empty, not `.` or `..`, and free of `/`, `\`, `:`, `"` and NUL; `#f` for anything else. Use it before joining a user-typed or downloaded name onto a path |
| `expand-home` | `(expand-home text)`{.sig} `text` with the home directory in place of a leading `~`, as `:e` reads it. Anything else is returned as it is, `~user` and variables like `$HOME` included |
| `split-path-position` | `(split-path-position text)`{.sig} The path and the position `text` ends in, as `:e` reads them: `("a.c" 12)` for `"a.c:12"`, `("a.c" 12 5)` for `"a.c:12:5"`, `#f` when it ends in none. It doesn't check that the path exists, and a number can be 0 |
| `repository-root` | `(repository-root path)`{.sig} The root of the git repository that the file or folder at `path` is in, or `#f` outside one. Symbolic links in it are resolved. It runs no program, so it works in an untrusted folder |
| `path->display` | `(path->display path [#:relative dir])`{.sig} `path` as `buffer-display-path` shows a file: absolute with the home directory as `~`, or with `#:relative dir`, relative to `dir` when inside it. See [Paths](#paths) |

HUME has one working directory: `(cwd)` reads it, and `(set-cwd! path)` and `:cd` move it. A path given to a HUME call is taken as written:

- A relative path joins onto that directory.
- `~` and variables like `$HOME` are not expanded.
- `..` resolves the way the operating system resolves it: after a symlink it leaves the link's target, and after a directory that doesn't exist it raises. `dir?`, `file?`, `symlink?`, `path-entries` and `find-buffer` find nothing there instead. Other links stay as typed.

The standard file procedures, `load` and the programs HUME starts resolve a relative path against the same directory, since `set-cwd!` and `:cd` move the process's working directory too.

`path-absolute?` is `#t` for a path starting with `/` on macOS and Linux. On Windows it is `#t` for a drive path (`C:\x` or `C:/x`) or a network path (`\\server\share`), and `/x` is not absolute there.

For `path->display`, a relative `path` or `dir` is taken against the working directory. A `..` in either is followed on disk, so it raises when the folder before it doesn't exist (on Windows a `..` only removes the folder before it). The paths are then compared as written, without following symbolic links.

### Listing programs

| Call | Effect |
|------|--------|
| `find-program` | `(find-program name)`{.sig} The path of the program `name` runs as, looked up on the `PATH` HUME started with (the one every program it starts gets); `#f` when there is none |
| `path-programs` | `(path-programs prefix extensions callback)`{.sig} List, in the background, the programs on `PATH` whose names start with `prefix`. Returns a job for `cancel-async!`. See [Listing programs](#listing-programs) |

`path-programs` calls `callback`, `(lambda (names done?) ...)`, as `PATH` is read, at most every 100 ms. Each call gets every name found so far, sorted. The last call, with `done?` `#t`, comes as soon as the listing ends. A `callback` that raises stops the listing. On Windows a program is a file ending in one of `extensions` (`'(".exe")`), named without it.

### Data files

| Call | Effect |
|------|--------|
| `read-data-file` | `(read-data-file path)`{.sig} The one Scheme value written in the file at `path`, with `;` comments allowed around it. Raises, naming the file, when its text doesn't parse or holds more or fewer than one value, an empty file included. See [Data files](#data-files) |
| `data-file` | `(data-file dir name)`{.sig} The path of `name.scm` in `dir` when `dir` holds that file, else `#f`. Only a name spelled like one of `dir`'s files, letter case included, matches: `Rust` does not match `rust.scm` on any platform, and `../x` never reaches outside `dir` |
| `data-file-names` | `(data-file-names dir)`{.sig} The names of `dir`'s `.scm` files without the suffix, sorted; `'()` when `dir` doesn't exist |

`read-data-file` reads with `read`, so text that doesn't parse raises. It adds the file's name to the error and checks that the file holds one value and nothing more.
