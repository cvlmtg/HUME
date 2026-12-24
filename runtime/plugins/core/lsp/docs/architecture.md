# core:lsp — Architecture

## File layout

`plugin.scm` includes one file per feature area and binds the default keys.
Installing servers is `core:lsp-install`'s job.

| File | Owns | Doc |
|---|---|---|
| `plugin.scm` | Includes, default key bindings | [Default keys](#default-keys) |
| `manifest.scm` | Lazy-activation triggers | [README](../README.md#usage) |
| `lib/helpers.scm` | Capability guards, error reporting, multi-server answers, trigger characters, drawer refresh | this file |
| `lib/locations.scm` | Locations drawer and its refresh session | this file |
| `lib/status.scm` | `:lsp-status`, `:lsp-stop`, `:lsp-restart` | this file |
| `lib/diagnostics.scm` | Diagnostics navigation and drawer, EOL summary, gutter signs | `decorations.md` |
| `lib/inlay.scm` | Inlay hints | `decorations.md` |
| `lib/goto.scm` | Goto family, references | `features.md` |
| `lib/symbols.scm` | Document and workspace symbol pickers | `features.md` |
| `lib/hover.scm` | Hover | `features.md` |
| `lib/sighelp.scm` | Signature help | `features.md` |
| `lib/completion.scm` | Completion | `features.md` |
| `lib/actions.scm` | Code actions | `features.md` |
| `lib/format.scm` | Formatting | `features.md` |
| `lib/rename.scm` | Rename | `features.md` |

## Default keys

`plugin.scm` binds every key in Normal mode.

- **`g`**: requests that name a destination (the four `lsp/goto-*` commands and diagnostic
  navigation), beside HUME's native line gotos and structural navigation.
- **`z`**, the view prefix: requests that answer with a panel rather than a jump
  (references, code actions and the two symbol pickers), the same shape `core:pickers`'
  finders use.
- **`G R`**: rename. `G` is a prefix for edit commands that sit near `g` without being
  gotos.
- **`K`**: hover, the conventional keyword-lookup key, used often enough that a prefix
  would cost a keystroke.

None of these collide with a binding in HUME's default keymap, and the `z` keys beside
them belong to `core:pickers`. Every binding is a two-key sequence or a fresh top-level
key, since a single-key bind over an existing prefix hides the whole subtree under it (see
[`core:vim-keybind`'s README](../../vim-keybind/README.md)). A user's own binding of any of
these keys beats this plugin's, even though the plugin binds them when it activates, after
`init.scm`.

## Request pattern

The request-driven files send a request, transform the response, and call a UI or store
builtin. Goto, references, symbols, completion, code actions, inlay hints and the locations
refresh ask every qualifying server with `lsp-request-all!`, whose callback gets one
`'server`/`'err`/`'result` hashmap per server, in attachment order. Hover, signature help,
rename, formatting and the code-action follow-ups send `lsp-request!` to one server.
`diagnostics.scm` sends no request: it reads the diagnostics store through
`buffer-diagnostics`.

```
lsp-request-all! ─┬─▶ transform response ──▶ UI builtin (popup-show!/menu-show!/goto-location!/picker-show!)
lsp-request!   ───┘                      └─▶ store builtin (set-inlay-hints!/completion-emit!/…)
```

## Response conventions

- **JSON `null`** is the symbol `null`; see the index's
  [Pitfalls](../../README.md#pitfalls-worth-knowing-before-you-hit-them).
- **Errors** go through `lsp/report-error!`, which takes a request's `err` hashmap and logs
  one line: at `'info` for `'unavailable` (no server could take the request, which is a fact
  about the setup) and `'stopped` (the server stopped or crashed first, which is reported on
  its own), at `'error` for every other kind.
- **Choosing a server.** A request for a standard method (`textDocument/hover`, …) is tied
  to that method's feature, and `#:feature` names the feature of a method the editor does
  not know. A server qualifies when it runs, is attached to the buffer, its list entry
  admits the feature and its capabilities advertise it. `lsp-request!` sends to the first
  qualifying server, `lsp-request-all!` to every one.
  - When none qualifies, the callback's `err` says why ("hover is not supported by
    rust-analyzer", "… still starting").
  - A request triggered without the user asking (completion, signature help, inlay hints)
    passes `#:unavailable 'empty` and gets an empty answer instead of that error. So does
    a code action's `codeAction/resolve`, so that a server without `resolveProvider` ends
    in the same "no edit or command" message as an empty resolved action.
  - `#:to` sends to one server chosen earlier. A code action's resolve and execute
    requests go `#:to` the `'server` of the `lsp-request-all!` entry the action came from.
    Range formatting picks its server with `lsp-route` and sends every range `#:to` it.
- **Capability fields.** `lsp/cap-field` and `lsp/cap-flag?` read a field off one
  server's `(lsp-capability server #:feature f)` (or `#:method m`), which is `#f`, the
  bare `#t` or an options object (for example a range-formatting provider's
  `rangesSupport`). `lsp/cap-field` returns its caller's default on every kind of miss;
  `lsp/cap-flag?` takes no default and is true only when the field is `#t`. The feature or
  method names the capability, so no plugin spells a `ServerCapabilities` key.

## Shared helpers (`lib/helpers.scm`)

### Multi-server answers

These read an `lsp-request-all!` answer.

| Helper | Does |
|---|---|
| `lsp/answered` | Keeps the entries that are neither an error nor null, in server order |
| `lsp/answers` | The results of those entries |
| `lsp/answer-items` | Concatenates every server's array answer into one list |
| `lsp/report-answer-errors!` | Reports each entry's error through `lsp/report-error!`, so one failing server never hides the others' answers |
| `lsp/on-answers` | Builds a callback that reports the request's error, or each server's error before handing the answer on, so no caller reports one level and forgets the other |
| `lsp/none-answered?` | True when the answer has entries and every one is an error. It tells a failure apart from an empty answer, so a caller can keep what it already shows |

### Other helpers

- **Guards.** Every command the user runs checks its route first. Most start with
  `lsp/with-servers`, which calls its body with the servers `lsp-route` says a request of
  a feature or method would reach. Otherwise it reports the route's `'unavailable` error
  through `lsp/report-error!`, so the message names the server that is starting, crashed
  or lacks the feature. Formatting makes the same check inside `lsp/format-document!`,
  which reads the ranges only once it passes. A buffer with no file has no server, so it
  reports "no LSP server attached to this buffer". Completion, signature help and inlay
  hints have no guard: they stay silent through `#:unavailable 'empty`.
- **Trigger characters.** `lsp/setup-trigger-chars!` registers an `on-lsp-attach` handler
  for a feature. For every server that attaches, it takes the `triggerCharacters` the
  server advertises for the feature's capability, adds the feature's own extra
  characters, and registers the set for that buffer's attachment to the server.
  - The editor ignores the set when the server's list entry excludes the feature or the
    server does not advertise it.
  - The set goes when the buffer detaches, or when a list change fires `on-lsp-attach`
    again.
  - A feature with a handler (signature help) registers through
    `set-attachment-hook-triggers!` and also gets an `on-trigger-char` dispatcher that
    filters on its source name.
  - A feature without one (completion) registers through
    `set-attachment-completion-triggers!`, and the editor invokes the source directly
    with no hook round trip.
- **Drawer refresh.** `lsp/refresh-drawer-list!` swaps an open drawer's rows in place and
  moves its selection to the row its `pick-row` gives for the old `(item . index)`
  selection, or returns `#f` when that drawer has closed or another replaced it.
  The diagnostics drawer and the locations drawer both refresh through it.
- **Position formatting.** `lsp/format-position` renders a 0-based line and column as
  1-based `line:col`, so a position reads the same in every drawer.
- **Payload rows.** `lsp/payload-rows` pairs each item with its display text, the
  `(display . payload)` rows `drawer-show-list!` and `menu-show!` take, so `on-select`
  gets the item itself.

## Locations drawer (`locations.scm`)

Goto and references open a drawer of locations when a response holds more than one
(references always). `lsp/response-locations` normalizes a non-null response to a list: an
array gives its elements, and a single `Location` gives a one-element list.
The wire shape (`{uri, range}` versus `{targetUri, targetRange}`) is decoded by the
`lsp-locations->places` and `lsp-locations->merged-places` builtins, shared with
`goto-location!`, so this plugin never reads a location's wire fields.

- **Rows.** `lsp/place-display` renders `path:line:col` with the path run through
  `path->display`, relative to the working directory when inside it. A location in a
  buffer that is not open carries the server's raw wire character offset instead of a
  grapheme column, because counting graphemes would mean reading a file that may never be
  opened. `lsp/place-row` is the drawer row: the same text, as one `markup.italic` span
  over the whole row when the place's `'buffer` is `#f`, because its column is the wire
  character. The span takes `ui.menu.selected` on the selected row, since a theme's
  `markup.italic` color can match that row's background. `lsp/place-display` stays plain
  text for the workspace-symbols picker.
- **Where it opens.** The drawer opens on `(focused-pane)`, not the request's invocation
  pane. The goto requests carry no `#:require-focus`, so a slow response still completes
  after the user looked elsewhere, and the drawer appears where the user is.
- **Session.** One session exists at a time, since the drawer is one slot. It holds the
  drawer token, the request's `track-position!` token, the request pane, method
  and params shape, the "nothing found" message, a sequence counter, whether the rows are
  stale, and, keyed by buffer, each listed buffer's line count and the lines its rows
  sit on. The position is recorded before the request is sent and passed with `#:tracked`,
  so the editor forgets it once the callback has run unless the drawer opened and called
  `keep-tracked-position!`.
- **Refresh.** The rows hold the server's positions, which edits make wrong. An
  `on-text-changed` hook in a listed buffer marks the rows stale when:
  - the line count differs from the stored one (which also catches a new reference typed
    below every row),
  - a hunk covers a row's line,
  - a hunk that adds or removes lines starts at or above a row's line, or
  - the hook carries no hunks.

  While the rows are stale, every change in a listed buffer counts, since the stored lines
  belong to an older text than the one the hunks start from. Each change that counts calls
  a 300 ms debounced refresh. It repeats the request at `tracked-position-params` with
  `#:allow-stale #t` under the drawer's one `#:supersede` key, and its answer decides the
  rest:
  - Locations: the rows are swapped, the selected index is clamped into the new list, the
    fresh counts and lines are stored and the stale mark is cleared.
  - No location HUME can jump to: the drawer closes with the skipped-locations warning or
    the original request's "nothing found" message.
  - An error, or every server failed: the rows stay, still stale, so the next edit asks
    again.

  A closed or replaced drawer ends the session.
- **Stale callbacks.** The row callback and each refresh response match the session by its
  drawer token, so the `#f` an outgoing drawer receives when another list replaces it ends
  only its own session. Each refresh also carries a sequence number, and a response for an
  older one is ignored.

## Status commands (`status.scm`)

The three status commands (see the [README](../README.md#commands)) wrap Rust builtins and
keep no Scheme-side state beyond the argument default: every server on the focused buffer.
