# R7RS conformance sections

These files are chibi-scheme's R7RS test suite, split one file per report
section. `COPYING` is chibi-scheme's license (BSD 3-clause), which allows
redistribution with its notice kept.

- Upstream: <https://github.com/ashinn/chibi-scheme>, file `tests/r7rs-tests.scm`
  and `COPYING`, release tag `0.12` (the newest numbered tag; `stable` is a
  moving pointer and is not used).
- Each `<section>.scm` is one `(test-begin "<section> …")` … `(test-end)` block of
  the upstream file, copied unchanged, and named by the number its
  `test-begin` string starts with (`4.1.scm`, `6.10.scm`, `5.scm`). Section 6.13
  keeps its two nested `Read syntax` and `Numeric syntax` blocks inside its own
  file.
- Not vendored: the `(import …)` header and comment, the outer
  `(test-begin "R7RS")` / `(test-end)` pair, and the comment lines between
  blocks. The runner supplies `test`, `test-assert`, `test-begin` and `test-end`
  as natives, so no import is needed.

To upgrade, download the new `r7rs-tests.scm`, split it the same way, and
replace the files and the tag above.

## Running

`../conformance/main.rs` has one test per section file, and each evaluates every
top-level form of its file. `../conformance/skips.rs` is the one file that names
every excluded case. Each entry gives the section, the form as `write` prints
it, and the reason. A skipped form is still evaluated and must fail, and an
entry that matches no form fails the run, so the list stays an honest record.

A form the reader rejects, such as one holding an exact integer past 64 bits,
has no datum for an entry to name. `UNREADABLE` in the same file names it by its
source text instead, which the run cuts out before reading. The text must occur
in the section file exactly once and must still be rejected by the reader when
read alone. The full rules are in `../conformance/main.rs`'s module doc.
