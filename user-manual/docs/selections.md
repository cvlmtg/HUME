# Selections

Every editing command acts on the current selection. There is no cursor without a selection: even a single-character "cursor position" is a one-character selection.

## How selections work

You select first, then act. A motion or a selection command changes what is selected, and you see it on screen before `d`, `c`, `y` or any other editing key touches it.

A selection has two ends: the **anchor** and the **head**. The head is the end that motions move. The anchor stays fixed until you reset the selection. A plain cursor is a selection whose anchor and head sit on the same character.

<div class="key-demo">
<strong>Cursor on the first character, press <code>w</code>: the anchor is on the space, the head on <code>m</code></strong><br>
Lorem<span class="sel">&nbsp;ipsu<span class="head">m</span></span> dolor sit<br>
<br>
<strong>Press <code>Ctrl-e</code>: the same text, with the head on the space and the anchor on <code>m</code></strong><br>
Lorem<span class="sel"><span class="head">&nbsp;</span>ipsum</span> dolor sit<br>
<br>
<strong>Press <code>;</code>: a plain cursor where the head was</strong><br>
Lorem<span class="head">&nbsp;</span>ipsum dolor sit
</div>

Three things follow from this model:

- **A motion replaces the selection.** `w` selects the next word and drops what was selected before. To grow a selection instead, use [Extend mode](#extend-mode).
- **`;` gives a plain cursor back.** It collapses the selection to its head. See [Flipping and collapsing the selection](#flipping-and-collapsing-the-selection).
- **There can be several selections.** Every editing command then acts on all of them at once. See [Multiple selections](#multiple-selections).

## Building a selection

### Whole lines

| Key | Effect |
|-----|--------|
| `x` | Select the current line. On a line that is already selected, select the next line instead |
| `X` | Select the current line. On a line that is already selected, select the line above instead |
| `Ctrl-x` | Grow the selection by one line downward |
| `Ctrl-Shift-x` | Grow the selection by one line upward, or shrink one grown downward (kitty only) |

`x` then `d` deletes a line, `x` then `y` copies it. Each `x` replaces the selection rather than adding to it, so pressing `x` three times leaves only the third line selected. To select three lines, press `x` then `Ctrl-x` twice, or use [Extend mode](#extend-mode).

### Extend mode

Press `e` to enter Extend mode. Every motion then moves only the head while the anchor stays put: moving away grows the selection, and moving back toward where you started shrinks it. Press `e` again or `Esc` to return to Normal. The statusline shows `EXT` while Extend mode is active.

For a one-shot extend without entering Extend mode:

- Under the kitty keyboard protocol, hold `Ctrl` with a motion key (`Ctrl-h`/`Ctrl-j`/`Ctrl-k`/`Ctrl-l`, `Ctrl-w`/`Ctrl-b`, `Ctrl-f`/`Ctrl-t`, `Ctrl-g h`, and so on): that one keypress runs the motion with extend on.
- Keys with their own `Ctrl` binding keep it (`Ctrl-d`, `Ctrl-u`, `Ctrl-o`, `Ctrl-e`), and `Ctrl` with a key that isn't a motion does nothing.
- `Ctrl-x` extends the line selection downward (see [Whole lines](#whole-lines)) on any terminal. Its backward twin `Ctrl-Shift-x` needs kitty, since other terminals can't tell the two apart.

Search has the same one-shot extend: `Ctrl-n` (kitty only) moves the head to the next search match while the anchor stays put, so the selection covers everything from where you started through that match. `Ctrl-Shift-n` extends to the previous match instead.

::: tip Extending to a brand-new search
Extend mode also works with a new `/` or `?` search, not only with `Ctrl-n`/`Ctrl-Shift-n` stepping through an existing one. Press `e`, then search: the anchor stays where you were, and the head jumps to the first match as you type, and again on every `n`/`N` afterward.
:::

In Extend mode, `w`/`b` and `x`/`X` also shrink in whole units: the opposite key shrinks the selection one word or one line at a time. The word or line where you started stays selected whichever way you grow or shrink, and crossing back past it flips the selection's direction instead of cutting it off partway.

<div class="key-demo">
<strong>Word selected with <code>w</code>, then <code>e</code> to enter Extend mode</strong><br>
Lorem<span class="sel">&nbsp;ipsu<span class="head">m</span></span> dolor sit<br>
<br>
<strong>Press <code>w</code></strong><br>
Lorem<span class="sel">&nbsp;ipsum dolo<span class="head">r</span></span> sit<br>
<br>
<strong>Press <code>w</code> again</strong><br>
Lorem<span class="sel">&nbsp;ipsum dolor si<span class="head">t</span></span><br>
<br>
<strong>Press <code>b</code></strong><br>
Lorem<span class="sel">&nbsp;ipsum dolo<span class="head">r</span></span> sit
</div>

The anchor stays on the space after `Lorem` throughout.

### Text objects

Text objects select structured regions in one step. They use the `m` prefix: `m i` for inner content, `m a` for around (including delimiters, or one adjacent whitespace run for words):

| Sequence | Selects |
|----------|---------|
| `m i w` / `m a w` | Inner word / word + one adjacent whitespace run (see `word-selects-whitespace`) |
| `m i W` / `m a W` | Inner WORD / WORD + one adjacent whitespace run (see `word-selects-whitespace`) |
| `m i (` / `m a (` | Inside `()` / including `()` |
| `m i [` / `m a [` | Inside `[]` / including `[]` |
| `m i {` / `m a {` | Inside `{}` / including `{}` |
| `m i <` / `m a <` | Inside `<>` / including `<>` |
| `m i "` / `m a "` | Inside `"…"` / including `"…"` |
| `m i '` / `m a '` | Inside `'…'` / including `'…'` |
| `` m i ` `` / `` m a ` `` | Inside `` `…` `` / including `` `…` `` |
| `m i a` / `m a a` | Argument (trimmed) / argument + separator comma |
| `m i l` / `m a l` | Line content (no newline) / full line (with newline) |
| `m i p` / `m a p` | Paragraph text / the paragraph plus its trailing blank gap |
| `m i f` / `m a f` | Inside a function / the function including its signature, and whatever the language's grammar counts as part of it: Rust attributes are, Python decorators are not |
| `m i t` / `m a t` | Inside a class or type / the class or type including its header |
| `m i c` / `m a c` | Inside a comment / the whole comment block |
| `m i u` / `m a u` | Inside a unit test function's body / the whole unit test, including its attribute or decorator |
| `m i v` / `m a v` | An array, tuple or struct value / the whole entry, a field with its name, plus its separator comma |
| `m i x` / `m a x` | Between a pair of tags / the tags and everything between them |

How `m i` and `m a` differ on a word and on brackets:

<div class="key-demo">
<strong>Cursor mid-word, press <code>m</code> <code>i</code> <code>w</code></strong><br>
Lorem <span class="sel">ipsu<span class="head">m</span></span> dolor<br>
<strong>Press <code>m</code> <code>a</code> <code>w</code></strong><br>
Lorem<span class="sel">&nbsp;ipsu<span class="head">m</span></span> dolor<br>
<br>
<strong>Cursor inside the parens, press <code>m</code> <code>i</code> <code>(</code></strong><br>
call(<span class="sel">one, tw<span class="head">o</span></span>)<br>
<strong>Press <code>m</code> <code>a</code> <code>(</code></strong><br>
call<span class="sel">(one, two<span class="head">)</span></span>
</div>

Closing brackets work as well as opening ones: `m i )` is the same as `m i (`, and likewise for `]`, `}`, and `>`.

The function, class, comment, unit test and value objects (`f`, `t`, `c`, `u`, `v`) need the language's grammar (see [Syntax Highlighting](syntax-highlighting.md)). The argument and tag objects (`a`, `x`) use it when there is one, and work without it.

A text object with nothing to select, such as `m i (` outside any parentheses or `m i p` on an empty line, shows "no match" and leaves the selections as they were. The word and line objects stay silent when they have nothing to select.

::: details Quotes, grammars and fallbacks
- Inside a string the language's grammar recognizes, the quote objects select that string by its own quotes: the whole run of quotes on each side when it opens with several, across lines when it spans them, and whatever it holds between them.
- Elsewhere quotes pair on the cursor's line, and a quote escaped with `\` is part of the text, not one of the pair: `m a '` in `'it\'s'` selects the whole string.
- Wherever the grammar doesn't cover the cursor (a syntax error, a buffer with no grammar at all), `a` and `x` fall back to a lexical scan.
- Without a grammar, `f`/`t`/`c`/`u`/`v` select nothing and show "no syntax tree for this buffer". With a grammar that doesn't describe the kind, they show "this buffer's grammar defines no such object".
- Where the grammar covers it, a nested list, tuple, or struct literal passed as a call argument is one argument as a whole; use `m i v` / `m a v` for its members.
- `m i x` selects the content without its surrounding whitespace. With the cursor on a tag itself, it selects the content of the enclosing pair.
:::

Under the `g` prefix, each of `f`/`t`/`a`/`c`/`u`/`v`/`x` also jumps to the next or previous instance of its kind (lowercase forward, uppercase backward, e.g. `g f`/`g F`). See [Moving Around](moving-around.md#structural-navigation).

Two shortcuts select the word under the cursor directly:

| Key | Effect |
|-----|--------|
| `m m` | Word under the cursor, same as `m a w` by default (see below) |
| `M M` | WORD under the cursor, same as `m a W` |

By default `m m` takes one adjacent whitespace run, by the same rule as `w`/`b`. Set `word-selects-whitespace` to `off` to get `m i w` instead (see [Buffer options](reference/settings.md#buffer-options)).

`m i i` selects the text you most recently typed before leaving Insert mode, however you entered it (`i`, `a`, `o`, `O`, `A`, `I`, `c`), so you can act on what you wrote. It follows the inserted text through later edits, and stops working once that text is deleted or the buffer's text is replaced. There is no `m a i`.

## Select all

| Key | Effect |
|-----|--------|
| `%` | Select entire buffer |
| `m /` | Turn every search match in the buffer into a selection. See [Moving Around](moving-around.md#search-navigation) |

## Multiple selections

HUME can hold several selections at once. Editing commands act on all of them, each independently: `c` changes every one to what you type, `d` deletes them all, `i` and `a` type at each.

The everyday ways to get several, and to get back to one:

- **Every match in the buffer:** search with `/`, or press `*` on a word, then `m /`.
- **Every match inside a region:** select the region (`x` for a line, `m i p` for a paragraph, `%` for the buffer), then press `s` and type a pattern. See [Sift within](#sift-within-s).
- **One per line:** select several lines, then `S`.
- **A column of cursors:** `C` adds a copy of each selection on the line below. Press it again, or give it a count, for more lines.
- **Words you pick:** `g W` marks the first character of every word on screen. Type the one a word starts with, then its label when several words start with it, to add that word as a selection. The [`word-jump-labels`](reference/settings.md#global-options) option lets you pick by a two-letter label instead.
- **Back to one:** `,` keeps the primary selection and drops the others.

<div class="key-demo">
<strong>Line selected with <code>x</code></strong><br>
<span class="sel">alpha, beta, gamm<span class="head">a</span></span><br>
<br>
<strong>Press <code>s</code>, type <code>\w+</code>, press <code>Enter</code>: one selection per word</strong><br>
<span class="sel">alph<span class="head">a</span></span>, <span class="sel">bet<span class="head">a</span></span>, <span class="sel">gamm<span class="head">a</span></span>
</div>

| Action | Key | Effect |
|--------|-----|--------|
| Sift within selection | `s` | Enter a regex pattern; each selection is narrowed to its sub-matches. Start it with `!/` to split at the matches instead, `k/` to keep the selections holding a match, `k!/` to keep the others |
| Split on newlines | `S` | Split multi-line selections into one selection per line |
| Copy to next line | `C` | Add a copy of each selection on the line below, at the same columns. No text is copied |
| Add a word | `g W` + label | Add the word you pick, by its label or its first character, as a selection, and make it the primary. See [Jump to a word on screen](moving-around.md#jump-to-a-word-on-screen) |
| Trim whitespace | `_` | Shrink each selection so it starts and ends on non-whitespace; the text is unchanged. A selection of only whitespace is dropped. When every selection is only whitespace, each becomes a cursor instead |
| Keep primary | `,` | Remove all selections except the primary |
| Remove primary | `Ctrl-,` | Remove the primary selection, promote next (kitty only) |
| Cycle primary forward | `)` | Make the next selection the primary |
| Cycle primary backward | `(` | Make the previous selection the primary |

Each copy `C` adds sits one selection-height below the last: a one-line selection copies to the next line, a three-line selection three lines further down. A count (`3C`) adds that many copies at once, stopping where the buffer ends. Pressing `C` repeatedly stacks cursors line by line for column editing. HUME has no rectangular (block) selection.

### The primary selection

One of the selections is always the **primary**. With a single selection, it is that one.

- The view scrolls to keep the primary on screen, and a theme can color it apart from the others and tint its line.
- The statusline shows which one it is and how many there are: `⌶ 2/5` for the second of five selections.
- `(` and `)` make the previous or the next selection the primary, so you can look at each in turn.
- `,` keeps only the primary, and `Ctrl-,` (kitty only) removes it and keeps the rest. Together with `(` and `)`, they drop the selections you don't want before an edit.
- Where one selection has to decide for all, the primary does: `&` aligns to its line, `G G` comments or uncomments as its lines need, and `Ctrl-/` searches for its text.

### Sift within (`s`)

Press `s` to enter Sift mode, type a regex pattern and press `Enter`. Each selection is narrowed to the parts matching the pattern, one new selection per match. This splits a line into tokens, for example:

1. Select a line (`x`)
2. Press `s` and type `\w+` to select each word individually
3. Press `d` to delete all words at once

The pattern sees each selection's text on its own, without a line break the selection ends on: the same text `c` would change.

- `^` and `$` match at the start and end of the selection, not of the line or the buffer. On `## Title` selected with `x`, `^#+` selects `##` and `Title$` selects `Title`.
- Add `(?m)` to make `^` and `$` also match at the start and end of each line inside the selection.
- `\b` treats the selection's edges as the edges of the text.
- A selection covering only an empty line has nothing to sift.

Start the pattern with one of these to do something else with the matches:

| Start | Effect |
|-------|--------|
| `!/` | Split each selection at its matches: the text between them is selected and the matches are left out. A selection without a match stays whole |
| `k/` | Keep the selections that contain a match, as they are, and drop the others |
| `k!/` | Keep the selections that contain no match, and drop the others |

For example, select a line with `x`, then `s` `!/,\s*` selects each item of a comma-separated list. After `%` and `S`, which select every line, `s` `k/\S` keeps the ones that aren't blank.

They combine with the `v` flag of [search](moving-around.md#flags), in any order: `kv/.rs` keeps the selections that contain a literal `.rs`.

Narrowing and splitting need at least one selection wider than a single character. On bare single-character cursors, `Enter` reports it and changes nothing. `k/` and `k!/` test single-character selections too.

While the pattern doesn't parse, as when it ends in `\` or has an unclosed `(`, the preview keeps what the pattern before it selected. Pressing `Enter` on an invalid pattern, or on a pattern that would leave no selection, reports it and leaves the selections as they were.

See [Regex syntax](moving-around.md#regex-syntax) for the pattern flavor and case-sensitivity rules.

## Flipping and collapsing the selection

| Key | Effect |
|-----|--------|
| `;` | Collapse selection to head and exit Extend mode |
| `Ctrl-;` | Collapse selection to anchor and exit Extend mode (kitty only) |
| `Ctrl-e` | Swap anchor and head of each selection (Normal and Extend mode, any terminal) |

Flip a selection to grow it from its other end: after `Ctrl-e` the head is where the anchor was, so in [Extend mode](#extend-mode) the next motion moves that end. Collapse it when you want a plain cursor again, at the head with `;` or at the anchor with `Ctrl-;`.

## Undoing a selection change

| Key | Effect |
|-----|--------|
| `m u` | Go back to the selections you last built, then to earlier ones |
| `m U` | Go forward again through the selections `m u` stepped back over |

`m u` brings back selections you built and then lost to a later change: a set of lines, several cursors, a text object, a drag. It restores every selection, not just the primary one.

- **Selection commands**, such as `x`, `%`, `C`, `g W`, `,`, `s`, `*` or a text object, save the selections they leave.
- **Extending**, in Extend mode or with a `Ctrl` key, updates the selections it started from. A run of extensions is saved once, and so is a mouse drag.
- **Moving around** saves nothing: a motion such as `j`, `w` or `f`, a jump with `g w`, a search with `/`, `?` or `n`, a click, scrolling or the jump list.

After you move away, the first `m u` returns to the selections you last saved, and each further one steps back. A count steps back that many (`3 m u`). Saving new selections after stepping back drops the ones `m U` would have returned to.

::: details Edits, panes and read-only buffers
An edit keeps two sets of selections in the undo history:

- The selections you made it with.
- The selections it left, such as the text a paste or `r` wrote, or the text you typed in Insert mode.

`i` and `a` keep the selection you pressed them on. Once you edit, `m u` goes back through these, newest edit first, so after `d` then `u`, `m u` selects what you deleted again, even if you have collapsed the selection since. Selections you built but did not edit with are dropped at your next edit. A single cursor is never a step.

Each pane keeps its own selections for each buffer and offers only the edits it made. Edits from another pane move them along with the text.

In a read-only buffer, `m u` goes back only as far as your last edit, as `u` cannot run there.
:::
