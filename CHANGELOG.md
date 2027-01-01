# Changelog

## Unreleased

### Breaking changes
- Renamed commands: `goto-first-line` → `goto-buffer-start`, `goto-last-line` → `goto-buffer-end`. Rename them in your key bindings and `call!`s.
- `g e` goes to the end of the file instead of the start of its last line, so extending with it selects up to the end. For the start of the last line, press `g e` then `g h`.
- A `Ctrl` key with no binding of its own, followed by keys whose command can't extend the selection, such as `Ctrl-z z`, no longer runs that command. Press the keys without `Ctrl`.
- HUME no longer uses a `runtime/` folder in the directory it is started in. If it reports no runtime directory, set `HUME_RUNTIME`.
- A relative `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_STATE_HOME` or `HUME_RUNTIME` is a startup error. Set an absolute path.
- HUME runs nothing from a folder you haven't trusted. Language servers, the git diff, the fuzzy file finder, web links and installs wait for `:trust`. Run `:trust` in each project, because every git repository is trusted separately. See [Trusted Folders](user-manual/docs/trusted-folders.md).
- A plugin can't start a program in an untrusted working directory. If your plugin runs a program that has nothing to do with the project, pass `#:cwd`, for example `(plugin-dir)`.
- While the file in view is in an untrusted folder, `set-option!`, `configure-statusline!`, `set-cwd!`, `register-lsp-server!`, `set-language-servers!`, `set-default-language-servers!`, `lsp-restart!`, `register-grammar!` and `check-grammar!` raise in a command, a hook or a callback. Call them from `init.scm` or the top level of a plugin, or check `(trust-code?)` first.
- A file with no project root, opened from a folder that doesn't contain it, gets its own folder as the language server's workspace instead of the folder HUME was started in.
- `core:markdown` needs the new `core:paths` plugin to follow a link to a file or a web address and to complete a link's path. Add `(load-plugin! "core:paths")` to your `init.scm`.
- `g o` follows a link in a Markdown file instead of `g d`. Press `g o`, or bind `markdown/follow-link` to `g d` in the `"markdown"` keymap.
- In Markdown, a link that starts with `/` is read from the root of the git repository, as on GitHub, or from the working directory outside one, and no longer from the root of your disk. Make a link such as `/home/me/notes/a.md` relative.
- `stdlib/open-externally!` raises for a URL other than an `http`, `https` or `mailto` one. If your plugin opens another kind, run the system's opener with `spawn-async!`.
- `stdlib/git-toplevel` is removed. Use `(repository-root (cwd))`, in the `session-root` line of your `init.scm` too. It runs no git, so it also works in a folder you haven't trusted.
- A `Ctrl` key with no binding of its own, held with `Alt` or with `Shift` on a named key, such as `Ctrl-Shift-Left`, no longer extends as the plain key would. Bind the key with its other modifier, such as `shift-left`.

### Installation
- Install with winget on Windows: `winget install cvlmtg.HUME`.

### Editing
- `g w` jumps to a word on screen, picked by its first character. `g W` adds that word as a new selection.
- `word-jump-labels=two-letter` makes `g w` and `g W` show a two-letter label over every word on screen instead.
- `Ctrl` can stay held through a one-shot extend: `Ctrl-g Ctrl-e` extends to the end of the file, as `Ctrl-g e` does.

### Configuration & options
- `:edit-config` opens your `init.scm`.
- New `buffer-write` and `buffer-write-all` editor commands save from a key or a script, as `:w` and `:wa` do.

### Panes & interface
- The statusline shows how many selections there are and which one is the primary, as in `⌶ 2/5`. If you call `configure-statusline!`, add `"Selections"` to get it.
- `gutter-signs=auto` keeps the sign column open while the buffer has a sign, in view or not, so scrolling doesn't change the width of the text.
- The statusline's search count reads `/ 1/4` instead of `[1/4]`, and `⟳ 1/4` when the search wrapped around.

### Plugins & scripting
- New `core:paths` plugin: file paths complete as you type in every buffer, and `g o` opens the file or web address under the cursor. Load it with `(load-plugin! "core:paths")`. See [core:paths](user-manual/docs/core-plugins/paths.md).
- In Markdown, `g o` on a link such as `main.rs#L12` goes to that line, and a link's path completes from the project's root after `](/`. Pasting the full path of a file in the project over text links to it from that root.
- `core:colorizer` paints the palette names of a theme file, such as the `sand` in `fg = "sand"`, with the color its `[palette]` table gives them.
- `trust-folder?`, `trust-code?`, `trust-program?`, `trust-ask!` and the `on-trust-changed` hook let a plugin check whether a folder is trusted first, and show nothing instead of being refused.
- `find-buffer` returns the open buffer of a file, without opening it.
- `core:stdlib`'s new `stdlib/resolve-path` reads a path written in a file, refusing one on another computer, which `stdlib/network-path?` tells. `stdlib/url?` tells whether text is a URL, and `stdlib/url-at` finds the URL at a place in a line, as `stdlib/match-at` does the match of any pattern.
- `core:stdlib`'s new `stdlib/path-kind` tells a file from a folder, and `stdlib/split-fragment` cuts a link at its `#`.
- `expand-home` and `split-path-position` read a `~` and a `:line:col` the way `:e` does, and `repository-root` returns the git repository a file is in.
- `goto-location!` takes `'grapheme-col`, a column counted in characters as you see them, in place of `'char-col`.
- `set-completion-triggers!` and `set-hook-triggers!` take `"*"` as the language, for every buffer.

### Fixes
- `dir?`, `file?` and `symlink?` return `#f`, and `path-entries` an empty list, for a path that climbs out of a missing folder with `..`, instead of raising an error.
- Opening a web address never opens a file of the project whose path reads like that address.
- Accepting a completion with several cursors, or repeating it with `.`, replaces the word before each cursor and no longer deletes unrelated text.
- The completion menu lists what matches after you erase part of the word it opened on, instead of filtering the earlier list.
- The statusline keeps a blank cell between its sections when the row is too narrow for the full file path.
- The hint that a language server is available to install goes away at the next key, and no longer counts as a warning in `:messages`.
- The prompt to reload a file changed on disk no longer opens over the `|` line.
- In Extend mode, `'extend` bindings apply to `Ctrl` keys too: a key bound with `ctrl-` in `'extend` runs, and a one-shot `Ctrl-w` runs what `w` is bound to there.
- A save made while you are in Insert mode leaves the buffer unmodified, and `u` stops at the text that was saved.
- The view follows the cursor when a plugin redraws the lines above it, as the Markdown preview does with a wrapped table after a jump.
- Jumps, `z j` and `z z` put the cursor on the right row when inlay hints wrap the lines they bring into view. It could end up off screen.
- Diagnostic messages, inlay hints and gutter signs show at once on the lines a jump brings into view.
- A plugin command that adds inlay hints or other decorations and then moves the cursor up or down moves it over the lines as they are now drawn.
- `:lsp-install` no longer runs its package managers in the working directory, where a project's files could take over the install.
- Plugins and language scripts still load after the folder HUME was started in is deleted.

## [0.25.0] - 2026-12-26

This is the last beta planned to have breaking changes. After some testing and polishing, the next version will be 1.0.0.

### Breaking changes

**Configuration & commands**
- `indent-style` defaults to `soft`, so HUME indents with spaces. To keep tabs, add `(set-option! "indent-style" "hard")` to `init.scm`.
- The `context-enabled` option is renamed `context-headers`. Rename it in your `init.scm` and `:set` calls.
- Renamed commands: `goto-next-tab`, `goto-prev-tab` → `tab-goto-next`, `tab-goto-prev`; `goto-next-buffer`, `goto-prev-buffer`, `goto-alternate-buffer` → `buffer-goto-next`, `buffer-goto-prev`, `buffer-goto-alternate`; `toggle-fold`, `open-fold`, `close-fold`, `open-all-folds`, `close-all-folds` → `fold-toggle`, `fold-open`, `fold-close`, `fold-open-all`, `fold-close-all`; `top-view-on-cursor`, `center-view-on-cursor`, `bottom-view-on-cursor` → `view-cursor-top`, `view-cursor-center`, `view-cursor-bottom`. Rename them in your key bindings.
- The editor commands `insert-before`, `insert-after`, `delete-selection` and `surround-paren`/`-bracket`/`-brace`/`-angle` are removed. Use `insert-at-selection-start`, `insert-at-selection-end`, `delete-char-forward` and `surround-select` with the character, as in `(call! "surround-select" pane #\()`.
- A `"` register applies only to the command right after it: type it right before the yank, delete or paste it is for.
- `_` drops the selections that hold only whitespace, and so does `trim-selection-whitespace` called from a script: don't call it where every selection must stay.
- A buffer option you set by hand, with `:set buffer` or a command you run, is kept when a language script or a hook of your `init.scm` sets it later. See [Which value wins](user-manual/docs/configuration.md#which-value-wins).
- `unbind-key!` with `#:keymap` turns the key off in the buffers the keymap is attached to, its global binding included. To get the global binding back there, detach the keymap or bind the same command in it. See [Keys for one buffer](user-manual/docs/key-bindings.md#keys-for-one-buffer).
- A second `define-language!` or `configure-language!` from `init.scm`, or from a plugin, replaces the first, where it was ignored with a warning: delete the one you don't want.
- A session saved by an earlier version is not restored.
- A control character other than a line break or a tab is an error in `--keys`: write that key's name in angle brackets instead.
- `PageUp` and `PageDown` record no jump, as `Ctrl-d` and `Ctrl-u` never did: `Ctrl-o` after one goes to the jump before it, so scroll back to return.
- `Ctrl` is ignored on the keys after a `Ctrl` key in a sequence, and `bind-key!` and `unbind-key!` refuse it there: write `"ctrl-p x"` instead of `"ctrl-p ctrl-x"`.
- `bind-key!` refuses `shift-` on a digit, a symbol or a lowercase accented letter: write the character `Shift` types on your keyboard, `"!"` instead of `"shift-1"`.
- A key bound in `'extend` runs its command extending, as every other key does in Extend mode. To keep a motion from extending there, bind a command of your own that calls it with `#:extend #f`.

**Themes**
- The `ui.drawer` scope is removed: the bottom drawer takes `ui.menu`, as its selected row already took `ui.menu.selected`. Drop `ui.drawer` from your theme, and style `ui.menu` instead.
- The `diagnostic.<severity>.message` scopes are renamed `<severity>.badge`, as in `error.badge`, and `<severity>.diagnostic.inline` is renamed `<severity>.inline`. The `diagnostic.<severity>.message-text` scopes are removed: style `error`, `warning`, `info` and `hint` instead.

**Plugins & scripting**
- The `'scope` of a span in a menu, drawer or picker row no longer styles the span while its row is the selected one. Add a `'selected-scope` to the span to keep a color there.
- A menu, drawer or picker row no longer takes a `'selected-scope` of its own, only its spans do: remove it. The selected row always has the list's selected style.
- `bind-key-extend!` and `bind-keys-extend!` are removed. Bind the key to a command of your own that calls the other with `#:extend #t`, as in `(call! "select-line" pane #:count count #:extend #t)`.
- Renamed functions: `buffer-selections` → `pane-selections`, `buffer-cursor-line` → `pane-cursor-line`, `command-exists?` → `name-exists?`, `diagnostics-for-buffer` → `buffer-diagnostics`, `diagnostic-counts` → `buffer-diagnostic-counts`, `viewport-range` → `pane-viewport-range`, `selections-linewise?` → `pane-selections-linewise?`, `selections-charwise?` → `pane-selections-charwise?`, `show-popup!` → `popup-show!`, `close-popup!` → `popup-close!`, `show-menu!` → `menu-show!`, `close-menu!` → `menu-close!`, `show-drawer-list!` → `drawer-show-list!`, `update-drawer-list!` → `drawer-update-list!`, `close-drawer!` → `drawer-close!`, `picker!` → `picker-show!`, `live-picker!` → `picker-show-live!`, `prompt!` → `prompt-show!`. Rename them in your scripts.
- Renamed hooks: `on-mode-change` → `on-mode-changed`, `on-viewport-change` → `on-viewport-changed`, `on-option-change` → `on-option-changed`. Rename them in your `register-hook!` calls and in `#:events`.
- A buffer and a pane are now two kinds of value, and a call that acts through a pane refuses a buffer: pick a pane with `(buffer-panes buffer)`. `buffer-key` is replaced by `pane-buffer`. See [Buffer and pane values](user-manual/docs/reference/plugin-api.md#buffer-and-pane-values).
- `call!` takes the count and the extend flag of an editor command as keywords, after the other arguments: write `(call! "find-forward" pane #\x #:count 2)` and `(call! "goto-line-end" pane #:extend #t)`. With no `#:count` the command runs as when no count is typed: write `#:count 1` for a count of one.
- The grammar-install calls, the shell-dialect calls, `replace-dir!`, `first-path-outside`, `stems-with-suffix`, `try-lock-file!` and `unlock-file!` are in libraries a script imports: add `(import (hume grammars))`, `(import (hume shells))` or `(import (hume install))`. See [Importable Libraries](user-manual/docs/reference/libraries.md).
- The procedures the core plugins share, such as `core:stdlib`'s helpers, are script functions now, so no key runs them. In your own plugin, define such a procedure with `define-function!` and list it under `#:functions` instead of `#:commands`.
- `define-command!` and `define-typed-command!` raise for a procedure that needs more than three arguments: make it a script function with `define-function!`.
- `define-typed-command!` refuses `#:complete` on a procedure that takes no argument: give the procedure an `arg` parameter, or drop `#:complete`.
- `show-read-only-buffer!` is replaced by `read-only-buffer!` and the new `split-pane!`. Write `(switch-to-buffer! pane (read-only-buffer! name text))` instead.
- A picker keymap binding that takes `(payload token)` waits for the rows of the query before it runs. Write a binding that only moves the selection or closes the picker as `(lambda (token) ...)`, so it runs at once. See [Picker keys](user-manual/docs/reference/plugin-api/ui.md#picker-keys).
- A `stdlib/picker-keymap` handler takes a second argument: call it in place of `switch-to-buffer!`. `stdlib/with-tab`, `stdlib/with-vsplit` and `stdlib/with-split` take a buffer instead of a handler: pass them the buffer to show.
- A `menu-show!` callback takes `(payload token)`: add the second parameter. `menu-close!` and `drawer-close!` call the callback with `#f`: handle that payload. `drawer-update-list!` takes the row to select as `#:selected`: pass it as a keyword.
- A popup's text formatter is registered with the new `register-text-formatter!`, and a lazy plugin lists its languages under `#:text-formatters`. A script function named `format-text/<language>` does nothing for popups: register its procedure instead.
- `diff-lines`, `diff-buffer-lines`, `buffer-revision-diff` and `diff-words` return the list of hunks itself: drop the `(hashmap-ref … 'hunks)` around them. A diagnostic's missing `'code` or `'source` is `#f` instead of `null`, `symbol-under-cursor` off a word is `#f` instead of `""`, and `completion-top` items have symbol keys: read `'source` instead of `"source"`.
- An `on-paste` handler that returns `""` leaves that selection as it is, rather than deleting it.
- `write-register!` with no text empties the register, and `read-register` then answers `#f`: test its answer before using it.
- `command-plugin` answers `#f`, not `"hume"`, for a name that is neither a command nor a script function.
- `completion-emit!` raises for a hashmap item with a key that is not a `CompletionItem` field or a value of the wrong type. Carry a value of your own to `on-completion-accept` under `"data"`.

### Editing
- New `:ro` command and `read-only` buffer option make a buffer read-only, and writable again.
- New `:reflow` command and `reflow-width` option rewrap the selected paragraphs, keeping comment markers, quotes and list items intact.
- Enter, `o`, `O`, `J` and `:reflow` treat the ` * ` that starts a line inside a `/* … */` or `(* … *)` comment like a comment marker.
- Insert mode highlights the bracket matching the one beside the cursor.
- `"q` names the macro register like any other: `"qy` yanks into it and `"qp` pastes it. `read-register` and `write-register!` take it too.
- `p` and `P` take a count.
- A recorded macro is stored in its register as text, so it can be pasted, edited and yanked back. See [Macros](user-manual/docs/copy-and-paste.md#macros).
- `s` can split selections on a regex, and keep or drop the selections that match one.
- `#` pairs tags as the language's grammar parses them, where the grammar supports tags.
- `Ctrl-o` returns the cursor to where it was before closing a fold moved it.
- Makefiles and Go files indent with tabs, YAML, Elm, Nim and F# with spaces, and `w` takes a whole identifier in CSS and Lisp files. See [Settings HUME ships](user-manual/docs/configuration.md#settings-hume-ships).

### Panes & interface
- The current buffer shows in the theme's info color in `:ls` and the buffers picker, where it was bold, and so does the current revision in the undo tree, whose saved revision takes the hint color. The `:diagnostics` list colors each severity mark.
- New `:tabmove` command moves the current tab to a position, or some places left or right.
- `Ctrl` can stay held for the key after `Ctrl-p`: `Ctrl-p Ctrl-p` focuses the next pane, as `Ctrl-p p` does.
- New `Ctrl-p z` zooms the focused pane to fill its tab, and back. The default statusline shows when a tab is zoomed.
- After a key such as `g` or `m`, a box lists the keys that can follow. The new `key-hints` option turns it off.
- The `:` prompt lists the matching commands as you type, then shows the help of the command you named. The first `Tab` on a command name fills in the first match, whatever `command-completion` is set to.
- Pickers mark the selected row with `>`, so it stands out in every theme.
- `core:pickers` adds `H`, a picker that lists the editor commands with their keys and runs the selected one.
- `:q` closes a split or tab a picker opened on a read-only buffer, rather than showing the file the picker was opened over.
- A saved session leaves out a pane showing a scratch buffer or a read-only view, such as `:help`'s, instead of reopening that pane on another file.
- New `core:help` plugin: `:help` shows the user manual's entry for a command, function, setting or key inside HUME. See [core:help](user-manual/docs/core-plugins/help.md).
- The Rosé Pine and Tokyo Night themes now use the colors of Helix's own versions.
- Completion menus and popups no longer cover the line being typed.
- A hover popup arriving while the `:` prompt is open no longer hides the prompt or closes its completion menu.

### Plugins & scripting
- New language scripts: HUME runs `languages/<language>.scm`, beside your `init.scm`, for each buffer of that language. See [Language scripts](user-manual/docs/configuration.md#language-scripts).
- `define-typed-command!` takes `#:usage`, shown in the command's help at the `:` prompt.
- `define-typed-command!` takes `#:aliases`, other names for the command. See [Aliases](user-manual/docs/writing-plugins/commands.md#aliases).
- New `open-tab!` opens a tab on a buffer.
- New `focus-pane!` focuses a pane, and `buffer-panes` takes `#:active-tab` to list only the current tab's panes.
- New `buffer?` tells a buffer value from a pane value.
- A menu, drawer or picker row takes a `'scope` that styles the whole row. See [Row display](user-manual/docs/reference/plugin-api/ui.md#row-display).
- `core:stdlib`'s new `stdlib/open-externally!` opens a URL or a file in the system's app for it.
- New `key-commands` lists the editor commands a key can run, and `run-command-as-key!` runs one as its key would.
- New `define-function!` defines a script function, a procedure reached by name with `call!` that no key runs.
- An editor command whose arguments after `(pane count extend)` are optional now runs from a key.
- `read-register` answers a recorded macro's keys as text, and `write-register!` can write a macro.
- `bind-key!` and `--keys` take the `super-`, `hyper-` and `meta-` modifiers, function keys past `f12`, and names for the lock, media and modifier keys. Lists of keys show Enter as `ret`.
- In `--keys`, a line break presses Enter and a tab presses Tab.
- `core:markdown`'s `m i |` and `m |` select a blank cell's whole width, rather than its last blank.
- `core:markdown`'s `Enter` starts the next list item only at the end of the item's line, and elsewhere breaks the line within the item.
- `core:markdown` draws a horizontal rule written longer than `'rule-width` at its own length.

### Performance
- Files with very long lines, such as minified JSON, draw and scroll much faster when `wrap-mode` is `none`.

### Fixes
- Yanking reaches the system clipboard on Wayland.
- `core:markdown` numbers an item from 1 when indenting it starts a nested list.
- `core:markdown` numbers each list from its own items when one change edits two numbered lists.
- `core:markdown` renumbers a numbered list when `O` adds an item above its first one right under a paragraph line, as in a nested list.
- `core:markdown` follows a link to an absolute path, and turns a pasted absolute path into a link, in a buffer that has no file yet.
- The structural keys such as `g f` and `m i f` say when the buffer has no syntax tree, or its grammar doesn't describe that kind, rather than "no match".
- The quote text objects and `m s` select a string by the grammar's own quotes, raw, triple-quoted and multi-line strings included, and skip a quote escaped with `\`.
- Enter, `o`, `O` and `J` keep a repeated comment marker such as `;;` or `///` whole, rather than continuing or dropping only its first part.
- `S` leaves the line break out of the last line's selection, as it does for every other line.
- `:wq!` keeps the buffer open when the write fails.
- `:` followed by a plugin's command or function name says what kind of name it is, rather than "unknown command".
- `Tab` on a `:` argument typed in full keeps it, rather than replacing it with the only longer match.
- A count, `"` register or half-typed keys pending when a picker, prompt or menu opens on its own are dropped, rather than applying to the first command after it closes.
- A `"` that gets no register name drops the count or register typed before it, as `Esc` does.
- The prompt about a file changed on disk waits while you're partway through a count or `"` register, as it does for half-typed keys, rather than dropping what you typed.
- Pressing `p` again after pasting a yank into a different number of selections adds another copy, rather than pasting over the first.
- `"cp` with an empty system clipboard reports an empty register, rather than deleting the selection.
- Pasting one piece per selection leaves a selection alone when its piece is empty, rather than deleting it.
- `p` after a yank that included a cursor on the buffer's last line break adds a copy beside the other selections, rather than pasting over them.
- When the system clipboard can't be written, `p` and `"cp` paste the yanked text, rather than the clipboard's old text.
- `&` lines up selections with tabs inside or between them, such as tab-separated columns.
- The `s` preview keeps its selections while the pattern is briefly invalid, rather than flashing back to the original selection.
- When `s` drops the primary selection, the next selection becomes the primary, rather than the first in the buffer.
- An unbound `Ctrl` key drops the count typed before it on every terminal, not only those with the kitty keyboard protocol.
- `Shift` with a letter runs the uppercase key, or types the uppercase letter, on terminals that report it as the lowercase letter with `Shift` held.
- `:help` finds a key written as `Ctrl-Shift` with a letter, such as `:help ctrl-shift-x`.
- `:help` finds every named key `bind-key!` takes, such as `:help menu` or `:help printscreen`.
- A key bound to a symbol, a digit or an accented letter typed with `Shift` runs in Insert mode, the command prompt and pickers on every terminal, not only in Normal mode.
- `Ctrl-Shift-c` does not stop a shell command the editor waits for, on any terminal: press `Ctrl-c`.
- Replacing the text of a syntax-highlighted read-only view with a shorter one no longer crashes the editor.
- Unbinding a sequence such as `g g` leaves a binding of `g` alone working, rather than turning it off too.
- `--keys` takes a key stream that starts with `-`.
- Headless `--output` keeps a file's CRLF line endings.
- `m a v` selects a value with its separator comma, and `m i v` selects an array or tuple element.
- A search confirmed from Extend mode stays in Extend mode, so `n` and `N` keep extending.
- `:reload-config` leaves the loaded configuration in force when the `--config` file is gone or the config file cannot be read.
- `Enter` typed right after a picker's query, as a macro types it, accepts a row of that query, rather than a row shown before it or none.
- A live picker whose source fills it with `picker-push!` stops showing "refreshing" once its rows arrive.
- The selected row of a list, such as the current buffer's in `:ls`, stays readable in themes that color bold or italic text.
- The selected row of a menu, drawer or picker keeps the list's own text or background color when the theme's selected style doesn't set one, rather than taking the terminal's.
- A menu, drawer or popup whose scope sets only a background, as in `nord`, takes the theme's text color, rather than the terminal's.
- The tab bar takes the statusline's colors in a Helix theme that doesn't set `ui.bufferline`, as in Helix.
- With several cursors, the line number of each cursor's line is highlighted, not only the primary's. Unfocused panes highlight none.
- `ui.gutter` and `ui.gutter.selected` style the gutter, as in Helix.
- `ui.linenr` colors only the line numbers, as in Helix. In `solarized_dark` and `solarized_light` the sign column no longer changes background where it has a sign.

## [0.24.0] - 2026-12-12

HUME now runs `init.scm` and plugins on its own Scheme interpreter in place of Steel. It follows R7RS-small, except for `call/cc`, and runs scripts about 5 times as fast as Steel. HUME also uses less than half the memory, and starts faster: about 5 times as fast with no configuration, and 7 times as fast with the example `init.scm`.

### Breaking changes

A configuration or plugin written for Steel needs the changes below. [Scripting Language](user-manual/docs/scripting.md) describes the language: R7RS-small, with SRFIs 1, 111, 113, 128, 132, 146 and 152.

**Commands and plugin files**
- Run a built-in command through `call!`: `(delete-selection pane)` becomes `(call! "delete-selection" pane)`.
- Drop the `load-plugin!` line for `core:steel-server`, which is removed. `:lsp-install scheme` installs a Scheme language server in its place.
- Replace `require` and `provide` with `include`: a plugin's entry file brings in the files beside it with `(include "lib/file.scm")`, and all of a plugin's files share its definitions.
- Find a plugin's own files with `(plugin-dir)` instead of `resolve-plugin-path`.

**Data types**
- Declare a record type with `define-record-type` instead of `struct`.
- Hash maps are [SRFI 146](https://srfi.schemers.org/srfi-146/srfi-146.html) hashmaps, and so is every map HUME hands a script or takes from one, a plugin's `#:config` included. `(hash 'key value)` still builds one; the table below renames the procedures that read and change it.
- Hash sets are [SRFI 113](https://srfi.schemers.org/srfi-113/srfi-113.html) sets: build one with `(set (make-default-comparator) x)`, and use `set-adjoin` and `set-contains?`.
- A JSON `null`, such as a language server's empty answer, is the symbol `null`: test it with `(eq? result 'null)` instead of `void?`.

**Output, errors and exit**
- Replace `to-string` by passing the value to `log!` or `error` after the message, as in `(log! 'info "count:" n)`, or convert it with `number->string`.
- Replace `print!` with `display` and `write`, which reach the terminal inside an `#:inline-output` command.
- Replace `with-handler` with `guard`.
- `(exit)` ends the script that called it, never HUME, and any status but success reports an error.

**Processes and timers**
- Run a program with `run-capture!` or `spawn-async!` instead of `command`, `spawn-process` and `wait`.
- Run code later with `after!` instead of `time/sleep-ms`.

**Renamed procedures**

| Was | Now |
|---|---|
| `hash-ref` | `hashmap-ref` |
| `hash-insert` | `hashmap-set` |
| `hash-contains?` | `hashmap-contains?` |
| `hash-remove` | `hashmap-delete` |
| `displayln` | `display`, then `newline` |
| `starts-with?`, `ends-with?` | `string-prefix?`, `string-suffix?` |
| `split-many` | `string-split` |
| `path-exists?` | `file-exists?` |
| `delete-file!` | `delete-file` or `remove-file!` |
| `create-directory!` | `make-dir!` |
| `read-dir` | `dir-entries` |
| `change-current-directory!` | `set-cwd!` |
| `maybe-get-env-var` | `get-environment-variable` |
| `current-milliseconds` | `current-jiffy`, which counts `(jiffies-per-second)` per second |
| `current-os!`, `target-arch!` | `platform-os`, `platform-arch`, which return symbols: `(eq? (platform-os) 'windows)` |
| `stdlib/find` | `find` |
| `stdlib/concat` | `concatenate` |
| `stdlib/write-file!` | `write-file!` |
| `stdlib/delete-dir!` | `remove-dir!` |
| `stdlib/delete-file!` | `remove-file!` |
| `stdlib/list-entries` | `dir-entries` |
| `stdlib/path-absolute?` | `path-absolute?` |

### Panes & interface
- `:q` on `[messages]`, another read-only buffer or an unedited scratch goes back to the file the pane showed before, keeping the pane and tab open. Closing a buffer takes each pane showing it back to the file that pane showed before, and lands on a read-only buffer or an unedited scratch only when no file is open.

### Plugins & scripting
- New libraries: SRFI 1 lists, SRFI 132 sorting, SRFI 152 strings, SRFI 111 boxes, SRFI 113 sets and bags, SRFI 146 maps, and file procedures such as `read-file`, `write-file!`, `make-dir!`, `dir-entries` and `rename-file!`.
- `define` and `lambda` take keyword and optional arguments, as in `(define (pad s #:width (width 8)) ...)`.
- `[` and `]` can stand in for parentheses, as in `(let ([x 1]) x)`.
- Outside an `#:inline-output` command, what a script writes with `display` or `write` goes to `:messages` as trace messages instead of drawing over the editor. Set `messages-min-severity` to `trace` to see them.
- `log!` shows the values passed after its message, as an error shows its irritants.
- `error-text` gives an error's message followed by its irritants, and any other raised value as `display` shows it.
- `remove-dir!` treats a missing directory as already removed.
- `core:colorizer` paints a full screen of longer lines: `'max-render-chars` defaults to 8,000 characters, up from 7,100.

### Language servers
- `:lsp-install scheme` installs [llsp](https://github.com/victorzhuk/llsp), a language server for Scheme files.

### Fixes
- A plugin loaded on first use, by a key, an event or a language, can start a timer with `after!` while it loads.
- `core:colorizer` paints the pane you are in first, so a file also shown above it, or in another tab, no longer leaves it unpainted.

## [0.23.0] - 2026-11-30

### Breaking changes
- The `"MiniBuf"` statusline element is gone: remove it from `configure-statusline!`.
- `surround-double-quote`, `surround-single-quote` and `surround-backtick` are gone: use `surround-select` with the character, as in `(call! "surround-select" pane #\")`.
- `syntax-captures` and `parsed-text-captures` return one list per match, holding the nodes it captures. For one flat list, write `(call! "stdlib/concat" (syntax-captures ...))`.

### Editing
- `.` reuses the pattern `s` sifted with, and the character `f`, `t`, `=` or `-` found in Extend mode, when it builds the selection again.
- `.` builds a selection made with `n` or `N` in Extend mode again with your current search.
- `f`, `t`, `=`, `-`, `#`, `{`, `}`, the surround and text-object keys and the structural jumps show "no match" when they find nothing, and leave the selections as they were.
- `Left` and `Right` move the cursor in a picker's query, so you can type or delete in the middle of it.
- `Up` and `Down` recall earlier patterns in the `s` prompt.
- `m s` followed by any character selects the pair of that character around the cursor.
- After you move the cursor in the `:` or `|` prompt, `Up` keeps walking the same history matches, as in `/`, `?` and `s`.
- A `/` or `?` pattern you confirm goes into the history even when it is invalid, so `Up` brings it back to fix.
- `surround-add` takes a count.
- Enter, `o` and `O` on a comment line start the new line with the same comment marker.
- `J` drops the comment marker of the line it joins when both lines are comments.

### Panes & interface
- Added a new theme: workbench

<p align="center">
  <img src="user-manual/docs/public/workbench.png" alt="Workbench theme" width="200" />
</p>

### Plugins & scripting
- `core:markdown` turns a URL or a file's path pasted over selected text into a link, and `Ctrl-Space` in a link's destination lists the files next to the Markdown file.
- `core:markdown` continues a list or quote when you press `Enter`, `o` or `O` on one, and keeps a numbered list in order as you edit it.
- `core:markdown` checks or unchecks a list's task boxes with `G X`.
- `core:markdown` toggles bold, italic, inline code and strikethrough with `M B`, `M I`, `M C` and `M S`.
- `core:markdown` turns the lines your selections touch into a heading with `G H`, or back into body text; a count sets the level.
- `core:markdown` follows the link under the cursor with `g d`.
- `core:markdown` selects a table cell with `m i |` or `m a |`, and a table column with `m |`.
- `core:markdown` moves table rows with `G T j`/`G T k` and columns with `G T h`/`G T l`.
- The `on-paste` hook lets a plugin change the text a paste puts in a buffer.
- `fold-start?` tells a script whether a fold starts on a line.
- A search or sift a script runs with `call!` stays out of the prompt history. It still sets the search register and the jump list.
- `buffer-panes` lists other tabs' panes in tab order, each tab's focused pane first.

### Fixes
- `:theme-debug` now lists the theme keys behind the highlight under the cursor and stops at the one that applies, in one short statusline line.
- Undo no longer crashes the editor when it merges two lines and a gutter sign sits on one of them.
- `Ctrl-w` deletes the word before the cursor in pickers.
- Deleting a `/` or `s` pattern with `Ctrl-w`, or going back down to an empty line in the search history, restores the selections, as Backspace does.
- A letter held with Alt, Cmd or any modifier but Shift that no key binds types nothing in Insert mode, the `:`, `/` and other prompts, or pickers.
- The Markdown preview draws a task box with nothing after it, as in `- [ ]`, as a checkbox.
- The Markdown preview draws a heading underlined with `===` or `---`.
- Adding a Markdown style whose marker is two characters (`**`, `~~`) takes one `u` to undo.
- `(` and `)` take a count.
- A `:`, `/` or other prompt line wider than the statusline scrolls to keep the cursor in view.
- A picker whose prompt is wider than its panel still shows the cursor.
- After `Tab` completes a prompt line, `Up` recalls only history entries that start with the completed text.
- A search a script runs while you walk a prompt's history keeps your place in it.
- `:qa` with unsaved changes goes to the pane or tab already showing the unsaved buffer, instead of opening it in the current pane.
- `G G` comments a shebang line, and a line that opens a block comment, such as CMake's `#[[`, instead of removing part of it.

## [0.22.2] - 2026-11-19

### Fixes
- The Markdown preview no longer scrolls the bottom of a pane up and down without end when a table wider than the pane starts just below it.
- The Markdown preview no longer shifts a pane's text up and down without end when a table row under the scope headers wraps. `viewport-range`, `buffer-viewport-ranges` and the `on-viewport-change` hook include the lines under the scope headers again.

## [0.22.1] - 2026-11-18

### Breaking changes
- `core:markdown-preview` is now `core:markdown`: write `(load-plugin! "core:markdown")`. Its `'enabled` option is now `'preview`, and the `markdown-preview/toggle` command is now `markdown/toggle-preview`.

## [0.22.0] - 2026-11-18

### Breaking changes
- `buffer-search` takes a pattern compiled with `regex` instead of a string: write `(buffer-search pane (regex "foo"))`.
- `on-viewport-change` handlers take a third argument, the lines the pane's scope headers show: write `(lambda (pane range headers) ...)`.

### Installation
- Install on Arch Linux from the AUR: `paru -S hume`, a community-maintained package.

### Configuration & options
- `hook-viewport-debounce-ms` defaults to 80 ms instead of 150, so lines scrolled into view get their inlay hints and Markdown preview sooner.

### Panes & interface
- Scope headers now show search matches and diagnostics, and highlights from plugins.
- A parameter, `self` and other local names keep the color of their definition wherever they are used, in every language whose grammar has a `locals.scm`.
- To drop the startup warning about Quarto's and R Markdown's `indents.scm`, and keep Rust macro names out of local-variable colors, install those grammars again with `:plum-install-grammar`.

### Plugins & scripting
- `core:markdown-preview` draws Markdown without its syntax, and the lines you are on show their source. Install its grammar with `:plum-install-grammar markdown`.
- `core:colorizer` paints color literals, such as `#ff0000`, `rgb()`, `hsl()`, `oklch()` and CSS color names, with the color they name.
- `set-scope-styles!` styles scopes from `init.scm` or a plugin without editing the theme, and the styles stay when you switch themes.
- `core:markdown-preview` also draws Markdown popups, the hover and the completion documentation box included.
- A plugin can format a language's popups by defining a `format-text/<language>` command; `parsed-text-captures` queries the popup text's syntax tree.
- `set-conceals!` hides part of a line or draws other text in its place.
- `syntax-captures` returns the nodes a tree-sitter query captures in a buffer.
- The `on-syntax-changed` hook runs after a buffer's syntax tree is parsed.
- `buffer-viewport-ranges` returns the lines every pane on a buffer shows, with the lines its scope headers show as a separate list, and `lsp-cancel!` cancels a pending request filed under a `#:supersede` key.
- `stdlib/lsp-batch` sends several language server requests as one batch and calls back once all have answered.
- `regex` compiles a search pattern once, and `string-matches` returns every place it matches in a string.
- A grammar's `folds.scm` can use `#trim!` and `#not-has-parent?`, its `textobjects.scm` `#make-range!` and `#offset!`, and its `context.scm` `#make-range!`.
- `register-grammar!` takes a `#:locals` query file, and `highlights.scm` can use `#is? local` and `#is-not? local`.
- A query pattern using a predicate or directive HUME doesn't apply is left out with a warning, as is an `injections.scm`, `textobjects.scm` or `indents.scm` that captures nothing.
- An optional query file that doesn't compile no longer keeps its grammar from loading.

### Performance
- Typing, scrolling and plugin scripts do less work per keystroke, most of all in large files and with many cursors.

### Fixes
- Inlay hints show in every pane on a buffer, not only one of them.
- A request replaced by a newer one under its `#:supersede` key, or cancelled with `lsp-cancel!`, never calls back, even when its answer had already arrived.
- `hume --keys` leaves the system clipboard alone.
- A closed Markdown section keeps the blank line before the next heading visible.
- A popup whose text ends in a line break shows no blank row after it.
- Formatting several selections waits for every range and reports the first failing one in selection order.
- Elm no longer folds parenthesized calls, and MoonBit's function and parameter text objects select the right text.
- A plugin naming more distinct scopes than a session can hold gets an error instead of drawing text in the wrong colors.
- `viewport-range`, `buffer-viewport-ranges` and the `on-viewport-change` hook name only the lines on screen, so plugins skip the lines below the bottom edge with wrapping on and the lines the scope header rows cover.
- `diff-buffer-lines`, `lsp-document-params`, `lsp-position->char-offset` and `lsp-range->char-range` work inside a drawer's or picker's `#:render` and a popup formatter.

## [0.21.0] - 2026-11-12

### Panes & interface
- Code folding: `z c`, `z o` and `z t` close and open the function, block or section around the cursor, and a caret in the gutter marks each one you can fold.
- Scope headers stay fast while scrolling inside a very large macro, table or `impl` block.
- To get the new fold regions and fast scope headers, install your grammars again with `:plum-install-grammar`.

### Editing
- `p` pastes the newest kill-ring entry even after an edit, instead of switching to the clipboard. Text copied in another application joins the kill ring at your next `p`, `d`, `c` or `y`, so `p` pastes it.
- After `p` and `[`/`]`, the kill-ring entry you cycled to becomes the newest one.
- `clipboard-joins-ring` sets when copied text joins the kill ring: at `p`, `d`, `c` or `y`, at `p` only, or never. `core:classic-paste` sets it to never.
- `.` after a paste pastes the same text again, the entry you cycled to with `[`/`]` included, instead of whatever the kill ring or register holds by then.
- `.` after `"3d` deletes into register 3 again, and a register typed before `.` replaces it, as a count does.
- Undoing a `.` puts back the selections that undoing the original change would.

### Language servers
- Type inlay hints sit right after the name they annotate: `offset: number` instead of `offset : number`.

### Fixes
- When the clipboard can't be read and nothing is pasted, the warning says so, instead of claiming HUME used its in-memory copy.
- `register-grammar!` fails with the reason when its `#:context` query has no `@context` capture, instead of showing no scope headers.
- Dragging the divider between two panes resizes them without `mouse-select` on.
- A click while a key waits for a character, such as after `f`, ends a divider drag.
- Tab completes a path typed right after the command, such as `:e!/tmp/fi`.
- Tab completes a `:` line that starts with spaces.
- `.` after a script command that pastes, such as one calling `paste-after`, pastes at the selection it rebuilt instead of where the cursor was.

## [0.20.1] - 2026-11-10

### Installation
- On Windows, `hume.exe` starts without the Visual C++ Redistributable installed.

## [0.20.0] - 2026-11-10

### Breaking changes
- `core:helix-surround` is removed. For Helix's `m s`/`m d`/`m r`, load the [helix.hume](https://github.com/cvlmtg/helix.hume) plugin instead: `(load-plugin! "cvlmtg/helix.hume")`, which binds the rest of Helix's keys too.

### Installation
- Install with Homebrew on macOS and Linux: `brew install cvlmtg/tap/hume`.
- Releases include a Linux arm64 archive.
- `hume` started through a symlink, such as `~/.local/bin/hume` pointing into an extracted archive, finds its themes and plugins.

### Files & buffers
- A file whose extension several languages share, such as `.pl` for Perl and Prolog, opens as the language its shebang runs. A language you define in `init.scm` gets its extensions, globs and interpreters over a plugin's, and a plugin's over HUME's own.

### Panes & interface
- Scope headers: while you scroll inside a function, class or Markdown section, its first line stays at the top of the pane.
- New `Ctrl-p >`, `Ctrl-p <`, `Ctrl-p +` and `Ctrl-p -` resize the focused pane, `Ctrl-p =` evens the panes out again, and dragging the divider between two panes resizes them.
- Saved sessions keep pane sizes.
- Saved sessions bring back only the files shown in a pane, in any tab, and the file `:b#` returns to, instead of every open file.
- Scrolling fast with the mouse wheel or a held key stops when you stop, instead of lagging behind.
- A macro, or keys typed faster than the screen redraws, leave the view where the same keys typed slowly would. Paging right after a jump, such as `g e` then `Ctrl-u`, pages from where the jump landed, and `(viewport-range)` reports the lines the jump shows.

### Plugins & scripting
- New `buffer-read-only?` tells a read-only view from a buffer you can edit.

## [0.19.0] - 2026-11-06

### Breaking changes
- A plugin declared with `#:languages` works only in buffers of those languages: its hooks and completions skip every other buffer. If you narrow a plugin such as `core:lsp` with your own `#:languages`, list every language you use it in, or use `'("*")`. Such a declaration can no longer list in `#:events` a hook about a buffer, such as `on-buffer-open`: remove it.
- `get-buffer-option` raises for a global-only option such as `theme`, as `set-buffer-option!` does: read it with `get-option`.
- An option value's list items must be strings, as a single value must: write `(set-option! "shell" '("sh" "-c"))`, not `'(sh -c)`. The same goes for the statusline sections given to `set-option!` and `configure-statusline!`.

### CLI
- `--keys` writes every logged message to stderr, including trace detail.

### Configuration & options
- New `:get` command shows an option's value, globally, for the current buffer or for the current pane.

### Editing
- New `undo-persist` option: saving a file also saves its undo history, and opening the file again brings it back.
- New `m u` brings back the selections you built and lost to a later change, all selections included, and `m U` redoes it.
- `u` after typing from `i` or `a` brings back the selection you pressed them on, and redo after Insert mode lands where `Esc` left you.
- Extending by word (`w`, `b`, `Ctrl-w`, `Ctrl-b`) keeps the selection's anchor end in place, for example after `ma(` and `Ctrl-e`.

### Files & buffers
- New `session-persist` option: quitting saves the open files, layout, cursor positions, macros and prompt history, and starting `hume` with no files brings them back. New `:save-session` saves the session at any time.
- New `:new` command (and `buffer-new` editor command) opens an empty scratch buffer. Scratch buffers are numbered: `*scratch*`, `*scratch-2*` and so on.

### Plugins & scripting
- New `unregister-sign-source!` gives back a plugin's gutter sign slot on a buffer.
- `focused-pane` takes `#:in-scope #t`, returning `#f` when the focused buffer is outside the calling plugin's `#:languages`.
- `set-option!` and `set-buffer-option!` refuse a value of the wrong type the way `:set` refuses a bad value: `invalid value for 'mouse': expected a boolean, got an integer`.

### Fixes
- In Insert mode, Up and Down move by screen line on wrapped lines, as `j` and `k` do.
- `Ctrl-o` after `goto-next-buffer`, `goto-prev-buffer` or `goto-alternate-buffer` brings back every selection you left, as after `:b`.
- `Ctrl-o` after `gg`, `ge`, `#`, `{`, `}` or a `g` object jump such as `g f` brings back every selection you left, as after `:goto`.
- A command bound to an Insert-mode or command prompt key gets a `count` of `0`, as a Normal-mode key press does.
- `O` opens the new line above the whole selection and `o` below it, instead of beside the line the cursor is on.
- A confirmation such as "Written 3 lines" no longer hides a warning or an error reported by the same key in the statusline.

## [0.18.0] - 2026-11-03

### Breaking changes
- `diff-lines`, `diff-buffer-lines`, `buffer-revision-diff` and `diff-words` no longer return `'deadline-hit`: drop any code that reads it.
- `on-text-changed` handlers take the changed lines as a second argument: write `(lambda (pane changes) ...)`.
- `buffer-generation` returns an opaque value instead of an integer: compare two with `equal?`, and give `#:expect-generation` only a value `buffer-generation` returned.
- Grammars are downloaded prebuilt instead of compiled on your machine, so installing one needs `curl` and `tar` rather than `git` and a C and C++ compiler. Grammars installed by an earlier version are no longer found: run `:plum-cleanup-grammars` to delete them, then install them again with `:plum-install-grammar` or `plum/ensure-grammars`.
- Release archives no longer include `hume-grammar-build`. To build a grammar yourself, get it from [treesitter.hume](https://github.com/cvlmtg/treesitter.hume).
- `compile-grammar!`, `bundled-language-grammar` and `bundled-grammar-languages` are gone: list HUME's languages with `bundled-languages`.
- `buffer-display-path`'s `#:relative` takes the directory to be relative to: replace `#:relative #t` with `#:relative (cwd)`.
- A drawer's `#:render` is called as `(render rows budget)`: drop the `start` argument, and find what a row needs from its item.
- `lsp-servers` takes no keywords: replace `(lsp-servers pane #:feature f)` with `(hash-ref (lsp-route pane #:feature f) 'servers)`.
- A `#:supersede` key cancels only the pending request for the same buffer: one key per plugin serves every buffer, so drop any per-buffer keys.
- The `"uri"` in `lsp-document-params` and the other `lsp-*-params` results is an opaque value instead of a string, and they return params for a buffer with no file instead of `#f`: drop `#f` checks on them, and don't read the URI out of them.
- `drawer-selected-index` is replaced by `drawer-selection`, which returns the selected row's item and index as `(item . index)`: use `(cdr (drawer-selection token))` where you read the index.
- `picker!` and `live-picker!` take a keymap in place of `on-select`, and `#:actions` is gone: a picker answers only the keys its keymap binds. Pass `(call! "stdlib/picker-keymap" on-select)` for the keys pickers had, add keys with `hash-insert`, and move cleanup that ran on `#f` into `#:on-close`.

### Panes & interface
- `:ls` and `z b` show the buffer you are in in bold and buffers with unsaved changes in the warning color, and `core:undotree` colors its graph and its `@` and `S` markers.
- `z m` colors each file's status, and keeps it visible when the path is too long for the picker.
- `z m` lists files as `git status` reports them, and stays open with git's error when `git status` fails.
- `:messages` shows only warnings and errors. Set the new `messages-min-severity` to `trace` to show debugging detail too, such as a language server's output.
- `:messages` stays up to date while it is open, including when `messages-min-severity` changes.

### Plugins & scripting
- A plugin's picker binds every key itself, and new `picker-move!` moves its selection.
- `core:plum` installs grammars from a folder you built them into before downloading them, with `#:config (hash 'grammar-source "/path")`, for a platform with no prebuilt grammars or for working offline.
- New `buffer-changes-since` lists the lines that changed since a `buffer-generation` value.
- `buffer-text` takes `#:range` to read part of a buffer, such as a selection's text.
- New `buffer-search` finds a pattern in a buffer without moving the selection or changing the current search, and new `word-search-pattern` gives the pattern `*` searches for a word.
- New `stdlib/concat` joins a list of lists, much faster than `(apply append …)` over many lists.
- New `error-text` gives the message of an error a handler caught, without its kind.
- New `stdlib/download!` downloads a file, or a byte range of one, with `curl`.
- New `stdlib/list-entries` lists every entry of a directory.
- New `stdlib/verify-sha256!` checks a file's SHA-256, and new `stdlib/extract-archive!` unpacks a tar or zip archive, refusing one whose symlinks point outside its directory. New `stdlib/find-extractor` finds the program that extracts an archive format.
- Drawer rows can give theme scopes to parts of their text and to the whole row while it is selected.
- Menu rows can give theme scopes to parts of their text and to the whole row while it is selected, as drawer rows can.
- `picker!` and `live-picker!` take `#:render`, which styles or rewrites each row as it is shown and gets the query the rows answer, and new `string-width` gives how many terminal cells a string takes.
- A drawer row too wide for the drawer ends in `…` instead of being clipped, and `show-drawer-list!` takes `#:truncate` to pick the end that is cut.
- New `string-fit` cuts a string to a number of terminal cells behind a `…`, as pickers and the drawer cut their rows.
- An error about one entry of a list given to a decoration, drawer, menu or picker function names that entry by its position, as in `lines 1 'segments 0`.
- New `lsp-route` gives the servers a request would reach, or why it would reach none.
- New `on-inlay-hints-refresh` hook runs when a language server asks for fresh inlay hints.
- `set-signs!` and `set-line-backgrounds!` entries take `'end-line`, to mark a run of lines with one entry.
- When two `set-eol-text!` entries name the same line, the first one in the list wins it, as with `set-signs!` and `set-line-backgrounds!`.
- New `diagnostic-glyph` gives the mark the status line shows for a diagnostic severity.
- `diagnostics-for-buffer`'s `#:range` also takes the `"range"` of `lsp-primary-range-params`.
- `show-popup!` takes `#:anchor 'fit`, which floats the popup near the cursor while its text fits there and docks it otherwise.

### Language servers
- The workspace symbols picker and the goto and references list show a file inside the working directory by its path relative to it.
- The symbol pickers color each symbol's kind and dim its detail.
- The goto and references list gives a row from a file that is not open, whose column is the server's own count, the `markup.italic` scope, so a theme can set it apart.
- Every language server command says why no server can take it, such as a server still starting or a buffer with no file, in the same words for every command.
- Hover docks at the bottom whenever its text, long lines wrapped, would not fit near the cursor.
- Inlay hints refresh when the language server asks, such as once it finishes indexing, instead of on every diagnostics update.

### Performance
- `core:git-diff` refreshes much faster while you type, most of all in large files and files with many changes, and the `diff-` functions no longer take up to a quarter of a second on a large diff.
- `core:buffer-words` updates its index after an edit much faster: it reads only the lines the edit changed instead of the whole buffer, and no longer restarts its scan at every edit.

### Fixes
- On macOS, installing several grammars in one command no longer stops at the script time limit.
- Reinstalling a grammar takes effect at once, without restarting HUME, even while a file of that language is open, and on Windows it no longer fails then.
- A grammar install that fails or is stopped partway keeps the installed grammar working, also when `plum/ensure-grammars` runs from `init.scm`, and `:plum-cleanup-grammars` clears the files it left.
- Installing a language server's `.zip` or `.tar` archive on Windows works when HUME runs from Git Bash.
- A failed or interrupted `:lsp-install` over an installed server keeps the installed version instead of removing it.
- The `z r` references list keeps every row on the right line and column after an edit that doesn't change the line count.
- `:plum-install-grammar`, `:plum-install-theme` and `:lsp-install` show what they are installing, and what they installed, on their output screen, which stays in the terminal after you quit.
- `core:git-diff` applies its `'signs` and `'inline` settings to buffers opened before it loaded, and its first toggle on such a buffer turns that rendering on.
- `core:git-diff` picks up a commit made outside HUME when HUME regains focus.
- `core:git-diff` warns about a bad ref when you give it to `:toggle-git-signs` or `:toggle-inline-diff`, not again each time it refetches.
- Messages about a broken grammar, a failed format or a failed language server install no longer start their reason with `Error: Generic:`.
- Removing a theme repository, or an update that drops a theme, keeps that theme when another installed repository ships it.
- When a grammar fails to install, `plum/ensure-grammars` skips the grammars that need it instead of installing them broken, and `:plum-install-grammar` reports the grammar it skipped.

## [0.17.0] - 2026-10-28

### Breaking changes
- `(hume/yield!)` is gone: the script budget stops a script on its own, so delete any call to it.
- `stdlib/run!` is gone: call `run-capture!`.
- `stdlib/selection-anchor`, `-head`, `-start-char`, `-end-char` and `-primary?` are gone: call the built-in `selection-anchor`, `selection-head`, `selection-start-char`, `selection-end-char` and `selection-primary?`.
- `grammar-url`, `grammar-rev`, `grammar-symbol` and `grammar-subpath` are gone, and `hume-version` and `bundled-language-grammar` return a hash instead of a list: read a field with `hash-ref`, such as `(hash-ref g 'url)`.
- `log!` spells its warning severity `'warning`: replace `'warn`.
- `core:buffer-words`'s `"lines"` option is `"chars"`, counted in characters: replace it in your `#:config`, or drop it.
- A plugin's options, key bindings, languages, grammars and language servers no longer override what your `init.scm` or `:set` set, even when the plugin loads later. A command you run, such as `:lsp-install`, still replaces them for the session.
- A second `define-language!` for one language in your `init.scm` is ignored with a warning: merge the two.
- `set-option!` and `set-buffer-option!` take a value only of the type `get-option` returns, and a named value is a string: write `"soft"` for `'soft`, `4` for `"4"`, `#t` for `"true"` and `'("fish" "-c")` for `"fish -c"`.
- `(get-option "statusline")` returns `(hash 'left 'center 'right)`, each a list of element names, instead of the `"a,b|c|d"` text, and `set-option!` takes that hash.
- A plugin's `#:config` and the `stdlib/config-*` readers take symbol keys: write `(hash 'signs #f)` for `(hash "signs" #f)`. `load-plugin!` raises for a string key.
- `plugin-config` and `plugin-dir` raise outside a plugin's code, such as at the top level of `init.scm`.
- `stdlib/config-integer` takes an integer minimum: replace a `#f` minimum with the lowest value you accept.
- `declare-plugin!` raises, instead of ignoring the entry, for an entry or command name declared twice, a command name already taken, or a declaration after the plugin's `load-plugin!`: merge, rename or move it.
- `call!` raises instead of returning `#f` for a command it can't reach, for a built-in command while `init.scm` or a plugin loads, and for a negative count: probe an optional command with `command-exists?` first.
- A built-in `:` command refuses an argument or a `!` it doesn't use, `:b!` and `:e! <path>` included.
- A callback handed to HUME that can't take the arguments it will get raises when you pass it, instead of failing when it runs.
- A `spawn-async!` callback takes one argument, the hash `run-capture!` returns: write `(lambda (result) ...)` and read `(hash-ref result 'exit)`.
- `on-trigger-char` passes a Scheme char, and the trigger setters take a list of chars: write `'(#\.)` for `'(".")`.
- `after!`, `spawn-async!` and `path-programs` return an opaque timer or job instead of an integer: compare two with `equal?`. `cancel-timer!` takes only a timer and `cancel-async!` only a job.
- `path-programs` lists in the background: it takes a `(lambda (names done?) ...)` callback and returns a job. Move code that used its result into the callback, and out of the top level of `init.scm` or of a plugin loaded at startup.
- `run-capture!` and `spawn-async!` cut a stderr longer than 8 KiB, and `run-capture!` fails past 64 MiB of stdout, as `spawn-async!` does.
- `run-inline-output!` raises outside an `#:inline-output` command, the top level of `init.scm` included: move the call into one, or use `run-capture!`.
- Steel's own print functions (`display`, `displayln`, `newline`, …) write over the editor's screen: report with `log!`, or print inside an `#:inline-output` command with the new `print!`.
- `close-buffer!` raises for a buffer with unsaved changes: pass `#:discard-unsaved #t` to drop them.
- `paste-text!` raises for a read-only buffer instead of doing nothing.
- `edit-text!` edits for no pane when `pane` no longer shows its buffer, as `apply-text-edits!` does.
- `switch-to-buffer!`, `show-read-only-buffer!` and `goto-location!` return the pane now showing their target: use it for the next call on that buffer.
- A path given to a HUME call resolves `..` the way the operating system does, and raises for a `..` after a directory that doesn't exist.
- `define-language!` raises, instead of skipping the entry, for an invalid glob, extension or shebang: give a shebang as the interpreter's name alone, such as `"python"`.
- The decoration and trigger setters take the pane first: write `(set-signs! pane source signs)` for `(set-signs! source pane signs)`, and the same for `set-inlay-hints!`, `register-sign-source!`, `set-virtual-lines!`, `set-eol-text!`, `set-extra-highlights!`, `set-line-backgrounds!`, `set-statusline-text!` and the two `set-attachment-*-triggers!`. `set-hook-triggers!` and `set-completion-triggers!` take the language first.
- A virtual line names its side with `'side` instead of `'anchor`, and its `'segments` take `'start-char-col`/`'end-char-col`, char columns in its `'text`, instead of `'start-char`/`'end-char`.
- The decoration, trigger and completion-source builtins raise for an empty or blank source name.
- `show-menu!`, `show-drawer-list!` and `update-drawer-list!` take `(display . payload)` pairs, as `picker!` does, and `on-select` gets the row's payload instead of its index.
- `update-drawer-list!` raises on an empty list instead of returning `#f`: close the drawer instead.
- `picker!` and `live-picker!` return `#f` when `.` answers them without opening, as `show-menu!` does.
- Keymap names are strings, like command and plugin names: write `#:keymap "my-keys"` for `#:keymap 'my-keys`.
- `#:supersede` takes a key made by the new `lsp-supersede-key` instead of a string: define one with `(define my-key (lsp-supersede-key))` at your plugin's top level.
- `diagnostic-counts` returns `(hash 'error 'warning 'info 'hint)` instead of `'errors`/`'warnings`, and, like the statusline, counts only severities at or above `lsp-diagnostics-min-severity` or its new `#:severity`.
- `diff-lines`, `diff-buffer-lines` and `buffer-revision-diff` return `(hash 'hunks … 'deadline-hit …)`, as `diff-words` does: read `(hash-ref result 'hunks)`. A hunk's `'words` is `#f` when it was too large to compare word by word.
- `completion-emit!` for a request already answered without `#:more` is dropped and returns `#f`: answer with `#:more #t` until the last part.
- A `'minibuf` completion source raises for a nonzero `#:priority` and for `#:incomplete #t`, which never had an effect there.

### Plugins & scripting
- `steel-command-budget-ms` and `steel-init-budget-ms` stop a script that runs past them, so a plugin stuck in a loop can't freeze HUME.
- `lsp-stop!` and `lsp-restart!` take a server value, to stop or restart that one server.
- `completion-emit!` takes `#:more #t` to answer a request in parts, and `register-completion-source!` takes `#:cancel` to stop work for a request HUME no longer waits on.
- `completion-emit!` with `#f` for its id returns `#f` instead of raising.
- `plugin-config` and `plugin-dir` work in a plugin's commands, hooks and callbacks, not only in its body.
- `edit-text!` takes `#:expect-generation`.
- `set-cwd!` works from `init.scm` too.
- New `buffer-char-count`, `find-program`, `remove-dir!`, `replace-dir!`, `try-lock-file!` and `unlock-file!`.
- An error from a HUME function starts with the name you called it by, once, and names the argument at fault.
- `set-option!` and `get-option` on `language` or `line-ending` point to `set-buffer-option!` and `get-buffer-option` instead of reporting an unknown setting.
- `.` passes a `#:repeatable` command the same `count` its first run got.

### Performance
- HUME starts faster: it loads each grammar the first time a file needs it instead of all at startup, and compiles `init.scm` and plugins faster.

### Fixes
- On Windows, closing the terminal window lets HUME shut down cleanly instead of ending it at once, also while a command's output is shown.
- `diff-lines` and `diff-words` work at the top level of `init.scm` and in a plugin body.
- `lsp-show-status!` opens the status view on the pane it was given.
- `lsp-language-servers` sees a `set-language-servers!` or a registration made earlier in the same call.
- `:b`, `:goto` and `:set` without an argument report what they take as an error in `:messages`.
- `apply-text-edits!` does nothing for an empty edit list instead of raising, and `apply-workspace-edit!` leaves a file with no edits alone instead of opening it.
- A language server's own workspace edit, such as one a code action asks for, shows how many buffers it changed, and an edit that changes nothing shows nothing.
- `:lsp-install` refuses a server archive with a symbolic link that points outside the server's directory, and a failed install removes what it had installed.
- A HUME that exited can't leave `:lsp-install` locked.
- The Linux archive runs on glibc 2.28 and later: Ubuntu 20.04, Debian 10, RHEL 8 and newer.
- Plugin code that runs later (debounced and timed functions, background process and language server replies, picker actions) no longer reads wrong values or crashes HUME after a while.
- A plugin error that passes through nested `with-handler`s no longer crashes HUME.
- Loading some plugin code no longer prints stray text over the screen.
- A debounced function no longer runs twice: `cancel-timer!` and `cancel-async!` also drop a timer or callback that was due but hadn't run. `cancel-timer!` can't cancel one of HUME's own timers.
- An error in a timer, a background reply or another plugin's callback no longer empties a completion menu that is still waiting on a source.
- `core:git-diff`'s inline diff keeps its word highlights when the machine is busy.
- `show-menu!` raises on an empty list instead of opening a menu that crashed HUME on Enter.
- Built-in languages are detected by file patterns that name a directory, such as GitHub workflow files and `.vscode/*.json`, and by extensions with several parts, such as `.js.map`.
- Scripts whose first line runs a versioned interpreter, such as `#!/usr/bin/env python3` or `#!/usr/bin/lua5.4`, get their language, and so do V scripts.
- Signs, virtual lines, end-of-line text and line backgrounds no longer disappear when you delete the first character of their line, or its whole indent.
- A plugin's gutter signs keep working after `:e!` reloads a changed file.
- A completion item whose range a language server sent backwards no longer moves the completion menu.
- `:e!`, and reloading a file that changed on disk, keep a language you set with `:set buffer language=` or `set-buffer-option!`.
- `Tab` on the `|` prompt lists programs as it finds them, so HUME keeps responding on a slow `PATH`, like WSL's Windows directories.
- `core:buffer-words` no longer stalls typing on a file with very long lines, nor resets the highlighted item of an open completion menu while it indexes.
- `Ctrl-c` during a command that shows a program's output, such as a grammar install, stops that program instead of quitting HUME.
- A file opened through a symlink is named after the link you opened, not its target, in the statusline, tab labels, `:ls` and `:b`.
- HUME notices when the symlink you opened a file through starts pointing at another file: `:w` refuses to overwrite it, and `:e!` reads the new one.
- `..` after a symlink in a path you type goes to the link target's parent.
- `goto-location!` takes a path as written, like every other path a plugin passes: a `$` or `~` in a file name no longer opens some other file.
- Every file named on the command line expands `~` and variables like `$HOME`, the first one included, and so do `--config` and `--output`.
- `r`, `J`, `&`, `>`, `<`, surround, case changes and a terminal paste on a read-only buffer say so instead of doing nothing, and every read-only refusal names the buffer.
- Macros record and replay in a read-only buffer such as `:messages`, and an edit a macro replays there is refused out loud.
- A failed `compile-grammar!` includes the compiler's error output, and the compiler never writes over the screen.

## [0.16.1] - 2026-10-22

### Fixes
- Installing into `~/.local` no longer mixes the bundled plugins and themes with your own: the macOS and Linux archives keep them in `share/hume/runtime/`. HUME refuses to start when `HUME_RUNTIME` points at the data directory.

## [0.16.0] - 2026-10-22

### Breaking changes
- Grammars are compiled by `hume-grammar-build`, which ships beside `hume`. Copy it along with `hume` when you install by hand, and name both packages with `cargo install`: `cargo install --git https://github.com/cvlmtg/HUME hume-editor hume-grammar-build`.
- Key-bindable commands of the core plugins take their plugin's prefix. Rename them in your bindings and `call!`s: `lsp-fmt` is `lsp/format-source`, the other `lsp-*` commands and `goto-next-diagnostic`/`goto-prev-diagnostic` take `lsp/`, `toggle-undotree` is `undotree/toggle`, `picker-*` are `pickers/*`, `plum-ensure-grammars` is `plum/ensure-grammars`, `classic-*` and `vim-*` are `classic-paste/*` and `vim-keybind/*`, and `helix-delete-surround`/`helix-replace-surround` are `helix-surround/delete`/`helix-surround/replace`. Typed `:` commands keep their names.
- Options start with the area they belong to. Rename them in your `init.scm` and `:set` calls: `tab-width` → `indent-width`, `tab-style` → `indent-style`, `smart-indent` → `indent-smart`, `auto-pairs` → `insert-auto-pairs`, `cursor-shape-insert` → `insert-cursor-shape`, `select-inserted-text` → `insert-select-on-exit`, `line-number-style` → `gutter-line-numbers`, `signcolumn` → `gutter-signs`, `object-jump-align` → `scroll-jump-align`, `jump-line-threshold` → `jump-list-min-lines`, `history-capacity` → `prompt-history-levels`, `prefer-line-comments` → `comment-prefer-line`, `auto-read` → `file-reload-prompt`, `before-save-timeout-ms` → `hook-before-save-timeout-ms`, `viewport-debounce-ms` → `hook-viewport-debounce-ms`, `statusline.mode-colors` → `statusline-mode-colors`, `lsp.diagnostics-severity-floor` → `lsp-diagnostics-min-severity`, and the other `lsp.` options take `lsp-` (`lsp-request-timeout-ms`).
- `offset->line`, `line->offset`, `lsp-position->offset` and `lsp-range->offsets` are `char-offset->line`, `line->char-offset`, `lsp-position->char-offset` and `lsp-range->char-range`, and `core:stdlib`'s `stdlib/cursor-char-index`, `stdlib/selection-start` and `stdlib/selection-end` are `stdlib/cursor-char-offset`, `stdlib/selection-start-char` and `stdlib/selection-end-char`.
- `lsp-locations->display-parts` is `lsp-locations->places`, which no longer merges locations; `lsp-locations->merged-places` does.
- Position hashes name their unit: `'start`/`'end` are `'start-char`/`'end-char` or `'start-line`/`'end-line` in `viewport-range`, `lsp-range->char-range`, `set-extra-highlights!`, `set-virtual-lines!` segments and `diagnostics-for-buffer`, whose `'line` is `'start-line` and whose `'end-line` is one past the diagnostic's last line. `set-inlay-hints!` takes `'char-offset` for `'offset`.
- `diff-words` hunks carry `'old-start-char`, `'old-end-char`, `'new-start-char` and `'new-end-char`. `diff-lines`, `diff-buffer-lines` and `buffer-revision-diff` hunks carry `'old-start-line`, `'old-end-line`, `'new-start-line` and `'new-end-line` (end exclusive) in place of `'old-start`, `'old-count`, `'new-start` and `'new-count`, and their `'words` spans change shape.
- A line range is one value, `(hash 'start-line s 'end-line e)`: `viewport-range` returns it, `buffer-lines` takes it as `#:range` in place of `#:start` and `#:end`, and `on-viewport-change` handlers receive `(pane range)`.
- `char-offset->line` and `buffer-cursor-line` put the end of the buffer on its last line and raise for an offset past it. `lsp-range->char-range` returns `#f`, and `apply-text-edits!` and `apply-workspace-edit!` raise, for a range past the end of the document instead of clamping it.
- `goto-location!` returns `#t` or `#f`, a pane target takes `'char-offset` in place of `'line` and `'char-col`, and a URI is no longer a target: pass the path. `diagnostics-for-buffer` entries have no `'char-col`: jump with `'start-char`.
- Calls that need language servers, diagnostics, completion, timers or background processes raise where those are unavailable, such as in a drawer's `#:render`, instead of returning an empty answer.
- `live-picker!` takes `#:source (picker-command-source argv-for)` in place of `#:command`.
- Typed command names can contain digits, so an argument needs a space before it: `:e 1.txt`, not `:e1.txt`. `:b2` still works.
- `bind-key!` raises for a key sequence in `'insert` mode, and `bind-key-extend!` outside `'normal`. Neither binding ever ran, so delete it.
- Command names ignore case, and `define-command!` and `#:commands` raise for an uppercase name: rename such commands to lowercase.
- `s` matches each selection's text on its own, without a line break it ends on, so `^`, `$` and `\b` see the selection's edges: add `(?m)` for `^` and `$` to match at each line inside it.
- `spawn-async!` passes `#f` as the exit code when the command could not start or was killed by a signal, as `run-capture!` does: compare it with `equal?`, not `=`.

### Editing
- `|` pipes each selection through a shell command in the background, and `Ctrl-|` in Insert mode inserts a command's output at each cursor. The new `shell` option sets the shell.
- `Ctrl-r` in Insert mode and on the command line inserts a register or the current file's path.
- `m i x` and `m a x` select inside or around a tag pair, and `g x` and `g X` jump to the next or previous one, with or without a markup grammar.
- `Ctrl-a` and `Ctrl-s` add to or subtract from the number, date or time at each selection, and `G A` and `G S` count up or down across selections.

### Panes & interface
- `Shift-Tab` (kitty) and `Ctrl-p P` focus the previous pane.
- `core:git-diff`'s new `"branch-style"` config can show the statusline branch as `⎇ main`.
- The bottom drawer has a border, which `popup-border` turns off.
- New bundled themes: Catppuccin, Tokyo Night, One Dark, Dracula, GitHub, Kanagawa, Rosé Pine, Solarized and Nord, with their variants.
- The statusline's search match count hides once you type in Insert mode and comes back when you leave it.

### Plugins & scripting
- A `live-picker!` source gets a token per query, so a slow source can't overwrite newer rows.
- New `on-before-buffer-save` hook can hold a write until its handler is done.
- `core:git-diff` has key-bindable `git-diff/toggle-inline-diff` and `git-diff/toggle-git-signs`.
- New `paste-text!` inserts text as a paste would, and `edit-text!` replaces char ranges of a buffer in one edit.
- `bind-key!` takes `'command` to bind keys in the command mode prompt and in plugin prompts.
- Key bindings can apply to some buffers only, with `bind-key!`'s `#:keymap` and the new `attach-keymap!`.
- `buffer-display-path` takes `#:relative #t` for the path relative to the working directory.
- New `register-name?` tells whether a string names a register.
- New `register-shell-dialect!` teaches `Tab` on the `|` prompt another shell's quoting.
- `completion-emit!` takes `#:span` and `#:prefix` for a `'minibuf` source.
- New `path-entries`, `path-programs`, `home-dir` and `string-common-prefix`.
- `load-plugin!` takes `#:ref` to pin a plugin to a tag, branch or commit, and `declared-plugin-ref` reads it back.

### Language servers
- `z s` and `z S` pick a symbol of the current file or of the whole project and jump to it.
- New `lsp/format-document` formats the buffer from a save hook. The manual's earlier format-on-save recipe never formatted the saved file: replace it with the new one.

### Performance
- Typing, scrolling and redrawing are faster.

### Fixes
- A `'minibuf` completion source gets the cursor counted in characters, not bytes.
- Tab completion of a file path treats a link to a directory as a directory, and ignores letter case on Windows.
- On Windows, closing a picker or stopping a language server also stops the programs it started.
- Git run by a language server fails at once on a private repository or expired credentials, instead of waiting for a password nobody can type.
- A language server's log keeps going after a line that is not valid UTF-8.
- A command or language server that cannot start because its working directory is missing says so, instead of reporting the program as missing.
- A failed `:plum-install-theme` or `:plum-install-grammar` over an installed theme or grammar keeps the installed one working.
- `:plum-install-grammar` installs grammars partly written in C++, such as YAML and Vue, and no longer needs the tree-sitter CLI.
- In Insert mode, `End`, `↑` and `↓` reach the end of a line, after its last character.
- The command line's completion menu opens right above the command line, over an open drawer or docked popup, instead of above them.
- Headless `--keys` runs print warnings and errors on stderr and exit with status 1 when an error is logged, lay the file out on an 80×25 screen, and honour a `FILE:LINE[:COL]` input.
- Centring, scrolling, `:split`, `viewport-range`, and popup and picker paging count a drawer, docked popup or tab bar that opened or closed since the last screen update.
- In a macro, `Ctrl-d` and `Ctrl-u` scroll a popup opened by the previous key, and the completion documentation box after a selection move, instead of closing the popup or paging the wrong text.
- `set-extra-highlights!`, `set-inlay-hints!` and `set-virtual-lines!` segments accept a char offset inside a character such as an emoji sequence.
- `json-ref-or` returns its default for a field the server sent as `null`, so a code action whose `disabled` is `null` is offered.
- `apply-text-edits!` and `apply-workspace-edit!` still apply after the pane switches buffers, and `apply-text-edits!` and `lsp-document-params` work without a pane.
- `#` on a closing tag finds its opening tag past a commented-out tag.
- `[` after pasting from the clipboard or a register skips the kill-ring entry holding the same text instead of pasting it again.
- A key bound with `bind-key-extend!` extends the selection, not only when the binding starts with `Ctrl`.
- `p` still pastes what you last deleted, changed or yanked after a language server, a background `|`, or a plugin's timer or hook changes some text.

## [0.15.0] - 2026-10-15

### Breaking changes
- `lsp.inlay-hints` is removed: `:toggle-inlay-hints` toggles them per buffer, and `core:lsp`'s `inlay-hints` config turns them on everywhere.
- `lsp.format-max-ranges` moves to `core:lsp`'s `#:config`, and `lsp.viewport-debounce-ms` is `viewport-debounce-ms`.
- `bind-wait-char!`, `request-wait-char!` and `pending-char` are removed: commands read keys with `on-next-char!`, so `bind-key!` binds any command.
- `repeat-last-action` runs only from a key: `call!` of it raises an error.
- `word-selects-whitespace` takes `off`, `before` or `after` instead of `true`/`false`, and `maw`/`maW` follow it.
- The bottom drawer moves one row with `Down`/`Up` instead of `Shift-Down`/`Shift-Up`; `j`/`k` still move the cursor in the buffer.
- `define-language!` no longer takes `#:roots` or `#:language-id`: set them with the new `configure-language!`.
- `:plum-install-grammar`, `:plum-list-grammars` and `plum-ensure-grammars` take and list language names: remove a grammar installed under another name, such as `proto`, with `:plum-cleanup-grammars`.

### Editing
- `G G` comments or uncomments the lines of each selection, and the new `prefer-line-comments` option prefers line comments to a block comment.
- `.` reuses your answers to a `#:repeatable` command's character read, picker, prompt or menu instead of asking again.
- With the kitty keyboard protocol, `Ctrl-?` searches backward and extends the selection.
- Enter, `o` and `O` indent new lines from the language's syntax tree. Run `:plum-install-grammar <language>` again for each grammar installed before this release.
- `:set buffer line-ending=lf|crlf` converts a buffer's line endings.

### Panes & interface
- `Ctrl-p r` and `Ctrl-p R` rotate the panes in the focused pane's row or column forward and back.
- Hover, signature help and the completion documentation box grow up to 120 columns wide, up from 60.

### Theming
- With no `theme` set, HUME loads `sand` from `themes/`, so edits to `sand.toml` apply.

### Plugins & scripting
- New `configure-language!` sets a language's project root markers, language server identifier and comments.
- New `bundled-language-grammar` and `bundled-grammar-languages` read the grammars HUME ships for each language.
- New `show-read-only-buffer!` shows text in a read-only buffer, reused by name.
- New `read-data-file`, `data-file` and `data-file-names` read a plugin's Scheme data files.
- New `safe-path-segment?` checks that a name is safe to use as one path component.
- New `stdlib/report-section` and `stdlib/show-report!` in `core:stdlib` show a list as titled sections in a read-only buffer.
- `call!` can pass a pattern to `search-forward`, `search-backward` and `sift-within`, and a character to `find-forward`, `find-backward`, `till-forward`, `till-backward`, `replace` and `surround-add`.
- A completion item's `documentation` and `detail` show in the completion documentation box.
- `register-grammar!` takes an `#:indents` query that indents new lines from the syntax tree.

### Language servers
- A box beside the completion menu shows the highlighted completion's documentation, which the new `completion-docs` option turns off.

### Fixes
- The search and sift prompts report an invalid or unmatched pattern the same way scripts do. An invalid search pattern is not stored.
- After `q`, `Q` or `"`, a click or paste cancels the register wait. Esc cancels only the wait.
- `.` after an Insert session in which you pressed an arrow key leaves a cursor, as Esc did, instead of selecting the typed text.
- `.` after an Insert session that ended at a key opening a search, sift or `:` prompt repeats the typed text without an error or a prompt.
- `.` inside a macro repeats the last change, including one made before the macro ran. After a macro, `.` repeats the last change the macro made.
- `n`, `N` and `m/` with no search pattern report it. `.` of a change whose selection step finds no pattern or no match leaves the text alone.
- `i`, `a`, `I`, `A` and the other Insert entries leave the selection where it was when they are refused: on a read-only buffer, or while another pane is in Insert mode on the same buffer.
- A paste with nothing to paste and `[`/`]` with nothing to cycle say why in the status line, and stop `.` or a macro there.
- `:e!` restores a file's line ending even when its text is unchanged.
- With soft wrap, `select-word-nearest-on-line` on a word that fills its display line no longer selects the space that starts the next display line.
- In Extend mode, `w` after a backward extend moves the selection's start forward by one word instead of doing nothing.
- In Extend mode, `w` onto the first word of an indented line takes the space after that word, as `w` does in Normal mode.
- `:plum-list-plugins`, `:plum-list-grammars` and `:plum-list-themes` show their whole lists in a read-only buffer.
- `:lsp-catalog` shows the server list in a read-only buffer, sorted by name, instead of printing it over the editor.
- `core:lsp-install` reports a server whose install receipt is damaged as an interrupted install, instead of failing to load.
- A position an `lsp-request!` holds through `#:tracked` is released when the code that sent the request raises an error afterwards, instead of staying tracked.

### Performance
- Text objects and highlighting are faster in Markdown files with many code blocks.

## [0.14.1] - 2026-10-08

### Fixes
- A server that is slow to start no longer gets a burst of inlay-hint requests and `lsp inlay hints: timed out` messages.
- On Windows, `buffer-path` and the `'root` of a `lsp-server-status` entry no longer start with `\\?\`.
- HUME reports its working directory to the terminal (OSC 7), so a new WezTerm split or tab opens in HUME's directory, including after `:cd`.

## [0.14.0] - 2026-10-08

### Breaking changes
- Every scripting function with an effect ends in `!`: `declare-plugin!`, `load-plugin!`, `lsp-request!`, `lsp-notify!`, `after!`, `stdlib/run!`, `stdlib/write-file!`, `stdlib/delete-file!`, `stdlib/delete-dir!`.
- `buffer-cursor-line` and `offset->line` return 0-based lines.
- `on-mode-change` passes the old and new modes as symbols (`'insert`).
- `spawn-async!`, `run-capture!` and `stdlib/run!` take the working directory as `#:cwd`.
- Ctrl-c during an inline-output command no longer reaches a child of `run-capture!` or `stdlib/run!`.
- `buffer-selections` entries are opaque: read them with `stdlib/selection-anchor`, `-head`, `-start`, `-end` and `-primary?`. `stdlib/selection-start` and `-end` are new.
- `show-popup!` and `show-menu!` return a token, which `close-popup!`, `close-menu!` and `picker-close!` take.
- The `on-select` of `show-drawer-list!` and `update-drawer-list!` takes a second argument, the token of the drawer that called it.
- Decoration entries are symbol-keyed hashmaps: `set-signs!`, `set-eol-text!`, `set-extra-highlights!`, `set-virtual-lines!`, `set-line-backgrounds!` and `set-inlay-hints!` take `(hash 'line l 'text t 'scope s)` and the like.
- Builtins that returned a positional list or pair return a symbol-keyed hashmap: `diagnostic-counts`, `run-capture!`, `stdlib/run!`, `viewport-range`, `lsp-range->offsets`, `diff-lines`, `diff-buffer-lines`, `diff-words`, `lsp-locations->display-parts`. `goto-location!` and the `#:range` of `diagnostics-for-buffer` take one.
- `diagnostics-for-buffer` and `lsp-server-status` entries use symbol keys, and a diagnostic's `'severity` and a server's `'state` are symbols.
- Options renamed: `scrolloff` → `scroll-margin`, `autoread` → `auto-read`, `mouse-enabled` → `mouse`, `auto-pairs-enabled` → `auto-pairs`.
- Options that take one of a fixed set of names return a symbol from `get-option`/`get-buffer-option` and the `on-option-change` hook, and `set-option!` accepts a symbol or a string.
- `configure-statusline!` rejects an empty element name.
- `register-trigger-chars!` is `set-hook-triggers!`, and `completion-set-trigger-chars!` is `set-completion-triggers!`.
- `language` is a buffer option: use `set-buffer-option!`/`get-buffer-option`. `set-buffer-language!` and `buffer-language` are gone. `""` clears the language, and `on-language-set` passes `""` instead of `#f`.
- A typed command whose lambda declares no `arg` parameter rejects a typed argument, and one that declares no `force` parameter rejects `!`, instead of dropping them. A lambda with a rest parameter still receives both.
- `on-lsp-notification` is a hook, called with `(server method params)`. `register-lsp-notification-hook!` handles only chosen methods.
- `:lsp-install`, `:lsp-uninstall` and `:lsp-servers` moved to the new `core:lsp-install` plugin: add `(load-plugin! "core:lsp-install")` to keep them. `:lsp-servers` is `:lsp-catalog`, and `:lsp-rescan-servers` is removed.
- `:ls` lists buffers in the bottom drawer instead of a `[buffers]` buffer, so `(buffers)` and `on-text-changed` see no `[buffers]` buffer.
- The bare `(declare-plugin! "core:x")` form is removed, and `declare-plugin!` no longer takes `#:config`: use `(load-plugin! "core:x" #:config …)`. A plugin that ships a `manifest.scm` loads lazily.
- `hume-target`, `sha256-file`, `unpack-gz`, `unpack-zip`, `unpack-tar`, `mark-executable!`, `acquire-install-lock!` and `release-install-lock!` are removed.
- `register-lsp-server!` takes a server name and only says how to start it: `(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")`. A language's servers come from `set-language-servers!`. `unregister-lsp-server!`, `:lsp-stop` and `:lsp-restart` take that name, and `lsp-registered-for-language?` is replaced by `lsp-server-registered?`.
- `on-lsp-attach`, `on-lsp-detach` and `on-lsp-notification` pass a server instead of a language, and attach and detach fire once per server.
- `lsp-server-status` entries have `'name` and `'languages` instead of `'language`. `lsp-server-for-buffer` is replaced by `lsp-servers` and `lsp-server-name`.
- `lsp-request!` and `lsp-notify!` pick among a buffer's servers by method, `#:feature` or `#:to`, and a request no server can take calls back with the reason. A request callback's `err` is a hash with `'kind` and `'message`.
- `lsp-capabilities` takes a server, not a pane.
- A server stopped with `:lsp-stop` stays stopped until `:lsp-restart` or `:reload-config`.
- `completion-emit!` takes a list of entries: pass an `lsp-request!` answer as `(list res)`.
- `diagnostics-for-buffer` entries carry `'server`, and `lsp-locations->display-parts` rows carry `'location`.
- `lsp-position-params` and its siblings give each server position values in its own column units, not line and character numbers.

### Plugins
- `:plugin-status` also lists plugins that are not installed or whose `manifest.scm` failed.
- `declare-plugin!` takes `#:entry` to load a plugin in pieces, and can name a local `./file.scm` to load it lazily.
- `core:plum` loads its plugin, grammar and theme commands separately, each on first use.
- New `(plugin-dir)` returns the calling plugin's directory.
- New `(hume-version)`, `(hume-version>=? major minor patch)` and `(command-exists? name)` let a plugin adapt to the running editor.
- `set-eol-text!` takes `#:hide-on-insert-line`.
- `register-completion-source!` takes `#:token-chars` for extra token characters in a `'buffer` source.
- New `lsp-capability` reads what a server advertises for a feature or a method.
- `define-language!` takes `#:roots`, the file names that mark a project root for the language. Language servers start in the root found for the buffer's language.
- New `track-position!`, `tracked-position-params`, `untrack-position!` and `lsp-request!`'s `#:tracked` keep a position through edits.
- New `lsp-request-all!` sends a request to every server of a buffer that can answer and calls back once.
- `set-attachment-hook-triggers!` and `set-attachment-completion-triggers!` set trigger characters for one buffer's attachment to one server, for one feature.
- `lsp-request!` and `lsp-request-all!` take `#:unavailable 'empty`, which answers a request no server can take with an empty result instead of an error.
- `run-inline-output!` takes `#:env`.
- `core:buffer-words` indexes 100 lines on each side of the cursor per step, down from 200.
- New `core:undotree` plugin: `:undotree` browses the buffer's undo tree in the bottom drawer.
- New `buffer-undo-tree` and `goto-revision!` read the undo tree and jump to a revision, and the `on-undo-history-changed` hook fires when it changes.
- New `buffer-revision-diff` returns the line hunks, with word spans, between a revision of the undo history and the buffer's current content.
- New `git-diff/render-diff` and `git-diff/release-diff` in `core:git-diff` let a plugin draw its own hunks inline in place of the buffer's git diff.
- `show-drawer-list!` takes `#:selected` to open on a given row, and the drawer keeps the selected row visible.
- `show-drawer-list!` and `update-drawer-list!` take `#:render`, which draws only the visible rows and lets the items be any values.

### Editing
- Tab on the `:` line first completes the text all candidates share. `command-completion=first-candidate` fills in the first candidate at once.
- Selections never split a character: text objects, motions, edits, search, `:sort`, join, paste and undo keep a letter with its combining marks, emoji sequences and flags whole.
- `f`/`t`/`F`/`T` match composed and decomposed forms alike, and `:sort` treats them as equal.
- `G C` capitalizes with title case.
- `#` matches tags with non-ASCII names.
- No-break and ideographic spaces count as indentation.
- A yank remembers whether it took whole lines, and pastes as lines or inline to match. Clipboard text counts as lines when it ends with a newline.
- `d` and `y` leave the file's last line break out of the register unless the selection covers whole lines. `d` or `c` that removes nothing leaves the register and kill ring alone.
- With several cursors, `d`, Backspace, `Ctrl-w` and pair deletion remove the union of overlapping ranges, and `J` joins a line once.
- Pasting lines over a selection adds a line break in front only when the selection does not start its line.
- `Tab` with several cursors moves each to its own tab stop, and copying a selection to the next or previous line keeps whole lines whole.
- `t`/`T` with a count stop against the counted match, and `=`/`-` after them move on to the next one.
- `X` and `x` select the cursor's own line.
- `mii` selects the last insertion after other edits.
- Search highlights follow a paste while it can still be cycled.
- Jumps from Insert mode record the right jump-list position and end the typed-text selection.
- A mouse drag extends from the selection's current anchor.
- Closing a pane that has a search or sift open ends it instead of crashing.
- Cancelling a search after a language server edited the buffer restores the original selection.
- A selection ending on a line break no longer covers virtual text at the end of that line.
- An inline diff's deleted lines wrap like the buffer line, so a word removed past the pane edge is visible.
- Typing a quote right after the same quote no longer opens a pair, so ```` ``` ```` and `"""` come out as typed.

### Files & buffers
- `:e path:line[:col]` jumps to a position on open.
- If HUME crashes or loses its terminal, it saves unsaved changes to a dump file and offers to restore them when the file is next opened.
- Text typed in Insert mode counts as unsaved at once, so `:q`, `:qa`, `:bd` and `:e` refuse to drop it.

### Terminal & compatibility
- A crash in a background thread leaves the terminal intact. It shows in `:messages` and is printed after you quit.
- Yanks reach the clipboard over SSH through OSC 52 when the terminal allows it.

### Language servers
- A buffer uses every server in its language's list at once, such as ESLint beside typescript-language-server. New `set-language-servers!`, `set-default-language-servers!` and `lsp-language-servers` set and read those lists.
- `:lsp-install` also takes a server name, such as ruff or tombi. With `core:lsp-install` loaded, every language starts with Helix's servers for it.
- A language server stops once no open buffer uses it.
- `:lsp-install` supports many more servers, including terraform-ls, jdtls and servers installed through `go`, `pip`, `gem` or `dotnet`, and says so when a server doesn't support your platform.
- The `:diagnostics` drawer names the tool that reported each diagnostic: its `source`, or the server's name when it sets none.
- Diagnostics from a server that only reports on request, such as ESLint, show.
- Diagnostics are hidden on the line you are typing on in Insert mode, unless the new `lsp.diagnostics-on-insert-line` is set.
- `on-viewport-change` fires when the lines a pane shows change, not on a resize or scroll that shows the same lines.
- Completion items are filtered against the text their own edit range covers, a list's default edit range is honored, and accepting replaces that range.
- The completion menu stays open when text elsewhere changes, and closes once a character outside the completed word is typed.
- The `z r` list follows your edits, so `Enter` lands on the right line.

### Theming
- `gruvbox_light`'s picker cursor matches upstream's reversed style.
- A reversed cursor stays visible on an indent guide.

## [0.13.0] - 2026-09-28

### Breaking changes
- `--keys` (headless mode) loads `init.scm` and plugins like interactive mode: pass `--no-config` to skip them.
- `show-drawer-list!` returns a token that `close-drawer!` takes as its first argument, errors on an empty list, and calls the replaced drawer's callback with `#f`.
- Completion sources are registered with `register-completion-source!` and answer with `completion-emit!`: `completion-begin!`, `completion-add-items!`, `completion-update-filter!` and `on-completion-refilter` are gone.
- `Ctrl-Space` is the built-in `completion-trigger`, and `core:lsp`'s `lsp-completion-trigger` is gone: remove it from a `core:lsp` declaration's `#:commands`.
- LSP responses and capabilities, a diagnostic's `"raw"` field, notification params, an accepted completion item and `json-parse`'s result are JSON handles: read them with the new `json-ref`/`json-ref-or`/`json-contains?`/`json-list`/`json-array?`/`json-object?` instead of `hash-ref` and friends.
- Scripting targets an explicit pane instead of the focused buffer: a command's lambda receives the invoking pane as its first argument, every builtin that took a buffer id takes a pane, and `buffers` returns panes. `current-buffer` and `focused-buffer` are gone (use `focused-pane` where no pane is at hand), and so are `buffer-id?`, `pane-id?`, `buffer-id=?` and `pane-id=?` (compare with `equal?`).
- `current-selections`, `current-line-number` and `char-index->line` are `buffer-selections`, `buffer-cursor-line` and `offset->line`, each taking a pane.
- `switch-to-buffer!`, `show-popup!`, `show-menu!`, `show-drawer-list!`, `picker!`, `live-picker!`, `prompt!`, `lsp-show-status!`, `goto-location!`, `apply-workspace-edit!` and `stdlib/resolve-lang-arg` take a leading pane, and `lsp-request`, `lsp-notify`, `lsp-capabilities`, `lsp-stop!` and `lsp-restart!` a required one (`lsp-stop!`/`lsp-restart!` also accept a language name).
- A builtin given a closed pane, or one no longer showing its buffer, raises an error, and a closed buffer raises the same "invalid buffer id" error from every builtin.
- `get-option` reads only the global value: the new `get-buffer-option` reads a buffer's effective value.
- `apply-text-edits!` and the other builtins reading LSP positions accept only values from a server response, and `lsp-locations->display-parts` and `lsp-label-offsets->text` drop their buffer argument.
- Native commands run through `call!` act on the given pane instead of requiring it to be focused, except those tied to focus.

### CLI
- New `--no-config` flag skips `init.scm` and plugins, and `--config` also works with `--keys`.

### Editing
- `/`, `?`, and `s` accept leading flags: `m/` moves every selection to its own next match, `v/` matches literally.
- New `:earlier`/`:later` step through undo history by count (`:earlier 3`) or by age (`:earlier 5m`).
- `.` repeats what you did during an Insert session, such as `Ctrl-w`, an accepted completion, a picker pick or an arrow key.

### Panes & interface
- New tab pages, with `:tabnew`, `:tabclose`, `:tabnext`, `:tabprev`, `Ctrl-p t`/`Ctrl-p T` and a tab bar set by the new `tabline` option.
- `Ctrl-d`/`Ctrl-u`/`PageDown`/`PageUp` scroll the view, not just the cursor.
- The bottom drawer's `Ctrl-d`/`Ctrl-u` page by half its height; `Shift-Down`/`Shift-Up` move one row.
- The file, buffer, and modified-files pickers open a selection in a new tab or split with `Ctrl-t`/`Ctrl-v`/`Ctrl-s`.
- Pasting while a picker is open goes to its query.
- Clicking or scrolling while a picker is open no longer affects the buffer beneath it.
- A click or scroll dismisses the "file changed on disk" prompt, like a stray key, and closes an open code-action menu.
- A `:` command that enters Insert mode stays in Insert.
- `:reload-config` returns to Normal mode.

### Language servers
- Hover, signature help, code actions, and references no longer pop up if you've moved on before the server answers.
- Signature help closes when you leave Insert mode.
- Completion triggered mid-word filters the list by what's already typed, and no longer offers a candidate identical to it.
- The completion menu shows each candidate's detail (e.g. its type) in its own column, and stays up while the server refreshes an incomplete list.
- Backspacing within a completed word keeps the completion menu open; backspacing past its start closes it.

### Plugins & scripting
- A plugin that fails to load no longer aborts the rest of `init.scm`, and its error points at the plugin's own file and line.
- New `core:buffer-words` plugin completes words already in the buffer, merged with language-server candidates without duplicates.
- New `register-completion-source!`/`completion-emit!` let a plugin provide Insert-mode or `:` command-line completions, and `completion-set-trigger-chars!` sets a source's trigger characters per language.
- `define-typed-command!` takes `#:complete` to complete its argument on `Tab`.
- `picker!`/`live-picker!` take `#:actions` for extra key bindings, and the new `stdlib/buffer-actions` provides the open-in-tab/split ones.
- New `update-drawer-list!` and `drawer-selected-index` refresh an open drawer in place.
- `lsp-request` takes `#:require-focus` to drop a response once you've moved to another pane.
- `close-menu!` and `close-drawer!` close their widget even when something else is open on top of it.
- `on-mode-change` no longer fires during a `.` repeat.
- New `buffer-panes`, `buffer-key`, `pane?`, `buffer-line-count`, and `split-words` builtins, and `debounce-by` takes `#:key`.
- New `insert-key!` lets a command bound to an Insert-mode key fall back to that key's normal behaviour.
- `show-menu!`/`show-drawer-list!` called from a mode that can't accept them log a warning naming the mode, instead of doing nothing.

### Fixes
- A plugin pasting while you type in Insert mode no longer drops your typing from undo.
- Mouse-wheel scrolling no longer gets stuck on inline virtual lines, such as an inline diff's deleted hunk.
- Scrolling to the end of a file no longer makes the view jump on the next cursor move.
- `j`/`k` at the top or bottom of a file collapse the selection.
- `o`/`O` keep the current line's indent.
- A key that dismisses the "file changed on disk" prompt also runs its own binding, and pasting while the prompt is open no longer edits the buffer.
- The `:diagnostics` drawer emptying while you type no longer drops you out of Insert mode.
- The bottom drawer no longer leaves blank rows after its list shrinks.
- Selecting a `:diagnostics` row after switching buffers jumps to the listed buffer.
- `:plum-install-plugins`/`:plum-update-plugins` fail instead of hanging when git asks for credentials.
- A server capability set to `null` is treated as unsupported.
- A macro that finishes while still in Insert mode no longer discards the Insert session it started when you finish it and press `.`.

### Performance
- Counted undo/redo (`5u`, `3 Ctrl-r`) is much faster over a long history.

## [0.12.0] - 2026-09-08

### Breaking changes
- `}`/`{` select the whole paragraph, plus its trailing blank line, instead of just moving the cursor. New `mip`/`map` text objects select just the paragraph.
- Case transforms moved from `gu`/`gU`/`gC` to `GL`/`GU`/`GC`.
- Several default keys moved to keep `g` for goto motions: fuzzy finders move from `gf`/`gb`/`gm` to `zf`/`zb`/`zm`, rename moves from `gr` to `GR`, hover moves to bare `K`, and the viewport keys become `zk`/`zz`/`zj`.
- The vim-keybind plugin no longer binds `G`, which overrode HUME's own case-transform keys.
- `goto-alternate-file` is renamed `goto-alternate-buffer`.
- A handful of commands (LSP install/status, PLUM plugin/grammar management, git-diff sign toggles, `:lsp-fmt` → `:format-source`) can no longer be typed at the `:` prompt by their old bindable name: bind them to a key instead, or use their new typed command name.
- Gutter sign columns are reserved per buffer: a sign source declares its column with `(register-sign-source! name bid priority)`, and `set-signs!` entries drop the trailing priority.
- `selection-spans-full-line?` is `selections-linewise?` and checks every selection, with a new `selections-charwise?`. `lsp-range-params` is `lsp-primary-range-params`, with a new `lsp-linewise-ranges-params`.
- Select mode (the `s` regex prompt) is renamed **Sift mode**: the status bar shows `SIF` instead of `SEL`, and `select-within` is renamed `sift-within`.
- `select-changed-text` is renamed `select-inserted-text`.

### Editing
- Leaving Insert mode selects the text you just typed however you entered it, not only after `c`.
- New `#` jumps between a bracket or tag and its matching partner.
- Word motions, `miw`/`maw`, `Ctrl-w`, `*`, and quote auto-pairing honor the new `word-chars` buffer option, settable per language, so `foo-bar` can be one word instead of three.
- New `>`/`<` indent and unindent the selected lines.
- `:format-source` formats a multi-line selection, and several selected line ranges at once when the server supports it, instead of the whole buffer.
- Count prefixes (`3w`, `12j`) are capped at 10,000.
- Pasting or typing unusual line-break characters no longer splits the buffer into an extra line.
- Files with old-style line endings (`\r\n`, bare `\r`) are normalized to `\n` everywhere text enters the buffer, not just on load.
- New tree-sitter text objects for functions, types, comments, unit tests, and array/struct values (`mif`/`maf`, `mit`/`mat`, `mic`/`mac`, `miu`/`mau`, `miv`/`mav`), for any language with textobject support.
- `mia`/`maa` (argument) handles nested lists, tuples, or structs inside a call.
- New `g` motions jump to the next or previous of each text-object kind above, such as `gf`/`gF` for functions.
- `}` and forward structural navigation re-center the view on the selected object instead of leaving it at the bottom of the screen. The new `object-jump-align` option sets where it lands.

### Files & buffers
- New `goto-next-buffer`/`goto-prev-buffer` commands, for binding to a key.

### Appearance
- New `cursor-shape-insert` option sets the cursor's shape in Insert mode.
- Curly, dotted, dashed, and double-line underlines render correctly on terminals that support them.
- Whitespace indicator glyphs (spaces, tabs, newlines) are themable.
- Inline diagnostic messages use their own theme color instead of always matching the underlined squiggle.
- The bundled `dark`/`light`/`gruvbox` themes are replaced by ports of Helix's `gruvbox` and `gruvbox_light`: the bundled themes are `sand`, `gruvbox` and `gruvbox_light`.
- Themes can use TOML section headers as well as HUME's flat dotted-key format.
- The theme loader follows Helix more closely (search-match highlighting, statusline mode colors, underline/modifier names, git-diff's gutter and line colors).
- The pane seam divider takes the theme's base text color when `ui.window` sets only a background.

### Configuration & options
- New `--config <FILE>` flag loads a config file other than the default `init.scm`; `:reload-config` re-evaluates the same file.
- File arguments can include a `:LINE` or `:LINE:COLUMN` suffix to open at that position (e.g. `hume src/main.rs:42:5`).

### Plugins
- New scripting support for structural text objects, live/streaming pickers, git helpers, and a per-buffer statusline element plugins can write to.
- `core:git-diff` can show the current git branch in the statusline.
- Clearer error messages when a key or `:` command targets a command that isn't reachable that way.
- New `:plum-install-theme`, `:plum-update-themes`, `:plum-list-themes`, and `:plum-remove-theme` manage third-party themes from GitHub, as PLUM does plugins and grammars.

### Fixes
- "Nothing to do here" refusals (no search match, unknown buffer name, mistyped setting, …) flash a message instead of being logged as errors.
- `Ctrl-o`/`Ctrl-i` jumps land correctly even after the buffer was edited, undone, or reloaded.
- `p` on an empty line pastes onto that line instead of the next one.
- `:reload-config` no longer leaves plugin-driven statusline elements (e.g. the git branch) blank until the next buffer switch or save.
- The sign column no longer shifts or resizes as gutter signs come and go.
- Diagnostic gutter markers no longer render underlined.
- `.` replays the selection step, not just the edit, for `m/`, `ms`, `C`, `,`, `S`, `_`, `(`/`)`, `Ctrl-,`, `Ctrl-e` and `select-word-nearest-on-line`.
- The bracket-match highlight no longer treats `<`/`>` as a pair, so it no longer misfires on generics or comparisons.
- The alternate buffer (`Ctrl-6`, `#`, `:b#`) follows visit order, so it keeps toggling with the buffer you actually came from.
- `:split`/`:vsplit` resize every pane on that axis equally instead of just halving the one being split, and closing a pane redistributes its space evenly.

## [0.11.0] - 2026-08-25

### Breaking changes
- `core:pickers`, `core:vim-keybind` and `core:lsp` require `core:stdlib` declared or loaded first.
- `core:plum`'s plugin commands are renamed `:plum-install-plugins`, `:plum-cleanup-plugins`, `:plum-update-plugins`, `:plum-list-plugins` (were `:plum-install`, `:plum-cleanup`, `:plum-update`, `:plum-list`).
- `set-inline-diagnostics!` is renamed `set-eol-text!` and takes a `source` argument first: `(set-eol-text! source bid entries)`.
- `set-inlay-hints!` takes a `source` argument first, `(set-inlay-hints! source bid hints)`, and each hint's position is a buffer char offset instead of an LSP wire position.
- `set-virtual-lines!`'s entries are hashmaps (`(hash 'line ... 'text ... 'scope ... 'anchor ... 'segments ...)`) instead of positional `(line text scope)` lists, and `'segments` are char offsets, not byte offsets.
- `declare-plugin`'s `#:events` entries must be symbols (e.g. `'(on-buffer-save)`), not strings.
- `(viewport-range bid)` returns `(first-line . end-line)` with `end-line` exclusive: drop any `(+ 1 (cdr vr))`. The `on-viewport-change` hook's third argument is renamed `end-line`.

### Editing
- `C` honours a count prefix: `3C` duplicates each selection onto the 3 lines below.
- `.` no longer replays `C`/`copy-selection-on-{next,prev}-line` as part of a selection.
- `core:vim-keybind`'s `C` (default `'smart` config) takes `copy-selection-on-next-line` with any count prefix, not just when a selection is already active.
- The kill ring dedupes its entries.
- `p`/`P` paste what you last deleted, changed or yanked until you edit something else, and the clipboard after that. They run the new `smart-paste-after`/`smart-paste-before`, and `paste-after`/`paste-before` are unbound.
- New `:sort` command sorts selected rows by their selected text.

### Files & buffers
- HUME notices when an open file changes on disk and offers to reload it, controlled by the `autoread` option. `:w`/`:wa` refuse to overwrite a changed file unless forced with `!`.

### Panes & interface
- The buffer picker (`g b`) shows each buffer's full display path instead of a `:pwd`-relative one.
- New `core:pickers` picker, `g m`, lists files with staged or unstaged git changes.
- `picker!` takes `#:pending`, which shows a loading indicator until the first results arrive.
- Scrollable popups and menus show a scrollbar.
- The whole statusline tints with the current mode's color, not just the mode indicator. Opt out with the new `statusline.mode-colors` option.
- `:messages` entries are colored by severity.

### Configuration & options
- `:reload-config` resets keymaps, options, hooks, commands and plugins to their defaults before it re-runs `init.scm`.
- `mouse-enabled`/`mouse-select` and `jump-list-capacity` apply immediately when changed with `:set`, instead of only at startup.
- `wrap-mode` is a buffer option, and `:set global wrap-mode=…` applies to buffers already open. A pane's `:wrap` pin is kept per buffer.

### Plugins & scripting
- New `core:git-diff` plugin: `:toggle-git-signs` shows git changes as gutter signs and `:toggle-inline-diff` inline. Requires `core:stdlib` declared or loaded first.
- New `buffer-text`/`buffer-lines` builtins return a buffer's live, unsaved content.
- New `diff-words`, `diff-lines` and `diff-buffer-lines` builtins compute word- and line-level diffs between two texts, or between a text and a buffer's live content.
- New `set-line-backgrounds!` builtin sets a full-line background tint.
- New `lsp-position->offset`/`lsp-range->offsets` builtins convert an LSP wire position or range into buffer char offsets.
- New `on-option-change`, `on-text-changed`, `on-buffer-enter` and `on-focus-gained` hooks.
- New `spawn-async!`/`cancel-async!` builtins run a subprocess in the background without blocking the editor.
- `core:steel-server` no longer flags HUME's own commands and configuration functions as unknown identifiers while you edit `init.scm` or a plugin file.
- Syntax highlighting no longer requires the `core:plum` plugin to be loaded: installed grammars register automatically at startup.
- `set-option!` can be called from a hook or command body, not just `init.scm`.

### Terminal & compatibility
- Quitting with Ctrl-C/SIGTERM/SIGHUP/SIGQUIT shuts down language servers gracefully and exits with the conventional `128 + signal` code.
- Tagged release builds show a clean `--version` string, with no commit-hash suffix.

### Fixes
- `:plum-list-plugins`/`:plum-install-plugins`/`:plum-update-plugins` no longer fail on a stray file such as `.DS_Store` among installed plugins.
- `C`/`copy-selection-on-{next,prev}-line` no longer lands a copy one column off after a tab or wide character, or merges a multi-line selection's copy into the original.
- The fuzzy picker's Ctrl-u/Ctrl-d move the selection by half a page.
- A closed terminal with no controlling process no longer leaves a HUME process spinning at 100% CPU.
- Opening a `.tsx`/`.jsx` file no longer makes the language server log an "Invalid languageId" warning.
- Quitting with an attached language server no longer leaves the screen frozen in the alternate screen while it shuts down: the terminal is restored first.
- `d`/`c`/`p` on a read-only buffer no longer overwrite the kill ring or a named register before refusing the edit.
- A hover or diagnostic popup closes on a mouse scroll or click.
- `.` after `[`/`]` (paste-ring cycling) repeats it.
- `.` keeps the last repeatable action when its replay is refused on a read-only buffer.

## [0.10.0] - 2026-07-24

### Language servers
- Full LSP support: hover, goto definition, references, rename, code actions, formatting, signature help.
- In-buffer autocompletion.
- Diagnostics: underlines, gutter signs, inline messages, statusline counts, `gn`/`gp` navigation, `:diagnostics` list.
- Inlay hints.
- One-command server installation (`:lsp-install`) from a bundled catalog.
- Manual server registration from config via `register-lsp-server!`.
- `core:steel-server` plugin: a Steel language server for editing your own config and plugins.
- Hover docs and other overflow popup/drawer content are syntax-highlighted, with scroll affordance arrows shown when there's more to see.

### Editing
- Leaving Insert mode after `c` selects the text you typed, unless the new `select-changed-text` option is off.
- `mii` selects the last insertion.
- Case transforms: `gu`, `gU`, `gC`.
- Word motions and `mm`/`MM` also select adjacent whitespace, unless the new `word-selects-whitespace` option is off.
- New `undo-levels` option caps the undo states kept per buffer.
- Character prompts (`r`, `t`, `f`, …) accept Enter and Tab.
- Extend-mode `o` (flip selection) moved into the `core:vim-keybind` plugin.

### Panes & interface
- Fuzzy file and buffer finders (`core:pickers` plugin): `g f` / `g b`. Plugins can build their own with `picker!`.
- Configurable sign column in the gutter (`signcolumn` option).
- `Diagnostics` statusline element, in the default statusline.
- New `indent-guides` option hides the indentation guides.

### Plugins & scripting
- `manifest.scm`: a bare `(declare-plugin "name")` is enough for lazy loading.
- Expanded plugin API: LSP requests, timers, new hooks, decorations, popups, menus, drawer lists, minibuffer prompts.
- `set-buffer-option!` builtin for per-buffer setting overrides from hooks and commands.

### Terminal & compatibility
- Bracketed paste: a paste lands in one step, without auto-pairing.
- Kitty keyboard protocol works on Windows (Windows Terminal ≥ 1.25).

### Performance
- HUME sleeps when idle instead of polling.

### Theming
- Theme editor rebuilt as a proper web app.
- `sand` theme refinements.

### Fixes
- `:wq` quit the whole editor instead of closing the focused pane.
- Crash when joining lines with a cursor on the last line.
- Syntax highlighting precedence for overlapping captures.
- `(set-option! ...)` from a lazily-activated plugin now takes effect immediately.
- `:set global theme=<name>` matches `:theme <name>`'s existing behavior.
- Minibuffer history recall (Up/Down in `:`, `/`, `?`) now filters to entries starting with the text typed before recalling.
- Statusline shows `*scratch*` and other synthetic buffer names instead of leaving the file-path element blank.
- Windows: statusline file paths and `:e`'s duplicate-buffer detection no longer choke on the `\\?\` canonical-path prefix.

## [0.9.0] - 2026-07-15

First tagged release, with prebuilt binaries.

### Editing model
- Multiple selections and multi-cursor editing.
- Full Unicode correctness.
- Registers and kill ring, with system-clipboard integration.
- Keyboard macros, count prefixes, dot-repeat, undo/redo tree.
- Incremental search, search-based multi-cursor selection, jump list.

### Syntax & language awareness
- Tree-sitter-powered syntax highlighting.
- Multi-layer language injections.
- Grammar installation and management built in.

### Plugins & scripting
- Steel (Scheme) scripting for configuration and plugins.
- Built-in plugin manager (PLUM) for installing and managing plugins.
- Lazy plugin loading.

### Panes & interface
- Split panes with directional focus movement, seam dividers, and focus dimming.
- Tab completion in the command line.
- Multi-buffer workflow.
- Configurable status line.

### Theming
- Hierarchical, scope-based theming compatible with Helix themes.

### Terminal & compatibility
- True color and synchronized output by default.
- Kitty keyboard protocol support with automatic fallback to legacy key encoding.
- Runs on macOS, Linux, and Windows.
