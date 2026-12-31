# Diagnostics & Decorations

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

Any plugin can populate these, though LSP diagnostics and inlay hints are the heaviest users. The LSP-only calls are on the [Language Server API](../lsp-api.md) page.

Every setter takes a `source`, a string your plugin chooses, such as its name. It identifies the plugin's decorations of that kind on the buffer. A call replaces everything the source set there before, so pass every entry each time, and `'()` to remove them all. An entry's `'scope` is a theme scope name, a string.

| Call | Effect |
|------|--------|
| `buffer-diagnostics` | `(buffer-diagnostics buffer [#:severity floor] [#:range range])`{.sig} The buffer's first 1000 diagnostics by position, at or above `floor`, a severity symbol (default: the `lsp-diagnostics-min-severity` option). `range`, a hashmap of `'start-char` and `'end-char`, restricts them to that char range. See [Diagnostic entries](#diagnostic-entries) |
| `buffer-diagnostic-counts` | `(buffer-diagnostic-counts buffer [#:severity floor])`{.sig} A hashmap of `'error`, `'warning`, `'info` and `'hint` to the buffer's count of each; a severity below `floor` (default: `lsp-diagnostics-min-severity`) counts 0 |
| `diagnostic-glyph` | `(diagnostic-glyph severity)`{.sig} The mark the status line shows for a severity symbol: `"✘"` for `'error`, `"⚠"` for `'warning`, `"ℹ"` for `'info`, `"·"` for `'hint`. Raises on any other symbol |
| `set-inlay-hints!` | `(set-inlay-hints! buffer source hints)`{.sig} Replace `source`'s inlay hints for the buffer. `hints`: a list of hashmaps of `'char-offset`, `'text` and `'side`, which is `'before` or `'after`. An offset inside a character puts a `'before` hint before the whole character and an `'after` hint after it |
| `register-sign-source!` | `(register-sign-source! buffer source priority)`{.sig} Reserve a gutter sign slot for `source` on the buffer. The buffer's slots are ordered by `priority`, an integer, higher first, with ties broken by source name |
| `unregister-sign-source!` | `(unregister-sign-source! buffer source)`{.sig} Give back `source`'s gutter sign slot on the buffer and remove its signs there; the sources after it move up a slot. Does nothing for a source not registered on the buffer |
| `set-signs!` | `(set-signs! buffer source signs)`{.sig} Replace `source`'s gutter signs for the buffer. `signs`: a list of hashmaps of `'line`, `'text` and `'scope`; add `'end-line` to put the sign on every line from `'line` up to, not including, `'end-line`. `source` must already be registered with `register-sign-source!`. See [Decoration entries](#decoration-entries) |
| `set-virtual-lines!` | `(set-virtual-lines! buffer source lines)`{.sig} Replace `source`'s virtual (ghost) lines for the buffer. `lines`: a list of hashmaps with `'line` and `'text` required, and optional `'side` (`'before` or `'after`, default `'after`), `'scope` and `'segments` (see [Decoration entries](#decoration-entries)). A line break in `'text` raises |
| `set-eol-text!` | `(set-eol-text! buffer source lines [#:hide-on-insert-line bool])`{.sig} Replace `source`'s end-of-line text for the buffer. `lines`: a list of hashmaps of `'line`, `'text` and `'scope`. When two entries name the same line, the first one in the list wins it. With `#:hide-on-insert-line #t` (default `#f`), the text hides on the cursor's line while you type in Insert mode |
| `set-extra-highlights!` | `(set-extra-highlights! buffer source spans)`{.sig} Replace `source`'s extra syntax highlights for the buffer. `spans`: a list of hashmaps of `'start-char`, `'end-char` and `'scope`. An edge inside a character widens the span to the whole character. Raises for an empty or reversed span, or a span past the end of the buffer |
| `set-line-backgrounds!` | `(set-line-backgrounds! buffer source entries)`{.sig} Replace `source`'s full-line background tints for the buffer. `entries`: a list of hashmaps of `'line` and `'scope`; add `'end-line` to tint every line from `'line` up to, not including, `'end-line`. When two entries cover the same line, the first one in the list wins it |
| `set-conceals!` | `(set-conceals! buffer source entries [#:overlaps 'drop])`{.sig} Replace `source`'s conceals for the buffer. A conceal draws part of a line as something else. `entries`: a list of hashmaps of `'start-char` and `'end-char`, the ranges to hide. See [Conceals](#conceals) |

## Diagnostic entries

A `buffer-diagnostics` `range` raises if it ends before it starts or past the end of the buffer. It may also be the `"range"` of `lsp-primary-range-params`, which raises once the buffer has changed since it was taken.

Each `buffer-diagnostics` entry is a hashmap with:

- `'start-char` and `'end-char`: a diagnostic past the last character of the buffer starts on that character;
- `'start-line`, and `'end-line`, one past the last line the diagnostic touches;
- `'grapheme-col`: the 0-based column, counted in characters as you see them;
- `'severity` (`'error`, `'warning`, `'info`, or `'hint`) and `'severity-rank`, a number from `0` for an error to `3` for a hint;
- `'message`, a string, and `'code` and `'source`, each a string, or `#f` when the diagnostic has none;
- `'raw`, a JSON handle onto the diagnostic as the server sent it, and `'server`, the server that published it.

[Hooks](../../writing-plugins/hooks.md) shows `buffer-diagnostics` and the hook that feeds it.

## Decoration entries

A `set-virtual-lines!` `'segments` is a list of hashmaps of `'start-char-col`, `'end-char-col` and `'scope`, char-column ranges in `'text`. An edge inside a character widens the segment to the whole character, and two segments sharing a character raise.

Once the session holds the most distinct scope names it can (65 280), a decoration whose `'scope` is new to the session raises, and the error says which entry.

A sign source's gutter slot is reserved the first time it registers for a buffer, before it places any sign, so the gutter's width stays stable as signs come and go. The slot stays reserved across `:e!` until the buffer closes or `unregister-sign-source!` gives it back, and re-registering the same `source` for the same buffer only replaces its priority.

When two `set-signs!` entries cover the same line, the first one in the list wins it. `set-signs!` raises for a `source` that is not registered, for a line past the buffer's last, and for a control character in `'text`.

Line backgrounds have no priority: same-line entries from different sources break ties by source name.

Signs, virtual lines, end-of-line text and line backgrounds stay on their line while you edit it, and move with it when lines are added or removed above. They go away when their line is deleted, or joined onto the line above or below. On a join, only the decorations of the line whose end survives stay, on the joined line.

## Conceals

Each `set-conceals!` entry is a hashmap of `'start-char` and `'end-char`, a range to hide, with optional keys:

- `'text`, drawn in its place;
- `'scope`, coloring that text (it needs `'text`);
- `'reveal`, a hashmap of `'start-line` and `'end-line`, end-exclusive: further lines that show this entry's source too.

A selection touching the entry's line or any of its `'reveal` lines shows the source instead of the conceal. An empty range needs `'text` and draws it before that char, hiding nothing. An edge inside a character widens the range to the whole character.

The call raises for an entry:

- out of range, ending before it starts, crossing a line break, or covering a line's break;
- with an empty `'text`, or a `'text` with a line break or other control character;
- with an empty range at the very end of the text;
- overlapping an earlier entry of the same `source`.

With `#:overlaps 'drop` (default `'error`), an entry overlapping an earlier one is left out instead, so the earlier entry in `entries` wins. Entries overlap when:

- two hidden ranges share a character;
- an empty range lies strictly inside a hidden one;
- two empty ranges sit at one position.

Conceals from different sources are taken in source-name order, and a conceal overlapping one already taken on its line is left out.

A conceal's hidden range follows the text it covers, and text typed at either edge lands outside it. It goes away when that text is deleted or an edit leaves it across a line break. A conceal that draws text in an empty range stays before the character it was drawn before, and stays even when that character is deleted.
