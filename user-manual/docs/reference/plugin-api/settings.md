# Settings & Messages

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Settings & statusline

| Call | Effect |
|------|--------|
| `set-option!` | `(set-option! key value)`{.sig} Set a global option, in the type `get-option` returns for it. Raises for the per-buffer `language`, `line-ending` and `read-only`, and while the file in view is in an [untrusted folder](../../writing-plugins/files-and-processes.md#untrusted-folders) |
| `set-buffer-option!` | `(set-buffer-option! buffer key value)`{.sig} Set an option on `buffer` only. The overrides of one buffer rank among themselves as global values do, and an override beats the global value, whoever set either. Raises for a global-only option |
| `get-option` | `(get-option key)`{.sig} Read an option's global value, ignoring any buffer override. Raises for the per-buffer `language`, `line-ending` and `read-only` |
| `get-buffer-option` | `(get-buffer-option buffer key)`{.sig} Read `buffer`'s effective value: its own override if set, else the global default (`language`, `line-ending` and `read-only` have no global default). Raises for a global-only option |
| `set-scope-styles!` | `(set-scope-styles! styles)`{.sig} Style scopes on top of every theme. `styles`: a list of hashmaps with the keys `'scope`, `'fg`, `'bg`, `'underline` (a hashmap of `'style` and `'color`) and `'modifiers` (a list of symbols), every key but `'scope` optional. See [Scope styles](#scope-styles) |
| `configure-statusline!` | `(configure-statusline! left center right)`{.sig} Set the three statusline sections, each a list of element name strings; `(get-option "statusline")` reads them back as a hashmap of `'left`, `'center` and `'right` |
| `set-statusline-text!` | `(set-statusline-text! buffer source text)`{.sig} Push `text` for a `"custom:<source>"` statusline element, scoped to `buffer`; an empty string clears it |

See [Reading options from Scheme](../../writing-plugins/options.md#reading-options-from-scheme) for the two option readers' fallback rules, [Styling scopes from your config](../../themes.md#styling-scopes-from-your-config) for scope styles and their colors, [Statusline](../settings.md#statusline) for the built-in element names, and [Custom elements](../settings.md#custom-elements) for the two statusline calls together.

### Scope styles

How `set-scope-styles!` ranks and fails:

- From `init.scm`, a style wins over the theme's entry for its scope.
- From a plugin, a style applies only where the theme has no entry of that name.
- Of two styles from the same rank, the later wins.
- The call raises for a malformed entry, a scope named twice, a malformed hex color, or an unknown modifier or underline name, and applies none of the entries.

## Logging

| Call | Effect |
|------|--------|
| `log!` | `(log! severity message irritant ...)`{.sig} Report `message` at `severity`, followed by each `irritant` as `write` prints it: `(log! 'info "saved" path)` shows `saved "/tmp/a.txt"`. The message goes to the statusline, to `:messages`, or to both (see below) |
| `error-text` | `(error-text value)`{.sig} The text HUME reports for a raised value: an error object's message, then its irritants as `write` prints them; any other value as `display` prints it |

`severity` is one of `'trace`, `'info`, `'warning`, `'error`; anything else raises. It decides where the message goes:

- `'info` only flashes in the statusline and is never kept in `:messages`.
- `'warning` and `'error` go to both.
- `'trace` goes to `:messages` only.

Until the next key, a message in the statusline gives way only to a message at least as severe, so an `'info` message logged after a warning or an error isn't shown.

`:messages` shows only the severities [`messages-min-severity`](../settings.md) admits: warnings and errors by default.

Report from a plugin with `log!`. What a script writes to the current output port, with `display`, `write` or `newline`, becomes `'trace` messages, and reaches the terminal inside an `#:inline-output` command (see [Output](../../scripting.md#output)).
