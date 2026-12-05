//! Every name `(srfi 1)`, `(srfi 111)`, `(srfi 132)` and `(srfi 152)` export is
//! the head of a call in the text of a test. The check reads text, so a call
//! that only an error case makes counts too.

use crate::testing::{SRFI_1_NAMES, SRFI_111_NAMES, SRFI_132_NAMES, SRFI_152_NAMES};

/// The Scheme-level tests of the four libraries and the two vendored chibi
/// files.
const CORPUS: [&str; 6] = [
    include_str!("boxes.rs"),
    include_str!("srfi_1.rs"),
    include_str!("srfi_132.rs"),
    include_str!("srfi_152.rs"),
    include_str!("../../../tests/srfi/1/test.sld"),
    include_str!("../../../tests/srfi/132/test.sld"),
];

/// Whether `source` holds a call of `name`: `(name` followed by a character no
/// identifier contains, so a call of `take-while` is not one of `take`. A line
/// that starts with `;` (Scheme) or `//` (Rust) is a comment, whose forms no
/// test runs.
fn calls(source: &str, name: &str) -> bool {
    let head = format!("({name}");
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with(';') && !line.starts_with("//"))
        .any(|line| {
            line.match_indices(&head).any(|(at, _)| {
                line[at + head.len()..].chars().next().is_none_or(|next| {
                    next.is_whitespace() || matches!(next, '(' | ')' | '"' | ';' | '\\')
                })
            })
        })
}

/// The names no source calls, in the order given.
fn uncalled<'a>(names: &[&'a str], sources: &[&str]) -> Vec<&'a str> {
    names
        .iter()
        .copied()
        .filter(|name| !sources.iter().any(|source| calls(source, name)))
        .collect()
}

#[test]
fn a_name_is_called_only_where_a_delimiter_follows_it() {
    let sources = ["(take-while odd? l) (fold-right cons '() l)"];
    assert_eq!(
        uncalled(&["take", "take-while", "fold", "fold-right"], &sources),
        ["take", "fold"]
    );
    assert!(uncalled(&["car"], &["(car\n"]).is_empty());
    assert_eq!(uncalled(&["car"], &["; (car x)\n  ;(car y)"]), ["car"]);
    assert!(uncalled(&["car"], &["(car)"]).is_empty());
    assert!(uncalled(&["car"], &["x (car"]).is_empty());
    assert_eq!(
        uncalled(&["car"], &["// (car x)\n    /// (car y)\n"]),
        ["car"]
    );
}

#[test]
fn every_exported_name_is_called_in_test_source() {
    let missing: Vec<(&str, Vec<&str>)> = [
        ("(srfi 1)", SRFI_1_NAMES),
        ("(srfi 111)", SRFI_111_NAMES),
        ("(srfi 132)", SRFI_132_NAMES),
        ("(srfi 152)", SRFI_152_NAMES),
    ]
    .into_iter()
    .map(|(library, names)| (library, uncalled(names, &CORPUS)))
    .filter(|(_, names)| !names.is_empty())
    .collect();
    assert!(missing.is_empty(), "names no test calls: {missing:?}");
}
