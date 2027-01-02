# Importable Libraries

Every call here follows the Plugin API's [Conventions](plugin-api.md#conventions).

The editor functions on the [Plugin API](plugin-api.md) pages are bound in `init.scm` and in every plugin, with nothing to import. The functions on this page do narrower jobs, such as installing files into HUME's directories, and live in three libraries a script imports by name:

- [`(hume install)`](#hume-install): replacing a directory whole, checking where links lead, and file locks
- [`(hume grammars)`](#hume-grammars): the folders and steps of a grammar install
- [`(hume shells)`](#hume-shells): how `Tab` on the `|` prompt reads and writes a word for a shell

```scheme
(import (hume install) (hume grammars))
```

An import is a separate form at the top level of `init.scm`, or of a plugin's entry file before the files it includes. Written inside a procedure, a `begin`, or an included file, it is not an import. Once it has run, every file of that plugin finds the names bound.

[`name-exists?`](plugin-api/commands.md#checking-a-name) answers `#t` for these names whether or not the calling code imports them.

## (hume install)

| Call | Effect |
|------|--------|
| `replace-dir!` | `(replace-dir! src dest)`{.sig} Move directory `src` to `dest`, replacing the directory at `dest` and creating `dest`'s parent if needed. Either `src` ends up at `dest`, or the call raises and leaves `dest` as it was, even if the [script time budget](plugin-api.md#script-time-budget) runs out during it |
| `first-path-outside` | `(first-path-outside dir paths)`{.sig} The first of `paths` that lies outside directory `dir` once every symbolic link in both is resolved, returned as you wrote it, or `#f` when none does. Use it to check that links, such as the ones an archive held, stay inside a directory. A path is taken as [Paths](plugin-api/files-and-processes.md#paths) describes |
| `stems-with-suffix` | `(stems-with-suffix dir suffix)`{.sig} The names of `dir`'s entries that end in `suffix`, with `suffix` cut off, sorted; `'()` when `dir` doesn't exist |
| `call-with-file-lock` | `(call-with-file-lock path proc)`{.sig} Call `proc`, a procedure of no arguments, while holding an exclusive lock on file `path`, and return what it returns. Returns `#f` without calling it when another HUME or program holds the lock. Creates the file if needed, and leaves it there. Raises when the same run already holds the lock. [File locks](#file-locks) says when it is released |

For `first-path-outside`, `dir` itself counts as inside. A link to a missing file counts as the path it points to. The call raises when a path can't be resolved, such as a link that points back to itself.

### File locks

`call-with-file-lock` releases its lock when `proc` returns or raises, and when the [run](plugin-api.md#runs) is stopped or HUME exits, so no lock is left behind.

## (hume grammars)

These calls give the folders where HUME keeps installed grammars, and carry out the steps that install a grammar there. [PLUM](../core-plugins/plum.md) installs grammars through them, and so can any plugin that fetches grammars another way.

At startup HUME registers the current install of each installed grammar of a language in `(bundled-languages)`, whichever plugin installed it and whether or not that plugin is loaded. The folders are in HUME's data directory, so each call that names a folder raises when `(data-dir)` is `#f`.

Each language's grammar lives in `(grammar-dir name)`, one folder per install, named by a number. An install folder holds:

- the grammar's compiled library, named `(grammar-library-file name)`;
- its queries under `queries/`: `highlights.scm`, which is required, and any of `injections.scm`, `textobjects.scm`, `indents.scm`, `context.scm`, `folds.scm` and `locals.scm`;
- `manifest.scm`, one list of `(key . value)` pairs. HUME reads `symbol`, the grammar's C symbol as a string. The archives of [treesitter.hume](https://github.com/cvlmtg/treesitter.hume) also carry `name`, `platform` and `tag`, which PLUM checks;
- `checked`, an empty file `mark-grammar-checked!` writes once the grammar has loaded from that folder.

A language's current install is its highest-numbered folder that holds `checked`. A grammar's library stays loaded until HUME exits, and on Windows the folder it was loaded from can't be deleted until then, so an installer never reuses or replaces an install folder. To install a grammar:

1. Put the library and queries into a new folder of `(grammar-dir name)`, named by a number above every name `(grammar-installs name)` returns, and write its `manifest.scm`.
2. Call `(check-grammar! name folder)`. If it raises, delete the folder. Without `checked` it is never the current install.
3. Call `(mark-grammar-checked! folder)`, which makes the folder the current install.
4. Call `(register-installed-grammar! name folder)` so this session uses it.
5. Delete the older installs `grammar-installs` returned. On Windows, a folder whose library this session loaded can't be deleted until HUME restarts.

Every `folder` argument is an install folder's path: `(path-join (grammar-dir name) install)` for an install `grammar-installs` returns.

| Call | Effect |
|------|--------|
| `grammars-dir` | `(grammars-dir)`{.sig} The folder of every installed grammar, `grammars` in HUME's data directory |
| `grammar-dir` | `(grammar-dir name)`{.sig} The folder of `name`'s installs |
| `grammar-installs` | `(grammar-installs name)`{.sig} The names of `name`'s install folders, oldest first, checked or not. An entry of `(grammar-dir name)` that is not a number is not an install |
| `grammar-installed?` | `(grammar-installed? name)`{.sig} `#t` when one of `name`'s installs holds `checked` |
| `installed-grammar-folders` | `(installed-grammar-folders)`{.sig} A `(name . folder)` pair for each installed grammar of a language in `(bundled-languages)`, sorted by name, where `folder` is its current install |
| `grammar-library-file` | `(grammar-library-file name)`{.sig} The file name of `name`'s library in an install folder: `name` with the platform's library extension (`dylib`, `dll` or `so`) |
| `grammar-query-file` | `(grammar-query-file file)`{.sig} The path of the query file `file` inside an install folder, `queries/` and `file` |
| `grammar-platform` | `(grammar-platform)`{.sig} The platform as a string, `<os>-<arch>` from `platform-os` and `platform-arch`, as treesitter.hume names its archives and manifests |
| `grammar-manifest` | `(grammar-manifest folder)`{.sig} The `manifest.scm` of the install folder `folder`, read as `read-data-file` reads it |
| `grammar-manifest-ref` | `(grammar-manifest-ref manifest key)`{.sig} The value of `key`, a symbol, in a manifest `grammar-manifest` returned. Raises when the manifest has none |
| `check-grammar!` | `(check-grammar! name folder)`{.sig} Load the grammar in the install folder `folder` and compile its queries, registering nothing. Raises when it can't load |
| `mark-grammar-checked!` | `(mark-grammar-checked! folder)`{.sig} Write the `checked` file in the install folder `folder` |
| `register-installed-grammar!` | `(register-installed-grammar! name folder)`{.sig} Register the grammar in the install folder `folder` with `register-grammar!`, passing each query file the folder holds |

## (hume shells)

| Call | Effect |
|------|--------|
| `register-shell-dialect!` | `(register-shell-dialect! name #:programs names [#:program-extensions exts] #:parse proc #:write proc)`{.sig} How `Tab` on the `\|` prompt reads and writes a word for the shells `#:programs` lists. `#:program-extensions` defaults to `'(".exe")`. See [Shell dialects](#shell-dialects) |
| `shell-word`<br>`shell-word?` | `(shell-word start end command? typed dir open prefix)`{.sig} `(shell-word? v)`{.sig} Build the word a dialect's `#:parse` returns, and tell one from any other value. [Shell dialects](#shell-dialects) lists the fields |
| `shell-word-start`<br>`shell-word-end`<br>`shell-word-command?`<br>`shell-word-typed`<br>`shell-word-dir`<br>`shell-word-open`<br>`shell-word-prefix` | `(shell-word-start word)`{.sig} The field of `word`, a `shell-word`, that the call is named after |
| `shell/posix-parse`<br>`shell/posix-write` | `(shell/posix-parse input cursor)`{.sig} `(shell/posix-write word name close?)`{.sig} The `#:parse` and `#:write` procedures of the shipped dialect for `sh` and the shells that read words as it does, for your own dialect to reuse |
| `shell/fish-parse`<br>`shell/fish-write`<br>`shell/pwsh-parse`<br>`shell/pwsh-write`<br>`shell/cmd-parse`<br>`shell/cmd-write` | The same two procedures for the shipped fish, PowerShell and `cmd` dialects |

### Shell dialects

`register-shell-dialect!` takes:

- `#:programs`: a list of the names of the shells the dialect is for, matched against the file name of the `shell` option's program.
- `#:program-extensions`: on Windows, the file extensions that make a file a program.
- `#:parse`: `(parse input cursor)` reads the word around `cursor` in the line `input` and returns a `shell-word`.
- `#:write`: `(write word name close?)` returns the string that replaces the word with `name`. With `close?` true the name is complete, and the result closes any quote it is in.

The fields of a `shell-word`:

- `start`, `end`: where the word starts and ends in `input`, in characters.
- `command?`: whether the shell reads the word as a program name.
- `typed`: the word as typed, from its start to past its last directory separator before the cursor.
- `dir`: what the shell reads for `typed`: the directory to list.
- `open`: the quote still open at the end of `typed`, or `#f`.
- `prefix`: what the shell reads from the end of `typed` up to the cursor: the start of the name.

[Shell dialects](../writing-plugins/completion.md#shell-dialects) explains each in full.
