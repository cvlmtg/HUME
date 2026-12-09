//! # Absent-as-`#f` locality
//!
//! A script sees an absent value as `#f`. Three files of `hume-scripting`
//! are the homes of that convention: `value.rs` and
//! `scheme_host/convert.rs` hold the `ABSENT` constants that build it, and
//! the `optional` decoders of `scheme_host/decode.rs` read it (`#f` ->
//! `None`, anything else -> `Some(...)`), so every procedure's absent values
//! and error wording agree.
//!
//! `absent_marker_lives_in_its_homes` scans the non-test code of
//! `hume-scripting`, the one crate that can name an interpreter value
//! (`scheme_deps.rs`), outside those files, for a literal `Bool(false)` of
//! `Value` or `ScriptValue`, read or built. A procedure answering a boolean
//! builds `Value::Bool(answer)` from a computed `bool`.
//!
//! **Opt-out**: `// absent-marker-safe: <reason>`, for a line where `#f` is
//! a boolean's own value and not an absent one.

use arch_lints::{crate_source_paths, scan_lines, workspace_root};

const OPT_OUT_MARKER: &str = "// absent-marker-safe:";

/// The files that build and read the absent value.
const HOMES: [&str; 3] = [
    "hume-scripting/src/value.rs",
    "hume-scripting/src/scheme_host/convert.rs",
    "hume-scripting/src/scheme_host/decode.rs",
];

/// How many times `code` spells the absent value by hand, as a `Value` or
/// a `ScriptValue`.
fn literal_absents(code: &str) -> usize {
    code.matches("Value::Bool(false)").count()
}

#[test]
fn absent_marker_lives_in_its_homes() {
    let root = workspace_root();
    let homes = HOMES.map(|home| root.join(home));
    let paths = crate_source_paths(&root, "hume-scripting", &homes);
    assert!(!paths.is_empty(), "the scan found no source files");

    let violations = scan_lines(&paths, &root, OPT_OUT_MARKER, literal_absents);

    assert!(
        violations.is_empty(),
        "\n`Bool(false)` written outside its homes.\n\
         Build an absent value with `ABSENT`, decode one with decode.rs's \
         `optional` family, and answer a boolean as `Value::Bool(answer)`.\n\
         Opt out a line with `// absent-marker-safe: <reason>` only when `#f` \
         is a boolean's own value.\n\
         Violations:\n{}\n",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn a_literal_false_is_found_as_either_value_and_a_computed_boolean_passes() {
    for (code, found) in [
        ("None => Value::Bool(false),", 1),
        ("Rooted::for_test(crate::ScriptValue::Bool(false)),", 1),
        (
            "matches!(a, Value::Bool(false)) || b == Value::Bool(false)",
            2,
        ),
        ("Ok(Value::Bool(answer))", 0),
        ("Value::Bool(true)", 0),
    ] {
        assert_eq!(literal_absents(code), found, "{code}");
    }
}
