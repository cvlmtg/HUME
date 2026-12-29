# core:help

<img src="/core_help.png" alt="core:help in action" />

`:help` shows this manual inside HUME: the entry for a command, an editor function, a setting, a statusline element or a key, in a read-only `[help]` buffer with the cursor on it.

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:help")
```

Requires `core:stdlib` loaded first.

The manual `:help` shows is the one of the HUME you run. It covers HUME and its core plugins; a third-party plugin's commands are documented by the plugin itself.

## Looking up a name

- `:help write` shows the entry for `:write`. Tab completes the names.
- With text selected, a bare `:help` looks up the selected text, so you can select a name in any buffer, a help page included, and run `:help`.
- With nothing selected, `:help` opens a picker of every name.

A name in more than one place, such as `theme`, which is both a typed command and a setting, opens a picker of its places. A command's short and long names find the same entry, and so do its forms with arguments or `!`: `:help write` shows `:w`, with `:w <path>` and `:w!` below it.

## Looking up a key

`:help` also takes a key, written the way `bind-key!` takes it or as the keys you type: `:help g d`, `:help gd`, `:help ctrl-a` and `:help c-a` all work. It shows the entry for the command the key runs, the one whose default key it is. A key that runs no command, such as `Esc` in a picker, shows its entry in [Default Keys](../reference/default-keys.md).

- A key with several uses, such as `Enter`, opens a picker of them, each with the screen or the command it belongs to.
- A key your configuration binds is found too. When it runs a command other than its default one, the picker offers both, marked "default" and "current".
- A text that is both a name and a key, such as `w` (the `:w` command and the `w` key), opens a picker of both.

## Where it opens

The help buffer opens in a new pane below the one you are in, so a page keeps the full width, and `:q` closes that pane. A pane of the current tab already showing help is reused instead.

## Inside a help page

In a help page, `Enter` follows the link under the cursor, and `[` and `]` go back and forward between pages: see [Commands](#commands). `Ctrl-o` and `Ctrl-i` move through the jump list within the page you are reading. A web address opens in your browser. Going back and forward also covers pages you opened with `:help`. The history starts afresh once you close the help buffer.

Every help page opens with a **Contents** link. Follow it for the list of every page of this manual, in reading order, and open any of them from there. That is how to reach the guide pages, such as Selections or Editing: `:help` itself finds the entries of the reference and core plugin pages.

A help page is laid out to read on an 80-column screen. Each row of a table on this website is a block in a help page: a heading naming it, then the row's other columns, each on a line headed by its column's name, then its description. Long lines wrap at their indent, whatever your `wrap-mode`.

The page is Markdown: install the `markdown` grammar for its highlighting. With [`core:markdown`](markdown.md) loaded, it is drawn without its syntax.

## Commands

| Command | Default key | Effect |
|---------|-------------|--------|
| `:help [name or key]`, `:h` | | Show the entry for `name` or `key`; with neither, the selected text's, or a picker of every name |
| `help/follow-link` | `Enter` in a help page | Follow the link under the cursor |
| `help/back` | `[` in a help page | Show the help page shown before this one |
| `help/forward` | `]` in a help page | Show again the page `help/back` left |

The help page's keys are in the keymap named `"help"`. Pass that name as `#:keymap` to rebind or unbind one; see [Keys for one buffer](../key-bindings.md#keys-for-one-buffer).
