//! # Absent-as-`#f` locality
//!
//! A script sees an absent value as `#f`. `hume-scripting/src/builtins/args.rs`
//! is the one home of that convention: its `optional_*` family decodes it
//! (`#f` -> `None`, anything else -> `Some(...)`) and its `ABSENT` constant
//! encodes it, so every builtin's absent values and error wording agree.
//!
//! `absent_marker_lives_in_args_rs` scans `hume-scripting/src` (non-test
//! code), the one crate that can name a `SteelVal` (`steel_deps.rs`),
//! outside `args.rs`, for a literal `BoolV(false)`, read or built. A
//! builtin answering a genuine boolean builds `BoolV(answer)` from a
//! computed `bool`.
//!
//! **Opt-out**: `// absent-marker-safe: <reason>`, for a line that reads
//! `#f` as a reserved sentinel to reject, not an absent value
//! (`builtins/ui.rs`'s picker-item payload check).

use arch_lints::{crate_source_paths, scan_lines, workspace_root};

const OPT_OUT_MARKER: &str = "// absent-marker-safe:";
const MARKER_PATTERN: &str = "BoolV(false)";

/// A literal `BoolV(false)` in any non-test file of `hume-scripting` other
/// than `args.rs` is reported with its file and line.
#[test]
fn absent_marker_lives_in_args_rs() {
    let root = workspace_root();
    let args_rs = root.join("hume-scripting/src/builtins/args.rs");
    let paths = crate_source_paths(&root, "hume-scripting", &[args_rs]);
    assert!(!paths.is_empty(), "the scan found no source files");

    let violations = scan_lines(&paths, &root, OPT_OUT_MARKER, |code| {
        code.matches(MARKER_PATTERN).count()
    });

    assert!(
        violations.is_empty(),
        "\n`BoolV(false)` written outside args.rs.\n\
         Build an absent value with args.rs's `ABSENT`, decode one with its \
         optional_* family, and answer a genuine boolean as `BoolV(answer)`.\n\
         Opt out a line with `// absent-marker-safe: <reason>` only when `#f` \
         is a reserved sentinel to reject, not an absent value.\n\
         Violations:\n{}\n",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}
