use super::*;
use std::cell::Cell;

// `tmp.path().join(name)` below is guaranteed absent from disk: `tmp` is a
// freshly created, otherwise empty tempdir.

#[test]
fn literal_probe_is_skipped_without_a_suffix() {
    let calls = Cell::new(0);
    let result = split_path_position("foo.rs", |_| {
        calls.set(calls.get() + 1);
        false
    });
    assert_eq!(result, Ok(("foo.rs", None)));
    assert_eq!(
        calls.get(),
        0,
        "no :<digits> suffix means nothing to disambiguate, so literal_exists must not run"
    );
}

#[test]
fn line_only_suffix() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs:12");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap();
    assert_eq!(parsed.path, AbsolutePath::rooted(tmp.path().join("foo.rs")));
    assert_eq!(
        parsed.pos,
        Some(PathPosition {
            line: hume_rope::line::ContentLine::from_number(12).unwrap(),
            grapheme_col: GraphemeCol::from_number(1).unwrap()
        })
    );
}

#[test]
fn line_and_column_suffix() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs:12:24");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap();
    assert_eq!(parsed.path, AbsolutePath::rooted(tmp.path().join("foo.rs")));
    assert_eq!(
        parsed.pos,
        Some(PathPosition {
            line: hume_rope::line::ContentLine::from_number(12).unwrap(),
            grapheme_col: GraphemeCol::from_number(24).unwrap()
        })
    );
}

#[test]
fn trailing_colon_is_tolerated() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs:12:");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap();
    assert_eq!(parsed.path, AbsolutePath::rooted(tmp.path().join("foo.rs")));
    assert_eq!(
        parsed.pos,
        Some(PathPosition {
            line: hume_rope::line::ContentLine::from_number(12).unwrap(),
            grapheme_col: GraphemeCol::from_number(1).unwrap()
        })
    );
}

#[test]
fn no_suffix_is_a_plain_path() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap();
    assert_eq!(parsed.path, AbsolutePath::rooted(&arg));
    assert_eq!(parsed.pos, None);
}

#[test]
fn non_digit_suffix_is_a_literal_path() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs:abc");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap();
    assert_eq!(parsed.path, AbsolutePath::rooted(&arg));
    assert_eq!(parsed.pos, None);
}

#[test]
fn bare_colon_number_with_no_path_is_literal() {
    let tmp = tempfile::tempdir().unwrap();
    // Before the number there is only a folder, so the whole is a path.
    let arg = tmp.path().join(":12");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap();
    assert_eq!(parsed.path, AbsolutePath::rooted(&arg));
    assert_eq!(parsed.pos, None);
}

#[test]
fn relative_bare_colon_number_is_literal() {
    // Before the number there is nothing at all.
    let arg = PathBuf::from(":12");
    let parsed = parse_file_arg(&arg, &AbsolutePath::rooted(std::env::temp_dir())).unwrap();
    assert_eq!(
        parsed.path,
        AbsolutePath::rooted(std::env::temp_dir().join(&arg))
    );
    assert_eq!(parsed.pos, None);
}

#[test]
fn line_zero_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs:0");
    let err = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap_err();
    assert!(err.contains(LINE_NUMBERS_START_AT_1), "got: {err}");
    assert!(
        err.contains(&arg.display().to_string()),
        "error must name the offending argument, got: {err}"
    );
}

#[test]
fn column_zero_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let arg = tmp.path().join("foo.rs:12:0");
    let err = parse_file_arg(&arg, &AbsolutePath::rooted(tmp.path())).unwrap_err();
    // A valid line paired with a bad column must not blame the line: the
    // two 1-based contracts get distinct error text.
    assert!(err.contains(GRAPHEME_COL_NUMBERS_START_AT_1), "got: {err}");
    assert!(
        !err.contains(LINE_NUMBERS_START_AT_1),
        "line was valid, must not be blamed, got: {err}"
    );
    assert!(
        err.contains(&arg.display().to_string()),
        "error must name the offending argument, got: {err}"
    );
}

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
