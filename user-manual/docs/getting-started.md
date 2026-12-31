# Getting Started

The ideas below take about five minutes and cover most of what you'll do all day.

## First launch

Launch HUME on a file:

```sh
hume path/to/file.txt
```

Or run `hume` with no arguments to open a scratch buffer.

When HUME asks you to run `:trust`, type it if you trust the project the file is in: until you do, no language server and no git command runs for its files. See [Trusted Folders](trusted-folders.md).

## The first minute

1. **Learn the keys:** type `:tutor` and press `Enter` to open the interactive tutorial. It is your own copy, so edit it freely.
2. **Where am I?** The mode label (`NOR`, `INS`, `EXT`, …) sits on the right of the statusline; the file path and cursor position sit on the left.
3. **Quit:** `:quit` (`:q`) closes the pane you are in. From the last pane it closes the file, and quits HUME once no other file is open. `:quit!` discards unsaved changes, `:write-quit` (`:wq`) saves first, and `:quit-all` (`:qa`) quits everything at once. [Quitting](files-and-buffers.md#quitting) has the full rules.
4. **Look things up:** three tools tell you what a key or a command does.
   - After a key that starts a sequence, such as `g`, `m`, `z` or `Ctrl-p`, a box in the bottom-right corner lists the keys that can follow, with a description of each.
   - With the [starter configuration](#configuration), `H` lists every command with the keys that run it. Type part of a name or a description to narrow the list, and press `Enter` to run the command. See [Running commands](pickers.md#running-commands).
   - With the [starter configuration](#configuration), `:help` shows this manual inside HUME. `:help write` shows a command's entry and `:help g l` a key's. The Contents link at the top of every help page lists the whole manual. See [core:help](core-plugins/help.md).

## Configuration

HUME starts lean: language servers, fuzzy pickers, live git diff, the undo-history graph and the plugin manager stay off until you ask for them. The [starter configuration](configuration.md#example-init-scm) turns them all on:

1. Copy the [starter configuration](configuration.md#example-init-scm).
2. Type `:edit-config` to open your config file, and paste it there.
3. Save with `:w`, then type `:reload-config` to apply it.

See [Configuration](configuration.md) for what each plugin does and for changing options, and [Key Bindings](key-bindings.md) for changing keys.

## The modal idea

HUME has distinct modes, and the current mode decides what each key you press does.

### How is this different from a normal editor?

In a conventional editor every letter you type lands in the document, so actions have to be chorded shortcuts (`Ctrl-c`, `Cmd-v`, `Ctrl-f`), and many moves need the mouse.

Modal editors invert that. In Normal mode letters are *commands*: `d` deletes, `w` selects the next word, `x` selects a line, and nothing you type reaches the buffer. To write text, switch to Insert mode, type, and press `Esc` to come back. The payoff: almost every edit is a plain keystroke, with no modifiers and no mouse.

## The three main modes

The modes you'll use most:

| Mode | How to enter | What it does |
|------|-------------|--------------|
| Normal | `Esc` from anywhere | Navigate and issue commands |
| Insert | `i`, `a`, `o`, `c` from Normal mode | Type text |
| Extend | `e` from Normal mode | Grow and shrink selections |

You spend most of your time in Normal, dropping into Insert only to type. See [Modes](modes.md) for the others: Command, Search and Sift.

## Motions

Motions move the cursor or change the current selection: `w` to the next word, `f` followed by a character to jump to it on the line, `g g` to the first line. In Extend mode they also grow or shrink the selection.

See [Moving Around](moving-around.md) for the full set.

## Selection-first editing

HUME follows the **select-then-act** model. First say *what* to act on (a word, a line, a paragraph, a pair of quotes), then *what to do with it*: `d` to delete, `c` to change, `y` to yank. There is no cursor without a selection. What looks like a single-character cursor is a one-character selection, and every editing command acts on the current selection.

This reverses the more familiar action-then-target order (press `d`, then say what to delete). Selecting first means you always see what an edit will touch before it happens.

See [Selections](selections.md) for how to build and shape selections.

## Multiple selections

HUME can hold several selections at once, and any editing command acts on all of them together. The classic example is renaming: select every occurrence of a word, press `c`, and type the new name once to change them all.

See [Selections](selections.md) for how to create and manage multiple selections.

## Try it: your first edit

Put all of the above together on a practice file. Run `hume practice.txt`; the file is created when you save it.

| Step | Keys | What happens |
|------|------|--------------|
| Type three lines | `i`, then type `apples are red`, `Enter`, `bananas are yellow`, `Enter`, `cherries are red`, then `Esc` | You're back in Normal mode, and what you typed stays selected |
| Go to the end of the first line | `g g` `g l` | `g g` goes to the first line and `g l` to the end of the line: the cursor sits on the `d` of `red` |
| Change `red` to `green` | `m i w` `c` `green` `Esc` | `m i w` selects the word, `c` deletes it and starts Insert mode |
| Delete the second line | `j` `x` `d` | `x` selects the whole line, `d` deletes it |
| Change every `are` to `were` | `%` `s` `are` `Enter` `c` `were` `Esc` | `%` selects the whole file, `s` keeps only the matches: one selection per `are`, all changed at once |
| Undo, then redo | `u` `U` | `u` brings `are` back, `U` changes it to `were` again |
| Save and quit | `:write-quit` `Enter` | `:wq` for short |

The file now reads:

```
apples were green
cherries were red
```

## Next steps

- [Modes](modes.md): full description of each mode
- [Moving Around](moving-around.md): navigating your file
- [Selections](selections.md): selecting the text
- [Editing](editing.md): edit your file
- [Copy & Paste](copy-and-paste.md): yank, paste, and the kill ring
- [Files & Buffers](files-and-buffers.md): opening, saving, and quitting
- [Default Keys](reference/default-keys.md): every key by mode
