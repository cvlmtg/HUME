# Standard Library

`core:stdlib` gives plugin authors small helpers that many plugins need: selections, directories, downloads and archives, git, system apps, command arguments, reports, word splitting, config validation, a picker keymap, buffers shown in a new tab or split, and batches of language server requests.

Each helper is a [script function](../writing-plugins/commands.md#script-functions) reached through `call!`, never a plain Scheme procedure. A script function may take an optional argument by position, where an editor function takes a keyword. Each signature shows which.

For lists, strings and files, use the procedures every script already has: [SRFI 1](https://srfi.schemers.org/srfi-1/srfi-1.html)'s `find` and `concatenate`, [SRFI 152](https://srfi.schemers.org/srfi-152/srfi-152.html)'s string procedures, and the [filesystem calls](plugin-api/files-and-processes.md#filesystem-directories) `write-file!`, `remove-dir!`, `remove-file!`, `dir-entries` and `path-absolute?`.

## Setup

```scheme
(load-plugin! "core:stdlib")
```

[core:stdlib](../core-plugins/stdlib.md) explains why this call should stay a plain `load-plugin!`. [Depending on another plugin](../writing-plugins/packaging.md#depending-on-another-plugin) shows how to check it's available before your plugin relies on it.

## Selections

| Call | Effect |
|------|--------|
| `stdlib/single-selection?` | `(call! "stdlib/single-selection?" sels)`{.sig} `#t` if `sels` holds one selection |
| `stdlib/all-single-char?` | `(call! "stdlib/all-single-char?" sels)`{.sig} `#t` if every selection in `sels` covers one character |
| `stdlib/cursor-char-offset` | `(call! "stdlib/cursor-char-offset" sels)`{.sig} The char offset of the primary selection's cursor in `sels`, or `#f` |
| `stdlib/primary-selection` | `(call! "stdlib/primary-selection" sels)`{.sig} The primary selection in `sels`, or `#f` |

`sels` is the list of selections `(pane-selections pane)` returns; read one selection with the [`selection-*` calls](plugin-api/buffers.md). All four return `#f` when `sels` is `#f`.

## Directories

| Call | Effect |
|------|--------|
| `stdlib/list-subdirs` | `(call! "stdlib/list-subdirs" dir)`{.sig} Sorted names of `dir`'s subdirectories |

`list-subdirs` skips stray non-directory entries such as `.DS_Store`. It raises when `dir` can't be read, including when it is missing. Check it with `dir?` first when a missing directory means there is nothing to list.

## Downloads

| Call | Effect |
|------|--------|
| `stdlib/download!` | `(call! "stdlib/download!" url path [offset size])`{.sig} Download `url` to the file `path` with `curl`, or only `size` bytes starting at byte `offset`. Raises on an HTTP error |
| `stdlib/verify-sha256!` | `(call! "stdlib/verify-sha256!" path hex)`{.sig} Raise unless the file at `path` has the SHA-256 `hex`, in upper or lower case |
| `stdlib/find-extractor` | `(call! "stdlib/find-extractor" format)`{.sig} The program `stdlib/extract-archive!` runs for `format`, `"tar"` or `"zip"`, or `#f` when none is installed. Raises for any other format |
| `stdlib/extract-archive!` | `(call! "stdlib/extract-archive!" format archive dir)`{.sig} Extract `archive`, a `"tar"` or `"zip"` archive, into `dir` (created if missing), and return the paths of the regular files under `dir`, each starting with `dir`. Raises if the archive holds a symlink pointing outside `dir` |

`stdlib/download!` and `stdlib/extract-archive!` run their program in the terminal, so call them only from a command or function defined with `#:inline-output #t` (see [Commands](plugin-api/commands.md#commands)). Anywhere else they raise. `verify-sha256!` and `find-extractor` work anywhere.

The digest and the archives use the platform's own tools: `shasum` on macOS, `sha256sum` on Linux and `certutil` on Windows, and `tar` or `unzip`. `tar` reads gzip-compressed archives too. On Windows, both kinds of archive are extracted with Windows' own `tar`.

## Git

| Call | Effect |
|------|--------|
| `stdlib/git-repo?` | `(call! "stdlib/git-repo?")`{.sig} `#t` when the editor's working directory is inside a git work tree |

It answers for HUME's working directory (`:pwd`), not necessarily the current buffer's, and is `#f` when git is missing and inside a bare repository. For the root of a repository, use [`repository-root`](plugin-api/files-and-processes.md).

It is also `#f` when the working directory or the file in view is in a folder you haven't [trusted](../trusted-folders.md), because HUME starts no program for a plugin there.

## Paths in text

| Call | Effect |
|------|--------|
| `stdlib/resolve-path` | `(call! "stdlib/resolve-path" text folder)`{.sig} The path `text` names when read from `folder`. With `folder` `#f`, only an absolute `text` names one. `#f` when it names none, and always for a network path. It doesn't check that the path exists |
| `stdlib/network-path?` | `(call! "stdlib/network-path?" path)`{.sig} `#t` when `path` starts with two slashes, `/` or `\`. On Windows such a path names a file on another computer |
| `stdlib/path-kind` | `(call! "stdlib/path-kind" path)`{.sig} `'file` when `path` is a regular file, `'folder` when it is a folder, `#f` when it is missing or anything else, such as a device |
| `stdlib/split-fragment` | `(call! "stdlib/split-fragment" link)`{.sig} `link` cut at its first `#`, as a `(path . fragment)` pair. `fragment` is `#f` when there is no `#` |

Use `stdlib/resolve-path` for every path you take from a file's text. On Windows, only checking whether a file on another computer exists connects to that computer and can send it the user's credentials.

## Matches in a line

| Call | Effect |
|------|--------|
| `stdlib/match-at` | `(call! "stdlib/match-at" line col pattern)`{.sig} Where the match of `pattern` around column `col` of the string `line` is, as a `(start . end)` pair, or `#f`. Columns count characters from 0, and `end` is the one after the match |

Use it for what is under the cursor, such as a link, in a line you have read.

## URLs in text

| Call | Effect |
|------|--------|
| `stdlib/url?` | `(call! "stdlib/url?" text)`{.sig} `#t` when the whole of `text` is a URL: `mailto:`, `tel:`, or a scheme such as `https` and `://`, then at least one character and no spaces |
| `stdlib/url-at` | `(call! "stdlib/url-at" line col)`{.sig} Where the URL around column `col` of the string `line` is, as a `(start . end)` pair, or `#f`. Columns count characters from 0, `end` is the one after the URL, and the punctuation and brackets around the URL are left out |

## System apps

| Call | Effect |
|------|--------|
| `stdlib/open-externally!` | `(call! "stdlib/open-externally!" target)`{.sig} Open `target`, a URL or a file's path, in the app your system uses for it, such as your browser for a web address. It returns at once, and a failure shows as a warning. Raises for a URL other than an `http`, `https` or `mailto` one |

The system's opener runs a program file it is handed, so open only files you trust.

## Command arguments

| Call | Effect |
|------|--------|
| `stdlib/resolve-lang-arg` | `(call! "stdlib/resolve-lang-arg" buffer cmd arg)`{.sig} A typed language-name argument, else `buffer`'s language, else `#f` after an info message naming `cmd` |

Use it for a typed command that takes an optional language name. `arg` is what the user typed after the command, or `#f` if they typed nothing.

## Reports

| Call | Effect |
|------|--------|
| `stdlib/report-section` | `(call! "stdlib/report-section" title items hint)`{.sig} One section as text: `title (count)`, then `, hint` when `items` is not empty (`hint` may be `#f`), then one indented line per item, or `none` |
| `stdlib/show-report!` | `(call! "stdlib/show-report!" pane name sections)`{.sig} Show `sections`, separated by blank lines, on `pane` in the read-only buffer `[name]` |

Use these for a typed command that lists things, since a list longer than one line does not fit on the statusline. A later call with the same `name` replaces that buffer's text.

`items` is a list of strings, and `sections` a list of the strings `stdlib/report-section` returns. `(call! "stdlib/report-section" "Grammars" '("rust" "toml") "installed")` returns:

```text
Grammars (2), installed
  rust
  toml
```

## Word tokenization

| Call | Effect |
|------|--------|
| `stdlib/split-words` | `(call! "stdlib/split-words" buffer str)`{.sig} Every word in `str`, split by `buffer`'s `word-chars` setting |
| `stdlib/whitespace-words` | `(call! "stdlib/whitespace-words" str)`{.sig} Every run of non-whitespace characters in `str` |

`stdlib/split-words` is `(split-words str (get-buffer-option buffer "word-chars"))`, so a word here is what the `w`/`b` motions and word text objects would select in that buffer.

Use it when `str` is text from that buffer, typically one of its lines. Call `split-words` directly for text not tied to a buffer, or to split words differently from that buffer's setting.

## Plugin configuration

| Call | Effect |
|------|--------|
| `stdlib/config-boolean` | `(call! "stdlib/config-boolean" plugin cfg key default)`{.sig} `cfg`'s value for `key`, or `default` if absent; raises if the value isn't `#t`/`#f` |
| `stdlib/config-string` | `(call! "stdlib/config-string" plugin cfg key default)`{.sig} The same, raising if the value isn't a string |
| `stdlib/config-enum` | `(call! "stdlib/config-enum" plugin cfg key default allowed)`{.sig} The same, raising if the value isn't one of the symbols in `allowed` |
| `stdlib/config-integer` | `(call! "stdlib/config-integer" plugin cfg key default minimum)`{.sig} The same, raising if the value isn't an integer, or is below the integer `minimum` |
| `stdlib/config-list` | `(call! "stdlib/config-list" plugin cfg key default)`{.sig} The same, raising if the value isn't a list of strings |

`cfg` is what `(plugin-config)` returns, and `key` a symbol, like `'signs`. Every error gives the calling plugin (`plugin`) and the offending key, so a bad `#:config` value fails at load time and says what to fix. [Configuring a plugin](../writing-plugins/packaging.md#configuring-a-plugin) covers reading `#:config` in full.

## Picker keymap

| Call | Effect |
|------|--------|
| `stdlib/picker-keymap` | `(call! "stdlib/picker-keymap" handler)`{.sig} A keymap for `picker-show!`/`picker-show-live!` that calls `handler` with the chosen item and where to show it. Its keys are listed under [Picker keymap](#picker-keymap) |

The keymap's keys:

- `Down`/`Ctrl-n` and `Up`/`Ctrl-p` move the selection; `PageDown`/`PageUp` move it a page, `Ctrl-d`/`Ctrl-u` half a page.
- `Esc` closes the picker.
- `Enter`/`Ctrl-o` close it and call `handler` with the selected item, to show it in the current pane.
- `Ctrl-t`, `Ctrl-v` and `Ctrl-s` do the same in a new tab, a vertical split and a horizontal split.

`handler` takes two arguments:

- the selected item's payload, or `#f` when nothing matches;
- `place`, a procedure that shows a buffer where the key asks.

What `place` does:

- `(place target)` shows the buffer `target` names, a buffer or pane value, and returns the pane value showing it.
- `(place target #:at loc)` also moves to `loc`, a location in that buffer in any form [`goto-location!`](plugin-api/editing.md#going-to-a-location) takes.
- It returns `#f` when it shows nothing: the pane is too small to split, or `loc`'s line has gone from its file.

`picker-keymap` returns a hashmap, so a plugin changes or adds a key with `hashmap-set` (see [Custom pickers](../writing-plugins/input.md#custom-pickers)).

## Showing a buffer

| Call | Effect |
|------|--------|
| `stdlib/with-tab` | `(call! "stdlib/with-tab" target [#:at loc])`{.sig} Show the buffer `target` names, a buffer or pane value, in a new tab, and return the pane value for it |
| `stdlib/with-vsplit` | `(call! "stdlib/with-vsplit" target [#:at loc])`{.sig} Show the buffer `target` names, a buffer or pane value, in a new pane beside the focused one, and return the pane value for it, or `#f` when the pane is too small to split |
| `stdlib/with-split` | `(call! "stdlib/with-split" target [#:at loc])`{.sig} The same, in a new pane below the focused one |

These do what `place` does for `Ctrl-t`, `Ctrl-v` and `Ctrl-s` in [`stdlib/picker-keymap`](#picker-keymap). Use them in your own command that shows a buffer the same way.

- With `#:at loc`, each also moves to `loc`, a location in that buffer in any form [`goto-location!`](plugin-api/editing.md#going-to-a-location) takes, and returns `#f` when `loc`'s line has gone from its file.
- A split or tab opens on the buffer itself, so `:q` there on a read-only buffer closes the split or tab.

## Language server request batches

| Call | Effect |
|------|--------|
| `stdlib/lsp-batch-key` | `(call! "stdlib/lsp-batch-key")`{.sig} A new key for a batch's `'supersede` option. Make one at your plugin's top level |
| `stdlib/lsp-batch` | `(call! "stdlib/lsp-batch" pane requests callback options)`{.sig} Send `requests` as one batch and call `callback` once, when every one has answered |

Use a batch for several requests that act as one, such as one request per range of lines on screen.

- Each entry of `requests` is a procedure `(lambda (key done) ...)` that sends one request. It passes `#:supersede key` and uses `done` as the request's callback, with `lsp-request!`, `lsp-request-all!` or anything that calls `done` once.
- `callback` gets one list per request, in the order of `requests`, holding the arguments that request's `done` was called with, such as `(err result)`.
- `options` is `#f` or a hashmap. With `'supersede` set to a key from `stdlib/lsp-batch-key`, a new batch for the same buffer replaces the one before it: requests of the old batch still waiting are cancelled, and its `callback` never runs.
- An empty `requests` calls `callback` with `'()` at once.

Here `hint-params` and `show-hints!` stand for your own procedures:

```scheme
(define hint-batch (call! "stdlib/lsp-batch-key"))

(define (request-hints pane ranges)
  (call! "stdlib/lsp-batch" pane
    (map (lambda (range)
           (lambda (key done)
             (lsp-request-all! pane "textDocument/inlayHint" (hint-params pane range) done
                               #:unavailable 'empty #:supersede key)))
         ranges)
    (lambda (answers) (show-hints! pane ranges answers))
    (hash 'supersede hint-batch)))
```
