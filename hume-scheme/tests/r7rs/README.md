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
  blocks. The runner supplies `test`, `test-begin` and `test-end` as natives, so
  no import is needed.

To upgrade, download the new `r7rs-tests.scm`, split it the same way, and
replace the files and the tag above.

## Running

`../conformance/main.rs` has one test per section file. A section whose
features are not implemented yet carries `#[ignore = "needs step N"]`, naming
the plan step of `docs/R7RS.md` whose features the section mostly tests.
Removing the attribute enables the section.

An enabled section evaluates every top-level form except the ones named in
`../conformance/skips.rs`, the single list of excluded cases. Each entry gives
the section, the form as `write` prints it, and the reason. An entry that
matches no form fails the run, so the list stays an honest record: when a step
lands, delete the entries whose reason was that step.
