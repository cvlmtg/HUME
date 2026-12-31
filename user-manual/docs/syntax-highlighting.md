# Syntax Highlighting

HUME colors your code with tree-sitter, which keeps highlighting correct as you type, even in partial or malformed code.

Highlighting is opt-in per language. HUME recognizes many languages out of the box but ships no grammars. For a language to light up, you install its grammar, a small prebuilt package tree-sitter uses to parse that language. [PLUM](core-plugins/plum.md) downloads it for you.

Installing, listing, and cleaning up grammars need [PLUM](core-plugins/plum.md) loaded in your [`init.scm`](configuration.md), with `core:stdlib` before it:

```scheme
(load-plugin! "core:stdlib")
(load-plugin! "core:plum")
```

Once a grammar is installed, it no longer needs PLUM. HUME registers every installed grammar at startup, so highlighting keeps working even if you later remove PLUM from `init.scm`. Each grammar loads the first time a file or an embedded block needs it, so installed grammars you don't use cost nothing at startup.

## Prerequisites

Installing a grammar downloads it with `curl` and unpacks it with `tar`. Both come with macOS, with Windows 10 and later, and with most Linux distributions. If one is missing, the install fails with an error that says which.

Prebuilt grammars exist for Linux on x86-64, macOS on Apple silicon, and Windows on x86-64. On any other platform, [install them from a local folder](#install-from-a-local-folder).

## Install a grammar

Open a file in the language you want highlighted, then run:

```
:plum-install-grammar
```

When it finishes, the current buffer and the other open buffers in the same language are highlighted right away.

While you view a file in a folder you haven't [trusted](trusted-folders.md), the install is refused: run `:trust` first.

You can also name the language instead of opening a file in it. Tab completes the languages that have a grammar:

```
:plum-install-grammar python
```

This is how to get a grammar for a language you only use inside a fenced code block (see [Embedded languages](#embedded-languages) below).

`:plum-install-grammar` always downloads the grammar again, and replaces the installed copy only once the new one is complete. Running it again is also how you repair a broken install or update a grammar after updating HUME.

When a grammar fails to install, the grammars that need it are skipped and the others still install. Each grammar that didn't install is listed in `:messages` with the reason.

To install several grammars at startup, skipping any already installed, add this to your `init.scm`:

```scheme
(call! "plum/ensure-grammars" '("rust" "toml" "python"))
```

## Embedded languages

Some languages embed others: a fenced code block in Markdown, or Markdown's own bold, italic, and inline-code spans. HUME resolves these automatically once the grammars involved are installed, with no extra configuration.

For Markdown, `:plum-install-grammar` installs the Markdown grammar and the one its emphasis and inline-code spans need. A fenced ` ```rust ` block then highlights as Rust once the Rust grammar is installed too, with `:plum-install-grammar rust`. Install a grammar for each language you use in fences.

## Scope headers

While the top of a pane is inside a function, class, or Markdown section whose first line has scrolled off, that line stays at the top of the pane, painted over the text beneath it. Outer scopes come first, up to three rows: inside a method in a class, you see the class line, then the method line.

- A header row shows its line's number and starts at the pane's left edge, whatever the horizontal scroll. A line too long for the pane is cut at its right edge, whatever the wrap mode.
  - It shows the line's text in its syntax colors, with search matches, diagnostics and plugin highlights on it.
  - Plugins can draw it differently, as the [Markdown preview](core-plugins/markdown.md) does for a heading.
  - It has no cursor or selection, inlay hints, end-of-line messages, gutter signs, virtual lines or line backgrounds.
- Scrolling keeps the cursor below the headers.
- Clicking a header row puts the cursor on its line, at the column you clicked. With `mouse-select` on, dragging over one extends the selection to that line the same way.
- The headers come from the grammar's `context.scm` query. A grammar without one falls back to its function and class text objects. A buffer with no grammar shows none.
- In Markdown, only `#` headings start a section. A heading underlined with `===` or `---` gets no header row, so write it as `#` or `##` to keep it in view. The text before the first `#` heading is a section too, so the file's first line shows as its header row.
- `:set buffer context-headers=false` turns the headers off. `context-outer-level` (off by default) keeps the outermost scope's line when a line is inside more scopes than there are rows. Otherwise the innermost ones stay. See [Buffer options](reference/settings.md#buffer-options).

## Folding

A column in the gutter, beside the text, marks each line a foldable region starts on, such as a function, a block or a Markdown section: `▾` while it is open, `▸` while it is closed. A closed fold hides the region behind its first line. A last line holding only the region's closing bracket or keyword stays shown.

| Key | Effect |
|-----|--------|
| `z c` | Close the innermost region around each cursor |
| `z o` | Open the fold on the cursor's line |
| `z t` | Open the fold on the cursor's line, or else close the region around it |
| `z C` | Close every region |
| `z O` | Open every fold |

Clicking a caret opens or closes its fold. See [Folding](reference/editor-commands.md#folding) for the commands behind the keys.

- Closing a fold moves a cursor inside it to the fold's first line. When that moves the main cursor more than [`jump-list-min-lines`](reference/settings.md#global-options) lines, `Ctrl-o` takes it back to where it was, so you can open the fold and return.
- A cursor that lands inside a closed fold, after a search, a jump, `:goto` or an undo, opens it. A selection covering every hidden line of a fold leaves it closed. `j` and `k` step over a closed fold.
- Each pane has its own folds. A split starts with the folds of the pane it splits.
- Folds follow your edits. Deleting a fold's first or last line opens it.
- The regions come from the grammar's `folds.scm` query. A grammar without one folds the scopes [scope headers](#scope-headers) come from. A buffer with no grammar has nothing to fold.
- `:set buffer gutter-folds=false` hides the caret column; the fold keys still work. See [Buffer options](reference/settings.md#buffer-options).

## When detection gets it wrong

If HUME guesses the buffer's language wrong, or can't guess it, override it:

```
:set buffer language=python
```

Use the exact language name; press `Tab` after `language=` to complete from the languages HUME recognizes. The override lasts for that buffer only.

## Manage installed grammars

```
:plum-list-grammars
```

Opens a read-only buffer listing the installed grammars. A second section lists everything else in the grammars folder: grammars installed under a name HUME doesn't know, older or broken copies that couldn't be deleted yet, and leftover files. A third section lists the files left behind by installs that were stopped.

```
:plum-cleanup-grammars
```

Removes everything in the second and third sections, keeping each language's installed grammar. On Windows, a grammar copy this session has loaded can't be deleted until HUME exits, so it is reported and removed the next time. Run it after a HUME update to reclaim space and avoid stale libraries.

## Large files

Buffers above a size threshold skip highlighting to stay responsive. The default is 1 MiB:

```scheme
(set-option! "syntax-highlight-max-bytes" 5242880)   ; raise to 5 MiB
```

See [Settings](reference/settings.md) for the full settings reference.

## Troubleshooting

**The file opens with no colors.** The language has no installed grammar. Run `:plum-list-grammars`. If the language isn't under **Installed grammars**, run `:plum-install-grammar <name>`, or `:plum-install-grammar` alone while that buffer is focused.

If the install says there is no grammar for the language, HUME has none to install for it. Check the language name on the statusline and fix a wrong detection with `:set buffer language=<name>`. For a language HUME ships no grammar for, [register one by hand](#registering-a-grammar-by-hand).

**`:plum-install-grammar` fails.** The message gives the cause, usually no network connection or a tool missing from your `PATH`. Check the [prerequisites](#prerequisites). On a platform with no prebuilt grammars, [install from a local folder](#install-from-a-local-folder). A failed install leaves the installed copy of the grammar, if any, working.

**Detection picks the wrong language.** Override with `:set buffer language=<name>`, or add the file pattern to your `init.scm` with `define-language!`.

**Colors look wrong after a HUME update.** The update may expect newer grammars or highlighting rules than the ones you installed. Run `:plum-install-grammar <name>` again for each installed grammar, and `:plum-cleanup-grammars`.

**A fenced code block doesn't highlight, but Markdown emphasis does.** The fence's language is a separate grammar that isn't installed (see [Embedded languages](#embedded-languages)). Install it by name, e.g. `:plum-install-grammar rust` for a ` ```rust ` fence.

## Install from a local folder

On a platform with no prebuilt grammars, or to install without a network connection, build the grammars yourself with `hume-grammar-build`. It comes from [treesitter.hume](https://github.com/cvlmtg/treesitter.hume), whose README explains how to get it and what it needs:

```sh
hume-grammar-build build --out /path/to/hume-grammars rust python markdown markdown.inline
```

It writes one archive per grammar into the folder, and `--all` builds every grammar instead of the ones you name. Then tell PLUM to look in that folder first:

```scheme
(load-plugin! "core:plum" #:config (hash 'grammar-source "/path/to/hume-grammars"))
```

The path must be absolute, and `~` is not expanded. It can't be inside the `plum-staging` or `grammars` folders of HUME's data directory, which PLUM clears.

`:plum-install-grammar` and `plum/ensure-grammars` then install each grammar the folder holds from it, and download the others as usual. The folder needs only the grammars you built yourself.

A grammar from a folder built by a different version of `hume-grammar-build` than the one your HUME expects still installs, with a warning in `:messages`.

## Teach HUME a new language

Add it to your `init.scm`:

```scheme
(define-language! "my-lang" '("myl") '("*.my") '("myinterpreter"))
```

The arguments, in order, are:
- the language name
- a list of file extensions, written **without** a leading dot (`"myl"`, not `".myl"`). An extension can have several parts, such as `"js.map"`; when several match, the longest wins. A leading or trailing dot, or a `/`, raises an error
- a list of glob patterns, matched against the end of the file's path:
  - `"Makefile"` matches a file with that name in any directory, and `".github/workflows/*.yaml"` matches a file in such a directory
  - a pattern that starts with `/` matches the whole path
  - a file opened through a symbolic link is matched by the path you opened, then by the path the link leads to
- a list of interpreter names, matched against the program a file's first line runs: `"python"` matches `#!/usr/bin/python3` and `#!/usr/bin/env python3.12`. A version after the name is ignored, unless a language names that version itself. A name with a space or a `/` raises an error.

You can drop trailing arguments you don't need: `(define-language! "my-lang" '("myl"))` is fine. Now `my-lang` is detected like any built-in.

Redefining a language with `define-language!` replaces only its extensions, globs and shebangs; its [settings](#language-settings) stay. A definition in your `init.scm` beats a plugin's, whichever runs first. A second definition in your `init.scm` replaces the first.

::: details When several languages claim the same file
Several languages can list the same extension or interpreter, or have globs that match the same file. When they do:

- A language you define in your `init.scm` gets the file over a plugin's, and a plugin's over HUME's own, so define the language there to choose.
- That ranking only decides between languages listing the same extension or interpreter name. A longer extension, or an interpreter name with a version, wins over a shorter one whoever defined it.
- Between languages of the same rank, a glob or an interpreter goes to the one defined last.
- Between languages of the same rank that share an extension, the file goes to the language that lists its first line's interpreter, when there is one. Otherwise which language gets the file isn't specified.
:::

### Language settings

Settings beyond detection go through `configure-language!`, which works on any language, built-in or your own. Call it after the `define-language!` that defines the language.

If the language server you'll connect expects a different identifier than `"my-lang"`, set `#:language-id`. It defaults to the language name:

```scheme
(configure-language! "my-lang" #:language-id "my-language-server-id")
```

`#:roots` lists the file or directory names that mark a project's root for this language. HUME walks up from the opened file to the nearest directory holding one, and language servers use that directory as their workspace:

```scheme
(configure-language! "my-lang" #:roots '("my-lang.toml" ".git"))
```

A language with no roots uses the directory HUME was started in.

`#:comment-tokens` and `#:block-comment-tokens` set what `G G` writes and recognises. `G G` writes the first entry of each list. Any entry counts as a comment when removing one. Enter, `o` and `O` continue a line that starts with any `#:comment-tokens` entry, and `J` drops it from a joined line that starts with the same entry as the line above:

```scheme
(configure-language! "my-lang"
  #:comment-tokens '("--")
  #:block-comment-tokens '(("{-" . "-}")))
```

Built-in languages already come with the roots, identifiers and comments their language servers and `G G` expect; `configure-language!` replaces them.

A setting from your `init.scm` beats one from a plugin, whichever runs first. Setting the same thing twice in your `init.scm` keeps the second value.

### Registering a grammar by hand

`:plum-install-grammar` installs grammars only for the languages HUME ships with. For your own language, or a private or experimental tree-sitter grammar, point HUME at the grammar's library and a highlight query file by hand.

To build the library from the grammar's source, run `hume-grammar-build compile <grammar-dir> <library>` (see [Install from a local folder](#install-from-a-local-folder) for where to get it):

```scheme
(register-grammar! "my-lang"
  "/path/to/my_grammar.so"
  "tree_sitter_my_lang"
  "/path/to/highlights.scm")
```

The required fields, in order:
- language name: one you haven't defined with `define-language!` works too, but no file is detected as that language until you define it
- path to the grammar's library
- the C symbol that library exposes (each grammar's repo documents this)
- a highlight query file

Six optional keyword arguments can follow, in any order, each the path to one more query file:

```scheme
(register-grammar! "my-lang"
  "/path/to/my_grammar.so"
  "tree_sitter_my_lang"
  "/path/to/highlights.scm"
  #:injections "/path/to/injections.scm"
  #:textobjects "/path/to/textobjects.scm"
  #:indents "/path/to/indents.scm"
  #:context "/path/to/context.scm"
  #:folds "/path/to/folds.scm"
  #:locals "/path/to/locals.scm")
```

- `#:injections`: the language embeds other languages, like Markdown's fenced code blocks. Its patterns capture the embedded text as `@injection.content` and name its language with `#set! injection.language` or an `@injection.language` capture.
- `#:textobjects`: structural text objects and navigation (functions, classes, arguments, …).
  - Each object is captured as `@<object>.inside`, `@<object>.around` or `@<object>.movement`, such as `@function.inside`.
  - `(#make-range! "parameter.around" @start @end)` makes an object running from the start of one capture through the end of another, or through the end of `@start` when `@end` captures nothing.
  - `(#offset! @capture 0 start 0 end)` moves an object's start and end that many bytes along their lines (`0 1 0 -1` leaves out a block's braces). It drops the object when a bound would leave its line or nothing would be left.
- `#:indents`: how new lines are indented, using Helix's `indents.scm` captures and predicates; see [Indentation](editing.md#indentation) for what it drives.
- `#:context`: the scopes whose first line stays at the top of the pane while you scroll inside them. See [Scope headers](#scope-headers).
  - Each scope is captured as `@context`, or made with `(#make-range! "context" @start @end)` from the start of one capture through the end of another.
  - A `@context.start` capture in the same pattern names the node whose first line heads the scope instead.
- `#:folds`: the regions you can fold, each captured as `@fold`. See [Folding](#folding).
  - `(#trim! @fold)` leaves a region's trailing blank lines out of it.
  - `(#not-has-parent? @capture kind…)` skips a match whose captured node sits directly inside a node of one of those kinds.
- `#:locals`: the language's local names.
  - A scope is captured as `@local.scope`, a definition as `@local.definition.<scope>` and a use as `@local.reference`.
  - A use of a name takes the color its definition names, so a parameter captured as `@local.definition.variable.parameter` keeps `variable.parameter` wherever it is used. A bare `@local.definition` makes a name's uses local without giving them a color.
  - A use sees the definitions before it in its own scope and the scopes around it, the nearest one winning. A scope with `(#set! local.scope-inherits false)` doesn't see the scopes around it.
  - A node any pattern captures under another name, such as `@_`, is never a use, so `(lifetime (identifier) @_)` keeps a lifetime from taking a variable's color.

Every query file can use `#eq?`, `#match?`, `#any-of?` and their `#not-` and `#any-` forms. Each optional file can also use what its entry above lists.

`highlights.scm` can also use `(#is? local)` and `(#is-not? local)`. A node is local when `locals.scm` captures it as a definition, or as a use of a definition it sees. Without a `locals.scm`, no node is local.

These are left out:

- a pattern using any other predicate or directive;
- an optional query file that can't be read, doesn't compile or captures nothing its entry above reads.

The rest of the grammar still loads, and `:messages` warns with the file and the line of the pattern. Only a `highlights.scm` that can't be read or doesn't compile keeps the grammar from loading.

Registered from `init.scm`, a grammar loads the first time a file or an embedded block needs it, and `:messages` reports then if it can't be loaded or left part of its queries out. Registered from a command, it loads right away, and the command fails with the reason.

A grammar you register, from your `init.scm` or from a command you run, beats one a plugin registers, whichever runs first. Registering a language's grammar again from the same place replaces the first one.
