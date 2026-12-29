# Configuration

Options, key bindings, the statusline, plugins, and language servers are all configured in one language, in one file. There's no separate config format to learn: `init.scm` is a Scheme program, so anything you can compute you can configure.

[Scripting Language](scripting.md) describes the Scheme it is written in. New to Scheme? [Scheme Crash Course](scripting/scheme-crash-course.md) covers what you need to read and write it.

Use the `:set` command for changes during a session, and an `init.scm` file for persistent configuration loaded at startup.

Type `:edit-config` to open it. If you don't have one yet, you get an empty buffer, and `:w` creates the file in the right place. `:reload-config` then applies it without a restart.

HUME reads `init.scm` from:

- **macOS / Linux:** `$XDG_CONFIG_HOME/hume/init.scm` (defaults to `~/.config/hume/init.scm`)
- **Windows:** `%APPDATA%\hume\init.scm`

Pass `--config <FILE>` (see [Command-line Flags](cli.md)) to load a different file instead. [Themes](themes.md) and the data directory still resolve from the standard directories above. `:reload-config` re-runs whichever file the session started from, and `:edit-config` opens it. With `--no-config`, `:edit-config` still opens your usual `init.scm`.

## Example init.scm

To start from HUME's starter configuration, copy it from here, type `:edit-config`, paste it and save with `:w`:

<<< @/../../runtime/init.scm.example{scheme}

The same file comes with HUME as `init.scm.example`, in the runtime directory (see [File locations](#file-locations)).

What the plugins it loads give you:

- `core:stdlib`: helpers the other plugins need. Keep it first.
- `core:pickers`: fuzzy pickers for files (`z f`), open buffers (`z b`) and changed files (`z m`), and for the editor commands (`H`), to run one. See [Fuzzy Finder](pickers.md).
- `core:help`: `:help` shows this manual inside HUME, at the entry for a command, a setting or a key. See [core:help](core-plugins/help.md).
- `core:lsp`: language-server features such as hover, go-to-definition, diagnostics and completion. See [Language Servers](lsp.md).
- `core:lsp-install`: `:lsp-install` downloads a language server for you.
- `core:plum`: installs the grammars syntax highlighting needs, and third-party plugins and themes. See [Syntax Highlighting](syntax-highlighting.md).
- `core:git-diff`: marks changed lines in the gutter as you edit.
- `core:undotree`: `:undotree` shows the undo history as a graph.
- `core:markdown`: draws Markdown without its syntax as you edit it. See [core:markdown](core-plugins/markdown.md).

The commented-out lines are optional; [Core Plugins](core-plugins.md) describes each one.

## Splitting init.scm into files

`(include "file.scm")` runs another file's code where the `include` is, as if it were written there. A relative path is taken from the folder of `init.scm`, so files beside it keep a long configuration in parts:

```scheme
(include "keys.scm")
(include "languages.scm")
```

`:reload-config` reads the included files again. See [Splitting code into files](scripting.md#splitting-code-into-files) for more.

## Errors and reloading

If the file does not exist, HUME starts with defaults. If it fails partway through, `:messages` reports the error and everything before it stays applied. A broken line late in the file leaves you half-configured, not back at defaults. Fix it and run `:reload-config` to re-run the file without restarting.

A plugin that fails to load doesn't stop the rest of `init.scm`; see [Recovering from a failed plugin](plugins.md#recovering-from-a-failed-plugin).

::: details What `:reload-config` resets
`:reload-config` starts from a clean slate. Every option, key binding, hook, command, and plugin goes back to its default, then the file runs again. So removing a line from `init.scm` and reloading undoes what it did. Any `:set global`/`:set buffer`/[`:theme`](themes.md) change you made during the session is discarded too, with two exceptions:

- A `:set pane` override stays as you left it.
- An explicit `:set buffer language=<name>` is restored after the reload.

If the file fails partway through this time, you're left with defaults plus whatever ran before the error, as at startup.

Buffers stay open and language servers stay attached across a reload. It behaves as if every open file were closed and reopened. Completion triggers, inline diagnostics, and any per-language setup from a [language script](#language-scripts) or an `on-language-set` hook come back too, without restarting the language server or losing your place in the file.

A file named with `--config` must exist. If it is missing at startup or when you reload, HUME reports an error instead of falling back to defaults. A reload that finds it missing, or that cannot read it or `init.scm`, leaves the configuration you had in force.
:::

## Setting options

Set an option with the `:set` command for runtime changes, or with `set-option!` in `init.scm` for persistent defaults. [Settings](reference/settings.md) lists every option.

### `:set` command

`:set` takes a scope, which is required, and a `key=value` pair:

```
:set global <option>=<value>     set the global default
:set buffer <option>=<value>     override for the current buffer only (takes precedence over global)
:set pane <option>=<value>       override for the current pane only (`wrap-mode` only)
```

For a buffer option (see [Buffer options](reference/settings.md#buffer-options)), `:set global` takes effect at once in every buffer without its own override, not only newly opened ones. `wrap-mode` also accepts `:set pane`, which pins one pane's wrap style above both the buffer and global setting (see [Text wrap](reference/settings.md#text-wrap)).

`:set` changes last for the current session only.

### From `init.scm`

```scheme
(set-option! "gutter-line-numbers" "absolute")
(set-option! "indent-width" 2)
```

`(set-option! "option-name" value)` sets the global default. It works anywhere Scheme code runs: `init.scm`, a plugin body, or a command or hook body.

The value has the type `get-option` returns for that option, and any other type raises an error:

- a boolean, an integer (write `4`, not `"4"`), or a string
- a string for a named value, such as `"soft"` or `"word:80"`
- a list of strings for a word-list option such as `shell`: `'("sh" "-c")`

To set an option for one language only, write a [language script](#language-scripts).

### Which value wins

When an option is set in more than one place, the value furthest down this list is the one in force:

1. HUME's built-in default
2. a plugin's `set-option!`
3. your own global value: `set-option!` in `init.scm`, in a hook it registers or in a language script, `:set global`, or a command you run
4. a language script HUME ships
5. a plugin's `set-buffer-option!`
6. your `set-buffer-option!` in a language script or in a hook `init.scm` registers
7. a buffer value you set by hand: `:set buffer`, or a command you run
8. `:set pane`, which only `wrap-mode` takes

- Lines 4 to 7 are values of one buffer, and any of them beats a global value, whoever set either.
- A line beats the ones above it whichever value comes first. A value that loses is ignored and noted at trace level, which `:messages` shows when `messages-min-severity` is `trace`.
- Within one line, the later value wins.
- A command you run is one run from a key or the `:` prompt, whoever wrote it, a plugin included.

## Language scripts

A language script holds your settings for one language. Name it after the language and put it in a `languages` folder beside `init.scm`. HUME runs it for each buffer that takes the language.

This is `~/.config/hume/languages/markdown.scm`, for 2-space indentation and word wrap in Markdown:

```scheme
(define buffer (language-script-buffer))

(set-buffer-option! buffer "indent-width" 2)
(set-buffer-option! buffer "wrap-mode" "word")
```

`(language-script-buffer)` is the buffer the script runs for. The language's name is the value of the buffer's `language` option, as in `css`, `make` or `cpp`, in the same upper and lower case.

::: warning Use `set-buffer-option!`, not `set-option!`
`set-option!` works in a language script, but it changes the option for every buffer of every language. `set-buffer-option!` changes it for this buffer only.
:::

A language script can also give a language keys of its own. Bind them in `init.scm`, in a keymap with a name:

```scheme
(bind-keys! 'normal #:keymap "markdown-keys"
  ("ctrl-j" "goto-next-paragraph")
  ("ctrl-k" "goto-prev-paragraph"))
```

Then attach the keymap in `languages/markdown.scm`:

```scheme
(attach-keymap! (language-script-buffer) "markdown-keys")
```

The keymap stays attached when the buffer changes to another language. To detach it then, use the hook in [Keys for one buffer](#keys-for-one-buffer) instead of the script.

::: details How language scripts run
- A script runs when a file of its language opens, when a buffer's language changes to it, and for every open buffer on `:reload-config`. It runs before `on-language-set` and `on-buffer-open` handlers.
- Each run starts afresh: a `define` in a script is gone when the run ends, and neither `init.scm` nor another script sees it.
- A script can do what a hook body can. Hooks, commands and global key bindings belong in `init.scm`.
- `(include "file.scm")` takes a path from the script's own folder, so languages can share a file.
- What you set here ranks as if you set it in `init.scm`, so it beats a plugin's value. A plugin's value beats that of a script HUME ships.
- A value you set by hand, with `:set buffer` or a command you run, beats the script's and stays when the script runs again. See [Which value wins](#which-value-wins).
- Options a script set stay when the buffer changes to another language.
- `:messages` reports a script that fails, with its file name. Options it set before the error stay, except `language`. The key bindings it made and the keymaps it attached are dropped.
- With `--config <FILE>`, HUME looks for `languages` beside that file. With `--no-config`, it runs no script of yours.
:::

To run the same code for several languages or for all of them, register an [`on-language-set`](writing-plugins/hooks.md) hook in `init.scm` instead.

### Settings HUME ships

HUME has scripts of its own, for the languages that leave no choice:

- Makefiles and Go files indent with tabs.
- YAML files, Elm, Nim and F# indent with spaces.
- `word-chars` holds `-` in CSS, SCSS and Less, and the punctuation of symbols in Scheme and the other Lisps.

Yours runs after HUME's, so what you set there wins. A global `set-option!` doesn't change these, since a buffer's own value beats the global one. To make `w` stop at each `-` in CSS, for example:

```scheme
; languages/css.scm
(set-buffer-option! (language-script-buffer) "word-chars" "")
```

## Key bindings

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

### Keys for one buffer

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

### Falling back to a key's normal Insert-mode behaviour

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

### Keys in the command line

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

### Binding a command that reads a character

A command that needs a character typed after its key (find/till motions, `replace`, `surround-add`) waits for it on its own, so you bind it like any other command:

```scheme
(bind-key! 'normal "m s" "surround-add")
```

See [Reading characters](writing-plugins/input.md#reading-characters) for writing a command of your own that reads characters.

### Key-string grammar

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

## Statusline

`configure-statusline!` chooses what the statusline shows. It takes three lists of element names, for its left, center and right sections. The default layout is:

```scheme
(configure-statusline!
  '("Position" "FilePath" "Language" "ReadOnly" "DirtyIndicator")
  '()
  '("Pipe" "MacroRecording" "SearchMatches" "Selections" "Diagnostics" "Zoom" "KittyProtocol" "Separator" "Mode"))
```

To change it, call it again in `init.scm` with the elements you want. This one shows the mode first, the file name rather than its full path, and the working directory on the right:

```scheme
(configure-statusline!
  '("Mode" "Separator" "FileName" "DirtyIndicator")
  '()
  '("Diagnostics" "Position" "Cwd"))
```

An element you add yourself is named `"custom:<name>"`, and `set-statusline-text!` sets the text it shows, from a hook or a command:

```scheme
(configure-statusline! '("custom:line-count" "FilePath") '() '("Position" "Mode"))

(define (refresh-line-count! buffer)
  (set-statusline-text! buffer "line-count"
    (string-append (number->string (buffer-line-count buffer)) "L")))

(register-hook! 'on-text-changed (lambda (buffer changes) (refresh-line-count! buffer)))
(register-hook! 'on-buffer-enter refresh-line-count!)
```

[Statusline](reference/settings.md#statusline) in Settings lists every element and the rules for custom ones.

## File locations

HUME resolves its directories per OS:

| Path | macOS / Linux | Windows |
|------|---------------|---------|
| Config dir (`init.scm`, your `languages/` scripts, hand-authored `themes/`) | `$XDG_CONFIG_HOME/hume/` (default `~/.config/hume/`) | `%APPDATA%\hume\` |
| Data dir (plugin clones, tree-sitter grammars, installed `themes/`) | `$XDG_DATA_HOME/hume/` (default `~/.local/share/hume/`) | `%LOCALAPPDATA%\hume\` (fallback `%APPDATA%\hume\`) |
| Runtime dir (bundled `runtime/`: `tutor.rst`, `themes/`, `scheme/`, `languages/`, `init.scm.example`, core plugins) | see below | see below |

HUME looks for its runtime directory in this order:

1. `$HUME_RUNTIME`, if set, used as given. HUME refuses to start when it names the data dir.
2. `../share/hume/runtime/` relative to the binary (macOS and Linux only; this is the layout you get from the release archive)
3. `runtime/` next to the binary (the Windows archive layout)
4. `runtime/` in the current working directory (a source checkout)

Without `$HUME_RUNTIME`, HUME takes the first of the others that exists.

A relative value in `$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`, `$HUME_RUNTIME` or `$TMPDIR` is resolved once, at startup, against the directory HUME was started in. A later `:cd` does not change where these point.

Notable subpaths inside the data dir:

- `plugins/`: PLUM-managed plugin clones
- `grammars/`: installed tree-sitter grammars, one folder each
- `themes/`: installed third-party themes

::: warning Plugins are trusted code
Plugins run with the same privileges as HUME itself: they can read and write any file your user account can, and run other programs. There is no sandbox. Install third-party plugins only from sources you trust.
:::

::: info
On macOS HUME follows the XDG convention (`~/.config/hume/`, `~/.local/share/hume/`) rather than `~/Library/Application Support/`.
:::
