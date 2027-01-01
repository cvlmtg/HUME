# core:paths

Completes file paths as you type, and opens the file or web address under the cursor, in every buffer.

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:paths")
```

Requires `core:stdlib` loaded first.

## Completing a path

In Insert mode, type a folder and a `/`, such as `src/`, and a menu lists the files and folders in it. `Ctrl-Space` opens the menu again at any point of the path.

- `src/` is the folder beside the file you are editing, or the one in HUME's working directory when there is none there.
- `./` is the folder of the file you are editing, and `../` the folder above it.
- `~/` is your home folder, and `/usr/` a folder from the root.

In the menu:

- `Enter` accepts the selected entry. To break the line instead, close the menu with `Esc` first.
- The list narrows as you type, and the letters need only appear in order, so `src/mnr` finds `src/main.rs`.
- With several cursors, the name goes after each one's own folder.
- Start the name with `.` to list hidden files.
- Accepting a folder leaves out its `/`. Type it to list that folder.
- In a buffer not yet saved to a file, a relative path starts from the working directory.

A word with no `/` in it is not completed as a file name: type `./` first. A path stops at a space, a quote or a bracket, so a folder with a space in its name is not completed.

## Following a link or path

`g o` follows what is under the cursor:

- A path, such as `src/main.rs`, opens the file. It is looked for beside the file you are editing, then in the working directory. `~/` is your home folder.
- A path with a line, or a line and a column, such as `src/main.rs:42` or `src/main.rs:42:5`, opens the file at that place. Both numbers start at 1, as in [`:e`](../files-and-buffers.md#opening-at-a-position).
- A path to a picture, such as `img/logo.png`, opens it in your system's image viewer. An SVG file opens in HUME, as source to edit.
- A web address or a mail link, such as `https://example.com` or `mailto:me@example.com`, opens in the app your system uses for it: your browser, or your mail app. The punctuation and the brackets around it are left out.

A file name with no `/` in it works too when the file exists.

With part of a path or an address selected, `g o` follows the whole of it: the selection only says where it is. To follow a path with a space in it, select the whole path first, then press `g o`. On Windows, do the same for a path written with `\` or a drive letter.

An error says why when `g o` can't open something:

- A path to a missing file, to a folder, or to a device such as `/dev/null`.
- An address with a scheme other than `http`, `https` and `mailto`, such as `file:` or `tel:`.

A path that starts with two slashes, such as `//server/share/notes.txt`, is not followed, because looking for it on Windows connects to that server. Open it with `:e`.

A web address or a picture opens only from a [trusted folder](../trusted-folders.md). Any other file opens from any folder.

## In Markdown

With [`core:markdown`](markdown.md) loaded too, a link's path [completes by Markdown's rules](markdown.md#completing-a-link-s-path), and `g o` [follows a link](markdown.md#following-a-link) from anywhere in it. Elsewhere in the file, both work as described here.

## Commands

| Command | Default key | Effect |
|---------|-------------|--------|
| `paths/follow-link` | `g o` | Follow the link or path under the cursor. See [Following a link or path](#following-a-link-or-path) |

Called with `call!`, `paths/follow-link` returns `#f` when there is no link or path under the cursor, so a key can run another command after it.
