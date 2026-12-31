# Commands & Keys

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

## Commands

| Call | Effect |
|------|--------|
| `define-command!` | `(define-command! name doc proc [#:repeatable bool] [#:inline-output bool])`{.sig} Register `name` as an editor command that runs `proc`. `#:repeatable #t` lets `.` repeat it, and `#:inline-output #t` lets it write to the terminal. See [Command definitions](#command-definitions) |
| `define-function!` | `(define-function! name doc proc [#:inline-output bool])`{.sig} Register `name` as a script function, which `call!` runs with the arguments it is given. `#:inline-output` works as it does for `define-command!`. See [Command definitions](#command-definitions) |
| `define-typed-command!` | `(define-typed-command! name doc proc [#:aliases names] [#:inline-output bool] [#:complete source] [#:usage text])`{.sig} Register `name` as a typed command, reachable as `:name`, that runs `proc`. `#:aliases` lists its other names, `#:complete` names a completion source for its argument, and `#:usage` says how its argument is written. See [Command definitions](#command-definitions) |
| `call!` | `(call! name arg ... [#:count n] [#:extend bool])`{.sig} Run an editor command (built-in or Scheme-defined) or a script function, activating its plugin on demand, and return its result. See [Calling a command](#calling-a-command) |
| `run-command-as-key!` | `(run-command-as-key! pane name)`{.sig} Run editor command `name` on `pane` as pressing a key bound to it would, once your code has returned. See [Running a command as a key](#running-a-command-as-a-key). `pane` must be the focused pane |
| `on-next-char!` | `(on-next-char! callback)`{.sig} Call `callback` with the next key typed as a character, or with `#f` when that key isn't one |
| `command-plugin` | `(command-plugin name)`{.sig} The id string of the plugin that registered editor command or script function `name`, loaded or not. `"user"` when the top level of `init.scm` defined it. `"hume"` for a built-in command and for a command HUME's runtime files define. `#f` for a name that is neither a command nor a script function |
| `name-exists?` | `(name-exists? name)`{.sig} `#t` if your code can use `name`, `#f` otherwise. See [Checking a name](#checking-a-name) |
| `key-commands` | `(key-commands buffer)`{.sig} The editor commands a key can run in `buffer`, in the current mode, as a list of hashmaps of `'name`, `'keys` and `'doc`. See [Listing commands](#listing-commands) |

[Editor commands](../../writing-plugins/commands.md#editor-commands), [Typed commands](../../writing-plugins/commands.md#typed-commands), [Script functions](../../writing-plugins/commands.md#script-functions), [Calling other commands](../../writing-plugins/commands.md#calling-other-commands), and [Reading characters](../../writing-plugins/input.md#reading-characters) show `define-command!`, `define-typed-command!`, `define-function!`, `call!`, and `on-next-char!` with examples.

### Command definitions

`proc` declares the leading arguments it wants:

- For `define-command!`: `()`, `(pane)`, `(pane count)` or `(pane count extend)`.
  - `pane` is the pane the command was invoked through.
  - `count` is the count typed before the key, `0` when none was typed.
  - `extend` says whether the command is asked to extend the selection: Extend mode is active, or the key was pressed with `Ctrl` for a one-shot extend.
- For `define-typed-command!`: `()`, `(pane)`, `(pane arg)` or `(pane arg force)`.
  - `arg` is the text typed after the command's name, a string, or `#f` when there is none.
  - `force` says whether `!` was appended.
  - A `proc` without `arg` refuses an argument, and a `proc` without `force` refuses `!`.
- For `define-function!`: the arguments `call!` is given.

`doc` is one line. The key-hint box shows its first 50 columns beside a key bound to the command, and the `:` prompt shows a typed command's doc beside its name, so start it with a short summary.

The keywords:

- `#:repeatable #t` (`define-command!` only): `.` repeats the command. It can't be combined with `#:inline-output`. See [Dot-repeat](../../writing-plugins/commands.md#dot-repeat).
- `#:inline-output #t`: the command writes to the terminal. The first time it prints, the editor's screen gives way to its output, and HUME waits for a key press before returning to the editor. `run-inline-output!` works only inside such a command.
- `#:aliases names` (`define-typed-command!` only): a list of other names that run the command from the `:` prompt.
- `#:complete source`: the name of the completion source for the command's argument, either a `'minibuf` source from `register-completion-source!` or a [built-in one](completion.md#built-in-sources).
- `#:usage text`: how the argument is written, shown after the command's name on the `:` prompt.

`#:complete` and `#:usage` raise for a `proc` that takes no `arg`. An editor command or script function name must be lowercase. `define-command!` and `define-typed-command!` raise for a name already taken, an alias included, and `define-typed-command!` for a name it lists twice.

### Calling a command

What `call!` passes on depends on what it runs:

- An editor command takes `pane` first, and the count and extend flag as `#:count` and `#:extend`, written after every other argument. With no `#:count`, or `#:count 0`, it runs as when no count is typed; with no `#:extend`, it does not extend.
  - A built-in command takes the character or pattern after `pane`, for the few that need one. A count written there raises.
  - A command a script defined is passed as many of `pane`, the count and the extend flag as its `proc` declares, as from a key, then the arguments between `pane` and the keywords. A command whose `proc` declares none needs no `pane`.
- A script function takes its arguments as they are, keywords included.
- A command that runs only from a key, such as `pipe`, raises.

See [Calling other commands](../../writing-plugins/commands.md#calling-other-commands).

What `call!` returns:

- For a built-in command, `#f` when the command refused, such as a find that found nothing, and `#t` otherwise.
- For a command or function a script defined, what its body returns.

### Running a command as a key

`run-command-as-key!` runs the command as a key press does:

- a command that takes a character or a pattern asks for it;
- a command that runs only from a key, such as `pipe`, runs;
- it extends the selection in Extend mode, and `.` repeats it;
- it runs with no count or register;
- what it sets ranks as set by hand, even when a hook calls `run-command-as-key!`. See [Which value wins](../../configuration.md#which-value-wins).

It raises for a name that is no editor command. When `pane` has closed or lost focus by the time your code returns, the command does not run and an error says why.

### Checking a name

`name-exists?` is `#t` for:

- a command or script function `call!` reaches: built-in, Scheme-defined, or a not-yet-loaded plugin's, but not a key-only command such as `pipe`;
- a name one of HUME's libraries exports, an [importable](../libraries.md) one included: an editor function, `call!` included, or a form such as `bind-keys!`.

It is `#f` otherwise, including for a standard or SRFI procedure and for your own `define`s. Nothing is evaluated to answer.

### Listing commands

In each `key-commands` entry:

- `'name` is the command;
- `'keys` is a list of the key sequences that run it, each written as `bind-key!` takes it;
- `'doc` is the first line of its doc.

The commands that keys run come first, ordered by their first key. After them, ordered by name, comes each editor command no key runs, built in or a plugin's, with no keys. Script functions are never listed. Insert-mode keys are left out, and so is a built-in command that works only in Insert mode, unless a key runs it.

## Key bindings

| Call | Effect |
|------|--------|
| `bind-key!` | `(bind-key! mode key cmd [#:keymap name])`{.sig} Bind `key` to editor command `cmd` in `'normal`, `'insert`, `'extend`, or `'command` mode; an `'insert` or `'command` binding is a single key. With `#:keymap`, the binding goes in keymap `name`, created by the first key bound or unbound in it. See `attach-keymap!` below, and [Keys for one buffer](../../key-bindings.md#keys-for-one-buffer) for a working example |
| `unbind-key!` | `(unbind-key! mode key [#:keymap name])`{.sig} Unbind `key` for the calling code and everything ranked below it: a plugin's unbind removes HUME's binding but leaves the user's, and the user's keeps any plugin from binding it again. With `#:keymap`, it also turns off the key's global binding in the buffers keymap `name` is attached to |
| `bind-keys!`<br>`unbind-keys!` | `(bind-keys! mode [#:keymap name] (key cmd) ...)`{.sig} `(unbind-keys! mode [#:keymap name] key ...)`{.sig} Batched forms of the two above |
| `attach-keymap!` | `(attach-keymap! buffer name)`{.sig} Turn on keymap `name` in `buffer`, ahead of the keymaps attached before it (a keymap already attached keeps its place). A name with no key bound or unbound in it logs a warning and does nothing |
| `detach-keymap!` | `(detach-keymap! buffer name)`{.sig} Turn off keymap `name` in `buffer`; a name with no key bound or unbound in it logs a warning |

See [Key Bindings](../../key-bindings.md) for the key-string grammar and full examples, and [Keys for one buffer](../../key-bindings.md#keys-for-one-buffer) for keymaps.
