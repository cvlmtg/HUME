# Options

## Setting options

- `(set-option! "option" value)` sets an option's global value, from a plugin body, a hook or a command. In a hook or a command it raises while the file in view is in an [untrusted folder](files-and-processes.md#untrusted-folders).
- `(set-buffer-option! pane "option" value)` sets it on `pane`'s buffer only ([Buffer options](../reference/settings.md#buffer-options) lists the options a buffer can override). Pass the pane or buffer value a hook hands you, because a hook can fire for a buffer that isn't focused.

Setting `language` changes the buffer's language; `""` clears it.

A value the user sets in `init.scm` or with `:set` wins over the value your plugin's body sets, whichever comes first. So what a plugin sets while loading is a default the user can always override. A buffer override from your plugin still beats the user's global value.

Outside the body, your code sets values on behalf of whoever made it run:

- A command the user runs from a key or the `:` prompt sets them as the user, even when your plugin defined the command. A buffer option it sets ranks with `:set buffer`, above what the user's scripts set for that buffer.
- A hook handler or callback sets them as whoever registered it: as the plugin when your plugin's body did, as the user when a command the user ran did.

So `set-option!` in a typed command of yours changes an option as `:set global` would, while the same call in a hook your plugin's body registered gives way to a value the user set.

## Reading options from Scheme

```scheme
(get-option "option-name")
(get-buffer-option pane "option-name")
```

`get-option` returns the option's global value, ignoring any buffer override. `get-buffer-option` returns the effective value for `pane`'s buffer: the buffer's override if it has one, else the global value.

A named value comes back as a string, like `indent-style`'s `"soft"`. Both functions raise for an unknown option name.

- A global-only option, such as `theme`, has no buffer value, so `get-buffer-option` and `set-buffer-option!` raise for it.
- `language`, `line-ending` and `read-only` are per-buffer, with no global value, so `get-option` and `set-option!` raise for them:
  - `(get-buffer-option pane "language")` returns the buffer's language name, or `""` if it has none.
  - `(get-buffer-option pane "line-ending")` returns `"lf"` or `"crlf"`.
  - `(get-buffer-option pane "read-only")` returns `#t` or `#f`. `set-buffer-option!` raises when it would make a view writable, or make a buffer read-only while a `|` is running in it.
- `(get-option "shell")` returns a list of strings, the program and its first arguments: `'("sh" "-c")`.
- For `wrap-mode`, `get-buffer-option` reads the buffer and global levels only, so a pane pinned with `:set pane wrap-mode=…` can show a different style than it reports.

```scheme
(get-option "indent-width")           ; the global indent-width
(get-buffer-option pane "indent-width") ; pane's effective indent-width
```
