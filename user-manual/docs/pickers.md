# Fuzzy Finder

A panel for jumping to a file or an open buffer, or running a command, without leaving the keyboard: type a few characters, watch the list narrow, press `Enter` to go there.

## Setup

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:pickers")
```

## Picking files

`z f` opens a file picker over HUME's working directory (`:pwd`; change it with `:cd`):

- **Inside a git repository**, it lists the files git knows about: tracked files, plus untracked ones that aren't ignored.
- **Outside a git repository**, it lists files with [`fd`](https://github.com/sharkdp/fd) (or Debian's `fdfind`) if you have it installed.
- If neither applies, an error message tells you to install `fd`.

Both run a program, so `z f` reports an error instead while the working directory, or the file you are viewing, is in a folder you haven't [trusted](trusted-folders.md).

A file deleted from disk without `git rm` still appears in the list, and opens as a new, empty file.

## Picking buffers

`z b` opens a picker over every open buffer. Each row shows the full path, so two open files with the same name stay distinct. As in `:ls`, the buffer you are in shows in the info color and buffers with unsaved changes in the warning color.

## Picking modified files

`z m` opens a picker over every file with staged or unstaged changes, as `git status` reports them. Selecting a row opens that file, whichever subdirectory `:pwd` points at.

Each row shows the path and its two-letter status (`M ` staged, ` M` unstaged, `??` untracked, and so on). The status letters are colored, and a path too long for the panel loses its start rather than its status.

Outside a git repository, or in a folder you haven't [trusted](trusted-folders.md), `z m` reports an error instead of opening a picker. In a clean tree, the picker opens with no rows.

Untracked files are included by default. To leave them out, configure the plugin when loading it:

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:pickers" #:config (hash 'untracked #f))
```

| Value | Effect |
|-------|--------|
| `#t` (default) | Untracked files are included |
| `#f` | Untracked files are left out |

## Narrowing the list

In the file, buffer and modified-files pickers, what you type is split at spaces into words, and a row stays when every word matches it. A word matches a row that has its letters in order, with or without others between them, so `mn` finds `src/main.rs`. The rows that match best come first.

A mark at the start or the end of a word asks for more:

| You type | The row must |
|----------|--------------|
| `'main` | contain `main` with nothing between its letters |
| `^src` | start with `src` |
| `.md$` | end with `.md` |
| `^README.md$` | be `README.md` and nothing more |
| `!test` | not contain `test` |
| `!^src`, `!.md$` | not start with `src`, not end with `.md` |

- A word in lower case matches upper case too. A word with a capital letter matches only as written: `README` finds `README.md`, and `Readme` does not.
- A backslash before a space or before one of these marks makes it a plain character, as in `to\ do` and `\^caret`.

Other pickers that list a fixed set of rows narrow the same way, such as the one `:help` opens and `core:lsp`'s document symbols. A picker that searches as you type, such as `core:lsp`'s workspace symbols, hands what you type to its search, and the command picker below has its own matching rules.

## Running commands

`H` opens a picker over the editor commands your keys run in this buffer. Each row shows the keys that run the command, its name and the first line of its description. Commands that no key runs come after them, with no keys shown, plugins' commands included. Built-in commands that work only in Insert mode, such as `exit-insert`, are left out unless one of your keys runs them.

Typing narrows the list to the commands that match every word you type, in upper or lower case. A word matches a name, a key or a description that contains it, and a name that has its letters in order, as `gbs` matches `goto-buffer-start`. The best matches come first:

1. the command whose name is the word;
2. names that start with it;
3. names that contain it;
4. keys;
5. descriptions;
6. names with its letters in order.

`Enter` runs the selected command in the pane you opened the picker from, as pressing its key would: a command that needs a character or a pattern asks for it, a motion extends the selection in Extend mode, and `.` repeats the command afterwards. A count or register typed before `H` is not passed on. `Ctrl-t`, `Ctrl-v` and `Ctrl-s` do nothing in this picker.

## Keys

| Key | Effect |
|-----|--------|
| `z f` | Open the file picker |
| `z b` | Open the buffer picker |
| `z m` | Open the modified-files picker |
| `H` | Open the command picker |

Once a picker is open:

| Key | Effect |
|-----|--------|
| Type | Filter the list |
| `Backspace` / `Ctrl-w` | Delete a character / a word from the query |
| `Left` / `Right` | Move the cursor in the query |
| `Down` / `Ctrl-n` | Move the selection down |
| `Up` / `Ctrl-p` | Move the selection up |
| `PageDown` / `PageUp` | Page the list |
| `Ctrl-d` / `Ctrl-u` | Move the selection by half a page |
| `Enter` / `Ctrl-o` | Open the selected item in the current pane |
| `Ctrl-t` | Open the selected item in a new tab |
| `Ctrl-v` | Open the selected item in a side-by-side split |
| `Ctrl-s` | Open the selected item in a stacked split |
| `Esc` | Close without opening anything |

A key that opens an item acts on the list for what you typed. Pressed while that list is still loading, the key waits for it, and so do the keys pressed after it. `Ctrl-c` stops the wait.
