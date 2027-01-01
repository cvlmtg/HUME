# core:lsp — Request-driven features

Each section covers one feature file: what it asks the server, how it decodes the answer,
and what it does with it. The flags every request passes to `lsp-request!` are collected
in [Request flags](#request-flags) at the end. The diagnostics commands and inlay hints
are in `decorations.md`.

## Goto and references

`goto.scm` serves the four goto commands (definition, declaration, type definition,
implementation) and `lsp/references` through one response handler. Each asks every server
offering the feature, and their locations merge into one list in which rows naming the
same path, line and column appear once (`lsp-locations->merged-places`):

1. A server's error is reported; the others' locations still count.
2. No location at all logs "No definition found" (or "No references found").
3. A single location jumps to it, so two servers agreeing on a definition still jump.
4. Several locations open the [locations drawer](architecture.md#locations-drawer-locationsscm).

A location HUME cannot jump to is left out, and one warning says how many were. That is a
location whose URI is not a file, such as `jdt://`, or whose line is past the end of the
file's open buffer. When nothing else is left, the warning is the whole report. What the
drawer's refresh does with such a location is under
[Locations drawer](architecture.md#locations-drawer-locationsscm).

`lsp/references` always opens the drawer, even for one result, because "where is this
used" expects a list. Its request adds `context.includeDeclaration`.

Every jump lands on `(focused-pane)`, so it goes where the user is when the response
arrives. Goto and the drawer's rows jump through `lsp/jump-to!`, which warns when
`goto-location!` answers `#f` because the line has gone from its file.

## Symbols

`symbols.scm` serves `lsp/document-symbols` and `lsp/workspace-symbols`. Both list their
rows as `name  kind  detail` and hand the accepted row's buffer and location to the
[Picker keymap](../../stdlib/README.md#picker-keymap)'s placement, which shows the buffer
and moves to the location. A location that is `#f`, a document symbol's range past the end
of the buffer, warns instead.

A row's payload is an `lsp/symbol-row`: its jump target, and the char lengths of its name
and kind. The pickers' `#:render`, `lsp/render-symbol-rows`, reads those lengths to give
the kind the `type` scope and the detail the `comment` scope, rather than splitting the
label on its separators, which a name or detail may contain. It leaves the text as it is,
so `#:truncate 'tail` still cuts a long row.

`lsp/document-symbols` asks every server offering `documentSymbolProvider` and shows one
`picker-show!` over every server's answers. No symbol at all logs "No symbols found". The
two answer shapes differ in where a row's detail and jump target come from:

- A `DocumentSymbol[]` answer is walked pre-order. A symbol's detail is its parent's name
  and its jump target is its `selectionRange`.
- A `SymbolInformation[]` answer jumps to its `location`'s range and uses `containerName`
  as the detail.

Every row's target is the pane and the range as a pair. `lsp-range->char-range` turns the
pair into the place to jump to, in the server's position encoding, only for the row that
is accepted.

`lsp/workspace-symbols` opens an empty `picker-show-live!`. Each query, once the debounce
window passes, sends `workspace/symbol` to every server offering the feature with one
`#:supersede` key, so a newer query replaces one still in flight. An empty query clears the
rows.

Every answer replaces the rows with every server's symbols, and an error or an answer with
nothing in it replaces them with none, so the picker stops refreshing whatever the outcome.
An answer that arrives after the user typed on is dropped, since its token is for the
earlier query.

The detail is the symbol's `path:line:col`, the path relative to the working directory when
inside it. A row's target is the symbol's `lsp-locations->places` entry: its `'buffer`, or
its `'path` opened when no buffer has the file, and its `'location`. A symbol HUME cannot
jump to is left out:

- one whose `location` has no `range`, since the client does not advertise
  `workspaceSymbol/resolve`;
- one in a `jdt://` file or on a line past the end of an open file.

## Hover

The response's `contents` is decoded to text: a bare string as is, an array of
`MarkedString`s joined with blank lines, a `{language, value}` `MarkedString` re-fenced as
a code block so the popup's markdown injection can highlight it, and a
`MarkupContent`'s `value` as is. The text is shown as markdown unless the contents is a
`MarkupContent` with `kind: "plaintext"`.

The popup floats near the cursor while all of its wrapped text fits there and docks at
the bottom otherwise (`popup-show!`'s `#:anchor 'fit`). Each `lsp/hover` closes the
previous hover popup before sending its request. An empty response logs "No hover info".

## Signature help

Typing a trigger character the server advertises, or `)`, reaches the plugin through
`on-trigger-char`. `)` closes the popup. Any other trigger character runs a request
debounced by 150 ms, which first checks that the pane is still live, since the pane may
have closed or changed buffer during the debounce window. A null response, an empty
signature list or an error closes the popup.

The server's `activeSignature` and `activeParameter` are clamped into range. A parameter
label is either a string or a `[start, end)` offset pair into the signature's label. The
offsets count code units in the server's negotiated encoding, so the host slices them
(`lsp-label-offsets->text`). The popup has no styling API, so the active parameter is
marked with `⟨…⟩` on a second line. A response with no `activeParameter` shows the label
alone.

## Completion

The plugin registers a completion source, `"lsp"`, and the editor drives it. The source
is a buffer-target source with `#:priority 10` and `#:resolve #t`. Its token is the
identifier before the cursor, and `#:resolve` licenses `completionItem/resolve` on accept
because its items come from the buffer's attached server. The editor calls it:

- on `Ctrl-Space`;
- on a trigger character of a server attached to the buffer, registered at attach (see
  [Trigger characters](architecture.md#other-helpers));
- again after each keystroke while the last answer was incomplete;
- again when part of the identifier it was asked about is erased.

The source answers with an empty list when no server of the buffer offers completion.
Otherwise it asks every server that does with `lsp-request-all!` under one `#:supersede`
key, so a newer request replaces an older one still in flight. Every non-null response
goes to `completion-emit!` as one entry, so the servers' items merge into one menu. A
server's error is reported; the others' items still show.

The rest happens in the editor. Each item's own edit range, or the list's default
`itemDefaults.editRange`, says where its token starts, and the item is filtered against
the text from there to the cursor. Snippet stripping happens as items enter the store.
Accepting an item applies its main edit, its `additionalTextEdits` and
`completionItem/resolve` together, so the plugin has no accept handler.

## Code actions

`lsp/code-actions` asks every server offering code actions, captures the pane and
`(buffer-generation pane)`, and threads both through the menu selection and any
`codeAction/resolve` round trip without re-reading focus, since each round trip is
asynchronous. The menu lists every server's actions in server order; when more than one
server offered some, each title ends with its server's name. A chosen action's resolve
and command go back to the server that offered it.

The `context.diagnostics` a server receives echoes the raw wire `Diagnostic` objects that
server published in the primary selection's range. They are the `'raw` field of the
diagnostics store entries with that `'server`, read with the request's range.
`triggerKind` is `1`. Actions with a truthy `"disabled"` field are dropped from the menu.

Running a chosen action applies its `edit`, then runs its `command`:

- The edit is applied with `#:expect-generation`, so an edit computed against text that
  has since changed fails instead of applying to the wrong text.
- A bare legacy `Command` (a string `command` and no `edit`) is passed to
  `workspace/executeCommand` as the whole action object.
- An action with neither is resolved once through `codeAction/resolve` when the server
  advertises `resolveProvider` (the editor sends no resolve request to a server that does
  not). If the resolved action is still empty it logs "Code action has no edit or
  command". Resolving at most once means a server that keeps returning an empty action
  cannot loop.

## Formatting

`lsp/format-source` and `:format-source` run the same function, which picks ranges from
the selections and hands them to `lsp/format-document`'s implementation.

`lsp/format-document` takes a `done`, which may be `#f`, and optional ranges. With no
ranges it formats the whole document. It calls `done` once the edits are applied or the
attempt has failed (no server, a server error, stale text), and it works on a buffer no
pane shows. Format-on-save is not wired by default; the user manual's "Format on save"
section has the recipe.

For a buffer no server can format, which includes a buffer with no file, the commands log
why and format nothing. `lsp/format-document` stays silent about it, since it runs from
save hooks.

- **Whole buffer**: goes to the first running server with the `format` feature and a
  `documentFormattingProvider`; when there is none, the error says why.
- **Ranges**: go to the first server with a `documentRangeFormattingProvider`, every range
  of one command to that same server, so the edits joined below all come from one server.
  No such server logs a message and formats nothing.

### Selection classification

| Selection set | Result |
|---|---|
| All selections linewise | Formats those ranges. Touching selections coalesce into one range, and disjoint ones stay separate, since an LSP range is one contiguous span |
| None linewise | Formats the whole buffer |
| A mix | Logs "mixed whole-line and partial selections" and formats nothing |

### Range requests

Several disjoint ranges go out as one `textDocument/rangesFormatting` request (LSP 3.18)
when the range-formatting server advertises `rangesSupport`, with no cap on their number.

Otherwise each range is its own `textDocument/rangeFormatting` request. More ranges than
the `format-max-ranges` config value log a message and format nothing, the same refusal a
mixed selection gets. The cap keeps a stray select-all-matches with hundreds of cursors
from bursting hundreds of requests at the server, and refusing beats narrowing to one
selection without a word.

The per-range requests go out as one `stdlib/lsp-batch`, which calls back once every range
has answered, with the answers in request order whatever order they landed in. When any
answer is an error, the first in request order is reported and nothing is applied;
otherwise all edits are applied together. Either way `done` runs once, at most one error
line is logged and no partial format is applied.

## Rename

A buffer with no server that supports renaming gets a "not supported" message before any
prompt opens. Otherwise `lsp/rename` prompts with the symbol under the cursor prefilled,
captures the buffer's generation when the name is accepted, and sends
`textDocument/rename`. The request names the `rename-symbol` feature, so it goes to
whichever server supports it when the name is accepted.

A null response logs "Nothing to rename". Otherwise the workspace edit is applied with
`#:expect-generation`.

## Request flags

| Request | Routed by | `#:require-focus` | `#:allow-stale` | `#:supersede` |
|---|---|---|---|---|
| `lsp/hover` | `'hover` | yes | yes | |
| `lsp/goto-*` (four), every server | `'goto-definition` and siblings | | | |
| `lsp/references`, every server | `'goto-reference` | yes | | |
| Signature help | `'signature-help` | yes | | |
| `lsp/document-symbols`, every server | `'document-symbols` | yes | | |
| `lsp/workspace-symbols`, every server | `'workspace-symbols` | | yes | one key |
| Code actions (menu request), every server | `'code-action` | yes | | |
| `codeAction/resolve`, `workspace/executeCommand` | `#:to` the server that offered the action | | yes | |
| Completion, every server | `'completion` | | | one key |
| Whole-buffer formatting | `'format` and `documentFormattingProvider` | | yes | |
| Range formatting (both shapes) | `#:to` the first range-formatting server | | yes | |
| Rename | `'rename-symbol` | | yes | |
| Inlay hints, every server | `'inlay-hints` | | | one key |
| Locations drawer refresh | the drawer's own feature | | yes | one key |

"Routed by" is what picks the server among a buffer's servers when the request is sent; see
[Choosing a server](architecture.md#response-conventions). A row marked "every server"
uses `lsp-request-all!`.

- **`#:require-focus`** drops the callback unless the invoking pane is still the focused
  pane and still shows the same buffer when the response arrives. It fits requests whose
  result is a popup or menu anchored to that pane.
- **`#:allow-stale`** runs the callback even if the buffer has changed since the request
  was sent. It fits requests whose result is checked another way: edits carry
  `#:expect-generation`, and the locations refresh re-requests at the tracked position.
- **`#:supersede`** cancels the pending request under the same key for the same buffer.
  Each key comes from `lsp-supersede-key`, minted once at the plugin's top level, so no
  other caller can cancel these requests. Inlay hints are the exception. For them the
  plugin mints a `stdlib/lsp-batch-key`, and core:stdlib mints one `lsp-supersede-key` per
  range of a round under it.

The goto commands use neither `#:require-focus` nor `#:allow-stale`, so a navigation the
user asked for completes even if they looked elsewhere while waiting.
