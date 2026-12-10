# Hooks

A plugin reacts to editor events by registering a hook handler with `register-hook!`. Call it at the top level or inside a plugin body, not from a command body:

```scheme
(register-hook! 'on-buffer-save
  (lambda (pane)
    (log! 'info (string-append "saved " (buffer-name pane)))))
```

`register-hook!` raises for a lambda that can't take its hook's arguments.

Every `pane` below is the same opaque value as a command's leading parameter (see [Defining commands](commands.md#defining-commands)): pass it straight to any editor function that takes one. Which pane it names depends on the hook:

- `on-buffer-enter`, `on-viewport-change`, `on-trigger-char` and `on-completion-accept`: the pane the event happened in.
- `on-paste`: the pane the text is pasted into.
- `on-before-buffer-save`: the pane the save was asked from (see below).
- Every other hook is about a buffer with no pane of its own, and its value carries no particular pane.

| Hook | Fires when | Lambda args |
|------|------------|-------------|
| `on-buffer-open` | A buffer is opened | `(pane)` |
| `on-buffer-close` | A buffer is about to close | `(pane)` |
| `on-before-buffer-save` | A buffer is about to be written to its file | `(pane)` or `(pane done)` |
| `on-buffer-save` | A buffer has been written to its file | `(pane)` |
| `on-buffer-enter` | The focused buffer changes | `(pane)` |
| `on-focus-gained` | The terminal regains focus | `()` |
| `on-mode-change` | The editor mode changes | `(old new)`: mode symbols (`'normal`, `'insert`, `'extend`, `'command`, `'search`, `'sift`); compare with `eq?` |
| `on-language-set` | A buffer's language is detected or changed | `(pane lang)`: `lang` is the language name, or `""` when the buffer has none |
| `on-diagnostics-changed` | A buffer's LSP diagnostics change | `(pane)`: pull details with `diagnostics-for-buffer` |
| `on-lsp-attach` | A language server is ready for a buffer, once per server on that buffer | `(pane server)`: `server` is the server value, the same one each time for one running server |
| `on-inlay-hints-refresh` | A language server asks for fresh inlay hints, once per buffer it gives hints to | `(pane server)`: `server` is the asking server's value |
| `on-lsp-detach` | A language server stops serving a buffer that stays open: it was stopped or restarted, or the server list or the buffer's language changed so it doesn't include it | `(pane server)` |
| `on-lsp-notification` | A language server sends a notification HUME doesn't handle itself | `(server method params)`: the sending server, the method name, and `params` as a JSON handle |
| `on-viewport-change` | The lines a pane shows change, the lines its scope headers show included | `(pane range headers)`: `range` is the value `viewport-range` returns; `headers` lists the lines the pane's scope headers show |
| `on-trigger-char` | A registered trigger character is typed | `(pane char source)`: `char` is a Scheme char, like `#\.` |
| `on-completion-accept` | A completion entry is accepted | `(pane item)` |
| `on-paste` | Text is about to be pasted into a buffer, by `p`, `P`, `[`, `]`, the terminal or `paste-text!` | `(pane pasted previous)`: return the text to paste instead, or `#f`; see [Rewriting a paste](#rewriting-a-paste) |
| `on-option-change` | A global setting is changed (`:set global`, `set-option!`, `:theme`) | `(key value)`: `key` is a string, `value` the option's new value as `get-option` returns it |
| `on-text-changed` | A buffer's text changes | `(pane changes)`: `changes` lists what changed since the previous `on-text-changed`, or is `#f`; see [Text and undo changes](#text-and-undo-changes) |
| `on-undo-history-changed` | A buffer's undo history changes: an edit is recorded, an undo, redo or jump moves to another revision, or a write changes which revision is saved | `(pane)`: pull the tree with `buffer-undo-tree` |
| `on-syntax-changed` | A buffer's syntax tree is parsed or reparsed, or the buffer loses its tree | `(pane)` |

- `on-lsp-notification`: HUME handles `window/logMessage`, `window/showMessage`, `$/progress`, and `publishDiagnostics` itself. To handle only some methods, use `register-lsp-notification-hook!`.
- `on-viewport-change`: `range` is 0-based and end-exclusive. `headers` holds one range of the same shape per header row, top row first, `'()` with none.
- `on-syntax-changed`: after a parse or reparse, `syntax-captures` answers from the new tree. A buffer loses its tree when its language is cleared or it grows past `syntax-highlight-max-bytes`, and `syntax-captures` then returns an empty list.

A handler can pull details when it fires. This one logs how many errors a buffer has whenever its diagnostics change:

```scheme
(register-hook! 'on-diagnostics-changed
  (lambda (pane)
    (let ((errs (diagnostics-for-buffer pane #:severity 'error)))
      (log! 'info "errors:" (length errs)))))
```

## Before a save

`on-before-buffer-save` fires for `:w`, `:wq` and `:wa`, but not for a write that doesn't reach the buffer's own file (a read-only buffer, a buffer with no path). The file is written once every handler has finished:

- A `(pane)` handler finishes when it returns.
- A `(pane done)` handler finishes when it calls `(done)`, so it can wait for a later reply, such as a language server's. Call `done` on every path, failures included.
- A handler that raises an error is reported and counts as finished.
- If a handler hasn't finished after `hook-before-save-timeout-ms`, the file is written anyway and a warning says so.

Closing the buffer while its save waits drops the save; `:reload-config` lets it go ahead. `:wa` reports what it saved and skipped once all its saves are done, and a failed save stops the ones still waiting.

`pane` is the pane the save was asked from if it shows the buffer when the handlers run, otherwise a value with no pane (`:wa` on a hidden buffer, or a pane that has switched buffers). [Format on save](../lsp.md#format-on-save) is an example.

## Opening and closing buffers

`on-buffer-open` and `on-buffer-close` always fire as a pair for a given buffer: a buffer opened and closed within one command fires neither.

A plugin declared with `#:languages` (see [Shipping a manifest](packaging.md#shipping-a-manifest)) hears only about buffers of those languages: none of its hooks fire for any other buffer.

- **Hooks about no buffer** (`on-focus-gained`, `on-mode-change`, `on-option-change` and `on-lsp-notification`) fire as usual. In one of them, take the buffer to act on with `(focused-pane #:in-scope #t)`, which is `#f` when the focused buffer is of another language. Plain `(focused-pane)` names whatever buffer the user is on.
- **A language in the list:** when a buffer's language changes to one in the list, the plugin gets `on-language-set` and then `on-buffer-open` for it, as for a buffer just opened.
- **A language outside the list:** when it changes to one outside the list, the plugin gets `on-buffer-close`, as for a buffer just closed.

So the pairing above holds for each plugin.

A buffer whose language moved outside the list is still open, though, and keeps whatever the plugin drew in it: signs, end-of-line text, inlay hints, virtual lines, highlights, line backgrounds, conceals and statusline text. HUME clears none of them.

So an `on-buffer-close` handler clears what its plugin drew when `(buffer-live? pane)` is `#t`, and gives back a sign slot with `unregister-sign-source!`:

```scheme
(register-hook! 'on-buffer-close
  (lambda (pane)
    (when (buffer-live? pane)
      (set-eol-text! pane "my-plugin" '())
      (unregister-sign-source! pane "my-plugin"))))
```

## Text and undo changes

`on-text-changed` covers edits, undo, redo, `:e!` reload, and refreshes of read-only view buffers (`:messages`, `:plugin-status`). Those buffers have no file, so a handler that looks up a path must handle a missing one.

All changes one command makes (a multi-cursor edit, a macro, a paste) fire it once. Each keystroke while typing is its own command and fires on its own. To react only after typing settles, pair it with `debounce`.

`changes` is a list of hunks shaped like those `diff-lines` returns, from the text at the previous `on-text-changed` (the old side) to the current one. It is `#f` when HUME can't say what changed:

- after a refresh of a read-only view buffer;
- after a long run of edits, or edits that change a lot of text, since the previous fire.

Treat `#f` as "anything may have changed" and rebuild from the whole buffer.

A debounced handler runs once for several fires and sees only the last one's `changes`. To get everything, keep the `(buffer-generation pane)` value from when you last caught up and pass it to `buffer-changes-since`.

`on-undo-history-changed` also fires once per command, but only when the undo history moves or a write changes the saved revision. So an insert session fires it once, when the session ends. It also fires for an undo whose net change to the text is nothing (undoing an insert together with its later delete), which `on-text-changed` does not.

## Rewriting a paste

An `on-paste` handler can change what a paste puts in the buffer. It runs before the text lands, once for each selection:

- `pasted` is the text that selection is about to get.
- `previous` is the text the paste replaces there, or `#f` when it replaces nothing, as at a cursor, where the text goes beside it.

Return the text to paste instead, or `#f` to leave it as it is. This one puts a selected word in front of the text pasted over it:

```scheme
(register-hook! 'on-paste
  (lambda (pane pasted previous)
    (and previous (string-append previous ": " pasted))))
```

- Handlers run in the order they were registered, each one given the text the one before it returned.
- The paste is still one undo step.
- `[` and `]` run the handlers again for each kill-ring entry, with the text the first paste replaced. `.` runs them again on the new selections.
- The kill ring and the registers keep the text as it was copied.
- When the pasted text is whole lines and the returned text doesn't end with a line break, it gets one. Return `""` to paste nothing.
- A handler that raises, or returns something other than a string or `#f`, is reported in `:messages`, and the paste goes on as if it had returned `#f`.
- A handler may read the editor but not change it:
  - Any call that changes the editor raises, such as pasting, editing a buffer, moving the cursor, setting an option, writing a register, opening or moving a picker, or running a built-in editor command. An editor command from a plugin is held to the same rule.
  - A handler that tries any of these is reported, and the paste goes on as if it had returned `#f`, even when the handler catches the error.
- A plugin that loads on `on-paste` loads before its handlers run, and its code may change the editor, but not paste.
