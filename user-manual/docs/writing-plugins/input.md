# Asking the User

## Reading characters

A command that needs characters from the user (a surround operation, say) reads them with `(on-next-char! callback)`:

- The next key calls `callback` with its character. `Enter` and `Tab` count as `#\newline` and `#\tab`.
- Any other key, such as `Esc`, a mouse click, or a paste, calls it with `#f` and does nothing else.
- The mouse wheel scrolls as usual and the read keeps waiting.

To read another character, call `on-next-char!` again from the callback:

```scheme
(define-command! "my-plugin/surround"
  "Select the pair for the next typed char, then replace it with the one after."
  (lambda (pane)
    (on-next-char!
      (lambda (ch)
        (when (eqv? ch #\()
          (call! "surround-paren" pane)
          (on-next-char!
            (lambda (new)
              (when new (call! "replace" pane new)))))))))
```

Several reads started before a key arrives take the next keys in the order they started. HUME shows nothing while it waits, so make it clear from context that a character is expected.

### Reading a line of text

`(prompt! pane label callback)` opens a prompt and calls `callback` with the confirmed text, or with `#f` when the user cancels. Unlike the `/` and `s` prompts, it doesn't preview matches as you type or recall earlier patterns:

```scheme
(define-command! "my-plugin/search-prompt"
  "Search forward for a pattern you type."
  (lambda (pane)
    (prompt! pane "search:"
      (lambda (pat) (when pat (call! "search-forward" pane pat))))))
```

`.` repeats a `#:repeatable` command with the characters and text it read, without waiting for keys; see [Dot-repeat](commands.md#dot-repeat).

## Custom pickers

The modal fuzzy-finder panel behind [Fuzzy Finder](../pickers.md) is a generic widget any plugin can drive: `core:pickers` builds its own file and buffer finders from this API alone.

```scheme
(picker! pane items keymap #:prompt "buffers: ")
```

`pane` must still be the focused pane when the picker opens. Pass the pane the enclosing command or hook was given, or `(focused-pane)` if none is in scope.

`items` is a list of `(display . payload)` pairs. `display` is the string shown and matched against. `payload` is anything you like (a path, a number, a hashmap) except `#f`, which means "nothing matches"; HUME never looks inside it.

### Picker keys

`keymap` is every key the picker answers besides typing. It's a hashmap from a key, a string, to a procedure of two arguments:

- The key is written as `bind-key!` writes one (`"ctrl-v"`, `"alt-o"`, `"f5"`), never a sequence like `"z f"`.
- The procedure gets the selected item's payload, or `#f` when nothing matches, and the picker's token.

A key the keymap doesn't bind does nothing, except a plain character, which types into the query, `Backspace`, which deletes a character from it, `Ctrl-w`, which deletes a word, and `Left` and `Right`, which move the cursor in it; bind any of them to change that. `picker!` raises when two keys in the keymap are the same key, such as `"ctrl-n"` and `"c-n"`.

A binding never closes the picker by itself: it calls `(picker-close! token)`. To move the selection it calls `(picker-move! token count #:by 'row)`. `#:by` is `'row` (the default), `'page` or `'half-page`, and a negative `count` moves up.

`core:stdlib`'s `stdlib/picker-keymap` is the keymap `core:pickers` uses. Give it the procedure that handles a chosen item, and it binds the usual picker keys to move, close, and open the selected item in place, in a new tab or in a split ([Picker keymap](../standard-library.md#picker-keymap) lists them). In the examples below, `open-item!` and `copy-path!` stand for procedures of your own:

```scheme
(picker! pane items (call! "stdlib/picker-keymap" open-item!) #:prompt "files: ")
```

To change or add a key, set it in that map:

```scheme
(picker! pane items
  (hashmap-set (call! "stdlib/picker-keymap" open-item!)
               "ctrl-y" (lambda (item token) (picker-close! token) (copy-path! item)))
  #:prompt "files: ")
```

### Closing a picker

`#:on-close` takes a procedure of no arguments, called once when the picker closes, however it closes: a binding's `picker-close!`, a `picker-close!` from anywhere else, or a second picker opening and replacing this one. Use it to clean up after the picker, such as cancelling a `spawn-async!` job still filling it.

`picker!` returns a token naming this picker, which `picker-close!` takes. The close does nothing if the picker has since been closed or replaced, so a late callback (a `spawn-async!` result, say) never tears down a different picker the user has opened since.

When `.` repeats a `#:repeatable` command, `picker!` answers without opening and returns `#f` (see [Dot-repeat](commands.md#dot-repeat)), so check the token before using it.

### Streaming items

For a handful of items (buffers, a plugin's own static list, a quick synchronous command's output), pass the whole list to `picker!`. For large lists (file lists, grep-style output), open the picker empty and stream an external command's output into it:

```scheme
(define-command! "my-plugin/git-files"
  "Pick a file git knows about and open it."
  (lambda (pane)
    (let ((token (picker! pane '()
                   (call! "stdlib/picker-keymap"
                     (lambda (path)
                       (when path (switch-to-buffer! (focused-pane) (open-buffer! path)))))
                   #:prompt "files: ")))
      (when token
        (picker-source-spawn! token "git" '("ls-files" "-z" "--cached" "--others" "--exclude-standard") #:nul #t)))))
```

`picker-source-spawn!` runs `cmd` with `args` directly, without a shell. Each line of its output (each NUL-separated field with `#:nul #t`) becomes an item whose display and payload are that line. This stays fast for tens of thousands of results, so parse the selected line in the binding, not up front.

A NUL inside a line shows as `:` in the display but stays in the payload. Some commands use NUL to separate the fields of one line (`rg --vimgrep --null`), and the binding still sees the real separator.

A spawned source's nonzero exit is reported as an error. For a command where some nonzero exits are a normal outcome (`rg` exits `1` for "no matches"), pass `#:ok-exit-codes`. The list replaces the usual "zero is success" rule instead of adding to it, so include `0`. Give `rg` an explicit path, since without one it searches its empty input:

```scheme
(picker-source-spawn! token "rg" (list "--vimgrep" "--" pattern ".") #:ok-exit-codes '(0 1))
```

Closing or replacing the picker before the command finishes stops the command. For results your plugin produces itself (an LSP request, a timer), append batches of `(display . payload)` items with `(picker-push! token items)` instead.

`picker-source-spawn!` shows the user that results are still loading. A picker filled by `picker-push!` from a `spawn-async!` callback has no such signal, so pass `#:pending #t` to `picker!` when opening it empty. That marks the panel as "results still arriving" until the first `picker-push!` or `picker-replace!` call lands.

For a query that drives the source itself instead of filtering an already-fetched list, see [Live requery](#live-requery-live-grep) below.

### Long rows

A row too wide for the panel is clipped to fit, with `…` at the dropped end. `#:truncate` picks the end:

- `'head` (default) drops the front and keeps the tail: right for a file path, whose file name sits at the end.
- `'tail` drops the back and keeps the head: right for a row whose distinguishing part sits at the front, like a grep match's `path:line:col:` prefix before the line preview.

### Drawing rows

To show rows differently from the text the query matches, pass `#:render`, a procedure of three arguments. Before the panel shows rows it hasn't drawn, it calls `(render rows budget query)`:

- `rows`: those rows' `(display . payload)` items, top to bottom.
- `budget`: how many terminal cells one row gets.
- `query`: the query the rows answer, to highlight what they matched.

It returns one [row display](../plugin-api.md#row-display) per item, a string or a hashmap with spans, which can change the text as well as style it. Streamed rows go through it too, so a row can show a status letter in color or a path with its directory dimmed without parsing every line up front.

The query still matches each item's display, `.` repeats a pick by it, and a binding still gets the payload.

Each row is drawn once for a given width and query, so `render` runs again only for rows scrolled into view, rows that arrive later, or every visible row after the panel changes width or the query changes.

Use `string-width` and `string-fit` to fit a row to `budget`; a row still wider than `budget` is cut at the `#:truncate` end, as a row without `render` is. This keeps a status prefix and drops the front of a long path:

```scheme
(define (render-status-rows rows budget query)
  (map (lambda (row)
         (let* ([entry (car row)]
                [path (substring entry 3 (string-length entry))])
           (hashmap (make-default-comparator)
                    'text (if (<= (string-width entry) budget)
                              entry
                              (string-append (substring entry 0 3)
                                             (string-fit path (max 0 (- budget 3)) 'head)))
                    'spans (list (hashmap (make-default-comparator)
                                          'start-char 0 'end-char 2 'scope "diff.delta")))))
       rows))
```

`render` can read buffers, selections and settings but not change the editor, as a drawer's can't. An attempt to change the editor, an error, or a result that isn't one row display per item closes the picker, calls `#:on-close`, and shows the error.

## Live requery (live grep)

A picker whose query should re-run an external command with the new pattern on every keystroke (a live grep, say) uses `live-picker!` instead of `picker!`. Here `grep/parse`, which turns a row into a location, stands for a procedure of your own:

```scheme
(define (grep/open! pane seed)
  (live-picker! pane (call! "stdlib/picker-keymap"
                       (lambda (row) (when row (goto-location! pane (grep/parse row)))))
                #:prompt "grep: " #:query seed
                #:source (picker-command-source
                          (lambda (query)
                            (and (not (equal? query ""))
                                 (list "rg" "--vimgrep" "--" query ".")))
                          #:ok-exit-codes '(0 1))
                #:truncate 'tail))
```

`live-picker!` takes a keymap and accepts `#:truncate`, `#:render` and `#:on-close` as `picker!` does (see [Custom pickers](#custom-pickers) above). Its `render` gets the query whose search produced the rows, so rows still shown while a new search runs keep matching what they were found for.

In the example, `#:truncate 'tail` keeps the `path:line:col` start of `rg --vimgrep`'s rows. `stdlib/picker-keymap`'s `Ctrl-t`, `Ctrl-v` and `Ctrl-s` open a match in a new tab or split instead of the current pane.

[grep.hume](https://github.com/cvlmtg/grep.hume) is this same idea, finished, with `grep/parse` included.

`live-picker!` opens empty, with no `items` argument and no `#:pending`: its own requery fills it, never a caller pushing items.

`#:source` is a function of the picker token and the current query. HUME calls it on every keystroke, after the debounce window, and it fills the picker with `picker-replace!`, `picker-push!` or `picker-source-spawn!`. A source that never answers leaves the previous rows up.

Each query gets its own token, the one `#:source` is called with. Fill the picker through that token, not the one `live-picker!` returns. Once the user has typed on, `picker-replace!`, `picker-push!` and `picker-source-spawn!` on an earlier query's token do nothing and return `#f`, so a late answer never overwrites newer rows.

The token `live-picker!` returns, which is also the one a binding gets, is for `picker-close!`, `picker-move!` and `picker-source-stop!`, and keeps working after the user types on. The picker shows "refreshing" until an answer for the current query arrives, so a source should reply even with nothing to show, with an empty list.

`picker-command-source` builds the common source, one that runs a subprocess. Its first argument maps the current query to a full argument list (the `cmd args...` shape `picker-source-spawn!` takes) or `#f`:

- The list is run as `picker-source-spawn!` would, with `#:cwd`, `#:nul` and `#:ok-exit-codes` applying the same way.
- Returning `#f`, as above for an empty query, makes the picker show nothing instead of searching for an empty pattern, once the debounce window has passed.

Every keystroke stops the running search at once. Its rows stay on screen, marked as refreshing, until the new search's results arrive, with no blank flash between.

`#:debounce-ms` (default `150`) delays only the new search, not the stop. Type fast and the new search waits until you pause for the window, showing the previous pattern's rows meanwhile. A query that matches nothing clears the list once the search finishes, so stale rows don't stay up.

A non-empty `#:query` (the `seed` above, resuming a search where the last one left off, say) runs the source as soon as the picker opens, before `live-picker!` returns. An empty or omitted `#:query` runs nothing until the user types.

A live picker shows rows in the order the source produced them, with its local fuzzy filter off: the query already selects what the source returns.
