# core:markdown — Links

## Link paste

The `on-paste` handler turns a paste into `[previous](destination)` when `pasted` is a URL
or a path, and `previous`, the text it replaces:

- exists and is on one line (a paste at a cursor replaces nothing);
- holds no `[` or `]` and does not end with `\`, any of which would keep the result from
  reading as a link. A whole link holds both, so pasting over one replaces it;
- is not a URL, so pasting over one replaces it. A file name is not checked, since it is
  common link text.

Otherwise the paste goes in unchanged.

A **URL** is what [`stdlib/url?`](../../stdlib/README.md#urls-in-text) says is one. A
**path** is a one-line `pasted` whose part before its first `#` names a file or a folder, as
`stdlib/path-kind` answers, so a path makes a link only when following the link would open it:

- A path is read as [Destinations](#destinations) describes, and is written as pasted.
- The absolute path of something below the root is written from the root, with `/` between its
  parts: a link holding it as pasted would name another place. It is compared with the root as
  written, so a path that reaches the project through a symlink is outside it.
- Any other absolute path pastes unchanged.
- So does one that starts with two slashes, which is not looked for, and one that starts with
  `#`, which names a heading: pasting a tag over text makes no link.

The link stays selected, so a second `p` replaces it with the bare text. Smart paste's
repeat check compares the selection with the pasted text, and the link differs from it.

## Destinations

[`stdlib/split-fragment`](../../stdlib/README.md#paths-in-text) splits a destination into its
path and its fragment. `destinations.scm` does two things with it:

- **Reads** a path. Link paste, completing and following all read one here:
  - A relative path is read from the folder of the buffer's file, and names nothing in a
    buffer without one.
  - A path that starts with `/` is read from the *root*: the git repository the file is in, or
    the one of the working directory for a buffer without a file. Outside a repository it is
    the working directory. CommonMark gives such a path no meaning. GitHub reads it from the
    repository and VS Code from the workspace folder, and neither from the filesystem's root.
  - A path that starts with two slashes, `/` or `\`, is never read: a renderer takes `//` for a
    web address, and Windows takes either for a file of another host and connects to it
    ([`stdlib/network-path?`](../../stdlib/README.md#paths-in-text)). Completing lists nothing
    for it and following it raises.

  A path is read as given, so a caller that decodes a destination splits it first, and a `%23`
  in a path stays part of a file's name.
- **Writes** every destination the plugin produces. A destination is written bare when
  CommonMark reads it bare: not empty, no whitespace, not starting with `<`, and
  parentheses paired. Otherwise it goes between `<` and `>`, which hold anything but a
  line break, `<` or `>`. A text holding one of those gets no destination, being too rare
  a name to escape.

A destination written or completed is never backslash-escaped. A followed destination is
read with its escapes, as [Following links](#following-links) describes.

## Without core:paths

`core:paths` opens files and URLs and answers path completion, in every buffer. When it is
loaded, `plugin.scm` gives it this plugin's trigger characters and two procedures for
Markdown buffers with `paths/set-link-syntax!`: `md-paths/site-at`, which finds the
destination being typed, and `md-links/follow!`, which follows a link. It is looked for when
a Markdown buffer first activates this plugin, after `init.scm` has run, so the order of
the two `load-plugin!` lines does not matter.

Without it, link paste, a link to a heading of the same file, and a reference or wiki link
that a language server answers work as they do with it. With no server, such a link does
nothing. Any other link raises, naming the plugin to load, and no path completes.

`g o` follows a link either way. With `core:paths` it is that plugin's key, whose command
runs `md-links/follow!` first. Without it, the `"markdown"` keymap binds `g o` to
`markdown/follow-link`, so the key still follows what needs no other plugin and names the
missing one on the rest.

## Link paths

`md-paths/site-at` finds the last `](` before the cursor on its line. What follows is the
destination typed so far, in one of two forms:

- the angle form after a `<`, holding no `<` or `>`;
- the bare form otherwise, holding no whitespace and no unpaired `)`, which would end the
  link.

Outside both forms it returns `#f`, and `core:paths` reads the text as it does in any
buffer. Inside one it returns a [site](../../paths/README.md#sites), whose folder is read as
[Destinations](#destinations) describes. The site has no folder, so nothing is listed:

- for a relative destination in a buffer without a file;
- for a destination holding `#`, since a fragment names no file.

A completed path is written by the form it is in:

- In the bare form, as [Destinations](#destinations) describes. A folder the bare form
  cannot hold gets the opening `<` alone, so the listing continues in the angle form.
- In the angle form, a file gets the closing `>`, covering a `>` already after the cursor.

An entry neither form can hold is left out.

`(` and `<` are Markdown trigger characters for the `"paths"` source, so `](` and `](<` open
the menu as a `/` does in every buffer.

## Following links

`markdown/follow-link` follows the innermost link holding the primary cursor's head:

- It follows an `inline_link`, `image`, `uri_autolink` or `email_autolink` itself, the last
  as a `mailto:` URL.
- On a reference link (`full_reference_link`, `collapsed_reference_link` or
  `shortcut_link`) it runs `lsp/goto-definition` when `lsp-route` says a server can answer.
  The server resolves the label against every file. With none, the link's text is followed as
  in any buffer, through `paths/follow-text!`.

The grammar has no wiki link node and reads `[[b]]` as a shortcut link `[b]` between two
brackets. So a reference link wrapped in one more pair of brackets also covers them, and a
wiki link takes the same path. The grammar also reads any bracketed text as a shortcut
link, so that text, a URL or a file's path included, asks the server too.

Anywhere else, or without the `markdown.inline` grammar, the command does nothing and
returns `#f`, so a binding can try another command after it. It does the same on a
reference link with no server to ask, when its text is neither a URL nor a file's path or
`core:paths` is not loaded.

`core:paths` runs `md-links/follow!`, which returns `#f` on a reference link with no server
to ask, and then follows the text itself, with an error for a missing file.
`markdown/follow-link` runs `md-links/follow-or-read!`, which adds that step for a link only.

An `inline_link` and an `image` go by their destination, its `<` `>` dropped, and a
`uri_autolink` by its text. Each reads as the preview shows it, with the conceals
`inline.scm` makes for its `markdown.inline` captures applied. So an autolink loses its
`<` `>`, and a destination loses its escapes and the entities and numeric references
`entities.scm` knows. An unknown entity stays as written. A `\#` or `&#35;` then splits
like a `#`, as in a renderer.

The destination is then one of three things:

- a URL, when [`stdlib/url?`](../../stdlib/README.md#urls-in-text) says it is one;
- a fragment, when it starts with `#`;
- else a path, read as [Destinations](#destinations) describes. `main.rs:12` is a path and not
  a line of `main.rs`: in a URL, what comes before a `:` is a scheme.

The path and the fragment are percent-decoded apart, after the split at the first `#`, so
`%20` names a space. A `%` without two hex digits stays as written, and an escape that
decodes to malformed UTF-8 raises.

A URL opens through `stdlib/open-externally!`, which raises for a scheme other than `http`,
`https` and `mailto`. `core:paths` opens a path by the rules of its
[Opening](../../paths/README.md#opening): an image's through `paths/open-image!`, and any
other, an image's that is no image file included, through `paths/open-file!`. This plugin
then moves to the fragment.

A fragment `L12` names line 12 and `L12-L20` the first line of that range, as GitHub and VS
Code write them, in a file of any language. A line past the end is the last one. The `L` is a
capital, since a heading's name has none, so `#l12` still reaches a heading called "L12".

Any other fragment names the first heading whose name equals it, ignoring case. The headings come
from the file's syntax tree: ATX headings, their closing `#`s dropped, and setext headings,
a heading in a quote or a list item included. A heading's text is what the preview shows of
it, so a link gives its text and an entity its character, and the raw source without that
grammar. Its slug is that text lowercased, with only letters, digits, `_`, `-` and spaces
kept and each space made a `-`. Its name is the slug, with `-1`, `-2` and so on added to
each later heading of the same slug, in the file's order, as GitHub names them.

An empty fragment, a bare `#`, names the file's start, as in a browser.

A file just opened has no tree until its first parse lands, and no language until the
command that opened it returns. No query tells a parse still to come from a file without
the heading, so a heading not found in a file whose language is `""` or `markdown` is
waited for. The exception is a file whose last `on-syntax-changed` came at its current
generation: its tree is current, and the miss warns at once.

While the follow waits, the pane shows the file's start. The file's next
`on-syntax-changed` moves it to the heading, or warns that no heading matches. It moves
only while the pane still shows the file, its text is unchanged and its primary cursor is
still at the start, so a move or an edit made before the parse lands keeps its place. The
second move records a second jump, so `Ctrl-o` stops at the file's start on its way back.
One follow waits at a time, and the next follow drops it.

A wait that no parse ends within a second warns that no heading matches and goes on
waiting, so a parse that lands later still moves to the heading. That covers a file that
turns out not to be Markdown, whose hooks never reach this plugin. A file in another
language, or any file while the `markdown` grammar is missing, warns at once.

## Implementation notes

- The URL pattern is all lowercase, so `regex` matches it in either case, and it writes
  `[^\s]` for `\S` for that reason.
