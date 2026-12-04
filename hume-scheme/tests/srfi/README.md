# SRFI test files

These files are chibi-scheme's own tests of the SRFI libraries `hume-scheme`
provides, copied unchanged. `../r7rs/COPYING` is chibi-scheme's license (BSD
3-clause), which allows redistribution with its notice kept.

- Upstream: <https://github.com/ashinn/chibi-scheme>, release tag `0.12`.
- Each file sits at its upstream path under `lib/srfi/`:

  | Here | Upstream |
  |---|---|
  | `1/test.sld` | `lib/srfi/1/test.sld` |
  | `113/test.sld` | `lib/srfi/113/test.sld` |
  | `128/test.sld` | `lib/srfi/128/test.sld` |
  | `132/test.sld` | `lib/srfi/132/test.sld` |
  | `146/test.sld` | `lib/srfi/146/test.sld` |
  | `146/hash-test.sld` | `lib/srfi/146/hash-test.sld` |

To upgrade, download the new files, replace these and the tag above, and fix
the skip entries.

## Running

`../conformance/srfi.rs` reads each file as one `define-library` form and runs
it through the public API, in the interaction environment of one interpreter.

- It does not import what its own definitions supply: `(chibi test)`,
  `(srfi 8)`, and chibi's `(chibi)`, which `hume-scheme` has no library for.
  Those definitions are `test`, `test-assert` and `test-error` (each with an
  optional name), `test-values`, `test-begin`, `test-end`, the parameter
  `current-test-comparator` and `receive`. A file that imports `(srfi 1)` gets
  `hume-scheme`'s own.
  `128/test.sld` also uses ten comparator variables it does not define, which
  the runner builds from SRFI 128's constructors.
- It evaluates the library's `begin` forms in order, then the body of
  `run-tests`. A `test-group` form is not evaluated: its forms are, in order,
  as top-level forms, so a group's definitions stay bound after it.
- Each test is judged alone, under its own datum, so a test nested in a `let`
  or a `parameterize` does not stop the forms after it.
- A skip entry in `../conformance/skips.rs` names a test by its section and its
  datum as `write` prints it. The section is the file's path under `srfi/`
  followed by the names of the enclosing groups, outermost first, each after
  ` > `. The run's skip discipline is the one `../conformance/main.rs`
  describes for the R7RS sections.
