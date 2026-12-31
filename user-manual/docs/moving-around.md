# Moving Around

HUME's motions put the common jumps (a word, a character on this line, a matching bracket, the line you were on a minute ago) one or two keystrokes away.

Motions move the cursor and replace the current selection. In Extend mode they grow or shrink it instead; see [Extend mode](selections.md#extend-mode).

## Basic movement

| Key | Movement |
|-----|----------|
| `h` | One character left |
| `l` | One character right |
| `j` | One line down |
| `k` | One line up |
| `w`/`W` | Select next word/WORD |
| `b`/`B` | Select previous word/WORD |
| `x`/`X` | Select the current line, then the next/previous one on each press (see [Whole lines](selections.md#whole-lines)) |

A word breaks at punctuation, so `don't` is three words. A WORD breaks only at whitespace, so `don't` is one WORD. Set `word-chars` (see [Buffer options](reference/settings.md#buffer-options)) to widen what counts as a word: adding `-` makes `foo-bar` one word instead of three.

By default, `w`/`W`/`b`/`B` also cover the whitespace *before* the destination word. When none precedes it (the first word of a line, where a leading run would be indentation, or a word right after punctuation), they cover its *trailing* whitespace instead. So deleting a word never leaves a double space behind.

Use `:set global word-selects-whitespace=after` (or per buffer) to prefer the whitespace *after* the word, or `=off` to select only the bare word. See [Buffer options](reference/settings.md#buffer-options).

<div class="key-demo">
<strong>Cursor on the first character, press <code>w</code></strong><br>
default&nbsp;&nbsp;&nbsp;Lorem<span class="sel">&nbsp;ipsu<span class="head">m</span></span> dolor sit<br>
off&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;Lorem <span class="sel">ipsu<span class="head">m</span></span> dolor sit
</div>

## Character find

Search within the current line for a specific character:

| Key | Movement |
|-----|----------|
| `f` + char | Jump forward to next occurrence of char (inclusive) |
| `F` + char | Jump backward to previous occurrence of char (inclusive) |
| `t` + char | Jump forward to the character before the next occurrence of char (exclusive) |
| `T` + char | Jump backward to the character after the previous occurrence of char (exclusive) |
| `=` | Repeat last find forward |
| `-` | Repeat last find backward |

After `f`, `F`, `t`, or `T`, HUME waits for the target character; `Tab` counts as one. When the character isn't on the line, HUME shows "no match" and the selection stays as it was. `=` and `-` before any find show "no find to repeat".

These keys jump rather than extend. The selection becomes the single character you land on, not a span from where the cursor started:

<div class="key-demo">
<strong>Cursor on the first character, press <code>f</code> <code>i</code></strong><br>
Lorem <span class="head">i</span>psum dolor sit<br>
<br>
<strong>Cursor on the first character, press <code>t</code> <code>i</code></strong><br>
Lorem<span class="head">&nbsp;</span>ipsum dolor sit
</div>

## Jump to a word on screen

`g w` marks the first character of every word on screen and waits for you to type the one your word starts with, uppercase or lowercase as in the text:

- When only one word on screen starts with that character, it becomes the selection at once.
- When several do, each shows a one-character label, a letter or a digit. Type the label of the word you want.

When more than 36 words start with that character, some share a label. Typing a shared label labels those words again, until one is left.

| Key | Movement |
|-----|----------|
| `g w` + label | Select the word you pick |

With the [`word-jump-labels`](reference/settings.md#global-options) option set to `two-letter`, `g w` shows two letters over the start of every word on screen instead. Type the two letters of a word and it becomes the selection. The words nearest the cursor get the first labels, and a word of a single character gets none.

Either way, text a plugin hides from view is never marked. A key that doesn't lead to a word cancels, and so does scrolling that pane with the wheel. The selection then stays as it was. When no word is on screen, HUME shows "no word in view".

The word is selected with the same whitespace `w` would give it, following [`word-selects-whitespace`](reference/settings.md#buffer-options).

In [Extend mode](selections.md#extend-mode) the selection grows to the word instead. With several selections only the primary one moves. To add the word as one more selection, use `g W` (see [Multiple selections](selections.md#multiple-selections)).

## Line movement

The idiomatic line movements live under the `g` prefix:

| Key | Movement |
|-----|----------|
| `g g` | Start of file |
| `g e` | End of file |
| `g h`/`Home` | Start of line |
| `g l`/`End` | End of line |
| `g s` | First non-whitespace character on the line |

## Matching pairs

| Key | Movement |
|-----|----------|
| `#` | Jump to the matching bracket or tag |

From an opening bracket or tag, `#` jumps to the closing one, and back again from the closing side.

::: details Where the cursor needs to be
- **Brackets.** `#` searches a selection that stays on one line, so it still finds `(` `)` `[` `]` `{` `}` when a motion leaves the cursor past one.
- **Tags.** The cursor must be on the tag's markup: its `<`, its `>`, the name, or an attribute.
- **Tags with a grammar.** When a grammar that supports tags parses any part of the buffer, whether the language's grammar or one embedded in it (see [Syntax Highlighting](syntax-highlighting.md)), `#` pairs tags as that grammar parses them, everywhere in the buffer. Tag-like text that no such grammar reads as a tag has no match.
- **Tags without a grammar.** `#` pairs tags by name with a plain-text scan.

A count has no effect. With no bracket or tag to match, `#` shows "no match" and the selection stays as it was.
:::

## Structural navigation

When the language's grammar supports it (see [Syntax Highlighting](syntax-highlighting.md)), these commands jump to the next or previous instance of a structural kind. They select all of it, with the cursor (head) on its first character:

| Key | Command | Selects |
|-----|---------|---------|
| `g f` / `g F` | `goto-next-function` / `goto-prev-function` | The next/previous function |
| `g t` / `g T` | `goto-next-class` / `goto-prev-class` | The next/previous class or type |
| `g a` / `g A` | `goto-next-argument` / `goto-prev-argument` | The next/previous argument |
| `g c` / `g C` | `goto-next-comment` / `goto-prev-comment` | The next/previous comment |
| `g u` / `g U` | `goto-next-test` / `goto-prev-test` | The next/previous unit test |
| `g v` / `g V` | `goto-next-value` / `goto-prev-value` | The next/previous array/tuple/struct value |
| `g x` / `g X` | `goto-next-tag` / `goto-prev-tag` | The next/previous tag pair |

Lowercase jumps forward, uppercase backward, and each kind uses the same letter as its [text object](selections.md#text-objects) key.

- They stop at either end of the buffer instead of wrapping.
- Each one records a jump-list entry, so `Ctrl-o` returns to where you jumped from.
- With nothing to jump to, they show "no match" and the selection stays as it was.
- Without a matching grammar, `g x`/`g X` find tags with a lexical scan. The others say why they can't work: "no syntax tree for this buffer" when the buffer isn't parsed (no grammar for its language, or a file larger than `syntax-highlight-max-bytes`), and "this buffer's grammar defines no such object" when the grammar doesn't describe that kind.

## Jump to a line by number

Type `:` then a line number and press `Enter` to jump there:

| Command | Movement |
|---------|----------|
| `:<n>` | Jump to line `<n>` (e.g. `:42`) |
| `:goto <n>` | Same, full form |

Line numbers are 1-based. A number past the end of the file lands on the last line. The jump is recorded, so `Ctrl-o` brings you back.

## Paragraph movement

| Key | Selects |
|-----|---------|
| `{` | The previous paragraph |
| `}` | The next paragraph |

A paragraph is a block of non-empty lines between empty lines. Both keys select the whole paragraph they land on, plus the gap of empty lines below it, if any. Pressing `{`/`}` past the first/last paragraph shows "no match" and leaves the selection as it was.

The jump is recorded, so `Ctrl-o` brings you back. To select the paragraph without moving, use `m i p` (see [Text objects](selections.md#text-objects)).

## Scrolling

| Key | Effect |
|-----|--------|
| `PageDown` | Scroll one viewport down |
| `PageUp` | Scroll one viewport up |
| `Ctrl-d` | Scroll half a viewport down |
| `Ctrl-u` | Scroll half a viewport up |

## View prefix (`z`)

Press `z` then a second key to reposition the view; the cursor stays put:

| Key | Effect |
|-----|--------|
| `z k` | Scroll cursor to top of screen |
| `z z` | Center view on cursor |
| `z j` | Scroll cursor to bottom of screen |

## Search navigation

| Key | Effect |
|-----|--------|
| `/pattern` | Search forward |
| `?pattern` | Search backward |
| `n` | Next match |
| `N` | Previous match |
| `*` | Select the word under the cursor and search for it as a whole word, ignoring any current selection. Does nothing on whitespace or a blank line |
| `m /` | Turn every search match in the buffer into a selection |
| `Ctrl-/` | Search for the primary selection's text, literally (kitty only). Does nothing when the selection is only a line ending |

A search selects the match it lands on. After `/foo` and `Enter`, `foo` is the selection, so `c` changes it and `d` deletes it at once. `n` and `N` select the next and the previous match the same way. The match previews as you type the pattern, and `Esc` takes you back to where you were.

`m /` uses the current search, or else the last pattern given to `/`, `?`, `*` or `Ctrl-/`. With no search at all it says "no search pattern" and the selections stay as they were. It runs from Normal or Extend mode.

### Regex syntax

`/`, `?`, `s` (sift-within), and `*` all use [Rust regex](https://docs.rs/regex) syntax. Notable points:

- **Smart case.** A pattern with no uppercase letter matches case-insensitively; one uppercase letter anywhere makes it case-sensitive. This looks at the raw pattern text, so an escape like `\W` or `\S` counts as uppercase and makes the search case-sensitive. Override with `(?i)` or `(?-i)`.
- **Anchors.** At `/` and `?`, `^` and `$` match at the start and end of the buffer. At `s` they match at the start and end of each selection; see [Sift within](selections.md#sift-within-s).
- **Other inline flags.** `(?m)` multiline `^`/`$`, `(?s)` dot-matches-newline, `(?x)` extended (whitespace ignored), `(?U)` swap greedy/non-greedy.
- **`.` does not match newlines** unless you add `(?s)`.
- **No backreferences, no lookaround, no possessive quantifiers.** `\c` and `\C` are not case toggles: a pattern containing them is invalid.
- **Invalid patterns** do nothing during live preview: the cursor stays put. Pressing `Enter` on an invalid pattern reports it and leaves your last search as it was. Pressing `Enter` on a pattern that matches nothing shows "no match"; the pattern still becomes the current search.

### Flags

Start a pattern typed at `/`, `?`, or `s` with one or more of these flags followed by `/` to change how it's matched:

| Flag | Effect |
|------|--------|
| `m` | Move (or extend) every selection to its own next match, instead of only the primary. No effect at `s`, which already applies to every selection. |
| `v` | Match the pattern literally: none of its characters are treated as regex syntax. |
| `k` | At `s`, keep the selections that contain a match instead of narrowing them. No effect at `/` and `?`. |
| `!` | At `s`, select what doesn't match: the text between matches, or with `k` the selections that contain none. No effect at `/` and `?`. |

Every prompt accepts every flag, so a pattern works at any of them. See [Sift within](selections.md#sift-within-s) for `k` and `!`.

Flags combine in any order: `mv/.rs` moves every selection to its own next literal `.rs`. `n` and `N` keep repeating with whichever flags were last used, until you search again.

Only a run of `m`, `v`, `k` and `!` followed by `/` is read as flags. A pattern that starts with `/` (a path, say) is plain text: `/usr/bin` searches for `/usr/bin`. To search literally for text that looks like flags, prefix it with `v/`: `v/m/s` searches for `m/s`.

## Search and replace

HUME has no substitute command. Replace with multiple selections instead:

1. Search for the pattern with `/foo` (or `*` on a word to match it).
2. Press `m /` to turn every match in the buffer into a selection.
3. Press `c` and type the replacement once: every selected instance changes together.
4. `Esc` returns you to Normal.

To replace within one region instead of the whole buffer, select the region first (e.g. `x` for a line, or `m i {` for a block), then use `s` (sift-within) with a regex instead of `m /`.

## Jump list

HUME keeps a jump list of the places you jumped from, one list per pane.

| Key | Effect |
|-----|--------|
| `Ctrl-o` | Jump to previous position |
| `Ctrl-i` | Jump to next position |
| `Tab` | Jump to next position (except under the kitty protocol, where `Tab` moves between panes) |

Two things record a jump:

- A command that takes you somewhere else: `g g` and `g e`, `g w` and `g W`, `#`, `{` and `}`, the structural jumps, a search and `n`/`N`, `%`, `:goto`, and a switch to another buffer.
- Any other motion that moves the cursor more than `jump-list-min-lines` lines, 5 by default (see [Global options](reference/settings.md#global-options)).

Scrolling with `PageUp`, `PageDown`, `Ctrl-d` or `Ctrl-u` records nothing, and neither does a command that leaves you where you were.

To get back to the buffer you were last in, use `:buffer #` (`:b#` for short). `:edit #` does the same for a buffer that has a file name.

## The mouse

The mouse works alongside the keys. Set the `mouse` option to `false` to turn it off (see [Global options](reference/settings.md#global-options)).

- A click puts a single cursor where you clicked, and moves focus to the pane you clicked in.
- The wheel scrolls the pane under the pointer, `mouse-scroll-lines` lines at a time.
- With the `mouse-select` option on, dragging from a click extends the selection to the pointer.
- A click on a tab in the tab bar switches to it, and a click on a fold caret in the gutter opens or closes its fold.
- Dragging the divider between two panes resizes them.
