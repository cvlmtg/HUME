# core:stdlib

General-purpose standard library for plugin authors: helpers any plugin might need,
exposed through `call!` so cross-plugin code never has to re-derive them.

Its public API is a set of `define-function!` script functions, since plugins reach each
other only through `call!` (see the index's
[Depending on `core:stdlib`](../README.md#depending-on-corestdlib)). A script function's
name and a Scheme binding live in separate namespaces, so the script function
`"stdlib/git-repo?"` does not collide with the procedure it wraps. The prelude
(convenience macros for `init.scm`) is a separate layer, not part of this plugin.

## Usage

```scheme
(load-plugin! "core:stdlib")
```

- **Depends on:** nothing.
- **Activates on:** the first call to one of its functions. `manifest.scm` declares two
  entries, `files.scm` (filesystem, download and archive functions) and `plugin.scm` (the
  rest), each with its own `#:functions`, so a plugin that never touches files does not
  load `files.scm`.
- **User docs:** [Standard Library](https://cvlmtg.github.io/HUME/reference/standard-library.html)
  for signatures, [core:stdlib](https://cvlmtg.github.io/HUME/core-plugins/stdlib.html)
  for load order.

## Functions

The manual page above has the signatures. This table groups the functions and names the
entry that defines each group; the sections under [How it works](#how-it-works) cover what
a contributor needs beyond that.

| Group | Entry | Functions |
|---|---|---|
| [Selections](#selections) | `plugin.scm` | `stdlib/primary-selection`, `stdlib/all-single-char?`, `stdlib/single-selection?`, `stdlib/cursor-char-offset` |
| [Filesystem](#filesystem) | `files.scm` | `stdlib/list-subdirs` |
| [Downloads, digests and archives](#downloads-digests-and-archives) | `files.scm` | `stdlib/download!`, `stdlib/verify-sha256!`, `stdlib/find-extractor`, `stdlib/extract-archive!` |
| [Git](#git) | `plugin.scm` | `stdlib/git-repo?` |
| [Paths in text](#paths-in-text) | `plugin.scm` | `stdlib/resolve-path`, `stdlib/network-path?`, `stdlib/path-kind`, `stdlib/split-fragment` |
| [Matches in a line](#matches-in-a-line) | `plugin.scm` | `stdlib/match-at` |
| [URLs in text](#urls-in-text) | `plugin.scm` | `stdlib/url?`, `stdlib/url-at` |
| [System apps](#system-apps) | `plugin.scm` | `stdlib/open-externally!` |
| [Command arguments](#command-arguments) | `plugin.scm` | `stdlib/resolve-lang-arg` |
| [Reports](#reports) | `plugin.scm` | `stdlib/report-section`, `stdlib/show-report!` |
| [Picker keymap](#picker-keymap) | `plugin.scm` | `stdlib/picker-keymap`, `stdlib/with-tab`, `stdlib/with-vsplit`, `stdlib/with-split` |
| [Word tokenization](#word-tokenization) | `plugin.scm`, `files.scm` | `stdlib/split-words`, `stdlib/whitespace-words` |
| [Plugin config](#plugin-config) | `plugin.scm` | `stdlib/config-boolean`, `-string`, `-enum`, `-integer`, `-list` |
| [LSP request batches](#lsp-request-batches) | `plugin.scm` | `stdlib/lsp-batch-key`, `stdlib/lsp-batch` |

## How it works

### Selections

The helpers work on the list `pane-selections` returns and read each selection with
the core `selection-*` builtins, the only readers of its shape. All four accept `#f` and
answer `#f` in turn, so a caller building on a value that may be `#f` (a picker payload,
an optional match) checks once, at the call site.

`(pane-selections pane)` is not one of the four. It raises for a pane that isn't live or
isn't shown, since it is where a selection list is fetched, not where an already-fetched
list is picked apart.

### Filesystem

`list-subdirs` returns the names of a directory's entries that are directories, sorted,
skipping stray files that sit alongside a directory tree (`.install-lock`, `.DS_Store`). It
raises when the directory cannot be read, a missing one included: a general listing cannot
tell a directory that does not exist yet from a wrong path, so a caller that means "empty"
checks `dir?` first.

### Downloads, digests and archives

`download!` runs `curl -fsSL`:

- an HTTP error fails the function instead of saving the error page;
- a redirect, as GitHub's release downloads use, is followed;
- a `--` before the URL keeps it from being read as an option.

An offset and a size fetch that byte range with `-r`, for one member of a bundle.

`curl`, the digest tool and the extractor all start in the plugin's folder, with the paths
they are given made absolute first. Their arguments say what to work on, and HUME starts
no program in an untrusted working directory, which the folder HUME was started in often
is.

`verify-sha256!` and `extract-archive!` shell out to the platform's tools rather than
adding hashing or archive crates; `docs/LSP-INSTALL.md` gives the reasoning.
`verify-sha256!` compares the digests case-insensitively. `extract-archive!` walks the
extracted tree once, refuses a symlink that resolves outside the target directory
(`first-path-outside`), and returns the regular files, so a caller can mark them
executable.

`find-extractor` picks the program for an archive format, and `extract-archive!` runs the
one it picks, so a caller that checks for an extractor before downloading finds the
program the extraction runs:

- Off Windows: `tar` for a tar archive and `unzip` for a zip archive, on the search path.
- On Windows: only Windows' own bsdtar, `%SystemRoot%\System32\tar.exe`, which extracts both
  and ships with every Windows HUME runs on. The search path's `tar` is no fallback: under
  Git Bash it is GNU tar, which reads a `C:\...` archive path as a remote host.

### Git

`stdlib/git-repo?` tells whether git can work in the working directory. The repository's root
is the editor function `repository-root`, which runs no program.

`git-repo?` answers `#f` when `git` is not on `$PATH` or the command fails, which leaves
stdout empty. It compares stdout with `true` rather than checking the exit code: inside a
bare repo, `rev-parse --is-inside-work-tree` exits 0 and prints `false`.

It also answers `#f` without running git unless `(trust-program? (cwd))` holds. A
repository's configuration can name programs for git to run, and no git command is free of
them. HUME would refuse the program anyway and log the refusal. The check answers quietly
instead.

### Paths in text

`stdlib/network-path?` is `#t` for a path that starts with two slashes, `/` or `\` in any mix.
Windows reads such a path as a file of the host it names, and only asking whether the file
exists connects to that host and can sign the user in to it. It answers the same on every
platform: elsewhere `//` in text is a comment or a web address with no scheme more often than
a path.

`stdlib/resolve-path` is how a plugin turns a path written in a buffer into one it can look
at, and it makes that check itself. It reads the path from `folder`, or only an absolute one
when `folder` is `#f`, and answers `#f` for a network path. The path need not exist. A plugin
whose message tells the two reasons for `#f` apart asks `stdlib/network-path?`.

`stdlib/path-kind` is `'file` only for a regular file. Reading a device or a pipe can block
for good, so a plugin that opens what a text names counts each as missing.

`stdlib/split-fragment` cuts a link at its first `#`. The text after it names a place in the
file, by the rules of the language the link is in.

### Matches in a line

`stdlib/match-at` is what "under the cursor" means for text a pattern finds: the match that
starts at or before the column and ends after it. Spans have an exclusive end, as
`string-matches` gives them, so a cursor just past a link is not on it.

### URLs in text

A URL starts at `mailto:` or `tel:`, or at a scheme of two or more characters followed by
`://`, and holds no whitespace. One letter is a Windows drive, and a colon alone also ends the
path in `file.c:12`, so the schemes written with no `//` are named one by one.
`stdlib/url?` tells whether a whole text is one.

`stdlib/url-at` finds the one around a column of a line, as a `(start . end)` span with an
exclusive end. There it also ends at `<`, `>`, `\`, `^`, `{`, `|`, `}`, a backtick, a quote or
a bracket other than `(`, `)`, `[` and `]`. It ends before a `)` or `]` that has no partner
inside it, and loses the punctuation `?!.,:;*_~` at its end, as GitHub's autolinks do. When
one URL holds another, as an archive's address does, the outer one is found.

Every plugin that reads links asks these two and has no pattern of its own, and
`stdlib/open-externally!` asks `stdlib/url?` again. So a text one of them took for a URL is
never opened as a file by another.

### System apps

`stdlib/open-externally!` hands its target to `open` on macOS, `xdg-open` elsewhere on
Unix, and `rundll32 url.dll,FileProtocolHandler` on Windows. None of them reads the target
as shell syntax, which `cmd /c start` does, running a URL's `&` as a command separator.
The function returns at once, and a non-zero exit logs a warning with the opener's stderr.

Each opener runs a program it is handed, a `file:` URL, an `.exe` or a `.command` file
alike. So the function opens only `http`, `https` and `mailto` URLs and raises for any other
scheme, which lets a caller pass it a URL taken from a file's text. For a file, the caller
decides what is safe to open.

A target that is a URL ([`stdlib/url?`](#urls-in-text)) goes to the opener as it is and is
never looked up as a file, since a project can hold a folder named `https:`. Any other target
is a file's path, read from the working directory. It reaches the opener as an absolute path,
so text such as `ms-msdt:x` can't run the program its scheme names.

The opener runs in the plugin's folder. The target says what to open, so the working
directory plays no part, and HUME starts no program in an untrusted one.

### Command arguments

`stdlib/resolve-lang-arg` resolves the optional `[lang]` argument of a typed command whose
lambda takes `(pane arg)`. `arg` is the string the user typed after the command name, or
`#f` when they typed none; the typed-command dispatch (`run_typed_script_command`,
`hume-editor/src/editor/dispatch.rs`) never passes anything else. `resolve-lang-arg` falls
back to the buffer's language when `arg` is not a string, and logs `'info` and answers `#f`
when the buffer has none.

### Reports

A list command shows its output in a read-only buffer, because a list does not fit the one
status-line slot `log!` writes to. `stdlib/report-section` renders one section: a
`title (count)` header, followed by `, hint` when the section has items (`hint` may be
`#f`), then one indented line per item, or `none`. `stdlib/show-report!` joins sections
with a blank line, puts them in the buffer `[name]` with `read-only-buffer!`, and shows it
in the pane with `switch-to-buffer!`.

### Picker keymap

`stdlib/picker-keymap` is the one default keymap a picker takes: `picker-show!` and
`picker-show-live!` answer no key besides typing, `Backspace`, `Ctrl-w`, `Left` and `Right`
unless their keymap binds it. It is a plain hashmap built per call around the plugin's
handler, so a plugin reuses it whole or `hashmap-set`s the keys it wants different.

Movement keys call `picker-move!` and leave the picker open. `Esc` only closes it. Both
are bindings of the token alone, so they run at once. The accept keys take the item, so an
accept key pressed before the rows of the query are in waits for them.

`Enter`, `Ctrl-o`, `Ctrl-t`, `Ctrl-v` and `Ctrl-s` go through `stdlib/picker-accept`, which
calls `picker-close!` before the handler. `.` runs the closing binding again in full, so
nothing may come before the close that `.` should not repeat.

The handler gets the picker's payload and a placement: `stdlib/in-pane` for `Enter` and
`Ctrl-o`, `stdlib/with-tab`, `stdlib/with-vsplit` and `stdlib/with-split` for the others.
The handler turns the payload into a buffer and calls `(place buffer)`, or
`(place buffer #:at loc)` to land on `loc`, a location in that buffer in any form
`goto-location!` takes. A placement answers the pane now showing the buffer, or `#f` when
it placed nothing.

The handler names the buffer before any pane opens, so a split or a tab opens directly on
it: the new pane has shown no other buffer, and `:q` there closes it instead of going back
to the file the picker was opened over. With `#:at`, `stdlib/in-pane` leaves the move to
`goto-location!`, so a jump into another file records one jump, not a switch and then a
goto.

A false payload (an empty or not-yet-matching picker) still calls the handler, which
decides what "nothing matched" means. A split the pane is too small for places nothing, and
`split-pane!` shows the refusal as `pane-split` does. A location whose line has gone from
its file warns and answers `#f`.

### Word tokenization

`(stdlib/split-words buffer str)` is `(split-words str (get-buffer-option buffer
"word-chars"))`. It tokenizes `str` with that buffer's `word-chars`, the same
classification the `w` and `b` motions and text objects use, without the caller fetching
`word-chars`. A plugin tokenizing text that is not `buffer`'s content calls the builtin
`split-words` directly.

`stdlib/whitespace-words` splits at runs of whitespace alone, for text in a fixed format
such as a program's output or an index file, where `word-chars` has no say. It lives in
`files.scm`, whose digest check reads `shasum` and `certutil` output with it.

### Plugin config

Every config helper's error names the calling plugin (its first argument) and the offending
key, so a bad `#:config` value fails at load time with a message that says what to fix.
All five build on an internal `stdlib/config-value`, which returns `cfg`'s value for `key`,
or `default` if absent.

### LSP request batches

A batch key is a record holding a list of `#:supersede` keys, one per request index,
minted with `lsp-supersede-key` the first time a batch reaches that index. Request *i* of
every batch under the key is filed under the key's *i*-th supersede key, so a new batch
for a buffer replaces the previous batch's request *i* for that buffer. The editor scopes
each supersede key to the buffer it is used for, so one list serves every buffer. When the
new batch is shorter, the previous batch's requests past its length are cancelled with
`lsp-cancel!` before any request is sent.

Each batch under a batch key takes a new serial, and the key holds, per buffer, the pane
and serial of the buffer's current batch. A batch calls back only while it is current, so a
replaced batch never completes, even when one of its requests leaves out `#:supersede`; the
supersede keys only cancel the old requests on the wire. A batch's entry leaves when it
calls back, and the entries of closed buffers leave when the next batch under the key
starts. The answers of a batch live in a box its `done` procedures share, keyed by request
index; the callback runs when the count reaches the number of requests.

## Implementation notes

- **The URL patterns are all lowercase**, so `regex` matches them in either case. They write
  `[^\s]` for `\S` and `\p{ps}` for `\p{Ps}` for that reason.
