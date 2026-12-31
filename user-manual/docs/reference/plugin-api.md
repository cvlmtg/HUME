# Plugin API

Reference for the editor functions a plugin or `init.scm` can call, the procedures of HUME's libraries. The editor commands that keys run are on [Editor Commands](editor-commands.md); [Commands and functions](#commands-and-functions) explains the difference. This surface has four layers:

- **Editor functions**: always available, called by name as plain Scheme: `(buffer-text buffer)`, `(get-option "indent-width")`.
- **[Language Server API](lsp-api.md)**: the editor functions for registering, configuring, and sending requests to language servers.
- **[Importable Libraries](libraries.md)**: the editor functions a script imports before using them, for installing files and grammars and for teaching the `|` prompt a shell.
- **[Standard Library](standard-library.md)**: `core:stdlib`, an optional core plugin. Reach its script functions through `call!`, like any plugin's: `(call! "stdlib/git-toplevel")`.

The language they are called from, R7RS-small with its SRFIs, is described on [Scripting Language](../scripting.md).

For walkthroughs and worked examples, see [Writing Plugins](../writing-plugins.md), [Language Servers](../lsp.md), [Configuration](../configuration.md), and the pages linked throughout.

The editor functions are grouped by topic:

- [Plugins & Versions](plugin-api/plugins.md): declaring and loading plugins, and the running version and platform
- [Commands & Keys](plugin-api/commands.md): defining, calling and listing commands, and binding keys
- [Hooks & Timers](plugin-api/hooks.md): running code when something happens, or later
- [Settings & Messages](plugin-api/settings.md): options, scope styles, the statusline and messages
- [Buffers, Panes & Selections](plugin-api/buffers.md): reading buffers and selections, and opening and showing buffers
- [Editing & Text](plugin-api/editing.md): changing text, registers, diffs and strings
- [Languages & Syntax](plugin-api/languages.md): languages, grammars and syntax tree queries
- [Diagnostics & Decorations](plugin-api/decorations.md): diagnostics, signs, virtual text, highlights and conceals
- [Completion](plugin-api/completion.md): completion sources, trigger characters and the completion menu
- [Pickers & Widgets](plugin-api/ui.md): pickers, prompts, popups, menus and the drawer
- [Files & Processes](plugin-api/files-and-processes.md): running programs, and files, directories and paths

## Commands and functions

A script can run four kinds of things:

| Kind | Examples | Run from | Bound to a key | `call!` | Listed in |
|------|----------|----------|----------------|---------|-----------|
| **Editor command** | `move-left`, `completion-trigger`, one a plugin defines with `define-command!` | A key, or a script | Yes | Yes | [Editor Commands](editor-commands.md) for the built-in ones, a plugin's own docs for its commands |
| **Typed command** | `:write`, one defined with `define-typed-command!` | The `:` prompt | No | No | [Command mode](command-mode.md), a plugin's own docs |
| **Script function** | `stdlib/git-toplevel`, one a plugin defines with `define-function!` | A script | No | Yes | [Standard Library](standard-library.md), a plugin's own docs |
| **Editor function** | `buffer-text`, `edit-text!`, `bind-key!` | A script | No | No | The Plugin API pages, the [Language Server API](lsp-api.md) and [Importable Libraries](libraries.md) |

An editor command takes what a key press supplies: the pane, then an optional count and extend flag. A script runs an editor command, built in or defined by a plugin, with `call!`: `(call! "move-left" pane)`.

A few built-in commands also act with a character or pattern that the key press asks for. A script passes it as an argument: `(call! "search-forward" pane "foo")` searches as if you had typed `foo` at the `/` prompt. [Calling other commands](../writing-plugins/commands.md#calling-other-commands) lists them. To search without moving anything, use [`buffer-search`](plugin-api/buffers.md).

A script function is how a plugin, or `init.scm`, shares a procedure with other code. It takes the arguments its definition gives it, and other code reaches it by name with `call!`: `(call! "stdlib/git-toplevel")`. No key runs it.

An editor function takes the arguments its entry lists. Something is an editor function rather than a command when it needs arguments a key press can't supply, or only makes sense as a step inside your own command.

The standard procedures, the SRFIs' and your own `define`s are plain Scheme procedures, not editor functions.

## Conventions

### Names and signatures

- A function whose call changes something (editor state, a registration, a process, a file) ends in `!`. Reads, and functions that only build a value like `debounce`, don't.
- A call that acts on a picker, a popup, a menu, the drawer or the completion menu starts with that word, so each one's calls sort together: `picker-push!`, `popup-close!`, `menu-show!`, `drawer-update-list!`, `completion-accept!`.
- A call on a buffer or a pane takes it first. A call on a whole language takes the language first, then what it names there: `(set-signs! buffer source signs)`, `(set-hook-triggers! language source chars)`.
- In a signature, `[#:kw value]` is an optional keyword argument, and its entry, or the section the entry links to, gives the default. A keyword that takes `#t` or `#f` defaults to `#f`. A keyword shown without brackets is required. The brackets belong to the notation: in code, `[` and `]` read as parentheses.
- Optional values are keywords, never a positional `#f` placeholder. The exception is `define-language!`, whose extensions, globs, and shebangs are positional lists you can drop from the end.
- A keyword shown with a literal value, such as `[#:in-scope #t]`, takes that value or its default. Leaving the keyword out gives the default.
- An entry that mentions no result returns nothing to rely on.

### Buffer and pane values

Two opaque values name what a call acts on:

- A **buffer value** names a buffer. You get one from `(buffers)`, `open-buffer!` and `(pane-buffer pane)`, and as the argument of a hook about a buffer.
- A **pane value** names a pane, together with the buffer it showed when the value was made. You get one as a command's leading argument, from `(focused-pane)`, `(panes)` and `(buffer-panes buffer)`, and as the argument of a hook about a pane.

[Buffers, panes & selections](plugin-api/buffers.md) lists the calls that give and read them.

In a signature, the parameter's name says which one a call takes:

- `buffer` takes a buffer value, or a pane value, which stands for its buffer. A command passes its `pane` straight to `buffer-text`.
- `pane` takes a pane value only, and the call acts through that pane. It raises if the pane has closed or has moved to another buffer. Where an entry says `pane` must be the focused pane, it also raises when it isn't.

A malformed argument is reported before either refusal.

Compare two values of one kind with `equal?`. Two pane values on the same buffer are not equal, so use buffer values to compare buffers or to key a hashmap of per-buffer state: `(pane-buffer pane)` gives a pane's buffer.

### Positions

- Lines, columns, and char offsets are 0-based everywhere. Add 1 only to show a line number to the user.
- `'start-char`/`'end-char` are char offsets into a whole text: the buffer, or a text you passed in, such as the new side of a `diff-lines` word span. `'start-char-col`/`'end-char-col` are char columns within one line, such as a virtual line's `'segments`.
- A char offset runs from 0 to the length of the text. The length is where a range ends, and a jump to it lands on the last character. Something attached to a character, like an inlay hint, needs an offset below it.
- One character can span several char offsets: a letter with its combining marks, an emoji sequence. An offset inside such a character moves to the whole character:
  - a jump or a `'before` inlay hint lands on its start;
  - an `'after` inlay hint lands after it;
  - a range widens to cover it.
- A position your plugin computes for a buffer raises when out of range. A position from outside, such as a language server's answer or a file on disk, may be out of date:
  - a column past the end of its line moves to the line's end;
  - a line past the end of the text gives `#f` (`lsp-position->char-offset`, `lsp-range->char-range`, `goto-location!`) or makes the whole call raise (`apply-text-edits!`, `apply-workspace-edit!`).

### Values

A value with named or optional fields that you pass in or get back (a decoration entry, a diagnostic, a request error, a plugin's `#:config`) is a [SRFI 146](https://srfi.schemers.org/srfi-146/srfi-146.html) hashmap with symbol keys. `hash` builds one from keys and values in turn, with the default comparator: `(hash 'line 0 'text "!" 'scope "error")`. Read a field with `(hashmap-ref d 'message)`.

| Call | Effect |
|------|--------|
| `hash` | `(hash key value ...)`{.sig} A hashmap of the keys and values given in turn, with the default comparator |

A field with no value is `#f`, as is a call's result when there is nothing to return.

Three kinds of value take another shape, and each entry says which it uses:

- A fixed pair or short list, read in order, where the parts need no names: a picker item `(display . payload)`, a `string-matches` match `(start . end)`, a `syntax-captures` entry `(name start-char end-char)`, an `#:env` pair `("KEY" . "VALUE")`.
- JSON for a language server keeps the protocol's own field names, as strings. A server's answer is a JSON handle (see [JSON handles](lsp-api.md#json-handles)), where JSON `null` reads as the symbol `null`. What you build for a server is a hashmap with string keys: the `lsp-*-params` results (`(hashmap-ref (lsp-position-params pane) "position")`) and a completion item (`"insertText"`).
- A selection from `pane-selections` is read with the `selection-*` calls. A picker's keymap is a hashmap with key-spec string keys.

A value from a fixed set of names (a mode, a hook name, a log level) is a symbol, like `'insert`. A symbol the editor hands you is `eq?` to the same one you wrote.

An option's value is the exception. An option that takes one of a fixed set of names, such as `indent-style`, uses a string both ways: `get-option` returns `"soft"`, and `set-option!` and `set-buffer-option!` refuse `'soft`.

### Widget tokens

Every UI opener (`popup-show!`, `menu-show!`, `drawer-show-list!`, `picker-show!`, `picker-show-live!`) returns a token, which every call that closes or changes that widget takes.

- A stale token (the widget already closed or was replaced) makes the call a no-op, or makes it return `#f` where its entry says so. A late callback can never touch someone else's widget.
- An opener returns `#f` when the open was dropped before it could happen, and `#f` is a stale token too.
- A menu's or a drawer's callback is passed its widget's token, and gets `#f` in place of a payload once the widget closes without a choice: see [Menus](plugin-api/ui.md#menus) and [The drawer](plugin-api/ui.md#the-drawer).

### Where a call may run

It depends on what the call touches:

- Calls that read or change a live buffer, pane, selection, or widget raise at the top level of `init.scm` and in a plugin body loaded at startup, since nothing is on screen yet. So do calls that start background work that calls you back later (`after!`, `spawn-async!`, `path-programs`) and the calls that stop it (`cancel-timer!`, `cancel-async!`). Call them from a command, hook, timer, callback, or [language script](../configuration.md#language-scripts).
- Registrations raise inside a command, hook, timer, callback, or language script. Call them at the top level of `init.scm` or in a plugin body. They are `bind-key!` and its variants without `#:keymap`, `define-command!`, `define-function!`, `define-typed-command!`, `register-hook!`, `register-lsp-notification-hook!`, `register-completion-source!`, `register-text-formatter!`, `define-language!` and `configure-language!`.
- `load-plugin!` works only at the top level of `init.scm`. `declare-plugin!` works there and in a plugin's own `manifest.scm`.

### When a call takes effect

Most calls act at once, and raise when they can't. These are applied once your code returns:

- `bind-key!`, `unbind-key!` and their variants, `attach-keymap!` and `detach-keymap!`;
- `define-language!`, `configure-language!`, and `set-buffer-option!` for `language`;
- `register-completion-source!` and the trigger character setters;
- language server registrations and server lists.

Each still raises at the call for a malformed argument. A problem that shows only when the call is applied is reported in `:messages`, after the rest of your code has run: a key bound to a command nothing defines, a keymap with nothing bound into it, a setting for a language no one defined, trigger characters for a source that is not registered.

### Runs

A run is everything one event starts:

- the command a key or the `:` prompt runs, along with every command it `call!`s;
- one hook, timer or callback;
- one language script, for one buffer;
- loading `init.scm` and its plugins at startup.

A file lock and a language server registration both go by the run that made them: see [File locks](libraries.md#file-locks) and [Registrations and server lists](lsp-api.md#registrations-and-server-lists).

### Callbacks

A procedure you hand over to be called later (a hook handler, a callback, a `#:render`) must take the arguments its call's entry lists, and the call that takes it raises at once when it can't.

- A lambda with a fitting rest or optional parameter is accepted, as is an editor function.
- An `on-before-buffer-save` handler is the exception: it must take one argument or two, not both.
- `define-function!` checks only that its `proc` is a procedure. `define-command!` and `define-typed-command!` also raise for a procedure that needs more than the three arguments a command is given.

### Ranking

Settings, key bindings, languages and their settings, grammars and text formatters rank by whose behalf they are made: the user's beat a plugin's, and a plugin's beat HUME's own. Of two values from the same rank, the later wins.

- Code acts for the user in `init.scm`, in the user's language scripts, at `:set`, and in any command run from a key or the `:` prompt, including one a plugin defined, along with the hooks, timers and callbacks that code sets up.
- A plugin's body acts for the plugin, as do the hooks, timers and callbacks the body sets up.

The options `set-buffer-option!` writes on a buffer rank one step finer. What the user does by hand, at `:set buffer` or in a command run from a key or the `:` prompt, with the timers and callbacks that command sets up, beats what `init.scm`, its hooks and the user's language scripts set. [Which value wins](../configuration.md#which-value-wins) lists the order.

### Script time budget

A script that runs past `script-init-budget-ms`/`script-command-budget-ms` (see [Global options](settings.md#global-options)) stops where it is, and none of its error handlers run.

- HUME's own waits don't count: running a program and waiting for it, deleting or replacing a directory tree (`remove-dir!`, `replace-dir!`), resolving paths with `first-path-outside`, and opening a grammar.
- Everything else the script does counts.
