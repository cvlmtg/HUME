# Command mode

Command mode runs commands that aren't bound to a key. Press `:` in Normal mode to open the `:` prompt, type a name, and press `Enter`. `Esc` dismisses it without running anything.

Every command in this manual is one of two kinds, and each kind is reached a different way:

- **Typed commands**: everything on this page. Reached only from the `:` prompt. Each takes a text argument, a `!`, both or neither, as its entry shows, and refuses an argument or `!` it doesn't take.
- **Editor commands**: everything in the [Editor Commands](editor-commands.md) reference. Reached only from a key or a plugin (including your `init.scm`), never by name at the `:` prompt.

For running HUME from a shell instead, see [Command-line Flags](../cli.md).

## The prompt

### Names

- Most typed commands have a short alias; the tables list both.
- Command names ignore case.
- A name ends at the first character that is not a letter, digit, `-` or `_`, so put a space before an argument: `:e 1.txt`, not `:e1.txt`.
- `:b2` is the one exception: `:b` followed only by digits switches to that buffer.

### The menu above the prompt

- As you type a command name, a menu above the prompt lists the commands it could be, each with its aliases and a one-line description. An alias counts only when typed in full: `:ls` lists `list-buffers`.
- Once the name is followed by a space or a `!`, the menu gives way to that command's help: how to type it, what it does and its aliases.
- In that help, `[!]` means the command takes a `!`, square brackets mark an optional argument, and `|` separates alternatives: `:write[!] [<path>]`, `:edit [<path>] | :edit!`.

### Completion

- `Tab` completes names and, where it makes sense, arguments.
- On a command name whose matches the menu already lists, the first `Tab` fills in the first of them, and each further `Tab` the next.
- Elsewhere, when several candidates match, the first `Tab` completes the text they share and opens the candidate list. Another `Tab` picks the first candidate and `Shift-Tab` the last.
- `:set global command-completion=first-candidate` makes that first `Tab` fill in the first candidate at once instead.

## Quitting and saving

| Command | Effect |
|---------|--------|
| `:q`, `:quit` | Go back from a read-only view or unedited scratch buffer; otherwise close the focused pane, or its tab, or the buffer; quit HUME when there is nothing left to return to. See [Quitting](../files-and-buffers.md#quitting) |
| `:q!` | Same, discarding unsaved changes |
| `:qa`, `:quit-all` | Quit everything. Refuses if any buffer has unsaved changes and shows the first such buffer, in a pane or tab already showing it or else in the focused pane |
| `:qa!` | Quit everything, discarding unsaved changes |
| `:w`, `:write` | Save the current buffer to disk |
| `:w <path>` | Save the current buffer under a different name/path |
| `:w!` | Save, retrying with a permission change if the first attempt is refused; also overwrites a file changed on disk since it was last read or saved |
| `:wa`, `:write-all` | Save every modified buffer, skipping read-only ones |
| `:wa!` | Save every modified buffer as `:w!` does, including those whose file changed on disk |
| `:wq`, `:write-quit` | Save, then close as `:q` does |
| `:wq <path>` | Save as, then close as `:q` does |
| `:wq!` | Save as `:w!` does, then close as `:wq` does |
| `:save-session` | Save the session now, even if HUME started with files; quitting then saves it again. Needs `session-persist`. See [Saved sessions](../files-and-buffers.md#saved-sessions) |

Relative paths given to `:w` resolve against HUME's working directory (`:pwd`).

To save from a key, bind the editor commands `buffer-write` and `buffer-write-all` in `init.scm`. They save as `:w` and `:wa` do.

```scheme
(bind-key! 'normal "space w" "buffer-write")
(bind-key! 'normal "space W" "buffer-write-all")
```

## Files

| Command | Effect |
|---------|--------|
| `:e <path>`, `:edit <path>` | Open a file. `<path>` may end in `:line` or `:line:col` to jump there, e.g. `:e file.txt:42:5` |
| `:e` | Reload the current file. Refuses if there are unsaved changes |
| `:e!` | Reload, discarding unsaved changes |
| `:checktime` | Check every open buffer against its file on disk now, instead of waiting for the next automatic check (switching back to HUME, switching to the buffer) |

In arguments, `%` expands to the current file's path and `#` to the alternate buffer's. Each expands only when it is a whole word, so `:w %.bak` won't expand. `#` needs a buffer with a file name. `:b` resolves `#` itself, so `:b #` also works for buffers without one.

See [Files & Buffers](../files-and-buffers.md#external-changes) for what happens when a file changes on disk.

## Buffers

| Command | Effect |
|---------|--------|
| `:ls`, `:list-buffers` | List open buffers in the bottom drawer |
| `:b <name>`, `:buffer <name>` | Switch buffer. Accepts a name, a unique filename prefix, a full path, a number from `:ls`, or `#` for the previous buffer (`:b#` and `:b #` both work) |
| `:bn`, `:bnext` | Next buffer |
| `:bp`, `:bprev` | Previous buffer |
| `:n`, `:new` | Open a new empty scratch buffer in the current pane |
| `:bd`, `:buffer-delete` | Close the buffer; each pane showing it goes back to the file it showed before. Refuses if there are unsaved changes; closing the last buffer leaves a scratch buffer |
| `:bd!` | Close the buffer, discarding unsaved changes |
| `:ro`, `:read-only` | Make the buffer read-only, or writable again. A read-only buffer refuses every edit and every write. See [Read-only buffers](../files-and-buffers.md#read-only-buffers) |

To switch buffers from a key, bind the editor commands `buffer-goto-prev`, `buffer-goto-next` and `buffer-goto-alternate` in `init.scm`; `core:vim-keybind` binds `buffer-goto-alternate` to `Ctrl-6`. `buffer-new` opens a new scratch buffer, as `:new` does.

```scheme
(bind-key! 'normal "ctrl-h" "buffer-goto-prev")
(bind-key! 'normal "ctrl-l" "buffer-goto-next")
```

## Panes

| Command | Effect |
|---------|--------|
| `:sp [path]`, `:split [path]` | Split the focused pane, stacking the new pane below. The new pane shows the current buffer, or opens `path` |
| `:vsp [path]`, `:vsplit [path]` | Split the focused pane side by side, the same way |

Splitting a pane that is already too small is refused with a message. Focusing, closing, rotating and resizing panes use the `Ctrl-p` prefix; see [Default Keys](default-keys.md). See [Splits and panes](../files-and-buffers.md#splits-and-panes) for how panes behave.

## Tabs

| Command | Effect |
|---------|--------|
| `:tabe [path]`, `:tabnew [path]` | Open a new tab. Its pane shows the current buffer, or opens `path` |
| `:tabc`, `:tabclose` | Close the current tab and its panes; its buffers stay open. Refused for the only tab, or while a shell command started with `\|` from one of its panes is running |
| `:tabc!` | Close the tab, stopping that shell command first |
| `:tabn`, `:tabnext` | Switch to the next tab, wrapping around |
| `:tabp`, `:tabprev` | Switch to the previous tab, wrapping around |
| `:tabm <N\|+N\|-N\|^\|$>`, `:tabmove …` | Move the current tab to position `N` (the first tab is 1), `N` places right or left, or to the first (`^`) or last (`$`) place. Refused when no tab is there |

`Ctrl-p t`/`Ctrl-p T` also cycle tabs. See [Tabs](../files-and-buffers.md#tabs) for how tabs behave.

## Editing

| Command | Effect |
|---------|--------|
| `:sort` | Sort adjacent rows by their selected text |
| `:sort -r`, `:sort --reverse` | Sort in reverse |
| `:sort -i`, `:sort --insensitive` | Sort case-insensitively. Flags combine: `:sort -ri` |
| `:reflow [n]` | Rewrap the selected lines so none is wider than `n` columns, or the `reflow-width` option (80 unless you change it) |
| `:earlier [n\|5m]` | Step back `n` revisions (`:earlier`, `:earlier 3`), or back to how the buffer looked that long ago (`:earlier 5m`) |
| `:later [n\|5m]` | Step forward again after `:earlier`, same argument forms |

### Sorting

`:sort` groups your selections into runs of adjacent rows and sorts each run separately. Each row's key is the text you selected on it, not necessarily the whole line:

- Select whole lines to sort a file (`%` selects the whole buffer).
- Select a single column across a block of lines to sort by that column.

A run sorts numerically only if every row's key looks like a number. One row with non-numeric text drops the whole run back to plain text order.

Two selections on the same row combine into one key rather than counting as separate rows, so `:sort` can't sort several items within one line.

A single selection that spans several rows keeps its place in the buffer: the rows underneath it reorder, but the selection still covers the same stretch of text afterward.

<div class="key-demo">
<strong>Select the count on each row, then run <code>:sort</code></strong><br>
mia&nbsp;&nbsp;&nbsp;<span class="sel">3<span class="head">4</span></span><br>
zoe&nbsp;&nbsp;&nbsp;<span class="sel">1<span class="head">9</span></span><br>
kai&nbsp;&nbsp;&nbsp;<span class="sel">5<span class="head">2</span></span><br>
<br>
<strong>Result</strong><br>
zoe&nbsp;&nbsp;&nbsp;19<br>
mia&nbsp;&nbsp;&nbsp;34<br>
kai&nbsp;&nbsp;&nbsp;52
</div>

### Reflowing

`:reflow` works on whole lines: every line a selection touches. A cursor rewraps the line it is on, and `m i p` then `:reflow` rewraps a paragraph.

Within those lines, a blank line separates paragraphs and stays where it is. Each paragraph's words are refilled to fit, and a word longer than the width gets a line to itself rather than being split.

- The first line keeps its indentation, and the later lines take the second line's, so a hanging indent keeps its shape. A one-line paragraph continues at that line's indentation.
- Each list item (`-`, `*`, `+`, `1.` or `1)`) is a separate paragraph, and its later lines start under its text.
- A heading (`#` to `######`) stays as it is and separates paragraphs.
- Quoted lines (`>`) are refilled as a quote. A line holding only `>` separates paragraphs, and a change in quote depth starts a new one.
- In a comment, each line keeps its comment marker (`//`, `#`, `--`, whatever the language uses). A line holding only the marker separates paragraphs, and a change from comment to code, or to another marker, starts a new one. The ` * ` that starts a line of a block comment is kept like a comment marker, in the comments where [Enter continues it](../editing.md#comments).
- A word that would turn a wrapped line into a list item, a quote, a heading or a comment line stays at the end of the line before, even when that makes the line too long.
- Afterwards each rewrapped stretch is selected. When the text is already wrapped this way, nothing changes and the message says so.

### Stepping through history

`:earlier` and `:later` step through the undo history: back, then forward again along the path redo follows. A bare number counts revisions; a number with an `s`/`m`/`h`/`d` suffix is an age (`:earlier 90s`, `:later 2h`). Going past either end stops at the oldest or newest revision with a message.

## Settings

| Command | Effect |
|---------|--------|
| `:set global <option>=<value>` | Set an option everywhere |
| `:set buffer <option>=<value>` | Set an option for this buffer only |
| `:set pane <option>=<value>` | Set an option for this pane only (`wrap-mode` only) |
| `:get global <option>` | Show an option's global value |
| `:get buffer <option>` | Show the value an option has in this buffer |
| `:get pane <option>` | Show the value an option has in this pane (`wrap-mode` only) |

See [Settings](settings.md) for every option.

## Display

| Command | Effect |
|---------|--------|
| `:theme <name>` | Load a theme; with no argument, show the current one |
| `:theme-debug` | Show the theme keys behind the highlight under the cursor |
| `:wrap`, `:toggle-soft-wrap` | Toggle line wrapping in this pane. See [wrap styles](settings.md#text-wrap) |
| `:mes`, `:messages` | Show the message log in a read-only buffer |

`:theme-debug` prints one line, strongest highlight first. Each highlight under the cursor is shown as its chain of theme keys followed by the style the chain resolves to, for example `comment.line.documentation → comment.line #927c5f/- italic`.

- The chain stops at the first key that has an entry in your theme or a script style; that last key sets the style.
- A `-` means that key leaves the channel unset, so a lower highlight, then the theme's `ui.text`, then the terminal's default show through.
- Modifiers follow the colors, then an underline the key sets as `underline=<shape>[/#rrggbb]` in the theme file's shape words, for example `markup.link.url -/- underline=line`.
- When no key on the chain has an entry, the line ends with `(no entry)` and `ui.text` colors the text.
- Only highlights are reported: the cursor, selection and cursorline are painted separately.
- A `…` marks where the line was cut to fit the statusline; weaker highlights are dropped first.

## Navigation

| Command | Effect |
|---------|--------|
| `:cd [path]`, `:change-directory [path]` | Change the working directory; with no `path`, to your home directory |
| `:pwd`, `:print-working-directory` | Print the working directory |
| `:trust [dir]` | Trust `dir` and the folders below it, so language servers, git and plugins work on its files; with no `dir`, the current file's project. A git repository below `dir` needs its own `:trust`. Refuses your home directory and the folders above it. See [Trusted Folders](../trusted-folders.md) |
| `:untrust [dir]` | Stop trusting `dir` and the folders below it. Refuses a folder that is trusted through a folder above it |
| `:trusted-folders` | List the folders you have trusted |
| `:goto <n>` | Jump to line `<n>`. `:42` is shorthand. Records a jump, so `Ctrl-o` comes back |

## Config and plugins

| Command | Effect |
|---------|--------|
| `:plugins`, `:plugin-status` | Show each plugin entry's state (declared, loaded or failed), what is still waiting to trigger it, and any plugin that is not installed (absent) |
| `:edit-config` | Open your `init.scm`, or the file given with `--config`. If there is none yet, it opens an empty buffer and the first `:w` creates the file, along with its folder. See [Configuration](../configuration.md) |
| `:reload-config` | Re-run `init.scm` from scratch |
| `:ver`, `:version` | Show the editor version |
| `:tutor` | Open the interactive tutorial |

Core plugins add more typed commands once you load them:

- `core:plum`: the `:plum-*` commands, which install and manage plugins, grammars and themes.
- `core:help`: `:help` and `:h`, which show this manual inside HUME.
- `core:lsp`: `:lsp-status`, `:lsp-stop`, `:lsp-restart`, `:diagnostics`, `:format-source` and `:toggle-inlay-hints`.
- `core:lsp-install`: `:lsp-install`, `:lsp-uninstall` and `:lsp-catalog`.
- `core:git-diff`: `:toggle-git-signs` and `:toggle-inline-diff`.
- `core:undotree`: `:undotree`.
- `core:markdown`: `:toggle-markdown-preview`.
- `core:colorizer`: `:toggle-colorizer`.

None of these plugins is loaded until you ask for it in `init.scm`. See [Core Plugins](../core-plugins.md).

## Finding a command

- Type the first letters of a name to see the typed commands that start with them, or press `:`, then `Tab`, to list every typed command, including those of plugins that haven't started yet. A command of such a plugin shows the plugin in place of a description; type its name and a space to start the plugin and see the command's help.
- With [`core:help`](../core-plugins/help.md) loaded, `:help` with nothing selected opens a picker of every name this reference documents, and `:help <name>` shows that name's entry.
- Neither prompt list shows editor commands: see [Editor Commands](editor-commands.md) for those, or, with `core:pickers` loaded, press `H` to [pick one and run it](../pickers.md#running-commands).
