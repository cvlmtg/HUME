# core:classic-paste

Opt-in "GUI-style" copy/paste split: `p`/`P` paste from the kill-ring and `Ctrl-v`/
`Ctrl-Shift-v` paste from the OS clipboard. This replaces HUME's default smart-`p`, which
adds text copied in another application to the kill ring and pastes the ring head
([Copy & Paste](https://cvlmtg.github.io/HUME/copy-and-paste.html)). The plugin also sets
`clipboard-joins-ring` to `never`, so no key brings that text into the ring.

## Usage

```scheme
(load-plugin! "core:classic-paste")
```

- **Depends on:** nothing.
- **Activates on:** `load-plugin!`. It exists to bind keys, so it has no `manifest.scm`
  (see the [core plugins index](../README.md#loading-model)).
- **User docs:** [core:classic-paste](https://cvlmtg.github.io/HUME/core-plugins/classic-paste.html).

## Key bindings

All four are bound in Normal mode.

| Key | Command | Effect |
|---|---|---|
| `p` | `classic-paste/ring-after` | Paste the kill-ring head after the selection, as `"kp` does |
| `P` | `classic-paste/ring-before` | Paste the kill-ring head before the selection, as `"kP` does |
| `Ctrl-v` | `classic-paste/clipboard-after` | Paste the OS clipboard after the selection, as `"cp` does |
| `Ctrl-Shift-v` | `classic-paste/clipboard-before` | Paste the OS clipboard before the selection, as `"cP` does |

## How it works

Each command calls `set-register-prefix!` (`"k"` for the kill-ring head, `"c"` for the OS
clipboard) and then `call!`s the built-in `paste-after` or `paste-before` with the count
it was given, so `3p` pastes three copies. The prefix applies to every `call!` after it in
the same command body and ends with that body, so no state carries over to the next
keypress. Each command is therefore the same paste as the register-prefixed form in its
table row.

The plugin's `set-option!` ranks as a plugin's, so a `clipboard-joins-ring` the user sets
in `init.scm` or with `:set` wins over it, whichever runs first.

## Known limitations

- **`Ctrl-Shift-v` needs the kitty keyboard protocol.** A legacy terminal encodes it the
  same as `Ctrl-v`, or the terminal emulator intercepts it as its own paste shortcut, so it
  may never reach HUME. `Ctrl-v` arrives under both encodings.
