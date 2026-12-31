# Commands

## The three kinds of command

A plugin, or your `init.scm`, can define three kinds of command. They differ in who runs them:

| Kind | Define it with | Runs from | Use it for |
|------|----------------|-----------|------------|
| [Editor command](#editor-commands) | `define-command!` | a key, or a script with `call!` | an action on the text or the editor |
| [Typed command](#typed-commands) | `define-typed-command!` | the `:` prompt only | something the user asks for by name, often with an argument |
| [Script function](#script-functions) | `define-function!` | a script with `call!` only | a procedure your plugin offers to other plugins and to `init.scm` |

Here is one of each:

```scheme
;; An editor command: bind it to a key.
(define-command! "my-plugin/delete-and-deselect"
  "Delete the selection, then collapse the cursor."
  (lambda (pane)
    (call! "delete-char-forward" pane)
    (call! "collapse-selection" pane)))

;; A typed command: the user types :greet Ada.
(define-typed-command! "greet"
  "Print a greeting."
  (lambda (pane arg)
    (log! 'info (string-append "Hello, " (or arg "world")))))

;; A script function: other code runs (call! "my-plugin/greeting" "Ada").
(define-function! "my-plugin/greeting"
  "Build a greeting for a name."
  (lambda (name)
    (string-append "Hello, " name)))
```

The sections below cover what the three have in common, then each kind in turn.

## What they have in common

- **Shape**: a name, a one-line description and a lambda, then optional keywords. What the lambda can take and which keywords there are depend on the kind.
- **Place**: define them in the plugin's [body](../writing-plugins.md#the-plugin-body) or at the top level of `init.scm`. Inside a command, a hook or a callback, a definition raises.
- **Names**: upper and lower case are the same, and all three kinds share one set of names. Defining a name already taken raises, a built-in command's name included, and so does listing one in `declare-plugin!`.
- **Output**: `#:inline-output #t` lets any of them write to the terminal, as described next.

### Terminal output

A command or function that writes to the terminal (an installer, a git operation) takes `#:inline-output #t`:

- The first time it prints something, the editor's screen gives way to its output. A run that prints nothing (an up-to-date check, a validation error) never shows an empty screen.
- Once something is printed, HUME waits for a key press before returning to the editor.
- While the output is on screen, `Ctrl-c` interrupts the running program and never quits HUME.
- This holds however it is reached: a key binding, the `:` prompt, or `call!` from another command's body, a hook or a timer. A command `call!`'d from inside another `#:inline-output` command shares that command's output screen and key press prompt.

Inside such a command, what it writes to the current output port, with `display`, `write` or `newline`, reaches the terminal, and so does the output of a program `run-inline-output!` runs. Outside such a command, `init.scm` included, `run-inline-output!` raises and written text becomes messages (see [Output](../scripting.md#output)).

```scheme
(define-command! "my-plugin/fetch-config"
  "Clone the team config repo into the data directory."
  (lambda ()
    (run-inline-output! "git" (list "clone" "--"
                                     "https://github.com/team/hume-config.git"
                                     (path-join (data-dir) "config"))))
  #:inline-output #t)
```

[Files & Processes](files-and-processes.md) covers the other ways to run a program.

## Editor commands

An editor command runs when the user presses a key bound to it, or when a script calls it:

```scheme
(define-command! "my-plugin/delete-and-deselect"
  "Delete the selection, then collapse the cursor."
  (lambda (pane)
    (call! "delete-char-forward" pane)
    (call! "collapse-selection" pane)))

(bind-key! 'normal "X" "my-plugin/delete-and-deselect")
```

The description is shown in the key-hint box, which has room for its first 50 columns, so start it with a short summary. [Key Bindings](../key-bindings.md) covers `bind-key!`, and [Calling other commands](#calling-other-commands) covers `call!`.

`define-command!` takes two keywords after the lambda: [`#:repeatable`](#dot-repeat) for a command that `.` should repeat, and [`#:inline-output`](#terminal-output) for one that writes to the terminal. A command can't have both.

### Arguments from a key

The lambda takes `()`, `(pane)`, `(pane count)` or `(pane count extend)`:

- `pane` is the pane the command was invoked through, as a [pane value](../writing-plugins.md#buffer-and-pane-values).
- `count` is the key press's count prefix. `0` means no count was typed.
- `extend` is whether the command is asked to extend the selection: Extend mode is active, or the key was pressed with `Ctrl` for a one-shot extend.

Declare only as many as the command uses: a command that only touches selections takes `(pane)`, not `(pane count extend)`. `define-command!` raises for a lambda that needs more than three arguments, but the lambda can take more as optional ones (see [Arguments only a script passes](#arguments-only-a-script-passes)).

### Naming an editor command

- Start every name with one prefix for the whole plugin and `/`, such as `git-diff/toggle-inline-diff`, so plugins never collide. The prefix is usually the plugin's name, but only has to be unique. The examples on this page use `my-plugin/`.
- The name must be lowercase: `define-command!` raises for any other, and so does `#:commands` in a [manifest](packaging.md).

### Dot-repeat

An editor command that `.` should repeat takes `#:repeatable #t`, which can't be combined with `#:inline-output`:

```scheme
(define-command! "my-plugin/delete-and-repeat"
  "Delete the current selection; dot-repeatable."
  (lambda (pane)
    (call! "delete-char-forward" pane))
  #:repeatable #t)
```

`.` repeats a `#:repeatable` command with its first run's `count`, `0` included, unless you type a count before `.`.

When the command asks the user for something, `.` hands it the same answer instead of asking, and the command decides again what to do with it. The questions are those of [Asking the User](input.md) (`on-next-char!`, `prompt-show!`, `picker-show!`, `picker-show-live!`) and the selection menu of [`menu-show!`](../reference/plugin-api/ui.md#other-ui-widgets). This covers questions its callbacks ask, and a `#:repeatable` command bound to an Insert-mode key.

- Anything else that asks the user while a change is recorded (a non-repeatable command bound in Insert mode, a hook, a timer) ends the change there: `.` repeats only what came before.
- `.` raises an error when the re-run asks for something different or more than the first run did.

[Pickers and dot-repeat](input.md#pickers-and-dot-repeat) has the rules for a pick in a picker, a menu or a drawer.

### Arguments only a script passes

An editor command may take more arguments after `(pane count extend)` as optional ones, through a rest parameter or a `case-lambda` clause (see [Optional and rest arguments](../scripting/scheme-crash-course.md#optional-and-rest-arguments)). A key passes none of them, and a script can pass them with `call!`. A command that asks the user for a value from a key can take that value this way from a script:

```scheme
(define-command! "my-plugin/insert-snippet"
  "Pick a snippet and insert it."
  (lambda (pane count extend . snippet)
    (if (null? snippet)
        (pick-snippet pane)
        (paste-text! pane (car snippet)))))
```

From a key it opens the picker; `(call! "my-plugin/insert-snippet" pane "Hello")` inserts `Hello` without it. The extra arguments go after the pane, before `#:count` and `#:extend`. `pick-snippet` stands for your own picker code, and `paste-text!` pastes text at every selection (see [Editing text](text.md#editing-text)).

## Typed commands

A typed command runs when the user types its name at the [`:` prompt](../reference/command-mode.md). No key and no `call!` reaches it, and `.` never repeats it.

```scheme
(define-typed-command! "greet"
  "Print a greeting."
  (lambda (pane arg)
    (log! 'info (string-append "Hello, " (or arg "world")))))
```

`:greet` prints `Hello, world` and `:greet Ada` prints `Hello, Ada`. The `:` prompt shows the description beside the command's name as you type.

These keywords go after the lambda:

- [`#:usage`](#usage-text) says how to write the argument.
- [`#:complete`](#completing-the-argument) completes the argument on `Tab`.
- [`#:aliases`](#aliases) gives the command other names.
- [`#:inline-output`](#terminal-output) lets the command write to the terminal.

### Arguments from the prompt

The lambda takes `()`, `(pane)`, `(pane arg)` or `(pane arg force)`:

- `pane` is the pane the command was invoked through, as a [pane value](../writing-plugins.md#buffer-and-pane-values).
- `arg` is the text typed after the command name, a string, or `#f` if there is none. Without `arg` in the lambda, the command rejects an argument.
- `force` is whether `!` was appended to the name. Without `force` in the lambda, the command rejects `!`.

Declare only as many as the command uses. A lambda with a rest parameter receives both `arg` and `force`. `define-typed-command!` raises for a lambda that needs more than three arguments.

### Usage text

`#:usage` says how to write the argument, with square brackets around an optional one. The prompt shows it after the command's name once the name is typed. This version of `greet` takes both an argument and `!`:

```scheme
(define-typed-command! "greet"
  "Print a greeting, in capitals with !."
  (lambda (pane arg force)
    (let ((text (string-append "Hello, " (or arg "world"))))
      (log! 'info (if force (string-upcase text) text))))
  #:usage "[<name>]")
```

`:greet` prints `Hello, world`, `:greet Ada` prints `Hello, Ada` and `:greet! Ada` prints `HELLO, ADA`.

The prompt shows its usage as `:greet[!] [<name>]`: `[!]` because the lambda takes `force`, then the `#:usage` text. With `(lambda (pane arg) ...)` it would read `:greet [<name>]`. `#:usage` on a lambda without `arg` raises.

### Completing the argument

`#:complete` makes `Tab` complete a typed command's argument. It takes the name of a completion source, which lists what the argument can be. HUME has a few built in, such as `"path"` for files and directories:

```scheme
(define-typed-command! "insert-file"
  "Paste a file's text at every selection."
  (lambda (pane arg)
    (if arg
        (paste-text! pane (read-file arg))
        (log! 'error "insert-file: which file?")))
  #:complete "path" #:usage "<path>")
```

`:insert-file src/ma` and `Tab` completes the path as `:edit` does. The command receives the text as typed: `Tab` completes after `~/`, but `read-file` does not expand the `~`.

The other built-in sources include `"path-dirs-only"` for directories, `"buffer-name"` for open buffers and `"theme"` for themes. [Built-in sources](../reference/plugin-api/completion.md#built-in-sources) lists them all.

For anything else, register a source of your own and name it. This source offers three names to the `greet` command above:

```scheme
(register-completion-source! "my-plugin:names"
  (lambda (id input cursor)
    (completion-emit! id '("Ada" "Alan" "Grace")))
  #:target 'minibuf #:match 'string)

(define-typed-command! "greet"
  "Print a greeting, in capitals with !."
  (lambda (pane arg force)
    (let ((text (string-append "Hello, " (or arg "world"))))
      (log! 'info (if force (string-upcase text) text))))
  #:complete "my-plugin:names" #:usage "[<name>]")
```

`:greet G` and `Tab` fills in `Grace`; `:greet A` and `Tab` lists `Ada` and `Alan`.

- HUME calls the source's procedure when it needs the list, and the procedure answers by passing the `id` it was given to `completion-emit!`. Build the list there when it can change, from a directory's entries for example.
- `#:target 'minibuf` is required: a `'buffer` source serves Insert mode, and `#:complete` can't use it.
- `#:match 'string` keeps the items that start with what is typed, upper and lower case being different. Without it, an item matches when it contains the typed characters in order.
- Completion only suggests: the user can still type anything, so check `arg` in the command.
- If `Tab` does nothing, check the name: `#:complete` with a name no `'minibuf` source has raises no error.

`#:complete` on a lambda without `arg` raises. [Completion sources](completion.md#completion-sources) covers items with a description and a source that waits for a program, such as one listing git branches.

### Aliases

`#:aliases` gives a typed command other names, usually shorter ones, as `:w` is for `:write`:

```scheme
(define-typed-command! "word-count"
  "Show how many words the buffer has."
  (lambda (pane) ...)
  #:aliases '("wc"))
```

`:wc` now runs `:word-count`. The `:` prompt shows both names in one row. A plugin that loads lazily also lists the alias in its [manifest](packaging.md#aliases-in-the-manifest), so that it works before the plugin has loaded.

### Naming a typed command

- A name takes no prefix: `greet`, not `my-plugin/greet`.
- It starts with a letter, `-` or `_` and continues with letters, digits, `-` or `_`. `b` followed only by digits is taken, since `:b2` switches to buffer 2. `define-typed-command!` raises for any other name, and so does `#:typed-commands` in a [manifest](packaging.md).
- It may use any case: `:Hello`, `:HELLO` and `:hello` run the same command, and `Tab` fills in the spelling it was defined with.
- An alias follows the same rules, and is taken once defined.

## Script functions

A plugin can't load another plugin's Scheme files. A procedure it offers to other plugins and to `init.scm` is a script function:

```scheme
(define-function! "my-plugin/greeting"
  "Build a greeting for a name."
  (lambda (name)
    (string-append "Hello, " name)))
```

Other code runs it with `call!`, which passes it the arguments as given and returns what it returns: `(call! "my-plugin/greeting" "Ada")`.

Define a function when the procedure takes arguments a key press can't supply, or returns a value for its caller.

- Its lambda takes any arguments: a function has no pane, count or extend flag unless it asks for them.
- No key runs it: a key bound to one reports an error, and the command picker doesn't list it.
- Its name must be lowercase. Start it with your plugin's prefix and `/`, as in `my-plugin/greeting`, so plugins never collide.
- [`#:inline-output #t`](#terminal-output), its only keyword, lets it write to the terminal.
- List it in the plugin's `manifest.scm` under `#:functions`, so the first `call!` of it loads the plugin. See [Packaging](packaging.md).

## Calling other commands

Use `(call! ...)` to run other commands from a plugin:

```scheme
(define-command! "my-plugin/delete-and-deselect"
  "Delete the selection, then collapse the cursor."
  (lambda (pane)
    (call! "delete-char-forward" pane)
    (call! "collapse-selection" pane)))
```

`call!` runs any editor command, built in or defined by a script, and any [script function](#script-functions). The exceptions are `repeat-last-action`, `pipe`, `goto-word` and `add-selection-at-word`, which run only from a key. `call!` activates the target's plugin on demand.

To run a command the way pressing its key does, use [`run-command-as-key!`](../reference/plugin-api/commands.md#commands) instead. It runs those four too, and a command that takes a character or a pattern asks the user for it. The command runs once your code has returned, not during the call.

A built-in command needs a pane to run on, so `call!` of one raises while `init.scm` and the plugins loaded at startup run. Call it from a key binding, a hook or a command.

Every editor command and script function, built in or defined by a plugin, is reached through `call!`. None of them is also a Scheme procedure. [Editor Commands](../reference/editor-commands.md) lists the built-in ones.

::: warning `call!` can't run typed commands
Typed commands like `write`, `quit`, or `edit` are not reachable through `call!`. Calling one raises, naming the `:` command to type instead, so `(call! "write")` will not save.
:::

### The pane argument

The first argument after the name is the pane the command acts through: `(call! "delete-char-forward" pane)`, `(call! "move-right" pane #:count 5)`.

- Most built-in commands act through whatever pane the value names, focused or not, as long as that pane still exists and still shows the buffer the value names. A few need the focused pane; [Editor Commands](../reference/editor-commands.md) lists them.
- A command defined by a script receives that pane as its `pane` argument, so pass on the one your command was given. A command whose procedure takes no arguments needs none.

### Return value

What `call!` returns:

- For a built-in command, `#f` when the command refused (a too-small split, the last pane, a find or text object that found nothing, …) and `#t` otherwise. `#t` means nothing was refused, not that anything changed.
- For a command or function defined by a script, whatever its body returns.

`call!` raises for a name it can't reach, and for a `pane` that doesn't resolve for that command.

### Counts

A count and the extend flag are written as keywords, after every other argument: `(call! "move-right" pane #:count 5)`, `(call! "goto-line-end" pane #:extend #t)`.

- Leaving `#:count` out means no count was typed, and so does `#:count 0`. `move-down` and `move-up` use this to choose between visual-line and buffer-line movement: `(call! "move-down" pane)` moves like a bare `j`, while `(call! "move-down" pane #:count 1)` moves one buffer line.
- A key-bound command that forwards its `count`, as in `(call! "paste-after" pane #:count count)`, behaves like a built-in key binding.
- A negative count raises.
- A built-in command raises for a count written without `#:count`.
- A command defined by a script receives the count and the extend flag in the `count` and `extend` arguments it declares, as from a key. A number written without `#:count` reaches it as a separate argument, after those.

### Characters and patterns

A few built-in commands take one more argument after the pane: what the command acts with. A key press asks for it; a script passes it.

- `find-forward`, `find-backward`, `till-forward`, `till-backward`, `replace`, `surround-add`, and `surround-select` take a Scheme character: `(call! "find-forward" pane #\x)`, `(call! "find-forward" pane #\x #:count 2)`. The character is required. To use a character the user types, read it with [`on-next-char!`](input.md#reading-characters) and pass it on. Convert a one-character string with `(string-ref s 0)`.
- `search-forward`, `search-backward`, and `sift-within` take a pattern, and work as if you had typed it at their prompt and pressed `Enter`, without opening the prompt. The pattern is required. To use a pattern the user types, read it with [`prompt-show!`](input.md#reading-a-line-of-text) and pass it on. `call!` returns `#f` when:
  - a search finds no match. The pattern still becomes the current search, as after `Enter`.
  - the pattern is invalid or empty. This is also reported in `:messages`, and the current search stays as it was.
  - `sift-within` would leave no selection: nothing matches, or with `!/` or `k!/` everything does.

`call!` raises an error for a string passed to a character command, a character passed to a pattern command, or an argument passed to a command that takes none.

### Example: trailing whitespace

Together, these make a command that removes trailing spaces and tabs from the selected lines, or from every line when no selection covers whole lines:

```scheme
(define-typed-command! "trim-trailing"
  "Remove trailing spaces and tabs."
  (lambda (pane)
    (when (pane-selections-charwise? pane)
      (call! "select-all" pane))
    (when (call! "sift-within" pane "(?m)[ \t]+$")
      (call! "delete-char-forward" pane)
      (call! "keep-primary-selection" pane))))
```

When nothing matches, `sift-within` leaves the selections as they were and returns `#f`, so the `when` keeps the command from deleting them.

## Register prefix

To make the following `(call! …)`s in a command body target a register, call `set-register-prefix!` with a one-character register name (`0`–`9`, `q`, `k`, `c`, `b`; see [Register prefix](../copy-and-paste.md#register-prefix) for what each one holds):

```scheme
(define-command! "my-plugin/paste-kill-ring-after"
  "Paste the kill-ring head after the selection."
  (lambda (pane count)
    (set-register-prefix! "k")
    (call! "paste-after" pane #:count count)))
```

The prefix persists for the rest of the command body. The command passes its `count` on, so a count typed before its key repeats the paste.

A register the user types before the command's key, as in `"5` and then the key, goes to the first `call!` that yanks, deletes, changes or pastes. The command body can make that call, or a callback of a question the command asks (see [Asking the User](input.md)): the callback of an `on-next-char!`, a `prompt-show!` or a [`menu-show!`](../reference/plugin-api/ui.md#other-ui-widgets) selection menu, or a picker's `#:on-close`.

The black hole register (`"b"`) discards a selection without touching the kill ring or clipboard, for a command that throws text away as a side effect:

```scheme
(define-command! "my-plugin/delete-without-clobbering"
  "Delete the selection without overwriting the kill ring (same as \"bd)."
  (lambda (pane)
    (set-register-prefix! "b")
    (call! "delete" pane)))
```
