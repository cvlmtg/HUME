# The Scheme prelude

`prelude.scm` holds the declarations of the library `(hume prelude)`: its imports and its
body. The library's name and its export list are in
`hume-scripting/src/scheme_host/libraries.rs`. It is loaded at startup, before `shells.scm`
(see this directory's `README.md` for the full load order), and from then on `init.scm` and
every plugin find it imported. It defines the forms that are sugar over the editor's own
procedures, and one command, `insert-register`, with its default keys.

## The `%` convention

A name prefixed `%` is internal: a helper of the runtime file that defines it, which the
library does not export, or a native of `(hume editor)` that exists for a runtime file
(`%check-grammar!` and `%grammar-optional-queries`, which `grammars.scm` calls). Neither is
for `init.scm` or a plugin to call.

## What is not here

`(call! name args…)` is not defined in the prelude. It belongs to `(hume editor)`, a library
compiled into HUME, so it exists without a `runtime/` directory. The prelude is optional: a
missing `runtime/` directory skips it without a message (see the README's load-order note).

## `insert-register`

`Ctrl-r` in Insert mode and on the command line reads one more key with `on-next-char!` and
inserts with `paste-text!`: `f` gives `(buffer-display-path pane #:relative (cwd))`, `p` that
path's `path-parent` joined with `""` for the trailing separator (`.` when the file sits in the
working directory), and a key for which `register-name?` holds `read-register`'s whole list,
which `paste-text!` places as `p` places a register. Any other key raises `insert-register`'s
own error, so the message names the command the user pressed. A cancelled read hands back `#f`
and inserts nothing. The command is `#:repeatable`, so `.` in Insert mode reuses the key read.

It lives here, not in Rust, so it stays plain Scheme a user can read and copy. Two consequences:
it is defined at startup as HUME's own, so `command-plugin` reports it as `"hume"` and an
`init.scm` `define-command!` of the same name raises; and without a `runtime/` directory
neither it nor its keys exist. The bindings are ordinary `bind-key!` calls, so a later binding
of `ctrl-r` in `init.scm` replaces them.

## What it defines

Four forms: the macros `bind-keys!`, `bind-keys-extend!` and `unbind-keys!`, and the procedure
`configure-statusline!`. For signatures and usage examples, see the user manual:
- [Configuration — Key bindings](https://cvlmtg.github.io/HUME/configuration.html#key-bindings)
- [Settings — Statusline](https://cvlmtg.github.io/HUME/settings.html#statusline)
