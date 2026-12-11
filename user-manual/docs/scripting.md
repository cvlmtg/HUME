# Scripting Language

Your `init.scm` and every plugin are Scheme programs, run by HUME's own Scheme interpreter. It implements R7RS-small, the language of the [Revised⁷ Report on the Algorithmic Language Scheme](https://standards.scheme.org/official/r7rs.pdf), adds a set of SRFIs, the community's standard libraries, and HUME's own libraries on top.

This page covers the language: what a script finds ready to call, where it differs from the report, and how code is split into files and environments. [Writing Plugins](writing-plugins.md) walks through using it, and the [Plugin API](plugin-api.md) lists every editor function.

New to Scheme? [Scheme Crash Course](scripting/scheme-crash-course.md) covers what you need to read and write HUME scripts.

## What a script can call

A script finds three layers already imported, in `init.scm` and in every plugin. It imports none of them.

- **R7RS-small.** Everything the report's standard libraries define, except `(scheme complex)`: lists, strings, characters, vectors, bytevectors, records (`define-record-type`), `guard` and error objects, parameters, ports, `call/cc`, `dynamic-wind`, `eval`, and the procedures of `(scheme file)`, `(scheme process-context)` and `(scheme time)`. The report is the reference for each.
- **SRFIs.** The libraries below, each in full, so its text is the reference.
- **HUME's libraries.** The editor functions, listed on the [Plugin API](plugin-api.md) and [Language Server API](lsp-api.md) pages.

| SRFI | Gives |
|------|-------|
| [SRFI&nbsp;1](https://srfi.schemers.org/srfi-1/srfi-1.html) | List procedures: `filter`, `fold`, `find`, `delete`, `delete-duplicates`, `concatenate`, `take`, `drop`, `last`, `iota`, `any`, `every`, `append-map`, … |
| [SRFI&nbsp;111](https://srfi.schemers.org/srfi-111/srfi-111.html) | Boxes: `box`, `unbox`, `set-box!` |
| [SRFI&nbsp;113](https://srfi.schemers.org/srfi-113/srfi-113.html) | Sets and bags: `set`, `set-adjoin`, `set-contains?`, `set-union`, `list->set`, … |
| [SRFI&nbsp;128](https://srfi.schemers.org/srfi-128/srfi-128.html) | Comparators, which sets and maps take: `make-default-comparator`, `make-comparator`, … |
| [SRFI&nbsp;132](https://srfi.schemers.org/srfi-132/srfi-132.html) | Sorting: `list-sort`, `vector-sort`, `list-merge`, … |
| [SRFI&nbsp;146](https://srfi.schemers.org/srfi-146/srfi-146.html) | Maps: mappings, whose keys the comparator orders (`mapping`, `mapping-ref`, …), and hashmaps, whose keys it hashes (`hashmap`, `hashmap-ref`, `hashmap-set`, …) |
| [SRFI&nbsp;152](https://srfi.schemers.org/srfi-152/srfi-152.html) | Strings: `string-index`, `string-contains`, `string-prefix?`, `string-split`, `string-join`, `string-pad`, `string-trim-both`, … |

`cond-expand` recognizes each as `srfi-1`, `srfi-111` and so on.

Mappings, hashmaps, sets and bags never change: a procedure that adds or removes an entry returns a new collection, so always use its result. The procedures whose names end in `!`, such as `hashmap-set!`, return a new collection too, and a mapping or hashmap passed to one can't be used again. `set-map`, `set-unfold`, `bag-map` and `bag-unfold` take the comparator after the procedure, `(set-map proc comparator set)`, as SRFI 146's `mapping-map` does, not in the order SRFI 113's text gives.

HUME's libraries:

| Library | Holds |
|---------|-------|
| `(hume editor)` | Settings, keys, commands, plugins, hooks, registers, buffers, edits, syntax, decorations, completion, pickers and other widgets, timers, language servers, `hash`, `log!`, `error-text`, `command-exists?` |
| `(hume fs)` | Directories, paths, files and locks, and the data files a plugin reads |
| `(hume process)` | Running programs: `run-capture!`, `spawn-async!`, `cancel-async!`, `run-inline-output!`, `find-program`, `path-programs` |
| `(hume platform)` | `platform-os`, `platform-arch`, `hume-version`, `hume-version>=?` |
| `(hume text)` | Regular expressions, word splitting, text fitted to terminal cells, diffs and JSON |
| `(hume prelude)` | `bind-keys!`, `bind-keys-extend!`, `unbind-keys!` and `configure-statusline!` |
| `(hume shells)` | The [shell dialects](writing-plugins/completion.md#shell-dialects) of the `\|` prompt: `register-shell-dialect!`, the `shell-word` record and the shipped dialects' procedures |
| `(hume grammars)` | Where installed grammars live, and the steps that install one: see [Installed grammars](plugin-api.md#installed-grammars) |

The last three are read from the runtime directory (see [File locations](configuration.md#file-locations)). Without one, HUME runs without them.

[`command-exists?`](plugin-api.md#commands) lets a plugin check for an editor function that newer releases add (see [Supporting several HUME versions](plugin-api.md#supporting-several-hume-versions)).

## Where it differs from the report

- **Continuations only escape.** A continuation `call/cc` captures can be called while that `call/cc` is still running, to leave a computation early. Calling it after `call/cc` has returned raises an error, so generators and coroutines built on re-entering a continuation don't work.
- **Two kinds of number.** Exact numbers are 64-bit integers, and an exact operation whose result doesn't fit raises `exact integer overflow` instead of wrapping. Inexact numbers are 64-bit floats. There are no rationals, big integers or complex numbers: `(/ 1 2)` is `0.5`, `(/ 4 2)` is `2`, and a constant written `1/3` reads as an inexact number.

Characters are Unicode scalar values, and strings hold any of them. `string-length`, `string-ref` and `substring` count characters, not bytes or terminal cells.

## Extensions

### Keyword arguments

Many editor functions take options by name, written as a keyword object, `#:` and a name, followed by the value:

```scheme
(define-command! "my-plugin/fetch" "Fetch from the remote."
  (lambda () (run-inline-output! "git" '("fetch")))
  #:inline-output #t)
```

A keyword object evaluates to itself, and `keyword?`, `keyword->string` and `string->keyword` work on it. A call raises for a keyword the procedure doesn't take, for one given twice, and for a required one left out.

Your own procedures take keyword and optional arguments too. In the parameters of `define` or `lambda`:

- `name` is a required argument, and `(name default)` an optional one, given in order;
- `#:key name` is a keyword argument the call must give, and `#:key (name default)` one it may leave out;
- `. rest` takes what is left.

```scheme
(define (greet name #:greeting (greeting "Hello") #:punctuation (punctuation "!"))
  (string-append greeting ", " name punctuation))

(greet "Ada")                   ; "Hello, Ada!"
(greet "Ada" #:greeting "Hi")   ; "Hi, Ada!"
```

A default is evaluated only when its argument is missing, and may use the parameters before it. This follows [SRFI 89](https://srfi.schemers.org/srfi-89/srfi-89.html), written with `#:name` in place of its `name:` and with plain `define` and `lambda` in place of its `define*` and `lambda*`. `case-lambda` and `define-values` take plain parameters only.

### Brackets

`[` and `]` read as `(` and `)`, which helps tell bindings from expressions:

```scheme
(let ([width (get-option "indent-width")]
      [style (get-option "indent-style")])
  (log! 'info "indent:" width style))
```

A list closes with the kind of bracket that opened it. `{` and `}` are reserved.

## Environments

`init.scm` runs in an environment of its own, and so does each plugin. A top-level `define` is private to the file or plugin that makes it: a plugin can't see your `init.scm`'s definitions, nor another plugin's. A plugin's files share its one environment. Plugins reach each other only through commands, with [`call!`](writing-plugins/commands.md#calling-other-commands).

A `define` of a name the layers already bind, such as `filter` or `cwd`, gives your environment its own definition of it. The procedures defined above it call your definition too. Two kinds of name are the exception: a standard procedure, and a HUME procedure written in Scheme, which is `hash`, `call!`, `load-plugin!`, `paste-text!`, `debounce`, `debounce-by`, `live-picker!`, `picker-command-source`, `read-data-file` and every procedure of `(hume prelude)`, `(hume shells)` and `(hume grammars)`. Defining one of those after a procedure above it refers to it raises `imported binding defined after its use`. Give your own helper a name of its own.

## Splitting code into files

`(include "file.scm")` reads another file's forms in place, as if they were written where the `include` is. A relative path is taken from the directory of the file that holds the `include`, so the same line works wherever HUME's working directory is:

```scheme
;; in init.scm, next to keys.scm and languages.scm
(include "keys.scm")
(include "languages.scm")
```

A plugin splits its code the same way: its entry file, `plugin.scm` or a file its manifest names with `#:entry`, includes the files beside it. Every entry runs in the plugin's one environment, so an entry sees what an earlier one defined. A file that two entries include runs again when the second entry loads, so keep commands, hooks and other registrations out of such a file.

`(load "file.scm")` runs a file when the call runs, in the same environment, but takes a relative path from HUME's working directory. A script can't declare a library of its own: `define-library` is not available.

## Values the editor hands over

- **Records with named parts**, such as a diagnostic, a program's result or a plugin's `#:config`, are [SRFI 146](https://srfi.schemers.org/srfi-146/srfi-146.html) hashmaps with symbol keys. Read one with `hashmap-ref`, which raises for a missing key, or `hashmap-ref/default`. Build one with `hash`, which takes keys and values in turn and uses the default comparator:

  ```scheme
  (hash 'line 0 'text "!" 'scope "error")
  ```

  An editor function also takes a hashmap built with another comparator. The parameters a language server request is built from mirror the server's JSON, so their keys are strings.
- **Names from a fixed set**, such as a mode, a hook name or a severity, are symbols. A symbol the editor hands you is `eq?` to the same symbol in your code.
- **Handles**, such as panes, timers, jobs and widget tokens, are opaque values. Compare two with `equal?`.
- **JSON** from a language server stays a handle you read with `json-ref` (see [JSON handles](lsp-api.md#json-handles)). JSON `null` reads as the symbol `null`, and the symbol `null` writes it. Any other symbol in a request's parameters is sent as its name, a JSON string.

## Errors

Raise an error with `error` or `raise`, and catch one with `guard` or `with-exception-handler`. [`error-text`](plugin-api.md#logging) gives the text HUME reports for a raised value.

```scheme
(guard (e (#t (log! 'warning "could not read the notes:" (error-text e))))
  (read-file (path-join (data-dir) "notes.txt")))
```

A file that can't be read, written, created, renamed or deleted raises an error that `file-error?` is true for, from the standard procedures and HUME's alike.

An error that nothing catches is reported in `:messages`, with the file, line and column it was raised at and that line of code. In `init.scm` it stops the rest of the file; in a plugin it stops that plugin and the rest of `init.scm` goes on (see [Recovering from a failed plugin](plugins.md#recovering-from-a-failed-plugin)).

A script that runs longer than its time budget is stopped where it is, and none of its error handlers run (see [Async & subprocesses](plugin-api.md#async-subprocesses)).

## Output

A script can't write to the terminal, because the editor is drawing on it. Each line a script writes with `display`, `write` or `newline` becomes a message in `:messages` instead:

- A line written to the current output port is a `'trace` message. `:messages` shows it once [`messages-min-severity`](settings.md) is `trace`.
- A line written to the current error port is an `'error` message.

Inside a command defined with `#:inline-output #t`, both go to the terminal instead, in order with the output of the programs the command runs. Writing never raises.

There is nothing to read: reading from the current input port raises.

To tell the user something, use [`log!`](plugin-api.md#logging), which shows a message in the statusline, `:messages` or both, and takes the values to show after the message: `(log! 'info "saved" (buffer-name pane))`.

## Ending a script

`(exit)` ends the script that called it, never HUME: the load of `init.scm`, the command, the hook, the callback. `(exit)`, `(exit #t)` and `(exit 0)` end it normally, keeping what it did. Any other value ends it with an error, as an error that nothing catches would, and an integer status is named in it. `emergency-exit` does the same.

## Running programs

HUME's four calls run a program: [`run-capture!`, `spawn-async!`, `run-inline-output!` and `picker-source-spawn!`](writing-plugins/files-and-processes.md). `get-environment-variable` reads the environment HUME started with, and `current-jiffy` counts the editor's own clock.
