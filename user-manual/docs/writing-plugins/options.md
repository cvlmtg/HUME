# Options

## Setting options

- `(set-option! "option" value)` sets an option's global value, from a plugin body, a hook or a command.
- `(set-buffer-option! pane "option" value)` sets it on `pane`'s buffer only ([Buffer options](../settings.md#buffer-options) lists the options a buffer can override). Pass the pane a hook hands you: a hook can fire for a buffer that isn't focused.

Setting `language` changes the buffer's language; `""` clears it.

A value the user sets in `init.scm` or with `:set` wins over one your plugin's body sets, whichever comes first. So what a plugin sets while loading is a default the user can always override. A buffer override from your plugin still beats the user's global value.

Outside the body, your code sets values on behalf of whoever made it run. A command the user runs from a key or the `:` prompt sets them as the user. A hook handler or callback sets them as whoever registered it.

## Reading options from Scheme

```scheme
(get-option "option-name")
(get-buffer-option pane "option-name")
```

`get-option` returns the option's global value, ignoring any buffer override. `get-buffer-option` returns `pane`'s buffer's effective value: its own override if one is set, else the global value.

Pass the pane you were given (an `on-language-set` handler receives one) rather than assuming the buffer you care about is the focused one. A named value comes back as a string, like `indent-style`'s `"soft"`. Both raise for an unknown option name.

- A global-only option, such as `theme`, has no buffer value, so `get-buffer-option` and `set-buffer-option!` raise for it.
- `language` and `line-ending` are per-buffer, with no global value, so `get-option` and `set-option!` raise for them. `(get-buffer-option pane "language")` returns the buffer's language name, or `""` if it has none. `(get-buffer-option pane "line-ending")` returns `"lf"` or `"crlf"`.
- `(get-option "shell")` returns a list of strings, the program and its first arguments: `'("sh" "-c")`.
- For `wrap-mode`, `get-buffer-option` reads the buffer and global levels only: a pane pinned with `:set pane wrap-mode=…` can show a different style than it reports.

```scheme
(get-option "indent-width")           ; the global indent-width
(get-buffer-option pane "indent-width") ; pane's effective indent-width
```
