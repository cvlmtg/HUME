# Key Bindings

Keys are bound in [`init.scm`](configuration.md), with `bind-key!` and `unbind-key!`:

```scheme
(bind-key! 'normal "ctrl-j" "move-down")
(bind-key! 'normal "space b" "buffer-goto-alternate")
(unbind-key! 'normal "ctrl-j")
```

`bind-key!` takes an editor command's name (as listed in [Editor Commands](reference/editor-commands.md)), never a typed command. There's no way to bind a typed command to a key.

- `bind-key!` binds a key in the given mode (`'normal`, `'insert`, `'extend`, `'command`). An `'insert` or `'command` binding is a single key.
- A `'normal` binding also runs in Extend mode, extending. An `'extend` binding takes the key's place there, and its command extends too.
- `unbind-key!` unbinds a key.

To make a key extend the selection in Normal mode too, as the one-shot `Ctrl-` motions do, bind it to a command of your own that asks for it:

```scheme
(define-command! "my/grow-line" "Grow the selection by a line."
  (lambda (pane count)
    (call! "select-line" pane #:count count #:extend #t)))
(bind-key! 'normal "x" "my/grow-line")
```

When bindings come from several places:

- A binding from your `init.scm` beats a plugin's binding of the same keys, whichever runs first, and a plugin's beats HUME's own.
- Unbinding keys in your `init.scm` removes a plugin's or HUME's binding of them, and no plugin can bind them again. A plugin's `unbind-key!` leaves yours alone.
- Bindings from different places combine under one prefix: your `g x` and HUME's `g g` both work, while binding a bare `g` hides every `g` sequence beneath it.
- Of two bindings of the same keys in your `init.scm`, the later one wins.

To set several bindings at once, use the plural forms:

```scheme
(bind-keys! 'normal
  ("ctrl-h" "select-prev-word")
  ("ctrl-l" "select-next-word"))

(unbind-keys! 'normal "ctrl-j" "ctrl-k")
```

Each plural form batches its singular one, taking one or more `(key cmd)` pairs (bare keys, for `unbind-keys!`) instead of a single one.

## Keys for one buffer

Add `#:keymap` and a name to put a binding in a keymap of its own instead of the global bindings. The first binding or unbinding in a name creates that keymap.

A keymap does nothing until you attach it to a buffer with `attach-keymap!`. `detach-keymap!` turns it off again. This makes `Ctrl-j` and `Ctrl-k` jump between paragraphs in Markdown buffers only:

```scheme
(bind-keys! 'normal #:keymap "markdown-keys"
  ("ctrl-j" "goto-next-paragraph")
  ("ctrl-k" "goto-prev-paragraph"))

(register-hook! 'on-language-set
  (lambda (buffer lang)
    (if (equal? lang "markdown")
        (attach-keymap! buffer "markdown-keys")
        (detach-keymap! buffer "markdown-keys"))))
```

The hook detaches the keymap when a buffer's language changes away from Markdown. Detaching removes only that keymap, so other keymaps attached to the buffer, a plugin's for instance, keep working.

`bind-key!` and `unbind-key!` take `#:keymap` after their other arguments, as in `(unbind-key! 'normal "ctrl-k" #:keymap "markdown-keys")`. The plural forms take it right after the mode.

Unbinding a key in a keymap turns the key off in the buffers the keymap is attached to, its global binding included. With this and the hook above, `Ctrl-e` does nothing in Markdown buffers and works as usual everywhere else:

```scheme
(unbind-key! 'normal "ctrl-e" #:keymap "markdown-keys")
```

- Unbinding the start of a sequence turns off every sequence under it, except those the same keymap binds.
- A key unbound in `'normal` is off in Extend mode too, unless an `'extend` binding in the same keymap, or in one attached later, takes it. Unbinding in `'extend` turns off only `'extend` bindings: the key then runs its `'normal` one, extending.
- A key unbound in `'insert` does what it does with no binding at all: `Tab` indents, a letter types itself.
- An unbound `Ctrl` key, such as `Ctrl-j`, is a `Ctrl` key with no binding of its own: see [Keybind ergonomics](#key-string-grammar).

How HUME looks up keys in a buffer:

- Its attached keymaps come first, most recently attached first, then the global bindings. Attaching a keymap that is already attached keeps its place.
- The first keymap that has the keys, as a binding, as the start of a longer one or as unbound, decides. Binding `g` in a keymap hides the global `g g`, while `G H` in a keymap and the global `G G` both work.
- In Extend mode, each keymap's `'extend` bindings are tried before its `'normal` ones, and both before the next keymap.

Other rules:

- Bind or unbind a key in a name before you attach it. Attaching or detaching a name with no keys bound or unbound in it does nothing and logs a warning in `:messages`.
- Global bindings belong in `init.scm` or a plugin body, but `#:keymap` bindings and attaching work from commands and hooks too.
- Keymap names are shared by every plugin, so a plugin's keymap names start with the plugin's own, like `"my-plugin/keys"`.
- `:reload-config` clears every keymap along with the other bindings. A hook like the one above attaches its keymap again when it runs.

## Falling back to a key's normal Insert-mode behaviour

Binding an Insert-mode key replaces its behaviour outright. `insert-key!` lets a command decide, per keypress, whether to override the key or fall back to what it would otherwise do. It works only from a command bound to an Insert-mode key. This binds `Tab` to complete after a letter and to insert a tab everywhere else:

```scheme
(define-command! "tab-or-complete" "Complete after a letter, else insert a tab."
  (lambda (pane)
    (if (letter-before-cursor? pane)
        (call! "completion-trigger" pane)
        (insert-key! pane "tab"))))
(bind-key! 'insert "tab" "tab-or-complete")
```

`letter-before-cursor?` is a helper you write yourself, not an editor function. See [Insert keys](reference/plugin-api/editing.md#insert-keys) in the Plugin API.

`.` runs an Insert-mode key's binding again at the new cursor. See [Dot-repeat](writing-plugins/commands.md#dot-repeat) for how it treats a binding that asks you for something.

## Keys in the command line

A `'command` binding applies in the `:` prompt and in prompts plugins open, not in search or sift.

- It replaces the prompt's own use of that key, except that an open candidate list keeps the keys it picks candidates with.
- Running a command this way doesn't change what `.` repeats.
- `Ctrl-r`, which inserts a register or the current file's path, is bound this way by default (see [Inserting a register while typing](copy-and-paste.md#inserting-a-register-while-typing)).

For example, `Ctrl-g` inserting the working directory:

```scheme
(define-command! "insert-cwd" "Insert the working directory."
  (lambda (pane) (paste-text! pane (cwd))))
(bind-key! 'command "ctrl-g" "insert-cwd")
```

## Binding a command that reads a character

A command that needs a character typed after its key (find/till motions, `replace`, `surround-add`) waits for it on its own, so you bind it like any other command:

```scheme
(bind-key! 'normal "m s" "surround-add")
```

See [Reading characters](writing-plugins/input.md#reading-characters) for writing a command of your own that reads characters.

## Key-string grammar

A key string is a whitespace-separated list of tokens. Each token is `[modifier-]*key`, where the modifier separator is a dash `-` (not `+`):

| Component | Values |
|-----------|--------|
| Modifiers | `ctrl-`/`c-`, `shift-`/`s-`, `alt-`/`a-`, `super-`, `hyper-`, `meta-` (case-insensitive, repeatable, any order, short and long forms may be mixed) |
| Named keys | `space`, `tab`, `ret` / `enter` / `return` / `cr`, `esc` / `escape`, `lt` (`<`), `backspace` / `bs`, `delete` / `del`, `insert` / `ins`, `home`, `end`, `pageup`, `pagedown`, `up`, `down`, `left`, `right`, `f0`–`f255` |
| Other keys | `capslock`, `scrolllock`, `numlock`, `printscreen`, `pause`, `menu`, `keypadbegin`, `null`; the media keys `mediaplay`, `mediapause`, `mediaplaypause`, `mediareverse`, `mediastop`, `mediafastforward`, `mediarewind`, `mediatracknext`, `mediatrackprevious`, `mediarecord`, `lowervolume`, `raisevolume`, `mutevolume`; a modifier key pressed on its own, `leftshift`, `leftcontrol`, `leftalt`, `leftsuper`, `lefthyper`, `leftmeta`, the same six with `right`, `isolevel3shift` and `isolevel5shift`. Most terminals send these only with the kitty keyboard protocol |
| Single char | Any single Unicode character. Case is preserved (`"G"` and `"g"` are distinct). An uppercase letter and an explicit `shift-` are equivalent (`"ctrl-X"` and `"ctrl-shift-x"` bind the same key). For any other character, write what Shift types on your keyboard: `"!"`, not `"shift-1"`, which is an error |

Examples: `"ctrl-j"`, `"shift-tab"`, `"ctrl-shift-left"`, and multi-key sequences such as `"g e"`, `"m i w"`, `"ctrl-p h"`.

::: tip Keybind ergonomics
You don't have to release `Ctrl` at the right moment in a key sequence. After a `Ctrl` key in a sequence, `Ctrl` is ignored on the later keys:

- With `"ctrl-p h"` bound, `Ctrl-p Ctrl-h` runs it too. Write the later keys without `ctrl-`: `"ctrl-p ctrl-h"` is an error.
- A `Ctrl` key with no binding of its own takes the binding the key has without `Ctrl` and extends the selection: with `"g e"` bound, `Ctrl-g e` and `Ctrl-g Ctrl-e` both extend to the end of the file. If the command can't extend the selection, nothing runs.

The second needs the kitty keyboard protocol. Other terminals can't tell some `Ctrl` keys from `Tab` or `Enter`, so there only a `Ctrl` key with a binding of its own does anything.
:::

::: tip Binding the backslash key
In Scheme string literals `\` is the escape character, so to bind the `\` key write it escaped: `"\\"`, not `"\"`:

```scheme
(bind-key! 'normal "\\" "my-command")
```
:::
