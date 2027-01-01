# Buffers, Panes & Selections

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

Buffer values, pane values, and what a `buffer` and a `pane` parameter take are explained under [Buffer and pane values](../plugin-api.md#buffer-and-pane-values).

A command body receives the pane it was invoked through as its leading parameter (see [Commands](../../writing-plugins/commands.md)). To pick a specific pane of a buffer shown in several, list them with `(buffer-panes buffer)`.

A debounced or async continuation can fire after focus has moved, so capture the pane it acts on up front. When `pane` was captured before the request went out, check `(equal? pane (focused-pane))` before acting on a response.

A value naming a closed buffer raises for almost every call:

- every call that takes a `pane`;
- every call that writes to a buffer;
- the reads of its bookkeeping: `buffer-path`, `buffer-text`, `buffer-generation`, `buffer-undo-tree`, `get-buffer-option`, the decoration setters, `apply-text-edits!`, `lsp-request!`, and the like.

Only `pane-buffer`, `buffer-live?`, `pane-live?`, `buffer-diagnostic-counts`, and `buffer-diagnostics` answer for a closed buffer. The last two answer with zero counts and an empty list, the same as for a buffer with no diagnostics, so check `buffer-live?` first to tell the two apart.

[Reading selections](../../writing-plugins/text.md#reading-selections) and [Reading buffer text](../../writing-plugins/text.md#reading-buffer-text) show these calls with examples.

## Panes and buffers

| Call | Effect |
|------|--------|
| `focused-pane` | `(focused-pane [#:in-scope #t])`{.sig} The pane focused right now: a live read, for code with no pane of its own, such as a response callback or a timer. With `#:in-scope #t`, `#f` when the calling plugin was declared with `#:languages` and the focused buffer is of another language |
| `buffers` | `(buffers)`{.sig} A list of every open buffer the calling plugin works in (all of them unless it was declared with `#:languages`), as buffer values, in the order they were opened |
| `panes` | `(panes)`{.sig} A list of every open pane on a buffer the calling plugin works in (all of them unless it was declared with `#:languages`), including panes in other tabs |
| `buffer-panes` | `(buffer-panes buffer [#:active-tab bool])`{.sig} Every pane showing `buffer`: the focused pane first if it shows that buffer, then the rest of the active tab, then the other tabs in tab order, each tab's focused pane first. `(car (buffer-panes buffer))` is the default pick when you need *some* pane on the buffer. With `#:active-tab #t`, only the active tab's panes |
| `pane-buffer` | `(pane-buffer pane)`{.sig} The buffer value of the buffer `pane` was made on. Two panes on one buffer give equal buffer values, so use it to compare buffers and to key a hashmap of per-buffer plugin state. A buffer value is returned as it is, so your own procedures can take either, as a `buffer` parameter does |
| `buffer-live?` | `(buffer-live? buffer)`{.sig} `#t` if `buffer` is still open, `#f` otherwise; never raises. A timer, debounce, or async callback whose captured value may have closed should check this before calling anything that raises on a closed buffer |
| `pane-live?` | `(pane-live? pane)`{.sig} `#t` if `pane` still exists and still shows the buffer it was made on, `#f` otherwise; never raises for a closed pane or buffer. Use it like `buffer-live?`, in a callback that goes on to call something that takes a `pane` |
| `trust-ask!` | `(trust-ask! buffer)`{.sig} Tell the user that the git repository `buffer`'s file is in is not trusted, and that `:trust` changes it, as HUME does before starting a language server. The user is told once per repository until HUME restarts. Does nothing outside a repository, or once the user has run `:trust` or `:untrust` for it. `on-trust-changed` runs when they do |
| `pane?`<br>`buffer?` | `(pane? v)`{.sig} `(buffer? v)`{.sig} `#t` if `v` is a pane value, or a buffer value |

## Buffer name, path and state

| Call | Effect |
|------|--------|
| `buffer-name` | `(buffer-name buffer)`{.sig} The display name: a view buffer's label (such as `[messages]`), else the filename, else the scratch buffer's name (`"*scratch*"`, `"*scratch-2*"`, …) |
| `buffer-path` | `(buffer-path buffer)`{.sig} The buffer's absolute path, or `#f` for an unsaved buffer |
| `buffer-display-path` | `(buffer-display-path buffer [#:relative dir])`{.sig} A path for display (absolute, home directory as `~`), or `#f` for an unsaved buffer. With `#:relative dir`, relative to `dir` when the file is inside it, such as `#:relative (cwd)` for the working directory. For printing only, never for file access |
| `buffer-dirty?` | `(buffer-dirty? buffer)`{.sig} `#t` if the buffer has unsaved edits |
| `buffer-read-only?` | `(buffer-read-only? buffer)`{.sig} `#t` for a read-only view (`[messages]`, `[plugin-status]`, `[lsp-status]`, `[trusted-folders]`, or a buffer `read-only-buffer!` fills) and for a buffer whose `read-only` option is on. A buffer where a `\|` is running is busy, not read-only |

## Buffer text

| Call | Effect |
|------|--------|
| `buffer-text` | `(buffer-text buffer [#:range range])`{.sig} The buffer's live content as a string, unsaved edits included. It always ends with a line break, and its line endings are always `\n`, whatever the file uses. For `range`, see [Buffer text](#buffer-text) |
| `buffer-lines` | `(buffer-lines buffer [#:range range])`{.sig} The content as a list of lines, each with its ending stripped. For `range`, see [Buffer text](#buffer-text) |
| `buffer-line-count` | `(buffer-line-count buffer)`{.sig} The number of lines `buffer-lines` returns, without building the list |
| `buffer-char-count` | `(buffer-char-count buffer)`{.sig} The length in characters, the final line break included: the largest offset `char-offset->line` accepts |
| `char-offset->line` | `(char-offset->line buffer idx)`{.sig} The line containing char offset `idx`; the offset at the end of the text is on the last line. Raises when `idx` is past the end of the text |
| `line->char-offset` | `(line->char-offset buffer line)`{.sig} The char offset where line `line` starts; raises when `line` is at or past the line count |
| `buffer-search` | `(buffer-search buffer re)`{.sig} A hashmap of `'start-char` and `'end-char` for the first match in the buffer of `re`, a pattern compiled with [`regex`](editing.md#text-strings), or `#f` when nothing matches. Moves no selection and leaves the current search as it was, unlike `(call! "search-forward" pane pattern)` |
| `word-search-pattern` | `(word-search-pattern buffer word)`{.sig} The pattern `*` would search for on `word` in this buffer: `word` taken literally, between word boundaries, ready for `regex` or the `/` prompt. Raises for an empty `word` |

The `range` of `buffer-text` and `buffer-lines` is end-exclusive, and a bad range raises instead of being clamped:

- `buffer-text` takes a hashmap of `'start-char` and `'end-char` and returns only those characters, line breaks inside it included. A range missing either end, ending past the buffer, or ending before it starts raises.
- `buffer-lines` takes a hashmap of `'start-line` and `'end-line`, the shape `pane-viewport-range` returns. A range missing either end, ending past the last line, or starting after it ends raises.

## Selections

| Call | Effect |
|------|--------|
| `pane-selections` | `(pane-selections pane)`{.sig} A list of opaque selections in `pane`, one per selection, sorted by start; read each with the `selection-*` calls below. Anchor and head each sit at the start of a character, and start..end (exclusive) is what the selection covers |
| `selection-anchor`<br>`selection-head` | `(selection-anchor sel)`{.sig} `(selection-head sel)`{.sig} The char offset where a `pane-selections` selection is anchored, and the offset of its head, the cursor |
| `selection-start-char`<br>`selection-end-char` | `(selection-start-char sel)`{.sig} `(selection-end-char sel)`{.sig} The first char offset `sel` covers, and the one past the last |
| `selection-primary?` | `(selection-primary? sel)`{.sig} `#t` if `sel` is the primary selection |
| `pane-cursor-line` | `(pane-cursor-line pane)`{.sig} The line of the primary cursor in `pane`; never the empty line after the final line break |
| `symbol-under-cursor` | `(symbol-under-cursor pane)`{.sig} The identifier under the primary cursor in `pane`, as a string; `#f` when the cursor is not on a word character |
| `pane-selections-linewise?` | `(pane-selections-linewise? pane)`{.sig} `#t` if every selection in `pane` covers whole lines, cursors on empty lines aside |
| `pane-selections-charwise?` | `(pane-selections-charwise? pane)`{.sig} `#t` if no selection in `pane` covers whole lines, cursors on empty lines aside |

A cursor on an empty line counts for neither `pane-selections-linewise?` nor `pane-selections-charwise?`, so the other selections decide the answer. When every selection is such a cursor, `pane-selections-linewise?` is `#f` and `pane-selections-charwise?` is `#t`.

## Viewport and folds

| Call | Effect |
|------|--------|
| `pane-viewport-range` | `(pane-viewport-range pane)`{.sig} A hashmap of `'start-line` and `'end-line`, end-exclusive: the lines `pane` shows. It runs from the line on the pane's top row, the lines under its scope headers included, to the last line with a row on screen, a line cut off at the bottom edge included |
| `buffer-viewport-ranges` | `(buffer-viewport-ranges buffer)`{.sig} The lines every pane showing `buffer` shows, as a hashmap of `'ranges` and `'headers`. See [Viewport and folds](#viewport-and-folds) |
| `fold-start?` | `(fold-start? pane line)`{.sig} `#t` if a fold starts on line `line` in `pane`: a closed fold, or a region its language can fold, where the fold column draws its caret. `#f` in a language with no folds. Raises when `line` is at or past the line count |

`buffer-viewport-ranges` returns two lists, both `'()` when no pane shows the buffer:

- `'ranges` is a list of `pane-viewport-range` values sorted by first line, with the ranges that overlap or touch joined into one. Two panes showing the same lines give one range, two panes far apart give two, and the lines between them are in neither.
- `'headers` lists the lines the panes' scope headers show that no range already holds, as a list of the same shape, sorted and joined the same way. Scope headers draw conceals and highlights but no inlay text, virtual line or line background.

## Opening and showing buffers

| Call | Effect |
|------|--------|
| `open-buffer!` | `(open-buffer! path)`{.sig} Open `path`, returning its buffer value |
| `find-buffer` | `(find-buffer path)`{.sig} The buffer value of `path` when it is open, or `#f`. Finds the buffer `open-buffer!` would return, through symbolic links and for a file not saved yet, and opens nothing |
| `read-only-buffer!` | `(read-only-buffer! name text)`{.sig} Put `text` in a read-only buffer named `[name]`, and return its buffer value. No pane shows it until you pass it to `switch-to-buffer!` or `split-pane!`. A second call with the same `name` replaces its text. Raises for an empty `name` and for a name one of HUME's own views uses |
| `close-buffer!` | `(close-buffer! buffer [#:discard-unsaved bool])`{.sig} Close a buffer. Raises when it has unsaved changes, unless `#:discard-unsaved` is `#t` (default `#f`). Also raises while a `\|` runs in it: stop that first with `(call! "cancel-pipe" pane)`, which returns whether one was running |
| `switch-to-buffer!` | `(switch-to-buffer! pane target)`{.sig} Redirect `pane` to the buffer `target` names, a buffer or pane value, and return the pane value now showing it; `pane` still names the buffer the pane left |
| `split-pane!` | `(split-pane! pane target [#:vertical bool])`{.sig} Split `pane` with a new pane on the buffer `target` names, a buffer or pane value. The new pane goes below `pane`, or beside it with `#:vertical #t`, as with `:split` and `:vsplit`. Focuses the new pane and returns its pane value. When `pane` is too small to split, changes nothing and returns `#f`. `pane` must be the focused pane |
| `open-tab!` | `(open-tab! target)`{.sig} Open a new tab after the current one, with one pane on the buffer `target` names (a buffer or pane value), switch to it, and return that pane's value |
| `focus-pane!` | `(focus-pane! pane)`{.sig} Focus `pane`, switching to its tab when it is in another one |

- `read-only-buffer!` raises for the names `messages`, `plugin-status`, `lsp-status` and `trusted-folders`, which HUME's own commands use. When a second call replaces a buffer's text, every pane that showed it starts again at its first line.
- The pane `split-pane!` or `open-tab!` makes has shown no other buffer, so `:q` on a read-only buffer there closes the pane, or the tab.

## Text versions and undo history

| Call | Effect |
|------|--------|
| `buffer-generation` | `(buffer-generation buffer)`{.sig} An opaque value naming the buffer's current text. A value taken before a change and a value taken after it compare unequal with `equal?`. Pass it to `#:expect-generation` or `buffer-changes-since` |
| `buffer-undo-tree` | `(buffer-undo-tree buffer)`{.sig} The buffer's undo history, as a list with one hashmap of `'id`, `'parent`, `'age-secs`, `'current?` and `'saved?` per revision, in `'id` order, so a parent comes before its children. See [Text versions and undo history](#text-versions-and-undo-history) |

In each `buffer-undo-tree` entry:

- `'parent` is `#f` for the root.
- `'age-secs` is whole seconds since the revision was made.
- `'current?` marks the revision the buffer is on, and `'saved?` the one last saved.
