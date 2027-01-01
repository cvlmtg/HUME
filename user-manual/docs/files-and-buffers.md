# Files & Buffers

Open several files, view one file in two places at once, and keep track of them all. This page teaches the commands for files, buffers, panes and tabs and how each behaves, plus what HUME does and doesn't guarantee about your data. [Command mode](reference/command-mode.md) lists every command with all its forms.

Three terms run through the page:

- A **buffer** is an open file, or text not yet saved to one.
- A **pane** shows a buffer. Split the screen and several panes show several buffers, or the same one twice.
- A **tab** holds a layout of panes, so each tab has its own splits.

## Opening files

Open a file with `:edit <path>`, or `:e <path>` for short; `Tab` completes file paths. `:edit` with no argument reloads the current file, and `:edit!` discards unsaved changes first. See [Files](reference/command-mode.md#files).

### Opening at a position

Append a line, or a line and column, to jump straight there: `:e file.txt:42` or `:e file.txt:42:5`. Both numbers are 1-based, as in a `file:line:col` diagnostic from a compiler, linter or `grep`, so you can paste one straight after `:e`.

A path that exists as typed, on disk or already open, always wins over splitting, so a file named `notes:2024` still opens as that file.

### Opening the path under the cursor

With [`core:paths`](core-plugins/paths.md) loaded, `g o` opens the file named under the cursor, at its line and column when it has them. On a web address, it opens your browser.

### New files

`:edit filename` on a path that doesn't exist yet opens an empty buffer bound to it instead of failing. `:write` (`:w`) creates the file the first time you save, and `:write-all` (`:wa`) saves it along with any other modified buffer. Until then, `:edit` with no argument does nothing on that buffer.

If something else creates a file at that path before you save, `:w` refuses to overwrite it. `:w!` saves anyway.

## Saving

`:write` (`:w`) saves the buffer to its file, and `:write <path>` saves it to another file.

- `:write-all` (`:wa`) saves every buffer with unsaved changes.
- `:write-quit` (`:wq`) saves, then closes as [`:quit`](#quitting) does.
- `:write!` saves even over a file that changed on disk since you last read or saved it, and retries with a permission change when the system refuses the first attempt.

To save from a key, bind the editor commands `buffer-write` and `buffer-write-all` in `init.scm`. [Quitting and saving](reference/command-mode.md#quitting-and-saving) lists every form.

A `[+]` in the statusline means the buffer has unsaved changes. CRLF line endings are preserved on save (see [Persistence and safety](#persistence-and-safety)).

A save made while you are in Insert mode ends the undo step there, so `u` first undoes what you typed after the save, then what you typed before it.

HUME has one working directory, which `:print-working-directory` (`:pwd`) shows and `:change-directory` (`:cd`) changes. Relative paths in commands resolve against it, which isn't necessarily the shell's.

## The buffer list

Several buffers, each an open file or scratch text, can be open at once. These commands move between them:

- `:list-buffers` (`:ls`) lists them; see below.
- `:buffer <name>` (`:b`) switches to a buffer by its name, the start of its file name, its full path or its number in the list. When two open files share a name, `Tab` completion shows their parent directories to tell them apart.
- `:bnext` and `:bprev` (`:bn` and `:bp`) switch to the next and previous buffer, in the order you opened them.
- `:buffer-delete` (`:bd`) closes the buffer, and each pane showing it goes back to the file it showed before. It refuses while the buffer has unsaved changes; `:buffer-delete!` discards them.

To switch buffers from a key, bind the editor commands `buffer-goto-next`, `buffer-goto-prev` and `buffer-goto-alternate` in `init.scm`. [Buffers](reference/command-mode.md#buffers) lists every buffer command.

`:list-buffers` opens a list across the bottom of the screen, one row per buffer: its number, `%` for the buffer you are in, `#` for the alternate, `+` for unsaved changes, its name and its path. It works like the [language server lists](lsp.md#the-list-drawer):

- `Down`/`Up` move the highlight and `Ctrl-d`/`Ctrl-u` page it.
- `Enter` switches the focused pane to the highlighted buffer and leaves the list open.
- `Esc` closes it.

::: details Styling the list in a theme
The row of a buffer with unsaved changes has the `warning` scope, and otherwise the row of the buffer you are in has `info`. The selected row has `ui.menu.selected`, whichever buffer it is for.
:::

To fuzzy-search files and buffers by typing a few characters instead, see [Fuzzy Finder](pickers.md).

### Alternate buffer

`:buffer #` (`:b#` for short) switches back to the buffer you were in before this one. `:edit #` does the same when that buffer has a file name, including a new file you haven't saved yet. For a scratch buffer or another buffer without a file name, use `:buffer #`.

## Splits and panes

A **pane** is a viewport onto a buffer. The buffer is the open file; a pane is where you view it. Two panes can show the same buffer at once, each with its own scroll position and, if you set one for the pane, its own wrap style (see [Wrapping per pane](#wrapping-per-pane)).

`:split` stacks a new pane below the focused one, and `:vsplit` puts one beside it (`:sp` and `:vsp` for short). Without a path, the new pane views the same buffer as the focused one; with a path, it opens that file.

From the keyboard, panes use the `Ctrl-p` prefix: press `Ctrl-p`, then a second key.

- `Ctrl-p s` and `Ctrl-p v` split, as `:split` and `:vsplit` do.
- `Ctrl-p h`, `j`, `k` and `l` move focus to the pane on the left, below, above or on the right.
- `Ctrl-p p` and `Ctrl-p P` step through the panes in turn, and so do `Tab` and `Shift-Tab` under the kitty keyboard protocol.
- `Ctrl-p c` closes the focused pane. Its buffer stays open. `:quit` closes it too (see [Quitting](#quitting)).
- `Ctrl-p r` and `Ctrl-p R` rotate the panes of the focused pane's row or column one place forward or back.

[Pane prefix](reference/default-keys.md#pane-prefix-ctrl-p) in Default Keys lists every pane key, and [Panes](reference/command-mode.md#panes) the pane commands.

A divider is drawn between panes (the `pane-dividers` option, on by default), and panes without focus are dimmed.

HUME refuses to split, with a message, when a pane would end up too small.

Until you resize one of them, panes sharing a split axis stay the same size. Three `:vsplit`s in a row give three equal columns, not one half and two quarters, and closing a pane shares its space equally among the rest.

### Resizing

`Ctrl-p >` and `Ctrl-p <` widen and narrow the focused pane, and `Ctrl-p +` and `Ctrl-p -` make it taller and shorter. Each step is one column or row, or a count typed first (`5 Ctrl-p >`).

The space comes from the next pane in the innermost row or column the focused pane belongs to, or from the one before when it is the last there. Panes further out keep their size. No pane shrinks below its minimum size. For example, with three panes side by side, widening the first narrows the second, and widening the third narrows the second too. A pane above or below that row keeps its size.

With `pane-dividers` on, you can also drag the divider between two panes.

Once a row or column has been resized, a split there halves the focused pane and leaves the other panes as they are, and closing a pane gives its space to the pane beside it. `Ctrl-p =` makes every row and column of the tab even again.

### Zooming

`Ctrl-p z` zooms: the focused pane fills the tab and the other panes are hidden. `Ctrl-p z` again brings the split back as it was. Moving focus to another pane, splitting, closing, rotating, resizing or evening out the panes shows the split first.

Each tab keeps its own zoom, and the statusline shows `⤢` while the tab is zoomed. A saved session reopens with its panes unzoomed.

### Wrapping per pane

Wrap follows the buffer/global setting unless you pin it for a pane: `:toggle-soft-wrap` (`:wrap`) toggles it for the focused pane, and `:set pane wrap-mode=<value>` pins its style directly. Two panes on the same buffer then wrap independently. See [Text wrap](reference/settings.md#text-wrap).

## Tabs

A **tab** is a saved window layout (its own splits and focused pane), not a per-buffer strip. Switching away from a tab and back restores its splits and focus where you left them.

- `:tabnew` (`:tabe`) opens a new tab. Its pane shows the current buffer, or opens the path you give it.
- `:tabnext` and `:tabprev` (`:tabn` and `:tabp`) switch to the next and previous tab, wrapping around. `Ctrl-p t` and `Ctrl-p T` do the same from the keyboard.
- `:tabmove` (`:tabm`) moves the current tab: `:tabmove 1` makes it the first tab, `:tabmove +1` moves it one place right, and `:tabmove $` makes it the last.
- `:tabclose` (`:tabc`) closes the current tab and its panes.

To bind keys of your own, the editor commands `tab-goto-next` and `tab-goto-prev` do what `:tabnext` and `:tabprev` do, and `tab-new` what `:tabnew` without a path does. [Tabs](reference/command-mode.md#tabs) lists every tab command.

Click a tab in the tab bar to switch to it. The bar scrolls when tabs overflow the screen width. By default it appears only once more than one tab is open; the `tabline` option changes this (see [Global options](reference/settings.md#global-options)).

Closing a tab, with `:tabclose` or with `:quit` on its last pane, leaves its buffers open in the buffer list. `:tabclose` refuses to close the only tab.

## Quitting

`:quit` (`:q`) closes the smallest thing that is open:

- With several panes in the tab, it closes the focused pane. The buffer stays open.
- On a tab's last pane, with other tabs open, it closes the tab. Its buffers stay open.
- On the last pane of the last tab, it closes the buffer and shows the file or unsaved buffer the pane showed before, or else the one you viewed last. When no other file, and no other buffer with unsaved changes, is open, it quits HUME instead.

A read-only view such as `[messages]`, and a scratch buffer you haven't edited, are the exception. There `:quit` takes the pane back to the file or unsaved buffer it showed before, and keeps the pane and tab open. The view or scratch buffer closes once no pane shows it. When the pane showed no file or unsaved buffer before, `:quit` closes as in the list above.

Unsaved changes block closing a buffer or quitting, and so does a running shell command (started with `|`) that closing would stop. `:quit!` discards the changes and stops the command. `:quit-all` (`:qa`) quits everything at once, and `:quit-all!` discards every unsaved change. See [Quitting and saving](reference/command-mode.md#quitting-and-saving).

## Scratch buffers

Launched with no arguments, HUME opens a scratch buffer named `*scratch*`. It has no file, so a bare `:w` fails with "no file name". Give it one with `:w <path>`.

`:new` (or `:n`) opens another empty scratch buffer in the current pane. Each one gets the next number, `*scratch-2*`, `*scratch-3*` and so on, and a number is not used again in the session, even after its buffer is closed or saved to a file.

## Read-only buffers

Some commands open read-only views for inspecting the editor's state:

| Command | Buffer | Contents |
|---------|--------|----------|
| `:messages` | `[messages]` | Message log |
| `:plugin-status` | `[plugin-status]` | Plugin states |
| `:trusted-folders` | `[trusted-folders]` | The folders you have [trusted](trusted-folders.md) |
| `:lsp-status` (`core:lsp`) | `[lsp-status]` | Language server status |
| `:lsp-catalog` (`core:lsp-install`) | `[lsp-catalog]` | Language servers HUME can install |
| `:help` (`core:help`) | `[help]` | This manual |

The statusline shows `[RO]` for them, and editing commands are refused with a warning. Otherwise they are regular buffers: you can scroll, search, and close them with `:q` or `:bd`.

Any file or scratch buffer can be made read-only too. `:read-only` (`:ro`) turns it on, and `:read-only` again turns it off. `:set buffer read-only=on` does the same.

A read-only buffer refuses every edit and every write:

- `:w`, `:w!` and `:w <path>` all fail until you turn it off, and `:wa` lists it among the buffers it skips.
- `:e!` still reloads it from disk, and it stays read-only.

A buffer can't be made read-only while a shell command started with `|` is running in it. A view such as `[messages]` is always read-only and can't be made writable.

Files you open are always editable, whatever their permissions on disk. A write you aren't allowed to make fails at `:w` rather than being blocked up front. On macOS and Linux a read-only file in a folder you can write to is still saved, because saving replaces the file.

## Messages

`:messages` (`:mes`) opens the message log in a read-only `[messages]` buffer: the warnings and errors that HUME, your config, plugins and language servers reported in this session.

- The log is kept in memory only: at most 1000 entries, discarded on exit. To keep warnings or errors, copy them out of `[messages]` before quitting.
- When the log is full, the oldest trace entry goes first, then the oldest warning, then the oldest error.
- Set `messages-min-severity` to `trace` to also show the detail useful for debugging, or to `error` to show errors only (see [Global options](reference/settings.md#global-options)). The setting changes only what is shown, so lowering it also shows messages reported before.

In `[messages]`, each entry's `[warning]`/`[error]`/`[trace]` tag and message text are colored by severity, and themes can restyle these independently of everything else.

`[messages]` stays up to date while it is open: new messages appear at the end, and changing `messages-min-severity` shows or hides entries. Your cursor stays on its entry. If that entry is hidden or dropped from the log, the cursor moves to the next entry, or to the one before when it was the last.

Messages count as read once the end of `[messages]` is on screen, and the statusline stops counting them.

## External changes

If something else changes a file you have open (another program, a formatter, `git checkout`), HUME notices the next time you switch back to its window, switch to that buffer, or run `:checktime`, and asks whether to reload:

- **`r`** (reload) replaces the buffer's content but keeps it undoable (`u` brings back what you had).
- **`k`** (keep) leaves the buffer as-is, and HUME doesn't ask again about that change. The file stays flagged as changed until you reload it or overwrite it with `:w!`.
- **Any other key**, or `Esc`, dismisses the prompt without answering, and HUME asks again the next time you land on the buffer. A key other than `Esc` still does its usual job.

The prompt only appears when it can't interrupt something else. While you're typing at a prompt, in Insert mode, or partway through a command (a count, a `"` register or the first keys of a sequence), HUME warns instead and asks the next time you land on the buffer.

Turn the prompt off with `:set global file-reload-prompt=false` (or `:set buffer file-reload-prompt=false` for the current buffer only). HUME still warns you, without asking.

Either way, `:w` refuses to overwrite a file that changed since you last read or saved it. `:w!` saves anyway.

## Persistence and safety

- **Undo history lasts until HUME exits, unless you save it.** With `undo-persist` on, saving a file saves its undo history too; see [Saved undo history](#saved-undo-history).
- **Your tabs, splits and the files they show last until HUME exits, unless you save the session.** With `session-persist` on, quitting saves them for the session root, by default the directory HUME started in; see [Saved sessions](#saved-sessions).
- **No swap or backup files.** HUME writes neither while you edit. A save writes to a temporary file and renames it into place, so the file on disk holds either the old content or the new, never a half-written mix.
- **Unsaved changes survive a crash.** If HUME panics, it writes them to disk and offers them back the next time you open the file; see [Crash recovery](#crash-recovery).
- **A background crash doesn't stop HUME.** If a background task crashes (syntax highlighting, a language server connection), HUME keeps running. The crash appears as an error in `:messages` and is printed on the terminal after you quit. The feature that task ran can stop working until you restart.
- **UTF-8 only.** Invalid bytes are rejected with an error (no lossy fallback). A byte-order mark isn't stripped; it appears as a character at the top of the buffer.
- **CRLF detected and preserved.** A CRLF file is normalized to LF in the buffer and re-expanded to CRLF on save. To see which a file has, add the `"LineEnding"` element to the [statusline](configuration.md#statusline).
  - To convert a file, run `:set buffer line-ending=lf` or `:set buffer line-ending=crlf` and save.
  - Text arriving from anywhere else (a paste, a register, an edit from a language server) is normalized the same way, so a buffer's lines always end in LF.
  - A file with bare CR line endings (pre-OS X Mac) reads correctly, but HUME doesn't preserve that convention: it loads and saves as LF.
- **No on-disk log file.** The message log is kept in memory and discarded on exit; see [Messages](#messages).

### Saved undo history

With `undo-persist` on, every save of a file, and every reload of it from disk, also saves its undo history: every revision, including branches you undid away from. The next time you open the file, `u`, `U`, `:earlier` and `:later` walk that history as if you had never closed it, and `m u` brings back the selections you edited with.

- Turn it on everywhere with `(set-option! "undo-persist" #t)` in `init.scm`, or for one buffer with `:set buffer undo-persist=true`. To keep some files out, such as files holding secrets, set it to `false` in a [language script](configuration.md#language-scripts) for their language.
- Opening a file brings its saved history back whatever `undo-persist` says. Turning the option off stops saving new history but deletes nothing.
- The history comes back only when the file still holds the text it was saved with. A file changed elsewhere since the save opens with fresh history. A file whose history file is damaged, can't be read, or isn't a HUME history file also opens with fresh history, and HUME warns.
- When two HUME instances save the same file, the last save's history wins.

Saved history lives in HUME's state directory. Set `undo-directory` to keep it elsewhere.

- Linux and macOS: `~/.local/state/hume/undo` (or `$XDG_STATE_HOME/hume/undo`).
- Windows: `%LOCALAPPDATA%\hume\undo`.

Inside it, each file's history sits at the file's full path with `.undo` added. The history of `/home/me/notes.txt` is `undo/home/me/notes.txt.undo`. On Windows the drive letter comes first, as in `undo/C/Users/me/notes.txt.undo`. A file opened through a symlink shares its history with the file it points to.

Saved history keeps text you deleted, so on Linux and macOS its files and the folders HUME creates for them are readable only by you.

Nothing removes old history files. To forget a file's history, delete its `.undo` file. To forget a whole project's, delete its folder.

### Saved sessions

With `session-persist` on, quitting HUME saves the session of its session root, by default the directory HUME started in. Starting `hume` with no files and the same root brings it back:

- the files shown in a pane of any tab, and the last file you saw before the current one, so `:buffer #` still goes back to it;
- your tabs and splits, their sizes, and which pane had focus;
- in each pane, the selections, scroll position and wrap setting of each of those files it showed, and its jumps within them;
- the registers `q` and `0`–`9`, recorded macros included;
- what you typed at the `:`, `/`, `?` and `|` prompts, and the last search, so `n` works at once.

Other open files, scratch buffers, read-only views such as `[messages]`, unsaved changes, the kill ring `k` and the clipboard `c` are not kept. A pane showing a scratch buffer or a read-only view is left out, as if you had closed it, and so is a tab with no other pane. If no pane shows a file, the last file you had open comes back in its place, where you left it. A session records which files to reopen, not their text, so save your changes to keep them.

- Turn it on with `(set-option! "session-persist" #t)` in `init.scm`. Turning it off stops both saving and restoring, and deletes nothing.
- Starting HUME with files, as in `hume notes.txt`, opens just those files and leaves the saved session alone. Quitting that run doesn't save over it.
- `:save-session` saves the session right away. In a run started with files, it replaces the saved session, and quitting then saves it again.
- `:cd` doesn't move the session. It stays with the session root, and restoring a session leaves you in the directory you started in.
- To share one session across a project, set `session-root` from `init.scm`. With `core:stdlib` loaded, this keys sessions by git repository, and by the starting directory outside one:

  ```scheme
  (set-option! "session-root" (or (call! "stdlib/git-toplevel") (cwd)))
  ```

  In a repository you haven't [trusted](trusted-folders.md), HUME doesn't run git, so the session is keyed by the starting directory until you trust it.

  Only the value `init.scm` sets decides which session comes back. `:reload-config` runs `init.scm` again, so a root worked out from the current directory, as this one is, follows a `:cd` made before the reload.

  A session root that isn't a directory is reported at startup, and nothing is saved to it.
- HUME saves the session however it ends, including when you close the terminal window, but not when HUME crashes.
- A file changed since the session was saved comes back in its place in the layout, at its top. A file that has been deleted since is not reopened, and a pane that showed it shows the file you used last among those that are. A damaged session file is ignored, with a warning.
- A pane that would be too small in the current terminal is left out, with a warning, and its space stays with the pane it was split from.
- When two HUME instances with the same session root quit, the last one's session wins, wherever under the root each was started.

Saved sessions live in HUME's state directory. Set `session-directory` to keep them elsewhere.

- Linux and macOS: `~/.local/state/hume/sessions` (or `$XDG_STATE_HOME/hume/sessions`).
- Windows: `%LOCALAPPDATA%\hume\sessions`.

Each session sits at its root's full path with `.session` added, so the session of `/home/me/project` is `sessions/home/me/project.session`. A root reached through a symlink shares its session with the directory it points to.

On Linux and macOS, session files and the folders HUME creates for them are readable only by you.

Nothing removes old sessions. To forget one, delete its `.session` file.

### Trusted folders

The folders you let run code are saved too, in the `trust` folder of the same state directory. See [Trusted Folders](trusted-folders.md).

### Crash recovery

If HUME panics, receives a signal such as `SIGTERM` or `SIGHUP`, or loses its terminal (you closed the window), it writes every buffer with unsaved changes to a dump file. It prints each path on stderr, if there's still a terminal to print to.

Where the dump goes:

- A buffer for `foo.txt` is dumped next to it as `foo.txt.dump`, with its line endings intact.
- An unsaved scratch buffer, or a file whose folder can't be written to, is dumped to the `dumps` folder of HUME's data directory as `scratch-<pid>-<n>.dump` (`<file>-<pid>-<n>.dump` for a file). HUME doesn't offer those dumps back, so open the dump and copy what you need out of it. That folder is:
  - Linux and macOS: `~/.local/share/hume/dumps` (or `$XDG_DATA_HOME/hume/dumps`).
  - Windows: `%LOCALAPPDATA%\hume\dumps`.

On Linux and macOS a dump is readable only by you; on Windows it gets the folder's permissions, like any new file there.

No dump is written:

- after `:q!` or `:qa!`, which discard on purpose;
- when HUME is killed outright (`SIGKILL`, a crash of the whole machine, a power cut).

A dump written moments before a machine crash or power cut may not have reached the disk. A HUME that is stuck and doesn't react to a signal within about three seconds is forced to exit without one.

The next time you open `foo.txt` and `foo.txt.dump` exists, HUME asks what to do with it:

| Key | Result |
|---|---|
| `r` | Restore: the dump replaces the buffer's content, the buffer is marked as modified, and the dump is deleted. `u` brings back the file as it is on disk. |
| `d` | Discard: the dump is deleted and the buffer stays as the file is on disk. |
| `k` or `Esc` | Keep: the dump stays on disk and HUME doesn't ask again this session. It asks again the next time you open the file. |

Any other key dismisses the prompt and still does its usual job. HUME asks again the next time you switch to the buffer. The prompt also appears for a file that doesn't exist yet but has a dump, and restoring fills the new buffer.

A dump that is a link, or that belongs to another user, is ignored with a warning and no prompt.

A restored buffer is not saved: write it with `:w` once you've looked it over.
