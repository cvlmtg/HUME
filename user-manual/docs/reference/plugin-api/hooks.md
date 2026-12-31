# Hooks & Timers

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Hooks

| Call | Effect |
|------|--------|
| `register-hook!` | `(register-hook! name proc)`{.sig} Register `proc` for lifecycle event `name`; raises for a lambda that can't take the event's arguments |

Each hook calls its handlers with the arguments listed here:

| Hook | Arguments | Fires when |
|------|-----------|------------|
| `on-buffer-open` | `(buffer)` | A buffer is opened |
| `on-buffer-close` | `(buffer)` | A buffer has closed. It is not live by then, so reading it raises |
| `on-before-buffer-save` | `(buffer)` or `(buffer done)` | A buffer is about to be written to its file. A handler that takes `done` finishes when it calls `(done)`, so it can wait for a later answer. See [Before a save](../../writing-plugins/hooks.md#before-a-save) |
| `on-buffer-save` | `(buffer)` | A buffer has been written to its file |
| `on-buffer-enter` | `(pane)` | The focused buffer changes |
| `on-focus-gained` | `()` | The terminal regains focus |
| `on-trust-changed` | `()` | The user trusts a folder with `:trust`, or stops trusting one with `:untrust`. Either covers the folders below it too |
| `on-mode-changed` | `(old new)` | The editor mode changes. Both are mode symbols (`'normal`, `'insert`, `'extend`, `'command`, `'search`, `'sift`); compare with `eq?` |
| `on-language-set` | `(buffer lang)` | A buffer's language is detected or changed. `lang` is the language name, or `""` when the buffer has none |
| `on-diagnostics-changed` | `(buffer)` | A buffer's LSP diagnostics change. Pull details with `buffer-diagnostics` |
| `on-lsp-attach` | `(buffer server)` | A language server is ready for a buffer, once per server on that buffer. `server` is the server value, the same one each time for one running server |
| `on-inlay-hints-refresh` | `(buffer server)` | A language server asks for fresh inlay hints, once per buffer it gives hints to. `server` is the asking server's value |
| `on-lsp-detach` | `(buffer server)` | A language server stops serving a buffer that stays open: the server was stopped or restarted, or a change to the server list or to the buffer's language left it out |
| `on-lsp-notification` | `(server method params)` | A language server sends a notification HUME doesn't handle itself. The arguments are the sending server, the method name, and `params` as a JSON handle |
| `on-viewport-changed` | `(pane range headers)` | The lines a pane shows change, the lines its scope headers show included. `range` is the value `pane-viewport-range` returns; `headers` lists the lines the pane's scope headers show |
| `on-trigger-char` | `(pane char source)` | A registered trigger character is typed. `char` is a Scheme char, like `#\.`, and `source` the string `set-hook-triggers!` registered it under |
| `on-completion-accept` | `(pane item)` | A completion entry is accepted. `item` is that entry, as a [JSON handle](../lsp-api.md#json-handles) |
| `on-paste` | `(pane pasted previous)` | Text is about to be pasted into a buffer, by `p`, `P`, `[`, `]`, the terminal or `paste-text!`. Called for each selection with `pasted`, the text it is about to get, and `previous`, the text the paste replaces there, or `#f` when it replaces none. Return the text to paste instead, or `#f`. See [Rewriting a paste](../../writing-plugins/hooks.md#rewriting-a-paste) |
| `on-option-changed` | `(key value)` | A global setting is changed (`:set global`, `set-option!`, `:theme`). `key` is a string, `value` the option's new value as `get-option` returns it |
| `on-text-changed` | `(buffer changes)` | A buffer's text changes. `changes` lists what changed since the previous `on-text-changed`, as hunks shaped like those `diff-lines` returns, or is `#f` when HUME can't say. See [Text and undo changes](../../writing-plugins/hooks.md#text-and-undo-changes) |
| `on-undo-history-changed` | `(buffer)` | A buffer's undo history changes: an edit is recorded, an undo, redo or jump moves to another revision, or a write changes which revision is saved. Pull the tree with `buffer-undo-tree` |
| `on-syntax-changed` | `(buffer)` | A buffer's syntax tree is parsed or reparsed, or the buffer loses its tree |

A `buffer` argument is a buffer value and a `pane` argument a pane value (see [Buffer and pane values](../plugin-api.md#buffer-and-pane-values)), except `on-before-buffer-save`'s `buffer`, which is one or the other:

- `on-buffer-enter`, `on-viewport-changed`, `on-trigger-char` and `on-completion-accept` get the pane the event happened in.
- `on-paste` gets the pane the text is pasted into.
- `on-before-buffer-save` gets the pane the save was asked from, as a pane value, while that pane still shows the buffer, and the buffer value otherwise.
- Every other hook is about a buffer, whatever pane shows it, and gets its buffer value. To act through a pane from such a hook, pick the pane with `(buffer-panes buffer)`.

More on three of them:

- `on-lsp-notification`: HUME handles `window/logMessage`, `window/showMessage`, `$/progress`, and `publishDiagnostics` itself. To handle only some methods, use [`register-lsp-notification-hook!`](../lsp-api.md#requests).
- `on-viewport-changed`: `range` is 0-based and end-exclusive. `headers` holds one range of the same shape per header row, top row first, or `'()` when there are none.
- `on-syntax-changed`: after a parse or reparse, `syntax-captures` answers from the new tree. A buffer loses its tree when its language is cleared or it grows past `syntax-highlight-max-bytes`, and `syntax-captures` then returns an empty list.

[Hooks](../../writing-plugins/hooks.md) shows handlers at work: before a save, on opening and closing buffers, on text and undo changes, and rewriting a paste.

## Timers

| Call | Effect |
|------|--------|
| `after!` | `(after! ms thunk)`{.sig} Call `thunk` with no args once `ms` milliseconds pass. Returns a timer for `cancel-timer!`, an opaque value you compare with `equal?` |
| `cancel-timer!` | `(cancel-timer! timer)`{.sig} Cancel a timer `after!` made: its thunk never runs, even when already due. A no-op once the thunk has run or after an earlier cancel. Raises for anything but a timer, a job included |
| `debounce` | `(debounce ms proc)`{.sig} Wrap `proc` so each call reschedules it `ms` out, cancelling any call still pending from an earlier invocation |
| `debounce-by` | `(debounce-by ms proc [#:key proc])`{.sig} Same, but calls are grouped by the value `#:key` returns for their arguments: a call cancels only a pending call of its own group. `#:key` defaults to the first argument, so calls that pass a buffer value first are grouped by buffer. To group by buffer when a call may pass a pane value, give `#:key (lambda (pane . _) (pane-buffer pane))` |
