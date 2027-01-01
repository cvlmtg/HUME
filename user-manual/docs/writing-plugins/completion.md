# Completion

## Completion sources

A plugin can feed the completion menu by registering a *source*: a procedure the editor calls with a request `id`. The source answers by calling `completion-emit!` with that `id` once, right away or later from a callback, or in parts with `#:more`. The smallest useful source offers a fixed list of words in Insert mode:

```scheme
(register-completion-source! "todo-markers"
  (lambda (id pane prefix)
    (completion-emit! id '("TODO" "FIXME" "HACK")))
  #:target 'buffer)
```

Press `Ctrl-Space` after typing `FI` and `FIXME` is offered alongside every other source's answers. The source can ignore `prefix`, the word being typed, because the editor filters and ranks the items against it, and replaces it with the item you accept. An empty list means the source has nothing to offer.

A bare string is shorthand for an item with only a label. For more control, pass a hashmap whose keys are the field names of an LSP `CompletionItem`, as strings:

- `label`: required.
- `detail`, such as a type or signature: shown in the documentation box described below.
- `insertText`: what accepting the item inserts (default: the label).
- `filterText` and `sortText`: change what the typed text is matched and tie-broken against.
- `kind`: an LSP `CompletionItemKind` number.
- `documentation`: a string, or a hashmap of `"kind"` and `"value"` such as `(hash "kind" "markdown" "value" text)`, shown below `detail` in a box beside the menu while the item is highlighted. `"kind" "plaintext"` shows it as plain text.
- `textEdit`: a range of the buffer to replace, where `insertText` replaces only the word being typed. [Item fields](../reference/plugin-api/completion.md#item-fields) describes it.

A key that is not a `CompletionItem` field raises an error, and so does a value of the wrong type, so a misspelled key doesn't go unnoticed.

```scheme
(register-completion-source! "todo-markers"
  (lambda (id pane prefix)
    (completion-emit! id
      (list (hash "label" "TODO" "detail" "work left to do" "insertText" "TODO: ")
            (hash "label" "FIXME" "detail" "known bug" "insertText" "FIXME: "))))
  #:target 'buffer)
```

The documentation box appears only in Insert mode, for an item with a `detail` or `documentation`. It is drawn right of the menu, or left when there is no room on the right. When neither side fits, or `:set global completion-docs=false` turns the box off, each item's `detail` shows next to its label in the menu instead.

Give each item its documentation with the rest of the item. Only a language server's items can have their documentation fetched later, when highlighted.

```scheme
(register-completion-source! "todo-markers"
  (lambda (id pane prefix)
    (completion-emit! id
      (list (hash "label" "TODO"
                  "detail" "work left to do"
                  "insertText" "TODO: "
                  "documentation" (hash "kind" "markdown"
                                        "value" "Marks *unfinished* work.\n\nSearch for it before a release."))
            (hash "label" "NOTE"
                  "detail" "remark for readers"
                  "insertText" "NOTE: "
                  "documentation" "Explains something the code alone does not."))))
  #:target 'buffer)
```

Highlighting `TODO` shows `work left to do` above the rendered markdown. Highlighting `NOTE` shows its `detail` above the plain text.

To open the menu without `Ctrl-Space`, give the source trigger characters for a language. This makes `todo-markers` fire whenever `@` is typed in a Markdown buffer:

```scheme
(set-completion-triggers! "markdown" "todo-markers" '(#\@))
```

Write `"*"` as the language to fire in every buffer, whatever its language.

A source can also complete the argument of a `:` command. A `'minibuf` source is called with the whole `:` line and the cursor position, counted in characters. The source below answers asynchronously, once `git` has listed the branches. `#:complete` connects it to the command:

```scheme
(register-completion-source! "git-branches"
  (lambda (id input cursor)
    (spawn-async! "git" '("branch" "--format=%(refname:short)")
      (lambda (result)
        (completion-emit! id
          (if (equal? (hashmap-ref result 'exit) 0)
              (filter (lambda (s) (not (equal? s "")))
                      (string-split (hashmap-ref result 'stdout) "\n"))
              '())))))
  #:target 'minibuf #:match 'string)

(define-typed-command! "checkout"
  "Switch to a git branch."
  (lambda (pane arg)
    (when (string? arg)
      (spawn-async! "git" (list "checkout" arg)
        (lambda (result)
          (unless (equal? (hashmap-ref result 'exit) 0)
            (log! 'error (hashmap-ref result 'stderr)))))))
  #:complete "git-branches" #:usage "<branch>")
```

If the user keeps typing or closes the menu before `git` answers, the request is out of date, so `completion-emit!` drops the answer and returns `#f`. To stop `git` as well, register the source with `#:cancel`.

### Source options

- **`#:target`** (required): `'buffer` or `'minibuf`. Each target has its own token: the text that items are matched against and that accepting an item replaces.
  - `'buffer` serves Insert mode and calls `(proc id pane prefix)`. A plugin declared with `#:languages` gets the call only in buffers of those languages (see [Limiting a plugin to some languages](packaging.md#limiting-a-plugin-to-some-languages)). The token is the run of word characters before the cursor.
  - `'minibuf` serves the `:` and `|` prompts and calls `(proc id input cursor)`, with `input` the whole line and `cursor` counted in characters. The token is the whitespace-delimited argument the cursor is in, unless the answer gives another with `#:span`.
- **`#:match`**: how items are scored against the token.
  - `'fuzzy` (default) keeps items containing the typed characters in order, not necessarily adjacent.
  - `'string` keeps only items that start with the token, all scored equally. Once something is typed, fuzzy matches from other sources rank above them.
  - `'delegated` treats the answer as already filtered and keeps the source's own order.
- **`#:priority`** (`'buffer` sources only, default `0`): breaks score ties between sources, higher first.
- **`#:token-chars`** (`'buffer` sources only, default `""`): characters added to the token on top of the buffer's `word-chars`. With `#:token-chars "-$"`, `foo-bar` is one token: it is what `prefix` holds and what accepting an item replaces, and typing `-` keeps the menu open. It cannot contain whitespace.
- **`#:resolve #t`** (`'buffer` sources only, default `#f`): the items come from the buffer's language server, so highlighting one (for its documentation) or accepting one may send `completionItem/resolve` for it. Set it only for a source that forwards that server's items, never for one that builds its own items in a buffer with a server attached.
- **`#:cancel`** (default `#f`): `(cancel id)` is called when HUME stops waiting for request `id` before its last answer. Use it to stop work started for that request, such as a `spawn-async!` job, with `cancel-async!`.
  - HUME stops waiting when the user typed on, closed the menu or accepted an item, when the source was called again, or when calling the source raised an error.
  - A request answered in full is never cancelled.
- **Names**: `'buffer` and `'minibuf` sources have separate names. Registering `name` again under the same target replaces the earlier source; the same `name` under the other target is a second, independent source.

HUME filters the answer as the user types on, and calls a `'buffer` source again only when the user erases part of the `prefix` it was called with.

`completion-emit!` takes these options:

- **`#:incomplete #t`** (`'buffer` sources only): call the source again as the user keeps typing, instead of filtering the first answer. A server response marked incomplete does the same.
- **`#:more #t`**: more of the answer follows. Each part replaces the one before, so send every item found so far, and send the last part without `#:more`. An answer without it closes the request; a later answer to it is dropped.
  - The menu shows each part as it arrives, and in Insert mode reports that nothing was found only after the last part.
  - On the `:` prompt, the first `Tab`'s insert and the insert of a lone item wait for the last part, and a row the user picks stays picked while more parts arrive.
  - Send the last part even when the work fails, or the request stays open until the user moves on. An error in a source's callback also leaves the request open, so answer `'()` when the work fails.

Two more options are for a `'minibuf` source registered with `#:match 'delegated`, one that does its own matching, as the completion of the `|` prompt does:

- **`#:span`**: a hashmap of `'start-char` and `'end-char`, the part of the line the answer completes, in characters, in place of the argument the cursor is in. It must hold the cursor. Use it when a word can contain spaces, like a quoted shell word.
- **`#:prefix`**: what the first `Tab` inserts over the token when the answer has several items.
  - Without it, `Tab` inserts what the items' insert texts all start with, when that extends what is typed.
  - A string cannot be empty. It is inserted as given only when the cursor is at the end of the token, since the source did not read the text after the cursor.
  - `#f` inserts nothing, and the first `Tab` only opens the menu.
  - Pass a string, or `#f`, when the insert texts have their own syntax, like quoted shell words, whose shared start is not something to put on the line.

The `items` list can also hold a server's whole `textDocument/completion` response, as [`lsp-request!` or `lsp-request-all!`](../reference/lsp-api.md#requests) delivered it; its items join the others. Any entry that is not a string, a hashmap with a `"label"`, or such a response is an error.

## Shell dialects

`Tab` on the `|` prompt finds, reads and writes the word under the cursor by the rules of the shell the `shell` option runs. HUME ships rules, called dialects, for `sh`, `bash`, `zsh`, `dash`, `ksh`, `ash`, `mksh`, `yash`, `posh` and `busybox` (one POSIX dialect), `fish`, PowerShell and `cmd`.

For another shell, register a dialect from `init.scm` or a plugin. The dialect calls are in the `(hume shells)` library, which the script imports (see [Importable Libraries](../reference/libraries.md)). A shell that reads words the way `sh` does can reuse the shipped procedures:

```scheme
(import (hume shells))

(register-shell-dialect! "oksh"
  #:programs '("oksh")
  #:parse shell/posix-parse
  #:write shell/posix-write)
```

A word has two forms: what is on the line, like `"my dir/no` or `my\ dir/no`, and what the shell reads for it, `my dir/no`. A dialect turns the first into the second with `#:parse`, and puts names back on the line with `#:write`. HUME finds and matches file names on what the shell reads, so a dialect only has to get the shell's quoting right.

- **The name**: registering a name again replaces that dialect, a shipped one included.
- **`#:programs`**: the shells the dialect is for, matched against the file name of the `shell` option's program, whatever its directory, letter case or `.exe`. When two dialects list a program, the one registered last is used.
- **`#:program-extensions`** (default `'(".exe")`): on Windows, the file extensions that make a file a program, which is then offered without its extension. Elsewhere a program is a file anyone may run, and this is not used.
- **`#:parse`**: `(parse input cursor)` reads the word around `cursor` in the line `input` and returns `(shell-word start end command? typed dir open prefix)`:
  - `start`, `end`: where the word starts and ends in `input`, in characters. A completion replaces this part of the line, so it must hold `cursor`.
  - `command?`: whether the shell reads the word as a program name.
  - `typed`: the word as typed, from its start to past its last directory separator before the cursor, together with a quote that opens right after it. `""` when there is none. When the last separator comes from a variable's value and a name written after the variable would read as part of its name (`$TMPDIR`), `typed` ends with that separator added, so it is `$TMPDIR/`.
  - `dir`: what the shell reads for `typed`, with `~` and variables expanded: the directory to list.
  - `open`: the quote still open at the end of `typed`, or `#f`.
  - `prefix`: what the shell reads from the end of `typed` up to the cursor: the start of the name.
- **`#:write`**: `(write word name close?)` returns the string that replaces the word: usually `typed` as it is, then `name` written for the quote `open` names. `name` is a program or a directory entry, and a directory's name ends in `/`.
  - With `close?` true the name is complete, and the result closes any quote it is in, also after a directory.
  - With `close?` false the name is the start of several names and the user keeps typing, so a quote stays open.

For the line `cat "my dir/no` with the cursor at its end, `shell/posix-parse` returns a word where:

- `start` and `end` are `4` and `14`: the word is `"my dir/no`.
- `command?` is `#f`: the word is an argument, not a program name.
- `typed` is `"my dir/`, its opening quote included.
- `dir` is `my dir/`, the directory to list.
- `open` is `#\"`, the quote still open.
- `prefix` is `no`.

For that word, `shell/posix-write` returns `"my dir/notes.md"` given the name `notes.md` with `close?` true, and `"my dir/no` given the name `no` with `close?` false.

The shipped procedures are `shell/posix-parse` and `shell/posix-write`, and the same two for the other dialects: `shell/fish-parse`, `shell/fish-write`, `shell/pwsh-parse`, `shell/pwsh-write`, `shell/cmd-parse` and `shell/cmd-write`. A `#:write` procedure reads its `word` with `shell-word-start`, `shell-word-end`, `shell-word-command?`, `shell-word-typed`, `shell-word-dir`, `shell-word-open` and `shell-word-prefix`, and `shell-word?` tells a word from any other value.
