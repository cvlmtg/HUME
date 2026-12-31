# Hooks

A plugin reacts to editor events by registering a hook handler with `register-hook!`. Call it at the top level of `init.scm` or in a plugin's [body](../writing-plugins.md#the-plugin-body), not from a command body:

```scheme
(register-hook! 'on-buffer-save
  (lambda (buffer)
    (log! 'info (string-append "saved " (buffer-name buffer)))))
```

`register-hook!` raises for a lambda that can't take its hook's arguments.

A `buffer` below is a buffer value and a `pane` a pane value (see [Buffer and pane values](../writing-plugins.md#buffer-and-pane-values)), except `on-before-buffer-save`'s `buffer`, which is one or the other. Pass each straight to any editor function that takes that kind of value.

- `on-buffer-enter`, `on-viewport-changed`, `on-trigger-char` and `on-completion-accept` get the pane the event happened in.
- `on-paste` gets the pane the text is pasted into.
- `on-before-buffer-save` gets the pane the save was asked from while that pane shows the buffer, and the buffer otherwise (see [Before a save](#before-a-save)).
- Every other hook is about a buffer, whatever pane shows it, and gets the buffer.

| Hook | Lambda args | Fires when |
|------|-------------|------------|
| `on-buffer-open` | `(buffer)` | A buffer is opened |
| `on-buffer-close` | `(buffer)` | A buffer has closed. It is not live by then, so reading it raises |
| `on-before-buffer-save` | `(buffer)` or `(buffer done)` | A buffer is about to be written to its file |
| `on-buffer-save` | `(buffer)` | A buffer has been written to its file |
| `on-buffer-enter` | `(pane)` | The focused buffer changes |
| `on-focus-gained` | `()` | The terminal regains focus |
| `on-trust-changed` | `()` | The user trusts a folder with `:trust`, or stops trusting one with `:untrust`. Either covers the folders below it too |
| `on-mode-changed` | `(old new)`: mode symbols (`'normal`, `'insert`, `'extend`, `'command`, `'search`, `'sift`); compare with `eq?` | The editor mode changes |
| `on-language-set` | `(buffer lang)`: `lang` is the language name, or `""` when the buffer has none | A buffer's language is detected or changed |
| `on-diagnostics-changed` | `(buffer)`: pull details with `buffer-diagnostics` | A buffer's LSP diagnostics change |
| `on-lsp-attach` | `(buffer server)`: `server` is the server value, the same one each time for one running server | A language server is ready for a buffer, once per server on that buffer |
| `on-inlay-hints-refresh` | `(buffer server)`: `server` is the asking server's value | A language server asks for fresh inlay hints, once per buffer it gives hints to |
| `on-lsp-detach` | `(buffer server)` | A language server stops serving a buffer that stays open: it was stopped or restarted, or the server list or the buffer's language changed so it doesn't include it |
| `on-lsp-notification` | `(server method params)`: the sending server, the method name, and `params` as a JSON handle | A language server sends a notification HUME doesn't handle itself |
| `on-viewport-changed` | `(pane range headers)`: `range` is the value `pane-viewport-range` returns; `headers` lists the lines the pane's scope headers show | The lines a pane shows change, the lines its scope headers show included |
| `on-trigger-char` | `(pane char source)`: `char` is a Scheme char, like `#\.`, and `source` the name it was registered under | A character registered with [`set-hook-triggers!`](../reference/plugin-api/completion.md) is typed |
| `on-completion-accept` | `(pane item)` | A completion entry is accepted |
| `on-paste` | `(pane pasted previous)`: return the text to paste instead, or `#f`; see [Rewriting a paste](#rewriting-a-paste) | Text is about to be pasted into a buffer, by `p`, `P`, `[`, `]`, the terminal or `paste-text!` |
| `on-option-changed` | `(key value)`: `key` is a string, `value` the option's new value as `get-option` returns it | A global setting is changed (`:set global`, `set-option!`, `:theme`) |
| `on-text-changed` | `(buffer changes)`: `changes` lists what changed since the previous `on-text-changed`, or is `#f`; see [Text and undo changes](#text-and-undo-changes) | A buffer's text changes |
| `on-undo-history-changed` | `(buffer)`: pull the tree with `buffer-undo-tree` | A buffer's undo history changes: an edit is recorded, an undo, redo or jump moves to another revision, or a write changes which revision is saved |
| `on-syntax-changed` | `(buffer)` | A buffer's syntax tree is parsed or reparsed, or the buffer loses its tree |

- `on-lsp-notification`: HUME handles `window/logMessage`, `window/showMessage`, `$/progress`, and `publishDiagnostics` itself. To handle only some methods, use `register-lsp-notification-hook!`.
- `on-viewport-changed`: `range` is 0-based and end-exclusive. `headers` holds one range of the same shape per header row, top row first, `'()` with none.
- `on-syntax-changed`: after a parse or reparse, `syntax-captures` answers from the new tree. A buffer loses its tree when its language is cleared or it grows past `syntax-highlight-max-bytes`, and `syntax-captures` then returns an empty list.

A handler can pull details when it fires. This one logs how many errors a buffer has whenever its diagnostics change:

```scheme
(register-hook! 'on-diagnostics-changed
  (lambda (buffer)
    (let ((errs (buffer-diagnostics buffer #:severity 'error)))
      (log! 'info "errors:" (length errs)))))
```

## Before a save

`on-before-buffer-save` fires for `:w`, `:wq` and `:wa` and for the editor commands `buffer-write` and `buffer-write-all`, but not for a write that doesn't reach the buffer's own file (a read-only buffer, a buffer with no path). The file is written once every handler has finished:

- A `(buffer)` handler finishes when it returns.
- A `(buffer done)` handler finishes when it calls `(done)`, so it can wait for a later reply, such as a language server's. Call `done` on every path, failures included.
- A handler that raises an error is reported and counts as finished.
- If a handler hasn't finished after `hook-before-save-timeout-ms`, the file is written anyway and a warning says so.

Closing the buffer while its save waits drops the save; `:reload-config` lets it go ahead. `:wa` reports what it saved and skipped once all its saves are done, and a failed save stops the ones still waiting.

`buffer` is a pane value, for the pane the save was asked from, if that pane shows the buffer when the handlers run. Otherwise it is the buffer value (`:wa` on a hidden buffer, or a pane that has switched buffers). [Format on save](../lsp.md#format-on-save) is an example.

## Opening and closing buffers

`on-buffer-open` and `on-buffer-close` always fire as a pair for a given buffer: a buffer opened and closed within one command fires neither.

## Plugins limited to some languages

A plugin declared with `#:languages` (see [Limiting a plugin to some languages](packaging.md#limiting-a-plugin-to-some-languages)) hears only about buffers of those languages: none of its hooks fire for any other buffer.

- **Hooks about no buffer** (`on-focus-gained`, `on-trust-changed`, `on-mode-changed`, `on-option-changed` and `on-lsp-notification`) fire as usual. In one of them, take the buffer to act on with `(focused-pane #:in-scope #t)`, which is `#f` when the focused buffer is of another language. Plain `(focused-pane)` names whatever buffer the user is on.
- **A language in the list:** when a buffer's language changes to one in the list, the plugin gets `on-language-set` and then `on-buffer-open` for it, as for a buffer just opened.
- **A language outside the list:** when it changes to one outside the list, the plugin gets `on-buffer-close`, as for a buffer just closed.

So `on-buffer-open` and `on-buffer-close` still come as a pair for each plugin.

A buffer whose language moved outside the list is still open, though, and keeps whatever the plugin drew in it with the [decoration calls](../reference/plugin-api/decorations.md): signs, end-of-line text, inlay hints, virtual lines, highlights, line backgrounds, conceals and statusline text. HUME clears none of them.

So an `on-buffer-close` handler clears what its plugin drew when `(buffer-live? buffer)` is `#t`. Each decoration call replaces what one source drew in a buffer, so an empty list clears it: `set-eol-text!` does that for end-of-line text. `unregister-sign-source!` removes a source's signs and gives back the gutter slot reserved for them:

```scheme
(register-hook! 'on-buffer-close
  (lambda (buffer)
    (when (buffer-live? buffer)
      (set-eol-text! buffer "my-plugin" '())
      (unregister-sign-source! buffer "my-plugin"))))
```

## Text and undo changes

`on-text-changed` covers edits, undo, redo, `:e!` reload, and refreshes of read-only view buffers (`:messages`, `:plugin-status`). Those buffers have no file, so a handler that looks up a path must handle a missing one.

All changes one command makes (a multi-cursor edit, a paste) fire it once. Each keystroke while typing is its own command and fires on its own, and so does each key a macro replays. To react only after typing settles, pair it with `debounce`: `(debounce ms proc)` returns a procedure that waits until `ms` milliseconds have passed since its last call, then calls `proc` once. `debounce-by` does the same for each key on its own, such as each buffer.

`changes` is a list of hunks shaped like those `diff-lines` returns, from the text at the previous `on-text-changed` (the old side) to the current one. It is `#f` when HUME can't say what changed:

- after a refresh of a read-only view buffer;
- after a long run of edits, or edits that change a lot of text, since the previous fire.

Treat `#f` as "anything may have changed" and rebuild from the whole buffer.

A debounced handler runs once for several fires and sees only the last one's `changes`. To get everything, keep the `(buffer-generation buffer)` value from when you last caught up and pass it to `buffer-changes-since`. Here `apply-changes!` and `rebuild!` stand for procedures of your own:

```scheme
(define seen (hash))    ; buffer → the generation last caught up with

(define (catch-up! buffer)
  (when (buffer-live? buffer)
    (let* ((since (hashmap-ref/default seen buffer #f))
           (changes (and since (buffer-changes-since buffer since))))
      (set! seen (hashmap-set seen buffer (buffer-generation buffer)))
      (if changes
          (apply-changes! buffer changes)
          (rebuild! buffer)))))

(define catch-up-soon! (debounce-by 300 catch-up!))

(register-hook! 'on-text-changed
  (lambda (buffer changes) (catch-up-soon! buffer)))

(register-hook! 'on-buffer-close
  (lambda (buffer) (set! seen (hashmap-delete seen buffer))))
```

- The hook hands over a buffer value, which keys both the debounce and the table of generations. From a pane, `(pane-buffer pane)` gives the same value.
- The buffer may have closed by the time the debounced call runs, hence the `buffer-live?` check.
- `buffer-changes-since` gives `#f` when HUME can't say what changed, as `changes` does, and the first call for a buffer has no generation to compare with. Both rebuild.

[Timers](../reference/plugin-api/hooks.md#timers) has `debounce`, `debounce-by` and `after!`.

`on-undo-history-changed` also fires once per command, but only when the undo history moves or a write changes the saved revision. So an insert session fires it once, when the session ends. It also fires for an undo whose net change to the text is nothing (undoing an insert together with its later delete), which `on-text-changed` does not.

## Rewriting a paste

An `on-paste` handler can change what a paste puts in the buffer. It runs before the text lands, once for each selection:

- `pasted` is the text that selection is about to get, every copy of it when a count repeats the paste. What the handler returns is pasted once.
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
- When the pasted text is whole lines and the returned text doesn't end with a line break, it gets one. Return `""` to paste nothing there, which leaves that selection as it is.
- A handler that raises, or returns something other than a string or `#f`, is reported in `:messages`, and the paste goes on as if it had returned `#f`.
- A handler may read the editor but not change it:
  - Any call that changes the editor raises, such as pasting, editing a buffer, moving the cursor, setting an option, writing a register, opening or moving a picker, or running a built-in editor command. An editor command from a plugin is held to the same rule.
  - A handler that tries any of these is reported, and the paste goes on as if it had returned `#f`, even when the handler catches the error.
- A plugin that loads on `on-paste` loads before its handlers run, and its code may change the editor, but not paste.
