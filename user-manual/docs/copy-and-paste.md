# Copy & Paste

HUME has two paste sources: the system clipboard and a kill ring that remembers the last 10 things you deleted, changed or yanked, and text you copied in other applications.

| Key | Effect |
|-----|--------|
| `y` | Yank (copy) selection: writes to the system clipboard and pushes onto the kill ring |
| `p` | Paste after the selection (smart paste) |
| `P` | Paste before the selection (smart paste) |
| `[` | Cycle one step older in the kill ring and re-paste |
| `]` | Cycle one step newer in the kill ring and re-paste |

On a bare cursor, `p` pastes after it and `P` before it. A real selection (more than a single character) is replaced, and the replaced text is thrown away rather than pushed onto the kill ring.

A count pastes the text that many times: `3p` puts three copies after the cursor, and copies of whole lines stay whole lines. With several cursors, each one gets its text that many times.

::: details Pasting the text that is already selected
When the text a bare `p` or `P` is about to paste at each selection matches that selection's text, once or several times over, it goes after or before the selection instead of replacing it. So pressing `p` again after a paste, `3p` included, adds another copy rather than overwriting the first, and each press is its own undo step. With a register prefix (`"cp`, `"kp`, `"5p`), a selection is always replaced.
:::

A plugin can change what a paste puts in: [`core:markdown`](core-plugins/markdown.md) turns a URL or a file's path pasted over selected text into a link.

## Lines and inline text

A paste remembers how its text was taken. A selection that starts at the beginning of a line and ends on a line break (what `x` selects) is taken as whole lines; any other selection as inline text. Text yanked in HUME keeps this shape when you paste it back from the system clipboard, until something else changes the clipboard.

| Taken as | On a bare cursor | Over a selection |
|----------|------------------|------------------|
| Whole lines | `p` puts the lines below the cursor's line, `P` above it | The lines replace the selection |
| Inline text | `p` puts the text after the cursor without crossing the line break, `P` before the cursor | The text replaces the selection |

When whole lines replace a selection that does not start its line, the pasted lines begin on a new line, and the text after the selection continues on the line below them.

Text from outside HUME, such as the system clipboard after another program wrote to it, or text a plugin supplies, has no remembered shape. It pastes as whole lines when it ends with a line break, and as inline text otherwise.

`d` and `y` take what the selection covers, except the buffer's final line break on its own. A cursor on that line break gives them nothing to take, and `x` then `d` on the last line leaves no empty line behind. `c` keeps the line break a selection ends on and always takes the rest as inline text.

## Smart paste

`p` and `P` paste the newest entry of the kill ring, and the kill ring takes in what you last deleted, changed or yanked, and what you copied in another application. So `p` pastes the last text you took, wherever you took it, and `[` reaches the ones before it.

For example, with a URL copied in your browser:

| Keys | What happens |
|------|--------------|
| `x` `d` | Deletes a line. The line becomes the newest kill-ring entry, and the URL joins the ring just below it |
| `p` | Pastes the line |
| `[` | Swaps the pasted line for the URL |

### What `p` pastes

A bare `p` or `P` pastes the newest kill-ring entry. Right after a `d`, `c`, or `y`, that is the text it deleted, changed, or yanked. Right after a paste or a `[`/`]` cycle, it is the entry that paste or cycle used. Editing in between doesn't change that.

With nothing on the kill ring and nothing new on the clipboard, `p` pastes nothing, and says why when the clipboard couldn't be read.

### Text copied in other applications

When the system clipboard holds text copied in another application, HUME adds it to the kill ring:

- `p` first adds it as the newest entry, so that is what it pastes.
- A `d`, `c`, or `y` adds it just below what it takes, so `d` then `p` still pastes what you deleted, and `[` reaches the copied text.

Text is added once. After you cycle past it, `p` keeps pasting the entry you chose until you copy something new. What HUME writes to the clipboard when you yank is never added this way.

The [`clipboard-joins-ring`](reference/settings.md) option sets when copied text is added:

- `always`, the default: at your next `p`, `d`, `c` or `y`, as described above.
- `paste`: only `p` adds it, so a `d` then `p` pastes the copied text and `[` brings back what you deleted.
- `never`: copied text stays on the clipboard, and `"cp` pastes it (see [Register prefix](#register-prefix)).

### Cycling with `[` and `]`

`[` and `]` only work inside a paste session, opened by a preceding `p` or `P`. Each cycle replaces the previous paste, as many times over as the paste's count, and the whole session is a single undo step. Saving the buffer ends the session. The entry the session ends on becomes the newest in the kill ring, so the next `p` pastes it again.

## Register prefix (`"`)

Prefix a yank, delete, change, or paste with `"` + a register name to target a specific source or destination:

| Example | Effect |
|---------|--------|
| `"cp` | Paste from the system clipboard explicitly |
| `"kp` | Paste from the kill-ring head |
| `"ky` | Yank to the kill ring only, leaving the clipboard alone |
| `"0y` | Yank to register 0 |
| `"5p` | Paste from register 5 |
| `"bd` | Delete to the black hole (nothing saved) |

These registers are addressable via `"`:

| Register | Contents |
|----------|----------|
| `0`–`9` | Numbered storage: `"5y` writes and `"5p` reads the same slot |
| `q` | Default macro register: `Q Q` recording and `"qy` write it, `q q` replay and `"qp` read it |
| `k` | Kill-ring head |
| `c` | System clipboard |
| `b` | Black hole: writes are discarded, reads return nothing |

::: warning Macros share their registers with text
`"3y` and `Q 3` write to the same slot, and the last write wins: recording a macro into `3` overwrites text you stored there, and yanking into `3` replaces the macro. Keep the two uses on separate registers.
:::

`y` always writes both the kill ring and the clipboard, and `"cy` the clipboard alone, whatever `clipboard-joins-ring` is set to.

Yanking to an explicit register (`"0y`) leaves the clipboard and the kill ring untouched, so a following bare `p` behaves as if the `"0y` hadn't happened. Use `"0p` to read the register back.

After a paste from `"c` or a numbered register, the first `[` starts at the newest kill-ring entry. When the newest entry holds the pasted text (as after a `y`, which writes both), it starts at the one after it.

One further register exists but can't be named through the `"` prefix: `s`, the search register. It holds the last search pattern, written by `/`, `?`, `*` and `Ctrl-/`, and reused when you repeat the search.

## Whitespace and the kill ring

When the kill-ring head is pure whitespace, the next delete, change, yank, or copied text added to the ring overwrites that slot instead of taking a fresh one. Pure whitespace means any whitespace characters, such as spaces, tabs and line breaks, and nothing else. To keep whitespace for later, yank it into a numbered register (`"0`–`"9`).

The ring never holds two identical entries, meaning the same text with the same shape (whole lines or inline). When you delete, change or yank text that is already in the ring, or copy it in another application, that entry moves back to the front instead of being added again, so cycling with `[`/`]` never shows the same entry twice.

## Clipboard over SSH

In an SSH session, or when no clipboard server is available (a Linux machine without X11 or Wayland), HUME asks your terminal to set the clipboard instead (OSC 52). `y` then puts the text on the clipboard of the machine you are sitting at.

- Your terminal must allow programs to set the clipboard. Some, iTerm2 for one, ask for this in their settings.
- Inside `tmux`, add `set -g set-clipboard on` to your `tmux.conf`.
- `p` pastes from the kill ring only, and `"cp` pastes what HUME last put on the clipboard. Terminals don't let programs read the clipboard back, so text copied in another application comes in through the terminal's own paste shortcut.

## Pasting from the terminal

Text pasted from outside HUME (your system clipboard via the terminal's paste shortcut, a mouse paste, or a paste from `tmux`/`screen`) lands in one step, however long it is.

- In Insert mode, the text is inserted at the cursor. Auto-pairing doesn't run on pasted text, so pasted brackets and quotes are never doubled.
- In Normal or Extend mode, a real selection is replaced; on a bare cursor the text is inserted in front of it.
- On the `:` prompt, the Search and Sift prompts, and picker query fields, line breaks become spaces and a trailing line break is dropped, since those fields are single-line.

## Macros

A macro records a sequence of keys into a register and replays it: `Q` starts and stops recording, `q` replays. [Macros](editing.md#macros) in Editing lists the keys and says how recording behaves. Register `q` is the default; `0`–`9` work too and are shared with yanked text, as the warning above explains.

A recorded macro is text in its register, one line of the keys you pressed, so you can edit it like any other text:

- A character you type appears as that character. Any other key appears as its name in angle brackets, as in `wbc<esc>` or `<ctrl-x>`, with `<lt>` for `<`. The names are those of the [key-string grammar](key-bindings.md#key-string-grammar).
- `"qp` pastes the macro in `q` as text, and after you edit it, `"qy` puts it back for `q q` to replay.
- Any text in `q` or `0`–`9` replays as the keys it spells, a line break as Enter and a tab as Tab.
- Text yanked from several selections replays as one macro, its pieces joined the way a paste at a single cursor joins them.
- Text that doesn't spell keys, such as an unknown name in angle brackets, replays nothing, and the status line says why.

## Inserting a register while typing

In Insert mode and on the `:` prompt, `Ctrl-r` followed by a register name inserts that register's text.

- When a register was yanked from several selections and there are as many cursors as selections, each cursor gets its own selection's text, as with `p`. Otherwise every cursor gets all of it joined, and so does the `:` prompt.
- Two other keys insert paths relative to the working directory. A file outside the working directory gets its full path.
  - `f` inserts the current file's path.
  - `p` inserts its directory's path. It ends in a separator so you can type a file name after it (`./` for a file directly in the working directory).
- Any other key inserts nothing and reports that it names no register. `Esc` cancels.

## GUI-style paste (core plugin)

To keep the clipboard and the kill ring on separate keys, load `core:classic-paste`. It sets `clipboard-joins-ring` to `never`, rebinds `p` / `P` to always paste from the kill ring, and binds `Ctrl-v` / `Ctrl-Shift-v` to always paste from the system clipboard (`Ctrl-Shift-v` needs the kitty protocol).

```scheme
(load-plugin! "core:classic-paste")
```

The plugin runs two editor commands that no key is bound to by default, `paste-after` and `paste-before`. They always read the kill-ring head without adding new clipboard text to it, and always replace a real selection, with no same-text check. To stack a copy with them, collapse the selection (`;`) before pasting. You can bind them yourself without the plugin.
