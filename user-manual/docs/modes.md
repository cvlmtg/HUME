# Modes

Each mode gives the keys a different meaning. `d` deletes in Normal mode and types a `d` in Insert mode, so HUME can put most commands on plain letters instead of modifier chords.

The statusline shows the active mode on its right, as a three-letter label. `Esc` always takes you back to Normal.

## Normal mode

Normal mode is the default. Its keys are commands: they move the cursor, modify text, or switch to another mode. Nothing you type appears in the buffer.

**Label:** `NOR`

**Enter:** at startup, or `Esc` from any mode

**Exit:** enter another mode (`i`, `e`, `:`, `/`, `s`, …)

## Insert mode

In Insert mode, what you type goes straight into the buffer. The cursor becomes a bar while you insert.

**Label:** `INS`

**Enter:** `i`, `a`, `I`, `A`, `o`, `O`, or `c`. See [Editing](editing.md) for what each key does.

**Exit:** `Esc` or `Ctrl-c`

## Extend mode

Extend mode works like Normal mode, but every motion *extends* the current selection instead of replacing it, and moving back toward where you started shrinks it. See [Extend mode](selections.md#extend-mode).

**Label:** `EXT`

**Enter:** `e`

**Exit:** `Esc` or `e` again. `;` leaves it too, and shrinks the selection back to a plain cursor (see [Flipping and collapsing the selection](selections.md#flipping-and-collapsing-the-selection)).

## Command mode

Command mode opens the `:` prompt at the bottom of the screen, where you type a command such as `:write` and press `Enter`. The commands you'll use most:

- `:write` (`:w`) saves, and `:quit` (`:q`) closes the pane, or quits HUME from the last one. See [Files & Buffers](files-and-buffers.md).
- `:edit <path>` (`:e`) opens a file.
- `:set global <option>=<value>` changes a setting. See [Setting options](configuration.md#setting-options).

While you type:

- `Tab` completes the command name or its argument, and pressing it again steps through the candidates. `Shift-Tab` steps back.
- `Up` and `Down` recall earlier commands that start with what you've typed.
- `Ctrl-w` deletes the word before the cursor, and `Ctrl-r` inserts a register or the current file's path.
- `Backspace` on an empty line closes the prompt.

[Command mode](reference/command-mode.md) lists every command, and [Keys in the command line](key-bindings.md#keys-in-the-command-line) shows how to bind keys there.

**Label:** `CMD`

**Enter:** `:`

**Exit:** `Enter` runs the command, `Esc` or `Ctrl-c` cancels

## Search mode

Search mode opens a prompt for a search pattern. The match it lands on becomes the selection, and `n` / `N` step through the other matches afterward. See [Search navigation](moving-around.md#search-navigation).

**Label:** `SRC`

**Enter:** `/` (forward) or `?` (backward)

**Exit:** `Enter` jumps to the first match, `Esc` or `Ctrl-c` cancels

## Sift mode

Sift mode opens a regex prompt (`⫽`) that works on the current selections. Depending on how the pattern starts, it does one of three things:

- It narrows each selection to the parts that match, for example to break a line into words.
- It splits each selection at the matches.
- It keeps only the selections that hold a match, or only those that don't.

See [Sift within](selections.md#sift-within-s).

**Label:** `SIF`

**Enter:** `s`

**Exit:** `Enter` applies the pattern, `Esc` or `Ctrl-c` cancels

## Multi-key sequences

Some Normal-mode keys wait for a second key before doing anything. Either they open a family of related commands, or they take a single character as their argument.

After a key that starts a sequence, a box in the bottom-right corner lists the keys that can follow, with a description of each. A key that starts a further sequence shows `+…`, and the box says so when none of the keys can run. Set the `key-hints` option to `false` to hide the box (see [Global options](reference/settings.md#global-options)).

### Prefixes

| Prefix | Keys | Purpose |
|--------|------|---------|
| Goto | `g` + key | Jump to a position in the buffer, or to the next/previous instance of a structural kind. See [Line movement](moving-around.md#line-movement) and [Structural navigation](moving-around.md#structural-navigation) |
| Edit | `G` + key | Change the selected text: case, comments, number sequences. See [Changing case](editing.md#changing-case), [Comments](editing.md#comments) and [Numbers and dates](editing.md#numbers-and-dates) |
| Match | `m` + key | Select text objects, or select and wrap surrounding delimiters. See [Text objects](selections.md#text-objects) and [Surround](editing.md#surround) |
| Match WORD | `M M` | Select the WORD under the cursor: a run of characters with no whitespace in it. See [Text objects](selections.md#text-objects) |
| View | `z` + key | Scroll the view to a position, open a fuzzy picker, or open a language-server list or menu. See [Moving Around](moving-around.md), [Fuzzy Finder](pickers.md) and [Language Servers](lsp.md#commands-and-keys) |
| Pane | `Ctrl-p` + key | Manage panes and tabs: move focus, split, close, rotate, resize, switch tabs. See [Splits and panes](files-and-buffers.md#splits-and-panes) |
| Register | `"` + char | Target a specific register for yank, paste, or delete. See [Copy & Paste](copy-and-paste.md#register-prefix) |

### Keys that take a character

| Keys | Purpose |
|------|---------|
| `f`, `F`, `t`, `T` + char | Jump to a character on the current line. See [Moving Around](moving-around.md) |
| `r` + char | Replace the selected characters with the typed character. See [Editing](editing.md) |
| `m w` + char | Wrap the selection in that character. See [Editing](editing.md#surround) |

### Count prefix

| Prefix | Purpose |
|--------|---------|
| A number bigger than zero | Repeat the next command that many times. See [Numeric count](editing.md#numeric-count) |

