//! # Interpreter values Rust keeps are rooted
//!
//! `hume-scheme`'s collector traces its own stack, its environments and its
//! registered roots, so a `hume_scheme::Value` stored in a Rust struct loses
//! the objects it reaches at a later collection. Every such store holds a
//! `hume_scripting::Rooted`, or the `hume_scheme::Rooted` under it, instead.
//!
//! `an_interpreter_value_is_never_a_stored_field` scans `hume-scripting/src`
//! (non-test code), the one crate that can name an interpreter value
//! (`scheme_deps.rs`), for one inside a `struct`, `enum`, `union` or `type`
//! declaration: `hume_scheme::Value` by its path, or the name a file's
//! `use hume_scheme::…` gives it. `serde_json::Value` and every other type of
//! that name pass.
//!
//! **Opt-out**: `// scheme-value-transient: <reason>`, for a type whose
//! values never live across a run of the interpreter.

use arch_lints::{
    crate_source_paths, scan_type_bodies, type_body_hits, word_qualifiers, workspace_root,
};

const OPT_OUT_MARKER: &str = "// scheme-value-transient:";
const CRATE: &str = "hume_scheme";
const TYPE: &str = "Value";

/// The names `src` gives the interpreter's value type by importing it:
/// `Value`, or the alias after `Value as`.
fn imported_names(src: &str) -> Vec<&str> {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    src.split("use hume_scheme::")
        .skip(1)
        .flat_map(|rest| {
            let statement = rest.split(';').next().unwrap_or_default();
            statement
                .match_indices(TYPE)
                .filter_map(move |(at, _)| {
                    if statement[..at].chars().next_back().is_some_and(is_ident) {
                        return None;
                    }
                    let after = &statement[at + TYPE.len()..];
                    if after.starts_with(is_ident) {
                        return None;
                    }
                    Some(match after.trim_start().strip_prefix("as ") {
                        Some(alias) => alias
                            .trim_start()
                            .split(|c| !is_ident(c))
                            .next()
                            .unwrap_or_default(),
                        None => TYPE,
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether `code` names the interpreter's value type: by its path, or bare
/// under one of the `imported` names.
fn names_interpreter_value(code: &str, imported: &[&str]) -> bool {
    word_qualifiers(code, TYPE).contains(&Some(CRATE))
        || imported
            .iter()
            .any(|name| word_qualifiers(code, name).contains(&None))
}

/// The 0-based indexes of the lines of `src` that store an interpreter value
/// in a type declaration.
fn stored_value_lines(src: &str) -> Vec<usize> {
    let imported = imported_names(src);
    type_body_hits(src, |code| names_interpreter_value(code, &imported))
}

fn hit_lines(src: &str) -> Vec<&str> {
    let lines: Vec<&str> = src.lines().collect();
    stored_value_lines(src)
        .into_iter()
        .map(|index| lines[index].trim())
        .collect()
}

#[test]
fn a_stored_value_is_found_as_a_field_a_payload_and_an_alias() {
    let src = r#"
use hume_scheme::{Heap, Value};

pub struct Braced {
    keep: Value,
}
struct Tuple(Value);
pub(crate) struct MultiLine(
    u8,
    hume_scheme::Value,
);
enum Kinds {
    Tuple(Value),
    Named { proc: Value },
}
struct Nested {
    slots: Vec<Option<Value>>,
}
type Call = (Value, Vec<Value>);
"#;
    assert_eq!(
        hit_lines(src),
        [
            "keep: Value,",
            "struct Tuple(Value);",
            "hume_scheme::Value,",
            "Tuple(Value),",
            "Named { proc: Value },",
            "slots: Vec<Option<Value>>,",
            "type Call = (Value, Vec<Value>);",
        ]
    );
}

#[test]
fn a_stored_value_is_found_by_its_path_and_under_an_alias() {
    let by_path = "struct Kept {\n    value: hume_scheme::Value,\n}\n";
    assert_eq!(hit_lines(by_path), ["value: hume_scheme::Value,"]);

    let aliased = r#"
use hume_scheme::{Heap, Value as Datum};

struct Kept {
    value: Datum,
    json: Value,
}
"#;
    assert_eq!(hit_lines(aliased), ["value: Datum,"]);
}

#[test]
fn other_values_and_code_outside_declarations_pass() {
    let scheme = r#"
use hume_scheme::{Heap, Rooted, Value};

struct Plain {
    n: u8,
    json: serde_json::Value,
    data: ScriptValue,
    option: OptionValue,
    root: Rooted,
    other: hume_scheme::Rooted,
}
impl Plain {
    fn take(&self, value: Value) -> Value {
        value
    }
}
fn after(value: Value) {}
trait Host {
    fn call(&mut self, proc: Value);
}
"#;
    assert_eq!(stored_value_lines(scheme), Vec::<usize>::new());

    let json = r#"
use serde_json::Value;

struct Response {
    body: Value,
}
"#;
    assert_eq!(stored_value_lines(json), Vec::<usize>::new());
}

/// An interpreter value stored in a struct or enum of `hume-scripting` is
/// reported with its file and line.
#[test]
fn an_interpreter_value_is_never_a_stored_field() {
    let workspace_root = workspace_root();
    let paths = crate_source_paths(&workspace_root, "hume-scripting", &[]);
    assert!(!paths.is_empty(), "the scan found no source files");

    for path in &paths {
        let src = std::fs::read_to_string(path).expect("readable source");
        for (index, line) in src.lines().enumerate() {
            if let Some((_, reason)) = line.split_once(OPT_OUT_MARKER) {
                assert!(
                    !reason.trim().is_empty(),
                    "{}:{}: an opt-out names why the value never outlives a run",
                    path.display(),
                    index + 1
                );
            }
        }
    }

    let violations = scan_type_bodies(&paths, &workspace_root, OPT_OUT_MARKER, stored_value_lines);

    assert!(
        violations.is_empty(),
        "\nAn interpreter value stored in a type: the collector cannot see it, so \
         the objects it reaches are freed by a later collection.\n\
         Store a `hume_scripting::Rooted` instead.\n\
         Opt out with `// scheme-value-transient: <reason>` only for a type whose \
         values never live across a run of the interpreter.\n\
         Violations:\n{}\n",
        violations
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
}
