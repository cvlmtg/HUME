# Pickers & Widgets

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Pickers

Any plugin can drive a picker with these editor functions, opening one and pushing items into it instead of building its own fuzzy finder. [Custom pickers](../../writing-plugins/input.md#custom-pickers) and [Live requery (live grep)](../../writing-plugins/input.md#live-requery-live-grep) have full walkthroughs.

| Call | Effect |
|------|--------|
| `picker-show!` | `(picker-show! pane items keymap [#:prompt text] [#:pending bool] [#:query text] [#:truncate side] [#:render proc] [#:on-close thunk])`{.sig} Open a fuzzy-finder panel over a fixed `items` list of `(display . payload)` pairs. `keymap` is a hashmap from each key the picker answers, a string, to a `(lambda (token) ...)` or a `(lambda (payload token) ...)`. Returns a token, or `#f` when a `#:repeatable` command's `.` answers the picker without opening it. See [Picker keys](#picker-keys) and [Picker options](#picker-options). `pane` must be the focused pane |
| `picker-show-live!` | `(picker-show-live! pane keymap #:source proc [#:prompt text] [#:query text] [#:debounce-ms ms] [#:truncate side] [#:render proc] [#:on-close thunk])`{.sig} Open a picker whose query runs `proc`, a function of the picker token and the query, on every keystroke, after `ms` milliseconds without typing (default 150). `keymap`, `#:truncate`, `#:render` and `#:on-close` as for `picker-show!`. Returns a token, or `#f` under `.` as `picker-show!` does. See [Picker options](#picker-options). `pane` must be the focused pane |
| `picker-command-source` | `(picker-command-source argv-for [#:cwd dir] [#:nul bool] [#:ok-exit-codes codes])`{.sig} A `#:source` for `picker-show-live!` that runs the program the procedure `argv-for` returns for the query. See [Picker options](#picker-options) |
| `picker-replace!` | `(picker-replace! token items)`{.sig} Replace an open picker's items with `items`, a list of `(display . payload)` pairs. The selected item stays selected when the new list has one with the same `display`; otherwise, and for the first items of a new query, the first row is selected. Returns `#t`, or `#f` for a stale token. A `picker-show-live!` source passes the token it was called with; once the user has typed on, that token stops feeding the picker |
| `picker-source-spawn!` | `(picker-source-spawn! token cmd args [#:cwd dir] [#:nul bool] [#:ok-exit-codes codes])`{.sig} Stream a subprocess's stdout lines into an open picker as items. Returns `#t`, or `#f` for a stale token, starting nothing. Raises when the program can't be started. See [Picker options](#picker-options) |
| `picker-source-stop!` | `(picker-source-stop! token)`{.sig} Kill a picker's still-running spawned source. Returns `#f` for a stale token |
| `picker-move!` | `(picker-move! token count [#:by step])`{.sig} Move the selection of the picker `token` names by `count` rows, pages or half pages (`step`: `'row`, the default, `'page` or `'half-page`); a negative `count` moves up |
| `picker-close!` | `(picker-close! token)`{.sig} Close the picker `token` names, calling its `#:on-close` |

### Picker keys

In an item, `display` is the string shown and matched against, and `payload` any value but `#f`.

`keymap` is a hashmap, not a keymap `attach-keymap!` names. Each key is a string written as `bind-key!` writes one key, and each value a binding, a procedure of one of two shapes:

- `(lambda (token) ...)` gets the picker's token and runs as soon as its key is pressed. Use it to move the selection or close the picker.
- `(lambda (payload token) ...)` also gets the selected item's payload, or `#f` when nothing matches. It runs once the picker has the item for the query as typed.

A procedure that accepts two arguments is called the second way.

The picker has the item for the query once the rows a live picker's source finds for that query have arrived, or once a picker still filling shows a match or has no more rows coming. While a binding waits for that, the keys pressed after it wait their turn, so `Enter` typed right after a query accepts a row of that query. `Ctrl-c` stops the wait and leaves the picker open.

- A binding closes the picker with `picker-close!` and moves its selection with `picker-move!`. Nothing else does.
- [`stdlib/picker-keymap`](../standard-library.md#picker-keymap) returns a keymap with the usual keys to move, close and open the selected item.
- `picker-show!` raises when two keys of the keymap are the same key, such as `"ctrl-n"` and `"c-n"`.

A key the `keymap` leaves unbound edits the query: a plain character types into it, `Backspace` deletes a character from it, `Ctrl-w` deletes a word and `Left` or `Right` moves the cursor in it.

### Picker options

`picker-show!`'s keywords:

- `#:prompt` is the label shown before the query (default `""`).
- `#:query` is the query the picker opens with (default `""`).
- `#:pending #t` marks the panel as "results still arriving" until the first `picker-replace!`.
- `#:truncate` is `'head` (default) or `'tail`, the end of an over-long row that is cut.
- `#:render` styles or rewrites each row as it is shown; see [Drawing rows](../../writing-plugins/input.md#drawing-rows).
- `#:on-close` is a procedure of no arguments, called once when the picker closes.

`picker-show-live!` takes the same keywords but `#:pending`, and:

- `#:source` (required): a procedure called as `(proc token query)`. It fills the picker with `picker-replace!` or `picker-source-spawn!`, through the `token` it was given.
- `#:debounce-ms` (default `150`): how long the user must stop typing before the source is called, in milliseconds.
- A `#:query` that is not empty runs the source as the picker opens.

`picker-command-source` and `picker-source-spawn!` run a program:

- `argv-for` is a procedure of one argument, the query. It returns the program and its arguments as a list of strings, or `#f` to run nothing.
- Each line of the program's output becomes an item whose display and payload are that line.
- `#:cwd` is the directory the program starts in (default: HUME's working directory).
- `#:nul #t` splits the output at NUL bytes, not at line breaks.
- `#:ok-exit-codes` is the list of exit codes that are no error (default `'(0)`). It replaces the default, so include `0`.

## Other UI widgets

| Call | Effect |
|------|--------|
| `prompt-show!` | `(prompt-show! pane label callback [#:prefill text])`{.sig} Open a text prompt; `callback` fires once, later, with the confirmed text, or `#f` on cancel. Raises when another `prompt-show!` prompt is already open. When a `#:repeatable` command opened it, `.` repeats the answer without opening it; see [Dot-repeat](../../writing-plugins/commands.md#dot-repeat). `pane` must be the focused pane |
| `popup-show!` | `(popup-show! pane text [#:anchor anchor] [#:kind kind] [#:lang language])`{.sig} Show a text popup, replacing any popup already showing. `#:lang` sets syntax highlighting, and the language's text formatter, when one is registered, draws the text; see [Formatting popup text](#formatting-popup-text). Returns a token for `popup-close!`, or `#f` if the popup didn't open. See [Popups](#popups). `pane` must be the focused pane |
| `popup-close!` | `(popup-close! token)`{.sig} Close the popup `token` names |
| `menu-show!` | `(menu-show! pane items callback)`{.sig} Show a selection menu over `items`, a non-empty list of `(display . payload)` pairs, each display a [row display](#row-display). `callback` is called once, as `(callback payload token)`, with the chosen row's payload, or `#f` when the menu closes without a choice. Returns a token for `menu-close!`, or `#f` if the menu didn't open. See [Menus](#menus). `pane` must be the focused pane |
| `menu-close!` | `(menu-close! token)`{.sig} Close the menu `token` names. Its `callback` gets `#f` |
| `drawer-show-list!` | `(drawer-show-list! pane items callback [#:selected row] [#:truncate side] [#:render proc])`{.sig} Show a list in the bottom drawer, replacing any drawer already open. Returns a token, or `#f`. See [The drawer](#the-drawer). `pane` must be the focused pane |
| `drawer-close!` | `(drawer-close! token)`{.sig} Close the drawer `token` names. Its `callback` gets `#f` |
| `drawer-update-list!` | `(drawer-update-list! token items callback [#:selected row] [#:render proc])`{.sig} Replace the open drawer's rows in place, keeping the selected row or selecting `row`. Returns `#t` when applied, `#f` for a stale token. See [The drawer](#the-drawer) |
| `drawer-selection` | `(drawer-selection token)`{.sig} The open drawer's selected row as `(payload . index)`, or `#f` for a stale token |

### Popups

`popup-show!`'s `#:anchor` places the popup:

- `'cursor` (default) floats near the cursor.
- `'bottom` docks above the statusline.
- `'fit` floats near the cursor while all of the text fits there, and docks otherwise, decided again whenever the screen changes.

A popup floating near the cursor never covers the cursor's line. It closes when neither the rows above nor the rows below that line have room for one line of text, or when the cursor is scrolled out of view.

Its `#:kind` sets how long it lives:

- `'sticky` (default) closes as soon as you leave the mode you opened it in.
- `'scrollable` stays open (`Ctrl-u`/`Ctrl-d` scroll it) until any other key, paste, or mouse input.

### Menus

`menu-show!` raises on an empty list, on a row whose spans don't fit its text, and on a row naming a scope new to the session at the limit. It returns `#f` when the editor is not in Normal or Extend mode, or moved on before the call landed.

A menu never covers the cursor's line. When neither the rows above nor the rows below that line have room for one row, or the cursor is scrolled out of view, the menu closes as if dismissed and `callback` gets `#f`. A new menu replaces the one already open, whose `callback` gets `#f` too.

`token` is the menu's token, the one `menu-show!` returned. When a `#:repeatable` command opened the menu, `.` repeats the choice without opening it, and `token` is `#f`; see [Pickers and dot-repeat](../../writing-plugins/input.md#pickers-and-dot-repeat).

### Row display

A menu row, a drawer row and a row a picker's `#:render` returns are each given as a row display, one of:

- a string, or a symbol, read as its name;
- a hashmap with the row's text under `'text`, and optionally `'spans` to style parts of the text and a `'scope` to style the whole row.

Each span is a hashmap of `'start-char` and `'end-char`, char offsets into the text, end-exclusive, and `'scope`, a theme scope name, a string or a symbol.

- `'scope` styles the span while its row is not the selected one. On the selected row the span's text looks like the rest of the row, so a color meant for the list's background can't make it unreadable. To style the span there too, add `'selected-scope name`, with a scope themes give both a text color and a background, such as `ui.cursor.match.search`.
- A color the span's scope doesn't set comes from the row.
- A span edge inside a character widens the span to the whole character.
- A span that is empty, runs past the text, or shares a character with another span raises.

The row's `'scope name` styles the whole row, past the end of its text, while the row is not selected. A color it doesn't set comes from the list. The selected row always has the list's style: `ui.menu.selected` in a menu or the drawer, `ui.text.focus` in a picker.

For example, a row that stands out as a warning, with a match that stays highlighted when the row is selected:

```scheme
(hash 'text "notes.md"
      'scope "warning"
      'spans (list (hash 'start-char 0
                         'end-char 5
                         'scope "ui.cursor.match.search"
                         'selected-scope "ui.cursor.match.search")))
```

Once the session holds the most distinct scope names it can (65 280), a row with a scope new to the session raises, and the error says which row. A row a `#:render` proc returns closes its list instead.

### The drawer

`drawer-show-list!` lists `items`, a non-empty list of `(display . payload)` pairs, each display a [row display](#row-display), in the bottom drawer. It raises on empty `items`: close the drawer, or don't open it, instead.

`#:selected` is the row to open on (default 0, clamped into `items`), scrolled into view.

`Enter` calls `callback` with `(payload token)`: the selected row's payload, and the token of the drawer that called it. The drawer stays open. `Esc` closes it and calls `callback` with `#f` and the token, and so does `drawer-close!`. [Drawer](../default-keys.md#drawer) lists the drawer's keys.

A row too wide for the drawer is cut to fit, with `…` at the dropped end. `#:truncate` picks the end: `'tail` (default) drops the back and keeps the start, and `'head` drops the front and keeps the end.

With `#:render`, `items` can be any values but `#f`, one per row, each its row's payload. Before showing rows it hasn't drawn at its current width, the drawer calls `(render rows budget)`. `rows` are the items of those rows, top to bottom, and `budget` is how many terminal cells one row gets. `render` returns one [row display](#row-display) for each.

Each row is drawn once for a given width, so `render` runs again only:

- for rows scrolled into view;
- for every visible row after the drawer changes width;
- after `drawer-update-list!`.

A row still wider than `budget` is cut at the `#:truncate` end.

`render` can read buffers, selections and settings but not change the editor. Calls that need language servers, diagnostics, completion, timers or background processes raise. An attempt to change the editor, an error, or a result that isn't one row display per item (a row whose spans don't fit its text included) closes the drawer, calls `callback` with `#f`, and shows the error.

A new drawer replaces the one already open. The outgoing drawer's `callback` fires with `#f` and that drawer's token, so its owner knows which drawer is gone and can tell this apart from its new drawer closing.

`drawer-show-list!` returns the token `drawer-close!`, `drawer-update-list!` and `drawer-selection` take. It returns `#f`, with a warning, when the editor is not in Normal or Extend mode, and `#f` when the editor moved on before the call landed. `.` never records a drawer pick; see [Pickers and dot-repeat](../../writing-plugins/input.md#pickers-and-dot-repeat).

`drawer-update-list!` takes `#:render` as `drawer-show-list!` does, and the drawer keeps the `#:truncate` it opened with. Without `#:selected`, the row selected now stays selected. Either way the row is clamped into `items`.

`drawer-update-list!` raises, as `drawer-show-list!` does, on:

- empty `items` (close the drawer instead of clearing it);
- a row whose spans don't fit its text;
- a row naming a scope new to the session at the limit.

### Formatting popup text

| Call | Effect |
|------|--------|
| `register-text-formatter!` | `(register-text-formatter! language proc)`{.sig} Make `proc` the text formatter of `language`: the procedure that draws popup text of that language |

A popup shown with `#:lang language` is drawn through the language's text formatter when one is registered and `language` has a grammar installed. The completion menu's documentation box uses the Markdown formatter for Markdown documentation, under the same condition. A plugin whose manifest lists the language in `#:text-formatters` is loaded the first time such a popup opens.

The formatter runs once per text, as `(proc text parsed)`. `text` is the popup's text, ending with a line break, and `parsed` names its syntax tree for `parsed-text-captures`. `register-text-formatter!` raises for a `proc` that can't take two arguments.

Like a drawer's `#:render`, the formatter can read the editor but not change it. It returns a hashmap, every key optional:

| Key | Value |
|---|---|
| `'conceals` | A list of entries as `set-conceals!` takes them. A `'reveal` has no effect: nothing in a popup shows its source |
| `'overlaps` | `'error` (default) or `'drop`, as `set-conceals!`'s `#:overlaps` |
| `'line-backgrounds` | A list of entries as `set-line-backgrounds!` takes them |
| `'highlights` | A list of entries as `set-extra-highlights!` takes them |

Char offsets and lines count from the start of `text`. The popup wraps the text as drawn. An error, a change to the editor, or a result that is malformed or doesn't fit the text is logged, and the popup shows its text highlighted, as written.
