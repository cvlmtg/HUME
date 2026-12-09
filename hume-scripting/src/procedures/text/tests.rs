use super::*;

/// The `(start . end)` pairs `string_matches` answers for `pattern` on
/// `text`.
fn matches(text: &str, pattern: &str) -> Vec<(i64, i64)> {
    let regex = ScriptRegex::compile(pattern).expect("the pattern compiles");
    let ScriptValue::List(pairs) = string_matches(text, &regex) else {
        panic!("the matches are a list");
    };
    pairs
        .into_iter()
        .map(|pair| match pair {
            ScriptValue::Pair(start, end) => match (*start, *end) {
                (ScriptValue::Int(start), ScriptValue::Int(end)) => (start, end),
                other => panic!("expected two integers, got {other:?}"),
            },
            other => panic!("expected a pair, got {other:?}"),
        })
        .collect()
}

#[test]
fn every_match_in_order() {
    assert_eq!(matches("ab ab xab", "ab"), [(0, 2), (3, 5), (7, 9)]);
}

#[test]
fn no_match_is_an_empty_list() {
    assert_eq!(matches("abc", "z"), []);
}

#[test]
fn matches_never_overlap() {
    assert_eq!(matches("aaaa", "aa"), [(0, 2), (2, 4)]);
}

#[test]
fn offsets_count_chars_not_bytes() {
    assert_eq!(
        matches("\u{e9}#fff \u{1f600}#000", "#[0-9a-f]+"),
        [(1, 5), (7, 11)]
    );
}

#[test]
fn a_match_widens_to_whole_clusters() {
    assert_eq!(matches("ae\u{301}b", "\u{301}"), [(1, 3)]);
}

#[test]
fn a_match_ends_at_the_end_of_the_string() {
    assert_eq!(matches("a ", "\\s+"), [(1, 2)]);
    assert_eq!(matches("foo bar", "bar$"), [(4, 7)]);
    assert_eq!(matches("ab", "\\n"), []);
}

#[test]
fn offsets_count_the_line_breaks_the_string_holds() {
    assert_eq!(matches("a\r\nb", "b"), [(3, 4)]);
    assert_eq!(matches("a\rb", "\\r"), [(1, 2)]);
}

#[test]
fn zero_width_matches_are_skipped() {
    assert_eq!(matches("ab", "x*"), []);
}

#[test]
fn a_lowercase_pattern_ignores_case() {
    assert_eq!(matches("ABC abc", "abc"), [(0, 3), (4, 7)]);
    assert_eq!(matches("ABC Abc", "Abc"), [(4, 7)]);
}

#[test]
fn the_verbatim_flag_matches_literally() {
    assert_eq!(matches("axb a.b", "v/a.b"), [(4, 7)]);
}

#[test]
fn the_multi_flag_changes_nothing() {
    assert_eq!(matches("foo m/foo", "m/foo"), [(0, 3), (6, 9)]);
    assert_eq!(matches("a.b axb", "mv/a.b"), [(0, 3)]);
}

#[test]
fn an_invalid_or_empty_pattern_is_refused_naming_it() {
    for pattern in ["(", "", "v/"] {
        let refused = ScriptRegex::compile(pattern)
            .err()
            .expect("the pattern is refused");
        assert_eq!(
            refused,
            format!("{pattern:?} is not a valid search pattern")
        );
    }
}

#[test]
fn two_regexes_of_one_pattern_are_equal() {
    let compile = |pattern| ScriptRegex::compile(pattern).expect("the pattern compiles");
    assert!(compile("a+") == compile("a+"));
    assert!(compile("a+") != compile("b"));
}
