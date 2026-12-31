# Languages & Syntax

Every call here follows the Plugin API's [Conventions](../plugin-api.md#conventions).

| Call | Effect |
|------|--------|
| `define-language!` | `(define-language! name [exts] [globs] [shebangs])`{.sig} Define a language, or replace how an existing one is detected. `exts`, `globs` and `shebangs` are lists of strings that default to `'()`: file extensions without the leading dot, glob patterns matched against the end of a file's path, and the names of the interpreters a file's first line may run |
| `configure-language!` | `(configure-language! name [#:roots files] [#:language-id id] [#:comment-tokens tokens] [#:block-comment-tokens pairs])`{.sig} Set a defined language's project root markers, language server identifier and comment tokens. See [Configuring a language](#configuring-a-language) |
| `bundled-languages` | `(bundled-languages)`{.sig} Every language HUME ships language data for, sorted |
| `language-script-buffer` | `(language-script-buffer)`{.sig} The buffer the running [language script](../../configuration.md#language-scripts) is for, also in code the script calls. `#f` everywhere else, including a timer or callback the script set, so capture the buffer for those first |
| `register-grammar!` | `(register-grammar! name grammar-path symbol highlights-path [#:injections path] [#:textobjects path] [#:indents path] [#:context path] [#:folds path] [#:locals path])`{.sig} Register an already-compiled tree-sitter grammar for language `name`. `grammar-path` is the path of the grammar's library, `symbol` the C symbol that library exposes, as a string, and `highlights-path` the path of its highlight query. Each keyword is the path of one more query file. See [Registering a grammar](#registering-a-grammar) |
| `language-has-grammar?` | `(language-has-grammar? name)`{.sig} `#t` if `name` has a registered grammar that hasn't failed to load |
| `syntax-captures` | `(syntax-captures buffer language query [#:ranges ranges])`{.sig} The matches a tree-sitter `query` finds in the buffer's syntax tree, as a list with one item per match. Each match is a list of `(name start-char end-char)` entries, one per node it captures, `name` being the capture's name without its `@`. See [Syntax captures](#syntax-captures) |
| `parsed-text-captures` | `(parsed-text-captures parsed language query)`{.sig} The matches `query` finds in the text a [text formatter](ui.md#formatting-popup-text) is drawing, as `syntax-captures` returns them for a buffer, over every line. `parsed` is the formatter's second argument, and names that text only while the formatter runs. See [Syntax captures](#syntax-captures) |

[Teach HUME a new language](../../syntax-highlighting.md#teach-hume-a-new-language) shows `define-language!`, `configure-language!` and `register-grammar!` with examples.

## Configuring a language

`configure-language!` takes:

- `#:roots`: the project root markers, a list of file names;
- `#:language-id`: the identifier language servers know the language by, when that differs from `name`;
- `#:comment-tokens`: its line comment tokens, a list of strings;
- `#:block-comment-tokens`: its block comment pairs, a list of `(start . end)` string pairs.

A keyword left out leaves its setting as it is. A `name` no language defines logs an error and changes nothing.

## Registering a grammar

A grammar registered during startup (`init.scm` and the plugins it loads at startup) loads the first time a file or an embedded block needs it. A grammar registered at any other time loads at once, and the call raises if it can't.

## Syntax captures

For `syntax-captures`, `language` is the buffer's own language or one embedded in it, and the query runs over every part of the buffer parsed as that language. The tree is first brought up to date with the text, which parses on the spot when the text changed since the last parse.

The order of the result:

- In a match, the entries are sorted by where their node starts. Of two nodes that start together the longer comes first, so a node comes before the nodes inside it.
- The matches are sorted by their first entry in the same way, then by their second, and so on. A match with fewer entries comes before one that begins with the same entries.
- A node two matches capture is in both: `(list (list_item) @item) @list` gives one match per item, each holding the list.
- A pattern that captures no node gives no match.

`(concatenate matches)` gives every entry in one list.

The list is empty for a buffer with no parsed syntax tree yet (a buffer just opened) or larger than `syntax-highlight-max-bytes`.

`ranges` is a list of line ranges, each the shape `pane-viewport-range` returns. With it, a match comes back when the node its pattern is rooted at overlaps the lines of any of them. The match comes with all of its captures, inside the ranges or not, and only once when several ranges reach it. The `'ranges` of `(buffer-viewport-ranges pane)` are the lines every pane on the buffer shows.

`syntax-captures` raises if:

- `language` has no grammar;
- the query doesn't compile, or uses a predicate or directive other than `#eq?`, `#match?`, `#any-of?` and their `#not-` and `#any-` forms;
- `ranges` is not a list, or holds a range that is malformed or past the end of the buffer.

`parsed-text-captures` raises if `parsed` names no text, `language` has no grammar, or the query doesn't compile or uses a predicate or directive other than those `syntax-captures` accepts.

## Installed grammars

The calls that name the folders of an installed grammar, and carry out the steps that install one, are in the [`(hume grammars)`](../libraries.md#hume-grammars) library, which a script imports.
