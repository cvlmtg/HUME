# core:lsp — Diagnostics and inlay hints

This file covers `diagnostics.scm` and `inlay.scm`, which requests inlay hints.

`diagnostics.scm` sends no request. It reads the diagnostics store through
`buffer-diagnostics`, which returns a buffer's first 1000 entries by position, and turns
them into navigation, a drawer, an end-of-line (EOL) summary and gutter signs.

Past 1000 diagnostics at the `lsp-diagnostics-min-severity` floor, all four stop at the
1000th while underlines go on. The read that cuts them notes it at trace level, which
`:messages` shows when `messages-min-severity` is `trace`.

## Diagnostics navigation

`g n` and `g p` (`lsp/goto-next-diagnostic`, `lsp/goto-prev-diagnostic`) jump to the first
diagnostic starting strictly after the cursor, or the last starting strictly before it,
and wrap around when none qualifies. A cursor inside a diagnostic therefore moves past it.
The jump also pops the target's full message in a scrollable popup: `Ctrl-u` and `Ctrl-d`
scroll it and any other key closes it.

`lsp/diag-jump-to!` passes `goto-location!` the diagnostic's own buffer as the target (the
pane value the command ran in, or the buffer value a drawer refresh was given), with its
`'start-char` as the `'char-offset`, and `(focused-pane)` as the invocation pane. The
drawer stays open across a buffer switch, so a row picked there must jump into the buffer
it was listed for, not whichever buffer is focused, and the pane that opened the drawer may
show a different buffer by then.

The `g n`/`g p` popup also opens on `(focused-pane)`: the jump has already navigated there,
so that is the pane showing the target.

## Diagnostics drawer

`:diagnostics` lists the buffer's diagnostics in a drawer, one row per diagnostic: a
severity glyph in the scope named after its severity (`error`, for example), `line:col`,
the diagnostic's `source` (the server's own name when it sets none) and the message's
first line. Selecting a row jumps the same way navigation does, without the popup, since
the row already showed the message.

Unlike a one-shot picker, the drawer's rows track the buffer's diagnostics as they change,
and this plugin owns refreshing them.

- **State.** The drawer-tracking state is either "no drawer open" (`#f`) or one record: the
  buffer and the drawer's token. A single value makes "closed" structural instead of an
  invariant over separate variables. A refresh reads the buffer's diagnostics again rather
  than keeping the ones shown. The refresh path compares the buffer, not the opening pane,
  because the `on-diagnostics-changed` hook hands over a buffer value.
- **Token.** The token is passed to every later call (update, close, read selection).
  The drawer ignores any call whose token does not name the open drawer (closed,
  replaced, or never this plugin's), so a stale drawer is never touched. A drawer closed
  by `Esc` or replaced is noticed the next time the plugin visits it. An update that
  reports the drawer gone leaves tracking cleared.
- **Selection survives a refresh.** The new list is never empty here, because an empty
  list closes the drawer first. The selected row moves to the diagnostic with the same
  message and severity nearest in line to the previous selection. The position is left out
  of the match because the edit that fixes a diagnostic can shift lines, and on equal
  distance the first wins. With no match the selection keeps the previous index, clamped
  into the new list, which lands on the next diagnostic when the selected one was fixed.

## Refresh path

These hooks keep every decoration current. The first two fetch the diagnostics once and use
the result for both the decorations and the drawer:

| Hook | Effect |
|---|---|
| `on-diagnostics-changed` | Refreshes the EOL summary, signs and drawer for that buffer |
| `on-option-changed` for `lsp-diagnostics-min-severity` or `lsp-diagnostics-on-insert-line` | Refreshes every buffer. The store applies a new floor only when it is read, so without this each buffer would keep the previous cut until its next diagnostics change |
| `on-buffer-close` for a buffer still open | Clears the EOL summary, gives back the sign slot with its signs, and closes the drawer listing the buffer. Such a close comes from a language change that took the buffer out of the plugin's `#:languages`; no later hook about the buffer would reach the plugin to clear them |

## Grouping and severity

- **Severity.** Each diagnostic carries a `'severity-rank` field, authored once in Rust
  (`0` for error up to `3` for hint). The worst diagnostic is the one with the lowest
  rank, which `lsp/more-severe?` compares.
- **EOL grouping.** `lsp/eol-entries` walks the diagnostics once, relying on the store
  returning them start-ascending so same-line entries are contiguous, and keeps each line's
  first diagnostic, count and worst.
- **Sign lines.** One sign entry per diagnostic, spanning its lines with `'end-line`, in
  order of severity: `set-signs!` gives a line two entries share to the first, so the
  most severe diagnostic on a line wins it. The entries are bucketed by rank, each bucket
  in position order, so no comparison sort runs.
- **Scopes.** A rank's scope names are built from the first diagnostic of that rank and
  kept, so a publish builds no scope string per diagnostic.

## End-of-line summary

One entry per line that has diagnostics, set through `set-eol-text!` under source
`"lsp-diagnostics"`. The text is the message's first line from the leftmost diagnostic on
the line, prefixed with `[n]` when the line has `n > 1` diagnostics. The color comes from
the most severe one. The two choices are independent: the most severe diagnostic is not
always the leftmost. `lsp/first-line` splits once at the first newline, which the drawer
rows also use.

- **Scope.** `<severity>.inline` (for example `error.inline`), a HUME-specific scope. It
  is separate from `diagnostic.<severity>`, which themes use for the text squiggle (the
  bundled `sand` theme underlines it) and which virtual text past the end of the line must
  not inherit. Putting the severity name first lets a theme color all four from one
  `error`/`warning`/`info`/`hint` entry through the usual dot-notation fallback.
- **Insert line.** The plugin passes the negation of `lsp-diagnostics-on-insert-line` as
  `#:hide-on-insert-line`, and the render side drops flagged entries on the primary
  cursor's line while its pane is in Insert mode. The underline is owned by Rust and
  reads the option directly.

## Gutter signs

Signs are set with `set-signs!` under the same source, glyph `●`. Every refresh
registers the source for the buffer with `register-sign-source!` at priority `10`. A
diagnostic spanning several lines gets a sign on each line from its `'start-line` up to,
not including, its `'end-line`.

The sign's scope is the bare severity name (`error`, `warning`, `info`, `hint`) rather
than the summary's `.inline` form, because the gutter glyph is a separate render surface
and must not inherit the text squiggle's underline. This plugin is the only place a
diagnostic becomes a gutter mark.

## Inlay hints

Hints are requested for the lines every pane on the buffer shows. Each buffer starts with
the `inlay-hints` config value (default off), and `:toggle-inlay-hints` flips the current
buffer. Only toggled buffers are recorded, keyed by buffer, so a buffer open before the
plugin activated needs no setup. `on-buffer-close` drops the record, and clears the hints
of a buffer that stays open (see [Refresh path](#refresh-path)).

| Trigger | Pane carried | Handling |
|---|---|---|
| `on-viewport-changed` | Live pane | Refreshes |
| `on-lsp-attach` | Buffer only | Refreshes, so a buffer shown while its server was starting gets hints once the server runs |
| `on-inlay-hints-refresh` | Buffer only | Refreshes. A server sends `workspace/inlayHint/refresh` when its analysis changes hints that no edit or scroll would reveal, such as once it finishes indexing |
| `on-lsp-detach` | Buffer only | Refreshes, or clears the hints of a buffer no pane shows |
| `on-text-changed` | Buffer only | Refreshes. It covers undo, redo and edits that do not scroll, so a hint dropped with its anchor character returns when the edit is undone |

Every trigger hands the refresh the pane or buffer value it received. A trigger for a
buffer whose hints are off, or that no pane shows, schedules nothing. Showing the buffer
later changes a viewport, which refreshes it.

Refreshes are debounced by 200 ms per buffer (keyed, not global), so a server's refresh
reaching two buffers cannot have the second buffer's call cancel the first's pending
refresh. When the debounce fires, the refresh:

1. Resolves a pane again with `lsp/resolve-pane`, since the pane that asked may have
   switched buffer or closed in the meantime and another pane showing the buffer serves
   instead. `lsp/resolve-pane` is `(car (buffer-panes buffer))`, or `#f` when no pane shows
   the buffer or the buffer has closed, so it never raises. `buffer-panes` lists every
   pane showing the buffer and gives the given pane no preference. Its order is the
   focused pane first, then the rest of the active tab, then the other tabs in order, each
   tab's focused pane first.
2. Sends nothing when the buffer's hints are off or no pane shows the buffer.
3. Otherwise takes the `'ranges` of `buffer-viewport-ranges`, so two panes showing the
   same lines send one request and two panes far apart send one each, never the lines
   between them. Its `'headers` are left out: a scope header row draws no inlay hint.
4. Sends one request per range, a round, each asking every server of the buffer that
   offers inlay hints. The round is one `stdlib/lsp-batch` under the plugin's batch key,
   so it replaces the buffer's previous round: that round's unanswered requests are
   cancelled, a slow server is never left with a queue of stale requests, and an answer
   to the earlier round is never used.

The hints are set once every request of the round has answered, as one set, since
`set-inlay-hints!` replaces the plugin's hints for the whole buffer. A range's hints are
those on its own lines: a server may answer with hints outside the range it was asked
for, and keeping them would set a hint twice where two ranges meet.

On the response:

- A hint's `paddingLeft` and `paddingRight` become one space on that side, since a
  terminal can only pad by a whole cell. A label that starts with `:` gets no left space,
  so the colon attaches to the code before it, as in a written type annotation (`offset:
  number`, not `offset : number`).
- A hint whose wire position lands at or past the end of the text (the text changed
  between request and response) is dropped.
- The hints shown are those of every server that answered. A null answer contributes
  none, so the hints left from an earlier, larger answer go.
- A response arriving after the buffer's hints were turned off is dropped.
- A request no server could take clears the buffer's hints.
- When every server failed for one of the round's ranges (an error, a timeout, a stop),
  the existing hints stay and each error is reported. A failure says nothing about what
  the buffer has, where a null answer says there are none.

Toggling a buffer off clears this plugin's hint source for it, and toggling it on
refreshes it. Other buffers are untouched. A detach refreshes the buffer, so the other
servers' hints stay; the hints of a buffer no pane shows return when it is shown again. The
hint store is per source, so another plugin's hints are unaffected.
