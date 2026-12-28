# core:vim-keybind

Vim keys: `$`, `^`, `0`, `C` and `D` (change/delete to end of line), `Ctrl-6` (alternate buffer), and `o` in Extend mode to swap the selection's ends. It doesn't bind `G`, which is HUME's own [edit prefix](../reference/default-keys.md#edit-prefix-g); `g e` already goes to the end of the file.

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:vim-keybind")
```

Requires `core:stdlib` loaded first.

## Commands

| Command | Default key | Effect |
|---------|-------------|--------|
| `vim-keybind/change-to-eol` | `C`, with `'change-to-eol` set to `'on` | Change from the cursor to the end of the line |
| `vim-keybind/change-to-eol-or-copy-line` | `C` | On a bare cursor with no count, change to the end of the line, as in Vim. With a real selection or any count prefix (e.g. `3C`), run HUME's own `copy-selection-on-next-line`, so that command stays reachable |
| `vim-keybind/delete-to-eol` | `D` | Delete from the cursor to the end of the line |

It also binds these keys to built-in commands:

| Key | Command | Action |
|-----|---------|--------|
| `0` | `goto-line-start` | Go to line start |
| `^` | `goto-first-nonblank` | Go to first non-blank on line |
| `$` | `goto-line-end` | Go to line end |
| `Ctrl-6` | `buffer-goto-alternate` | Switch to the most recently focused other buffer |
| `o` (Extend mode) | `flip-selections` | Swap anchor and head |

## Configuration

Configure with `#:config`:

```scheme
(load-plugin! "core:vim-keybind" #:config (hash 'change-to-eol 'on))
```

| Option | Type | Default | Effect |
|---|---|---|---|
| `'change-to-eol` | `'smart`, `'on` or `'off` | `'smart` | What `C` runs: `'smart` binds `vim-keybind/change-to-eol-or-copy-line`, `'on` binds `vim-keybind/change-to-eol`, and `'off` leaves `C` alone |
