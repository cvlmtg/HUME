# Language Identity and Detection

## What a buffer "is"

Every buffer carries a language name: `"rust"`, `"python"`, `"markdown"`. This
name is the **single source of truth** for the buffer's language. It lives in
one place, and every subsystem that cares about language (the statusline, the
hook system, the syntax highlighter, the LSP client) reads it from there.

The name is only a name, not a pointer to a grammar object or a compiled-in
enum variant. That choice matters for two reasons.

First, **identity is separate from capability**. A buffer can know it is a
Rust file even if no Rust grammar is installed. The statusline can show the
language, hooks can fire, and plugins can branch on it, all without a parser.
When a grammar is installed later, the buffer gains syntax highlighting
without its identity changing.

Second, **plugins can add languages without recompiling HUME**. A plugin
declares `"my-dsl"` as a language at runtime. Because languages are named,
not compiled in, no Rust enum needs a new variant and no match needs a new
arm. The language registry learns the name, buffers whose file names match
are tagged with it, and the rest of the editor follows.

## How a buffer learns its language

When a buffer is opened, HUME runs detection. It tries three strategies in
order and stops at the first match:

1. **Glob patterns.** Registered patterns like `Makefile`, `*.config.js` or
   `{Dockerfile,dockerfile}` are matched against the end of the file's path,
   so `Makefile` matches in any directory and `.github/workflows/*.yaml`
   matches only under that directory. This tier exists for files with a
   meaningful name but no extension, or whose extension alone is ambiguous.

2. **Extensions.** If no glob matches, the file extension is looked up (`.rs`
   is Rust, `.py` is Python, and so on). This handles the common case, since
   most source files are unambiguous from their extension. The longest
   extension that matches is the one looked up (`app.js.map` is `js.map`
   before `map`).

   When several languages list the same extension, the languages defined by
   whoever ranks highest (the user, then a plugin, then the built-in data)
   are the candidates, and the shebang chooses among them. `.pl` is both
   Perl and Prolog, and a file whose first line runs `swipl` is Prolog. A
   shebang naming none of them leaves the choice unspecified.

   A file opened through a symlink tries both tiers on the path as you
   opened it first, then on the file the link points to, so a link named
   `vimrc-local` pointing at `config.lua` is still Lua.

3. **Shebangs.** If neither path's name or extension identifies the file,
   the first line is checked for a shebang (`#!/usr/bin/env python3`,
   `#!/bin/bash`). This covers extensionless scripts like `build` or
   `configure`.

   A language lists interpreter names. A version after the name (`python3`,
   `lua5.4`) still finds the language listing `python` or `lua`, unless some
   language lists that exact version, because the most specific name counts
   before who defined it. An interpreter several languages list goes by the
   same ranking, then to the language defined last.

When two languages' glob patterns match the same file, the same ranking
decides, then the language defined last. Which definition of one language
counts is decided by who made it, not when: the user's beats a plugin's, and
a plugin's beats the built-in one.

If no tier matches, the buffer has no language. That is a valid state: plain
text files, scratch buffers and binary files have none.

Detection also runs when a buffer is reloaded, because a file can change what
language it is. A language set by hand stays: detection never replaces one
the user or a script chose.

## The funnel

The language is an ordinary buffer option, readable and settable like any
other. Every change to it, whether from detection, the
`:set buffer language=` command, or a script setting the `language` buffer
option, goes through a single function. Nothing writes the language
directly. Clearing the option removes the language.

The funnel does five things in order:

1. Writes the new language name to the buffer.
2. Queues the language's scripts, then the `on-language-set` hook so plugins
   can react. What is queued runs at the end of the current event, after the
   steps below.
3. Activates any lazy plugins that listed this language as an activation
   entry, so a plugin declared with `#:languages '("rust")` loads its body
   the first time a buffer becomes Rust.
4. Sets up (or tears down) syntax parsing for the new language.
5. Attaches the buffer to every language server on the new language's list,
   starting any that is not running yet (see [LSP](lsp.md)).

Plugins activate in step 3, inside the change, and not later when the hook
runs. Steps 4 and 5 therefore already see what a plugin's body set up, such
as its servers and the project roots they start in. A body may change the
buffer's language again, which queues a second hook after the first, so
every plugin sees each language the buffer took, in order. A body may also
close the buffer, which ends the change there.

The identifier sent to a language server is usually the language name, but a
language can register a separate one for that purpose, because some servers
expect a different spelling (TypeScript's servers expect `"typescriptreact"`
where HUME says `"tsx"`). That is the one place the name and the wire
identity may differ; every other subsystem reads the name.

With one funnel, no code path can change the language and forget to update
syntax state, activate plugins, notify hooks or attach servers.

## Language scripts

A language can have two scripts: one the editor ships and one the user wrote,
each a file named after the language. They run once for each buffer that takes
the language, the shipped one first, so the user's script has the last word.
Both run before any `on-language-set` handler, which therefore sees the
options they set.

The scripts belong to one change of language. If the buffer has changed
language again by the time they would run, or has closed, they are skipped:
only the scripts of the language the buffer ends up with matter. A hook is
different, and hears of every change in order.

A script sets options on the buffer, and a buffer's option beats the global
one. The editor therefore ships a script only where a language or its tools
leave no choice, such as tabs in a Makefile. Shipping a matter of taste would
override what the user chose globally.

## The `on-language-set` hook

`on-language-set` fires every time a buffer's language changes: set to a new
value, or cleared. Setting the same value again fires nothing. A handler
receives two arguments: the buffer, and the language name as a string (the
empty string when the language was cleared). The language belongs to the
buffer, not to any view of it, so the handler gets a buffer value, not a
pane showing it. That value works with anything that needs only the buffer.

When a buffer is first opened, the hook fires *before* `on-buffer-open`. A
plugin whose `on-buffer-open` handler branches on language can rely on the
language being set by the time the handler runs, with no need to check
whether it is available yet.

---

*See also: [Tree-sitter: Grammars, Queries, and Plum](tree-sitter-pipeline.md)
for the capability half of a language; [Plugin
Architecture](plugin-architecture.md) for `#:languages` activation.*
