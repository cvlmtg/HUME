# core:pickers

Fuzzy file, buffer, and git-modified-file pickers, and a command picker, built on HUME's
generic picker widget with no native (Rust) picker definitions.

## Usage

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:pickers" #:config (hash 'untracked #f))
```

- **Depends on:** `core:stdlib`, at load time for config validation and when a picker
  opens.
- **Activates on:** `load-plugin!`. Its `bind-key!` calls must run at startup, so it has
  no `manifest.scm` (see the [core plugins index](../README.md#loading-model)).
- **User docs:** [Fuzzy Finder](https://cvlmtg.github.io/HUME/pickers.html) and
  [core:pickers](https://cvlmtg.github.io/HUME/core-plugins/pickers.html).

## Configuration

| Key | Type | Default | Effect |
|---|---|---|---|
| `'untracked` | boolean | `#t` | `#t` passes `--untracked-files=all` to `git status`, which walks every untracked directory and can be slow on a large un-ignored one. `#f` passes `no`, which skips the walk and populates sooner. The editor does not block either way. |

## Commands

| Key | Command | Effect |
|---|---|---|
| `z f` | `pickers/files` | Fuzzy-pick a file in the current directory tree and open it |
| `z b` | `pickers/buffers` | Fuzzy-pick an open buffer and switch to it |
| `z m` | `pickers/git-modified` | Fuzzy-pick a file with staged or unstaged git changes and open it |
| `H` | `pickers/commands` | Pick an editor command and run it as its key would |

The finders' keys sit under `z` because a picker opens a panel and waits, following the
layout [`core:lsp`'s default keys](../lsp/docs/architecture.md#default-keys) explain. The
command picker is the exception and takes `H`, a key HUME's default keymap leaves free.

## How it works

Every finder takes `core:stdlib`'s [Picker keymap](../stdlib/README.md#picker-keymap)
around a handler that hands the picked buffer to the placement the key gives it, opening a
picked file first. The placement reads `(focused-pane)`: the index's
[capture the target](../README.md#capture-the-target-dont-re-read-focus) pattern does not
apply, since a binding runs before the next key is read.

`z f` and `z m` fill their picker from a command's NUL-separated output through
`picker-source-spawn!`, which shows the picker as pending until the command exits, stops
the command when the picker closes, and reports a failed exit with the command's stderr.

### Untrusted folders

HUME starts no program for a script while the working directory, or the file in view, is
in a folder the user has not trusted. `pickers/files` and `pickers/git-modified` would open
an empty picker and then fail, so `pickers/require-trust!` asks `(trust-program? (cwd))`
first, which answers for both, and raises before a picker opens.

### File source

`pickers/files` picks its source per invocation, not at load time, so `:cd` re-scopes it:

1. Inside a git work tree: `git ls-files -z --cached --others --exclude-standard`. It reads
   the index with no filesystem walk and includes untracked-but-not-ignored files.
2. Otherwise, if `fd` (or Debian's `fdfind`) is installed: `fd --type f -0`.
3. Otherwise, an error naming `fd` as the thing to install.

`git ls-files --cached` can list a file that was deleted from disk without `git rm`;
selecting one opens an empty buffer on its path, as `:e` does for a file that does not exist.

### Buffers

`pickers/buffers` shows `buffer-display-path`, falling back to the buffer's name
(`*scratch*`, etc.) for a pathless one; see the manual's
[Picking buffers](https://cvlmtg.github.io/HUME/pickers.html#picking-buffers). Each item's
payload is the [buffer value](../README.md#pane-values-vs-buffer-values) `(buffers)`
hands, which the handler switches to directly.

Rows take `:ls`'s scopes through the picker's `#:render`: the unsaved ones for an unsaved
buffer, and otherwise the current ones for the buffer the picker opened from (see
[List row scopes](../README.md#list-row-scopes)). A buffer closed while the picker is open
(`buffer-live?` is `#f`) keeps a plain row, since `buffer-dirty?` raises for it.

### Git-modified files

`pickers/git-modified` resolves the repo root with `repository-root` at dispatch. It raises an
error before a picker opens when `stdlib/git-repo?` is `#f`: the cwd is outside any git
repository, or git is missing.

#### Source

`git status --porcelain -z --no-renames --untracked-files=<mode>` fills the picker. Each
item is one entry: the two-letter status code (`M `, `A `, ` M`, `??`, …), a space, and
the path relative to the repo root.

| Flag | Why |
|---|---|
| `-z` | Avoids git's C-quoting of paths with whitespace or non-ASCII |
| `--no-renames` | Gives one field per entry; a rename otherwise prints as two NUL-separated fields under `-z` and lists its old path as an extra row |

#### Rows

The picker's `#:render` keeps each row's status visible and colors it. Each status letter
gets its own span, so the index (staged) letter and the worktree letter are colored apart,
as `git status` shows them.

A row wider than the panel keeps its three status columns and drops the front of the path
behind `…` with `string-fit`, which never splits a character. Below four cells there is no
room for both, and the picker's own head cut takes over.

#### Opening

Rows are repo-root-relative but `open-buffer!` resolves a relative path against the
editor's cwd. The handler joins the selected row's path onto the root resolved at dispatch
before `open-buffer!`, so a selection opens the right file when `:pwd` is a subdirectory
of the repo.

### Command picker

`pickers/commands` lists what `key-commands` answers for the pane it was called with. It is
a `picker-show-live!` picker whose source ranks the commands itself. The fuzzy filter of
`picker-show!` scores one string per row, so a word found in a doc ties with the same word
as a whole name, and the tie goes to the list's order. The picker opens holding every row,
fed through the token `picker-show-live!` returns.

The source lowercases the query and splits it at spaces. A row matches when every word
does, its rank is the sum of its words' ranks, and rows of one rank keep `key-commands`'
order. A word ranks by the first of these it meets, against the lowercased name, keys and
doc:

| Rank | The word |
|------|----------|
| 0 | is the name |
| 1 | starts the name |
| 2 | starts a part of the name, after a `-` or a `/` |
| 3 | is found in the name |
| 4 | is found in the keys |
| 5 | is found in the doc |
| 6 | has its letters in the name in order, with gaps |

Ranking every command takes well under a millisecond, so `#:debounce-ms 30` is there to
fold a held key or a paste into one requery, not to save work. The rows follow a keystroke
one timer later whatever the delay, and `Enter` sent in the same key stream as the query,
as a macro or `--keys` does, waits for them: the accept bindings take the item.

An item's text is the command's name. Its `#:render` lays a row out as a key column, a
name column and the doc. Each column is as wide as its widest entry, measured once when
the picker opens, and at most a third of the panel, and `#:truncate 'tail` cuts the doc. A
command's key sequences are joined with ` / `, and each sequence is styled
`markup.raw.inline`, so a `/` key reads apart from the separator. A sequence the key
column cuts keeps its style up to the `…`.

The keymap is the Picker keymap without `Ctrl-t`, `Ctrl-v` and `Ctrl-s`. The handler runs
the picked command with `run-command-as-key!` on the pane the picker was opened over,
which refuses a pane that has lost focus, so a placement key would open a pane and then
fail. The command is not `#:repeatable`: `.` repeats the command the picker ran, not the
pick.
