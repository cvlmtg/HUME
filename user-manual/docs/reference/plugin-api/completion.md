# Completion

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

A plugin registers a completion *source*; the editor drives it. A request goes to:

- every source registered for the buffer, on `Ctrl-Space` in Insert mode (the `completion-trigger` editor command);
- the source a trigger character was registered for, when you type that character;
- the source a typed command declared, on the first `Tab` on its argument;
- the source for the shell the `shell` option runs, on the first `Tab` on the `|` prompt. The calls that teach it another shell are in the [`(hume shells)`](../libraries.md#hume-shells) library.

All answers are ranked together in one menu, each against its source's token, the word being completed. No source renders its own UI.

[Completion sources](../../writing-plugins/completion.md#completion-sources) has the full walkthrough (a static source, richer items, trigger characters, an asynchronous typed-command argument source) and every option `register-completion-source!` takes. [Hooks](../../writing-plugins/hooks.md) has the `on-trigger-char` and `on-completion-accept` lambda signatures. The per-server variants of the two trigger calls are under [Attachment triggers](../lsp-api.md#attachment-triggers).

| Call | Effect |
|------|--------|
| `register-completion-source!` | `(register-completion-source! name proc #:target target [#:match kind] [#:priority n] [#:resolve bool] [#:token-chars chars] [#:cancel proc])`{.sig} Register `proc` as completion source `name`, a string. `#:target` is `'buffer` for Insert mode, or `'minibuf` for the `:` and `\|` prompts. HUME calls `proc` with a request id, and `proc` answers with `completion-emit!`. See [Completion sources](#completion-sources) |
| `completion-emit!` | `(completion-emit! id items [#:incomplete bool] [#:more bool] [#:span span] [#:prefix text])`{.sig} Answer request `id` with `items`, a list, or with part of the answer when `#:more` is `#t`. Returns `#f` if the answer was dropped: it was out of date, or the request was already answered without `#:more`. An `id` of `#f` is out of date the same way. See [Completion answers](#completion-answers) |
| `set-completion-triggers!` | `(set-completion-triggers! language source chars)`{.sig} Characters, a list of chars like `'(#\.)`, that invoke `'buffer` source `source` when typed in a `language` buffer. `"*"` as the language is every buffer, one with no language included. Replaces the previous set for that language; `'()` removes it. An unknown `source` is reported in the message log |
| `set-hook-triggers!` | `(set-hook-triggers! language source chars)`{.sig} Characters that fire the `on-trigger-char` hook, tagged `source`, when typed in a `language` buffer, or in every buffer for `"*"`, for features other than completion such as signature help. Replaces the previous set for that language; `'()` removes it |
| `completion-top` | `(completion-top n)`{.sig} The top `n` ranked items of the open menu, each a hashmap of `'label`, `'kind`, `'detail` and `'source`, the name of the source that offered it. `'kind` and `'detail` are `#f` for an item with none |
| `completion-accept!` | `(completion-accept! idx)`{.sig} Accept item `idx` in `completion-top`'s ranked order, firing the `on-completion-accept` hook. Raises when no Insert-mode completion menu is open |
| `completion-dismiss!` | `(completion-dismiss!)`{.sig} Close the open menu; a no-op if none is open |

## Built-in sources

`#:complete` on `define-typed-command!` takes a `'minibuf` source you registered, or one of these:

| Source | Completes |
|--------|-----------|
| `"path"` | files and directories, as for `:edit` |
| `"path-dirs-only"` | directories, as for `:cd` |
| `"buffer-name"` | open buffers, inserting the full path, as for `:buffer` |
| `"theme"` | installed themes, as for `:theme` |
| `"command"` | typed command names |
| `"set"`<br>`"get"` | the arguments of `:set` and `:get` |

## Completion sources

`register-completion-source!` takes:

- `#:target` (required): `'buffer` or `'minibuf`.
  - A `'buffer` source serves Insert mode and is called as `(proc id pane prefix)`, where `prefix` is the word before the cursor.
  - A `'minibuf` source serves the `:` and `|` prompts and is called as `(proc id input cursor)`, where `input` is the whole line and `cursor` the cursor's place in it, counted in characters.
- `#:match`: how items are matched against what is typed. `'fuzzy` is the default, `'string` keeps only the items that start with it, and `'delegated` takes the answer as already filtered and keeps its order.
- `#:priority` (`'buffer` sources only, default `0`): an integer that breaks score ties between sources, higher first.
- `#:token-chars` (`'buffer` sources only, default `""`): a string of characters that count as part of the word being completed, on top of the buffer's `word-chars`.
- `#:resolve #t` (`'buffer` sources only): the items come from the buffer's language server, so highlighting or accepting one may send `completionItem/resolve` for it.
- `#:cancel`: a procedure called as `(cancel id)` when HUME stops waiting for request `id` before its last answer.

`'buffer` and `'minibuf` sources have separate names. Registering `name` again under the same target replaces the earlier source. [Source options](../../writing-plugins/completion.md#source-options) covers each option in full.

## Completion answers

A source answers request `id` by calling `completion-emit!` with it, at once or later from a callback. Each of `items` is one of:

- a string, an item with only a label;
- a hashmap with the fields of an LSP `CompletionItem` as string keys: `"label"`, which is required, and any other of them. See [Item fields](#item-fields);
- a server's whole `textDocument/completion` response, as `lsp-request!` or `lsp-request-all!` delivered it.

`completion-emit!` takes:

- `#:incomplete #t` (`'buffer` sources only): call the source again as the user keeps typing, instead of filtering the first answer. Without it, the source is called again only when the user erases part of the `prefix` it was called with.
- `#:more #t`: more of the answer follows. Each part replaces the one before, so send every item found so far, and send the last part without `#:more`.
- `#:span` (`'minibuf` sources registered with `#:match 'delegated` only): a hashmap of `'start-char` and `'end-char`, the part of the line the answer completes, in place of the argument the cursor is in.
- `#:prefix` (the same sources only): what the first `Tab` inserts when the answer has several items, a string or `#f` for nothing. When it is left out, `Tab` inserts what the items' insert texts all start with.

### Item fields

Of a hashmap item's fields, HUME uses `"label"`, `"detail"`, `"insertText"`, `"filterText"`, `"sortText"`, `"kind"`, `"documentation"`, `"textEdit"` and `"additionalTextEdits"`. The item reaches the `on-completion-accept` hook whole, so `"data"` can carry a value of your own to it.

- `"textEdit"` replaces a range of the buffer when the item is accepted, in place of the word being completed. It is a hashmap of `"newText"` and `"range"`, whose `"start"` and `"end"` are each a hashmap of `"line"` and `"character"`, both 0-based, with `"character"` counted in characters.
- `completion-emit!` raises, and applies none of the answer, for a hashmap item with a key that is not a `CompletionItem` field or a value of the wrong type. The error gives the item's 0-based place in `items` and the key.

Items inside a server's response are read leniently: an item without a string `"label"` is left out, and a field HUME can't read is ignored.
