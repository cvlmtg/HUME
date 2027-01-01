# Configuration

Options, [key bindings](key-bindings.md), the statusline, plugins, and language servers are all configured in one language, in one file. There's no separate config format to learn: `init.scm` is a Scheme program, so anything you can compute you can configure.

[Scripting Language](scripting.md) describes the Scheme it is written in. If you are new to Scheme, [Scheme Crash Course](scripting/scheme-crash-course.md) covers what you need to read and write it.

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
- `core:paths`: completes file paths as you type, and `g o` opens the file or web address under the cursor. See [core:paths](core-plugins/paths.md).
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

For a buffer option (see [Buffer options](reference/settings.md#buffer-options)), `:set global` takes effect at once in every buffer that has no override, not only newly opened ones. `wrap-mode` also accepts `:set pane`, which pins one pane's wrap style above both the buffer and global setting (see [Text wrap](reference/settings.md#text-wrap)).

`:set` changes last for the current session only.

### From `init.scm`

```scheme
(set-option! "gutter-line-numbers" "absolute")
(set-option! "indent-width" 2)
```

`(set-option! "option-name" value)` sets the global default. It works in `init.scm` and in a plugin body. In a command or a hook body it works too, except while the file in view is in a folder you haven't [trusted](trusted-folders.md).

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

- Lines 4 to 7 are values for one buffer. Any of them beats a global value, whoever set either.
- A line beats the ones above it, whichever value was set first. A value that loses is ignored and noted at trace level, which `:messages` shows when `messages-min-severity` is `trace`.
- Within one line, the later value wins.
- "A command you run" means a command run from a key or the `:` prompt, whoever wrote it, a plugin included.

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

A language script can also give a language its own keys. Bind them in `init.scm`, in a named keymap:

```scheme
(bind-keys! 'normal #:keymap "markdown-keys"
  ("ctrl-j" "goto-next-paragraph")
  ("ctrl-k" "goto-prev-paragraph"))
```

Then attach the keymap in `languages/markdown.scm`:

```scheme
(attach-keymap! (language-script-buffer) "markdown-keys")
```

The keymap stays attached when the buffer changes to another language. To detach it then, use the hook in [Keys for one buffer](key-bindings.md#keys-for-one-buffer) instead of the script.

::: details How language scripts run
- A script runs when a file of its language opens, when a buffer's language changes to it, and for every open buffer on `:reload-config`. It runs before `on-language-set` and `on-buffer-open` handlers.
- Each run starts afresh: a `define` in a script is gone when the run ends, and neither `init.scm` nor another script sees it.
- A script can do what a hook body can. Hooks, commands and global key bindings belong in `init.scm`.
- `(include "file.scm")` takes a path from the script's folder, so languages can share a file.
- What you set here ranks as if you set it in `init.scm`, so it beats a plugin's value. A plugin's value beats that of a script HUME ships.
- A value you set by hand, with `:set buffer` or a command you run, beats the script's and stays when the script runs again. See [Which value wins](#which-value-wins).
- Options a script set stay when the buffer changes to another language.
- `:messages` reports a script that fails, with its file name. Options it set before the error stay, except `language`. The key bindings it made and the keymaps it attached are dropped.
- With `--config <FILE>`, HUME looks for `languages` beside that file. With `--no-config`, it runs no script of yours.
:::

To run the same code for several languages or for all of them, register an [`on-language-set`](writing-plugins/hooks.md) hook in `init.scm` instead.

### Settings HUME ships

HUME ships scripts for the languages that leave no choice:

- Makefiles and Go files indent with tabs.
- YAML files, Elm, Nim and F# indent with spaces.
- `word-chars` holds `-` in CSS, SCSS and Less, and the punctuation of symbols in Scheme and the other Lisps.

Your script runs after HUME's, so what you set there wins. A global `set-option!` doesn't change these, since a buffer's value beats the global one. To make `w` stop at each `-` in CSS, for example:

```scheme
; languages/css.scm
(set-buffer-option! (language-script-buffer) "word-chars" "")
```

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

1. `$HUME_RUNTIME`, if set, used as given. HUME refuses to start when it is a relative path or names the data dir.
2. `../share/hume/runtime/` relative to the binary (macOS and Linux only; this is the layout you get from the release archive)
3. `runtime/` next to the binary (the Windows archive layout)
4. `runtime/` in the source checkout the binary was built in

Without `$HUME_RUNTIME`, HUME takes the first of the others that exists.

`$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`, `$XDG_STATE_HOME` and `$HUME_RUNTIME` must be absolute paths: HUME refuses to start on a relative one. A relative `$TMPDIR` is resolved once, at startup, against the directory HUME was started in. A later `:cd` does not change where it points.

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
