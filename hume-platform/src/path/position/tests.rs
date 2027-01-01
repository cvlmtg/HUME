use super::*;

fn split(text: &str) -> Option<(&str, usize, Option<usize>)> {
    split_position(text).map(|at| (at.path, at.line, at.col))
}

#[test]
fn a_path_may_end_in_a_line_or_a_line_and_a_column() {
    for (text, expected) in [
        ("a.rs:12", ("a.rs", 12, None)),
        ("a.rs:12:5", ("a.rs", 12, Some(5))),
        ("a.rs:12:", ("a.rs", 12, None)),
        ("a.rs:12:5:", ("a.rs", 12, Some(5))),
        ("a.rs:1:2:3", ("a.rs:1", 2, Some(3))),
        ("a.rs:0", ("a.rs", 0, None)),
        ("src/a b:7", ("src/a b", 7, None)),
    ] {
        assert_eq!(split(text), Some(expected), "{text}");
    }
}

#[test]
fn text_with_no_path_or_no_number_has_no_position() {
    for text in [
        "a.rs",
        "a.rs:",
        "a.rs::",
        "a.rs:x",
        "a.rs:+1",
        ":12",
        "src/:12",
        "a.rs:99999999999999999999999",
        "",
    ] {
        assert_eq!(split(text), None, "{text}");
    }
}

#[cfg(windows)]
mod windows;
