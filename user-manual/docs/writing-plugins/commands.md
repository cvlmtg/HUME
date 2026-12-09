# Commands

## Defining commands

Two verbs, matching the two kinds of command described in [Command mode](../command-mode.md):

```scheme
(define-command! "command-name"
  "One-line description of what the command does."
  (lambda ()
    ...))

(define-typed-command! "typed-command-name"
  "One-line description of what the command does."
  (lambda ()
    ...))
```

`define-command!` registers an editor command: bind it to a key or run it with `call!`. The `:` prompt never reaches it. `define-typed-command!` registers a typed command, reachable only as `:typed-command-name`, never from a key or `call!`.

Command names follow these rules:

- Start every `define-command!` name of a plugin with one shared prefix and `/`, such as `git-diff/toggle-inline-diff`, so plugins never collide. The prefix is usually the plugin's name, but only has to be unique. Typed command names take no prefix. The examples on this page use `my-plugin/`.
- Names ignore case: `:Hello`, `:HELLO` and `:hello` run the same command. `define-command!`, `define-typed-command!` and `declare-plugin!` raise for a name already taken, and two names that differ only in case collide.
- An editor command name must be lowercase: `define-command!` and `#:commands` raise for any other. A typed command name may use any case, and `:` Tab completion fills in the spelling it was defined with.
- A typed command name starts with a letter, `-` or `_` and continues with letters, digits, `-` or `_`. `b` followed only by digits is taken, since `:b2` switches to buffer 2. `define-typed-command!` and `#:typed-commands` raise for any other name.

A command's lambda declares the leading arguments it wants, `pane` always first:

- An editor command takes `()`, `(pane)`, `(pane count)` or `(pane count extend)`. `pane` is the pane the command was invoked through, `count` the key press's count prefix (`0` means no count was typed), and `extend` whether Extend mode is active.
- A typed command takes `()`, `(pane)`, `(pane arg)` or `(pane arg force)`. `arg` is the text typed after the command name (a string, or `#f` if none), and `force` whether `!` was appended. Without `arg`, the command rejects an argument; without `force`, it rejects `!`. A lambda with a rest parameter receives both.

Declare only as many leading arguments as the command uses: one that only touches selections takes `(pane)`, not `(pane count extend)`.

A command that writes to the terminal (an installer, a git operation) takes `#:inline-output #t`, with either verb:

- The first time the command prints something, the editor's screen gives way to its output. A run that prints nothing (an up-to-date check, a validation error) never shows an empty screen.
- Once something is printed, HUME waits for a key press before returning to the editor.
- While the output is on screen, `Ctrl-c` interrupts the running program and never quits HUME.
- This holds however the command is reached: a key binding, `:`, or, for an editor command, `call!` from another command's body, a hook or a timer. A command `call!`'d from inside another `#:inline-output` command shares its output screen and key press prompt.

Inside such a command, what the command writes to the current output port, with `display`, `write` or `newline`, reaches the terminal, and so does the output of a program `run-inline-output!` runs. `run-inline-output!` raises outside such a command, `init.scm` included, and text written outside one becomes messages (see [Output](../scripting.md#output)).

```scheme
(define-command! "my-plugin/fetch-config"
  "Clone the team config repo into the data directory."
  (lambda ()
    (run-inline-output! "git" (list "clone" "--"
                                     "https://github.com/team/hume-config.git"
                                     (path-join (data-dir) "config"))))
  #:inline-output #t)
```

[Filesystem and processes](files-and-processes.md) covers the other ways to run a program.

An editor command that `.` should repeat takes `#:repeatable #t`; see [Dot-repeat](#dot-repeat).

## Calling other commands

Use `(call! ...)` to run other commands from a plugin:

```scheme
(define-command! "my-plugin/delete-and-deselect"
  "Delete the selection, then collapse the cursor."
  (lambda (pane)
    (call! "delete-selection" pane)
    (call! "collapse-selection" pane)))
```

`call!` runs any editor command, built in or defined by a script, except `repeat-last-action` and `pipe`, which run only from a key. It activates the target command's plugin on demand.

A built-in command needs a pane to run on, so `call!` of one raises while `init.scm` and the plugins loaded at startup run. Call it from a key binding, a hook or a command.

The first argument after the name is the pane the command acts through: `(call! "delete-selection" pane)`, `(call! "move-right" pane 5)`.

- Most built-in commands act through whatever pane the value names, focused or not, as long as that pane still exists and still shows the buffer the value names. A few need the focused pane; [Editor Commands](../editor-commands.md) lists them.
- A command defined by a script receives the arguments it declares, so pass on the `pane` your command was given.

What `call!` returns:

- For a built-in command, `#f` when the command refused (a too-small split, the last pane, a find or text object that found nothing, …) and `#t` otherwise. `#t` means nothing was refused, not that anything changed.
- For a command defined by a script, whatever its body returns.

`call!` raises for a name it can't reach, and for a `pane` that doesn't resolve for that command.

Every editor command, built in or defined by a plugin, is reached through `call!`: no command is also a Scheme procedure. [Editor Commands](../editor-commands.md) lists the built-in ones.

::: warning `call!` can't run typed commands
Typed commands like `write`, `quit`, or `edit` are not reachable through `call!`. Calling one raises, naming the `:` command to type instead, so `(call! "write")` will not save.
:::

When you forward a `count`:

- `0` means no count was typed, and leaving the count out means one. `move-down` and `move-up` use this to choose between visual-line and buffer-line movement: `(call! "move-down" pane)` moves one buffer line, while `(call! "move-down" pane 0)` moves like a bare `j`.
- A key-bound command that forwards its own `count` behaves like a built-in key binding.
- A negative count raises.

A few built-in commands take one more argument after the optional count and extend flag: what the command acts with. A key press asks for it; a script passes it.

- `find-forward`, `find-backward`, `till-forward`, `till-backward`, `replace`, `surround-add`, and `surround-select` take a Scheme character: `(call! "find-forward" pane #\x)`, `(call! "find-forward" pane 2 #\x)`. The character is required: to use one the user types, read it with [`on-next-char!`](input.md#reading-characters) and pass it on. Convert a one-character string with `(string-ref s 0)`.
- `search-forward`, `search-backward`, and `sift-within` take a pattern, and work as if you had typed it at their prompt and pressed `Enter`, without opening the prompt. The pattern is required: to use one the user types, read it with [`prompt!`](input.md#reading-a-line-of-text) and pass it on. `call!` returns `#f` when:
  - a search finds no match. The pattern still becomes the current search, as after `Enter`.
  - the pattern is invalid or empty. This is also reported in `:messages`, and the current search stays as it was.
  - `sift-within` finds no match.

`call!` raises an error for a string passed to a character command, a character passed to a pattern command, or an argument passed to a command that takes none.

Together, these make a command that removes trailing spaces and tabs from the selected lines, or from every line when no selection covers whole lines:

```scheme
(define-typed-command! "trim-trailing"
  "Remove trailing spaces and tabs."
  (lambda (pane)
    (when (selections-charwise? pane)
      (call! "select-all" pane))
    (when (call! "sift-within" pane "(?m)[ \t]+$")
      (call! "delete-selection" pane)
      (call! "keep-primary-selection" pane))))
```

When nothing matches, `sift-within` leaves the selections as they were and returns `#f`, so the `when` keeps the command from deleting them.

## Register prefix

To make the following `(call! …)`s in a command body target a register, call `set-register-prefix!` with a one-character register name (`0`–`9`, `k`, `c`, `b`; see [Register prefix](../copy-and-paste.md#register-prefix) for what each one holds):

```scheme
(define-command! "my-plugin/paste-kill-ring-after"
  "Paste the kill-ring head after the selection (same as \"kp)."
  (lambda (pane)
    (set-register-prefix! "k")
    (call! "paste-after" pane)))
```

The prefix persists for the rest of the command body.

The black hole register (`"b"`) discards a selection without touching the kill ring or clipboard, for a command that throws text away as a side effect:

```scheme
(define-command! "my-plugin/delete-without-clobbering"
  "Delete the selection without overwriting the kill ring (same as \"bd)."
  (lambda (pane)
    (set-register-prefix! "b")
    (call! "delete" pane)))
```

## Dot-repeat

An editor command that `.` should repeat takes `#:repeatable #t`. `define-typed-command!` has no such keyword, since dot-repeat has no meaning for a `:` command, and `#:repeatable` and `#:inline-output` exclude each other:

```scheme
(define-command! "my-plugin/delete-and-repeat"
  "Delete the current selection; dot-repeatable."
  (lambda (pane)
    (call! "delete-selection" pane))
  #:repeatable #t)
```

`.` repeats a `#:repeatable` command with its first run's `count`, `0` included, unless you type a count before `.`.

When the command asks the user for something (`on-next-char!`, `picker!`, `live-picker!`, `prompt!`, `show-menu!`), `.` hands it the same answer instead of asking, and the command decides again what to do with it. This covers questions its callbacks ask, and a `#:repeatable` command bound to an Insert-mode key.

- Anything else that asks the user while a change is recorded (a non-repeatable command bound in Insert mode, a hook, a timer) ends the change there: `.` repeats only what came before.
- A `picker!` pick or `show-menu!` choice is matched by its text in the list the command builds this time, so the second of two "foo" items stays the second. A `live-picker!` pick, or one from a `picker!` that got items after it opened (`#:pending`, `picker-push!`, `picker-source-spawn!`), reuses its original payload, which a configuration reload forgets.
- A picker is repeated through the binding of the key that closed it, called with the item it got the first time, without opening the picker.
  - Bindings that left the picker open (moving the selection, say) are not repeated.
  - The closing binding runs again in full, including whatever it did before its `picker-close!`, so call `picker-close!` before anything else.
  - A picker closed by anything but one of its bindings repeats only its `#:on-close`.
- A `show-drawer-list!` pick is never recorded, and its callback is not part of the change.
- `.` raises an error when the re-run:
  - asks for something different or more than the first run did;
  - can't find the picked item or a forgotten payload;
  - opens a picker whose keymap doesn't bind the key that closed it the first time.
