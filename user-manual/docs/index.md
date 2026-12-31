<div align="center">
  <img src="/HUME-logo.svg" alt="HUME logo" width="200" />
</div>

## The pragmatic modal editor

**A modal editor for the terminal, extensible in Scheme.**

HUME follows the select-then-act model: first select what you want to change, then say what to do with it. On top of that, it is extensible thanks to its embedded Scheme interpreter and runs on *Windows*, *macOS* and *Linux*.

<img src="/HUME.png" alt="HUME editing a source file" />

## Why try it

- **Extensible to the core.** Fuzzy pickers, language server support, live git diff and the undo history graph are plugins written in Scheme, the same language as your config. They ship with the editor: enable them with one line, customize them, or rewrite them to your taste.
- **Installs from inside the editor.** Language servers, tree-sitter grammars, themes and plugins: each is a single command away, no manual downloads.
- **See it before you change it.** Selections come first, so every edit starts from something visible on screen. Common changes take fewer keys and cause fewer surprises.
- **Markdown rendered as you write.** Headings, lists, tables and code blocks are drawn right in the buffer you edit. Small helpers handle the busywork: lists continue themselves, pasted URLs and file paths become links, and link paths complete.
- **Paste that does the obvious thing.** `p` reaches for what you most likely meant, and a kill ring keeps your recent deletes and yanks within reach.
- **Comfortable with real text.** Emoji, accents and other multi-byte characters count as single characters.
- **Easy to pick up.** HUME ships with an interactive `:tutor` and the manual teaches you how to migrate from your editor.

## Quickstart

1. **Install.** Download the archive for your platform and extract it. See [Installation](./installation.md).
2. **Turn on the extras.** HUME starts lean. Paste the [starter configuration](configuration.md#example-init-scm) into the file `:edit-config` opens, save it with `:w` and type `:reload-config` to turn on the fuzzy pickers, language servers, live git diff, the undo-history graph, the Markdown preview and the plugin manager.
3. **Add your languages.** Open a file, run `:trust` if its project is one whose code you would run yourself (see [Trusted Folders](./trusted-folders.md)), then `:plum-install-grammar` for syntax highlighting and `:lsp-install` for a language server. Both act on the open file's language, once per language. Both need [the plugins from step 2](./core-plugins.md).
4. **Learn the keys.** Type `:tutor` and press `Enter` for the interactive tutorial.

The question every modal editor must answer up front: **to quit, press `Esc`, then type `:quit` (or `:q`) and press `Enter`.** Use `:quit!` to quit without saving, `:write-quit` (`:wq`) to save and quit.

## Where to go next

- New to modal editors? Start with [Getting Started](./getting-started.md) and [Modes](./modes.md).
- Coming from Vim or Neovim? See [Coming From Vim](./from-vim.md).
- Coming from Helix? See [Coming From Helix](./from-helix.md).
- Coming from Kakoune? See [Coming From Kakoune](./from-kakoune.md).
- Looking for a specific key? Jump to the [Default Keys](reference/default-keys.md).

## Credits

- [Helix](https://helix-editor.com): the language definitions, the language servers each language uses and their default settings, and the tree-sitter queries behind syntax highlighting, indentation and text objects.
- [nvim-treesitter-context](https://github.com/nvim-treesitter/nvim-treesitter-context): most of the tree-sitter queries behind scope headers.
- [nvim-treesitter](https://github.com/nvim-treesitter/nvim-treesitter): the tree-sitter queries behind code folding.
- [Mason](https://github.com/mason-org/mason-registry): the registry `:lsp-install` uses to download and install language servers.
