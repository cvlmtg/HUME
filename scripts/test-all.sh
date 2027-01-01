#!/usr/bin/env bash
# Run the full test suite exactly as CI does (.github/workflows/ci.yml).
#
# Fetches the tree-sitter grammar fixtures the suite needs, then runs every
# test. Run it before pushing.
set -euo pipefail

REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

bash scripts/fetch-test-grammars.sh

# tools/theme-editor is a separate npm package (pure-logic modules only, no
# JSX under test) with its own test runner. Run before the Rust suite: it takes
# under a second, and a missing Node shouldn't surface only after the slow half
# of the run has already passed.
#
# CI additionally runs scripts/check-theme-editor-bundle.sh (a Linux-only
# job), deliberately not repeated here: it needs vite/react installed, a
# ~39MB dev dependency the rest of this local loop has no other use for.
(cd tools/theme-editor && npm test)

# The sync scripts' parsing logic, against fixtures: no network, instant.
python3 -m unittest discover -s scripts/tests

# Denies `disallowed_methods` (the workspace-wide bans `clippy.toml` lists:
# raw `unicode-width` calls, `std::env::set_var`/`remove_var`, raw `ropey`
# line-index methods) and `unwrap_used` (tests exempt, see `clippy.toml`).
# Every other clippy lint stays at its default (non-failing) level: adopting
# those is a separate decision, not a side effect of this one.
cargo clippy --workspace --all-targets -- -D clippy::disallowed_methods -D clippy::unwrap_used

# Every crate root denies `rustdoc::broken_intra_doc_links` and
# `rustdoc::private_intra_doc_links` — this is what actually evaluates those
# links, since the attributes alone are inert without a `cargo doc` run to
# check them against. Private items too: most of the workspace's docs sit on
# crate-private items.
cargo doc --workspace --no-deps --document-private-items

# Plain `cargo test` runs unit, integration and doc tests but not benches:
# those run on demand with `cargo bench`. Clippy above still compiles them.
# `--no-fail-fast` runs the test binaries after a failing one too, so one run
# reports every failure.
cargo test --no-fail-fast

# tools/unicode-tables is a workspace of its own. Its test regenerates
# hume-scheme's Unicode tables from the pinned data and fails when a
# checked-in table differs.
cargo test --manifest-path tools/unicode-tables/Cargo.toml

# Every golf solution must still produce its expected output. Unix only, as
# in CI: a solution is not guaranteed to replay the same way on Windows.
case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) ;;
    *) bash tools/golf/golf.sh ;;
esac
