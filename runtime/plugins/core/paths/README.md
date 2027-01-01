# core:paths

Completes local file paths in Insert mode and follows the link or path under the cursor, in
every buffer.

## Usage

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:paths")
```

- **Depends on:** `core:stdlib`.
- **Activates on:** `load-plugin!`. It binds a key and registers a completion source at
  load, so it has no `manifest.scm` (see the
  [core plugins index](../README.md#loading-model)).
- **User docs:** [core:paths](https://cvlmtg.github.io/HUME/core-plugins/paths.html).

| Mode | Key | Command | Effect |
|---|---|---|---|
| Normal | `g o` | `paths/follow-link` | Follow the link or path under the primary cursor |

## Path text

One character class says what a path in plain text is made of, for completing and for
following: anything but whitespace, quotes, brackets and `|`, `,`, `;`, `:`, `=`, `*`, `?`,
`&`, `$`, `!`, `#` and `\`. Quotes and brackets are the ASCII ones and every other one Unicode
has, such as `“`, `»` and `「`. These are the characters that surround a path in code and prose
more often than they are in its name.

## Resolving

A path is read from the folder of the buffer's file, then from the working directory, and
the first place where it exists wins. Prose and imports name files from their own folder,
compiler output and config files from the project. A buffer with no file has only the
working directory. An absolute path is read as it is, and a leading `~` is the home folder
where `expand-home` reads it as one, as in `:e`. Variables such as `$HOME` are not expanded: a
path in text ends at a `$`.

Two kinds of path are never read, whatever asks for them:

- One that starts with two slashes, `/` or `\`, which
  [`stdlib/resolve-path`](../stdlib/README.md#paths-in-text) gives no path for.
- One that names neither a regular file nor a folder, as
  [`stdlib/path-kind`](../stdlib/README.md#paths-in-text) answers. It counts as missing.

## Completion

The `"paths"` source answers in every buffer, with `/` as its trigger character.

### Sites

What is completed is a *site*, a list of three:

- the path text typed so far, which ends at the cursor;
- a procedure from that text's folder part, up to its last `/`, to the list of the paths it
  may name. The first that is a folder is listed;
- a procedure from a completed path, and whether it is a folder, to what to write: the text
  that replaces the typed one, paired with how many characters after the cursor it replaces
  too. `#f` leaves the entry out.

The buffer's language gives the site when it has a [link syntax](#link-syntax-of-a-language)
and the cursor is in one of its links. Elsewhere the site is the run of
[path text](#path-text) before the cursor, when it holds a `/`. A `/` alone is none, nor is
text holding `//`, since division, comments, closing tags and URLs are written more often
than paths from the root.

The language's own reader comes first and sets its own cost. The plain one reads the line
once, at most `paths/typed-limit` characters of it.

### Answering

`path-entries` lists the folder, or its hidden entries when the name typed starts with `.`.
Each item:

- is a `textEdit` over the name typed after the last `/`, and is matched as its name. The
  folder part stays as it is, so the same item completes at a cursor after another folder,
  and a capital letter in a folder does not make the match case-sensitive;
- shows a folder's `/` but inserts the path without it, so typing the `/` lists the folder
  through its trigger.

When the site writes one of the entries with another folder part, as Markdown's `<` before a
name with a space does, every item of that answer covers the whole typed path instead and is
matched as it. The menu ranks a longer match higher, so one answer never mixes the two.

The menu's fuzzy matcher does the filtering, so typing does not read the folder on every
keystroke:

- `#:token-chars` hold every ASCII punctuation character but `(`, `)`, `<`, `>`, `#` and
  `\`, so the answer stays while a path is typed.
- The answer is incomplete only while the name is empty, so its first character asks again,
  which a leading `.` needs, and later ones only narrow. Erasing into the text the answer was
  for asks again too, so a name erased to nothing lists the folder afresh.
- The empty answer outside a site is complete, so typing on does not ask again.

## Following

`paths/follow-link` tries, in this order:

1. the link of the buffer's language, when it has a
   [link syntax](#link-syntax-of-a-language);
2. the [URL](../stdlib/README.md#urls-in-text) or path that holds the whole primary selection, without the
   blanks around it. The selection only says where the path is: a word motion selects one
   part of it, and the whole path is what is followed. When that one names no file, the
   command says so and does not try the selected part;
3. the selection itself, when no URL or path holds it whole and it is a URL or
   [names a file](#places). This is how a path with a space is followed;
4. the URL or path around the cursor.

It returns `#t` when it followed something. A path holding a `/` raises when it names nothing
or a folder. Without a `/` it is a plain word, so unless it names a file the command says so
and returns `#f`, as it does on text that is no path, and a binding can try another command
after it. Text of only dots and
slashes is no path here: it is an operator or an ellipsis far more often than a folder.

### Places

A path may end in `:line` or `:line:col`, with one more `:` after it, the shape most tools
print. `split-path-position` tells the path from the position, by the rule `:e` has: `src/:12`
names a file called `:12`, since a folder has no lines. Numbers count from 1, a column in
characters as they are seen, and one past the end lands on the last. The text is read in three
ways, and the first whose path exists is opened:

1. the whole text, so a file named `notes:12` opens;
2. the path before the position;
3. that path without its trailing dots, for the end of a sentence.

A buffer open on the path (`find-buffer`) counts as its file, so a file not written yet is
followed, as `:e` finds it, through a symlinked folder too. `paths/open-file!`, which a link
syntax opens its links with, needs the file on disk.

## Opening

A URL opens through
[`stdlib/open-externally!`](../stdlib/README.md#system-apps), which raises for a scheme other
than `http`, `https` and `mailto`. A followed path opens in HUME whatever the file holds,
through `open-buffer!` and `goto-location!`, since the system's opener would run a program.

`paths/open-image!` also hands the opener a file whose name ends in a raster or SVG image
extension. Only a link syntax that marks an image calls it: an image's path in plain text is
followed like any other, since an SVG in a project is source to edit.

`spawn-async!` refuses the opener in an untrusted folder. Opening a file starts no program,
so it works there.

## Link syntax of a language

A plugin that knows a language's links gives them to this one, and both the completion and
the command then read them in every buffer of that language:

```scheme
(when (name-exists? "paths/set-link-syntax!")
  (call! "paths/set-link-syntax!" "markdown" (list #\( #\<) site-at follow!))
```

- The list holds the characters that open the completion menu in the language's buffers,
  beside the `/` of every buffer.
- `(site-at pane head)` returns the [site](#sites) of the path typed before the char offset
  `head`, or `#f` when no link's path is there.
- `(follow! pane)` follows the link under the primary cursor and returns `#t`, or returns `#f`
  when it followed none. The command then follows the text under the cursor as in any other
  buffer.

A language has one syntax, the last one set. `core:markdown` is the plugin that sets one.

The script functions such a plugin follows its links with:

| Function | Effect |
|---|---|
| `paths/follow-text!` | `(pane)` Follow the text under the cursor as in a buffer with no link syntax and return `#t`, or `#f`, saying nothing, when it is neither a URL nor a file's path. It lets the plugin's own command fall back as `paths/follow-link` does |
| `paths/open-file!` | `(path)` The buffer value of the file, opened but not shown. Raises for a folder, and for anything but a regular file |
| `paths/open-image!` | `(path)` Open an image's file in the system's viewer and return `#t`, or `#f` when its extension is no image's. For an image, raises as `paths/open-file!` does |

`path` is absolute: the plugin resolves it by its own language's rule, and refuses a network
path as `stdlib/resolve-path` does. An absolute path may itself be on a network share, when the buffer's
file is.

## Implementation notes

- The patterns are all lowercase, so `regex` matches them in either case. They write
  `[^\s]` for `\S` and `\p{ps}` for `\p{Ps}` for that reason.
