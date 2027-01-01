# core:help

`:help` shows the user manual's entry for a name or a key in a read-only `[help]` buffer,
with the cursor on the block that defines it. The manual is the only reference: this
plugin reads the pages HUME ships, compiled to plain Markdown, and holds no documentation
of its own.

## Usage

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:help")
```

- **Depends on:** `core:stdlib`, for the picker keymap, the selection helpers,
  `stdlib/url?` and `stdlib/open-externally!`.
- **Activates on:** `:help`, `:h` and its three editor commands (`manifest.scm`).
- **User docs:** [core:help](https://cvlmtg.github.io/HUME/core-plugins/help.html).

## Commands

| Key | Command | Effect |
|---|---|---|
| | `:help [<name or key>]`, `:h` | Show the entry for `name` or `key`, the selected text's, or a picker of every name |
| `Enter` | `help/follow-link` | Follow the link under the cursor in a help page |
| `[` | `help/back` | Show the help page shown before this one |
| `]` | `help/forward` | Show again the page `help/back` left |

The keys are bound in the `help` keymap, which only the help buffer attaches.

## How it works

### Files

| File | Role |
|---|---|
| `manifest.scm` | Lazy activation on the five commands |
| `plugin.scm` | `:help`, the help buffer, where it opens, its history and keys |
| `lib/index.scm` | Reading the manual: its blocks, the names they define and where |
| `lib/keys.scm` | Reading a key, the keys the manual names, and the commands a key runs now |
| `lib/links.scm` | A page's headings, a link under the cursor, its target page, and the heading an anchor names |

### The manual

`runtime/manual/` holds the manual's pages compiled by `scripts/compile-manual.py`. A
release archive gets them from `scripts/stage.sh`, and a build from a checkout gets them
from `hume-editor/build.rs`. `:help` raises when the folder is missing.

Every page opens with a link to `contents.md`, which the compiler writes from the website's
sidebar: every page of the manual, in reading order. It is how a reader reaches the guide
pages, which the lookup below leaves out.

The compiler writes each row of a page's tables as a block (`scripts/README.md`):

```
#### `clipboard-joins-ring`

Type: `always` | `paste` | `never`
Default: `always`

When text copied in another application joins the kill ring.
```

The marker, a level 4 heading, holds the row's first cell, so a block stacks in the
context rows under the page's headings. The label lines hold its middle cells under their
headers, and the paragraph after them its last cell. A source page has no level 4 heading,
since the compiler stops at one.

This plugin reads the blocks. A block's labels are the first paragraph after its marker,
each line `Label: value` with no code span in the label.

### Lookup

The index is built on the first lookup and kept for the session. It reads the pages of
`manual/reference/`, `manual/reference/plugin-api/` and `manual/core-plugins/`. Guide
pages repeat names in their tables and stay out. A manual page follows these rules for its
names to be found:

1. **A name is defined by a table row:** a code span in the row's first cell, which is
   the block's marker. A row may define several: aliases share the cell separated by
   commas (`` `:w`, `:write` ``), and distinct names sharing one row are joined by `<br>`.
2. **A variant gets its own row, directly below the row it varies:** the same command
   with arguments (`` `:w <path>` ``) or with `!` (`` `:w!` ``), its cell starting with
   the same name. It does not repeat the aliases.
3. **Every table's rows define names,** except a row whose `Command` cell holds a code
   span. Such a row gives a key and the command it runs, and that command's row already
   covers it. A last cell must not start with `Command: ` or `Default key: `, which would
   read as a label.

A code span and a query are read into a name the same way. A typed command, which starts
with `:`, drops the `:`, keeps its first word and drops a trailing `!`. Any other span is
kept whole, so a key sequence such as `` `G T j` `` defines `G T j`. Then a leading `'`
and surrounding `"` are dropped. So `` `:w <path>` `` and `` `:w!` `` define `w`,
`` `'mode` `` defines `mode` and `` `"Mode"` `` defines `Mode`. Names are case-sensitive.

A name defined twice in one block, or by blocks next to each other under one heading, is
one place, its first block, so `:help write` lands on `:w` with its variants below it.

A query is looked up both as a name and as a key, and a place found as both counts once.
One place opens; several, from either, open a picker; none raises. A picker row shows the
place's page title and, after ` › `, the heading above it unless that is the page title, so
each of the many `Backspace` rows of Default Keys shows its screen.

### Keys

A key is read as `bind-key!` reads one: tokens separated by whitespace, each its modifiers
(`ctrl-`/`c-`, `alt-`/`a-`, `shift-`/`s-`, `super-`, `hyper-`, `meta-`, any case) and then
a named key or one character, whose case counts. A query that is no such sequence and has
no space reads each character as a key, so `gd` is `g d`. The manual's arrows (`←`, `→`,
`↑`, `↓`) stand for the arrow keys.

Each key is spelled one way, `shift-` with a letter as the uppercase letter, so `Ctrl-a`,
`c-a` and the `ctrl-a` `key-commands` writes compare equal, and so do `Ctrl-Shift-x` and
`ctrl-X`. `shift-` alone on any other character, such as `shift-1`, is no key, as in
`bind-key!`, because the keyboard layout decides what it types. `hume-scripting`'s
`the_help_plugin_reads_keys_as_bind_key_does` test holds the two parsers to the same
answers, over every named key and modifier `bind-key!` knows.

The manual names keys in two places, both read from the same pages as the names:

1. **A `Default key` column:** each code span in it that reads as a key is a key of the
   command its row names first. A code span that is not a key is skipped, so a cell must
   not hold one that reads as a key, such as `:` for the command prompt.
2. **A row's first cell,** in the rows that define names: each code span of it that reads
   as a key is one, so `Esc` in a picker's key table and the command `delete` are both
   keys.

Blocks next to each other under one heading naming one key are one place, as for names.

The commands a key runs now come from `key-commands` for the buffer `:help` runs in, in
its mode, which is Normal or Extend, since the `:` prompt has closed by then. Each such
command adds its entry unless the manual gives it as one of the key's defaults. When a
command adds an entry, the key's default commands are marked "default" and the added one
"current". A key that only runs a command the manual has no entry for raises.

### Where help opens

When a pane of the active tab shows the help buffer, that pane is focused and reused.
Otherwise `split-pane!` opens a new pane on the help buffer below the focused pane, so a
page keeps the full width, and `:q` there closes the pane. A split the pane is too small
for leaves help in the focused pane. A help pane in another tab is left alone.

### Links

`help/follow-link` reads the link under the cursor from the page's text, code spans
masked: an inline link's destination, or a URL between `<` and `>`. A URL, as `stdlib/url?`
reads one, opens through `stdlib/open-externally!`. Any other target is a page path
read from the shown page's folder, then an optional `#anchor`.

An anchor is built as the website builds it: the heading's text with links reduced to
their text, lowercased, each run of spaces and punctuation one `-`, none at either end,
and `_` before a leading digit. A heading repeated in a page numbers its anchor `-1`, `-2`
and so on. An anchor no heading has opens the page at its top with a warning.

### History

Showing a page while a pane shows the help buffer, by a link or by `:help`, puts the page
left on the back list. Showing any page empties the forward list. A place is a page and
the cursor's line. `help/back` and `help/forward` move between the two lists. Both lists
start empty once the help buffer has been closed.

## Design decisions

- The page history is on `[` and `]`, and `Ctrl-o`/`Ctrl-i` keep the jump list. Every page
  is shown in the one `[help]` buffer, so a jump into a page left behind reads as absent:
  the jump list moves within the page shown. `[` and `]` cycle the paste ring elsewhere,
  which a read-only buffer has no use for.

- The help buffer wraps at its indent (`wrap-mode` `indent`) whatever the global setting:
  a page holds a paragraph on one line, and a block's lines wrap inside the block.

- `Enter` follows a link, and `g o` does not: `core:paths` and `core:markdown` know nothing of
  the manual's pages, and the help buffer has no file to read a relative link from. The help
  buffer is a Markdown buffer, so with `core:markdown` loaded it gets that plugin's keymap
  too, attached after the `help` keymap and so ahead of it. `core:markdown` binds no
  Normal-mode `Enter`, `[` or `]`.
