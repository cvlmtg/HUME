use std::borrow::Cow;

use super::*;
use crate::testing::scalar_values;

fn full_upper(c: char) -> String {
    c.to_uppercase().collect()
}

fn full_lower(c: char) -> String {
    c.to_lowercase().collect()
}

#[test]
fn folds_with_case_folding_not_lowercase() {
    let cases = [
        ("ß", "ss"),
        ("ẞ", "ss"),
        ("ς", "σ"),
        ("Σ", "σ"),
        ("\u{212A}", "k"),
        ("ﬃ", "ffi"),
        ("\u{13A0}", "\u{13A0}"),
        ("\u{AB70}", "\u{13A0}"),
        ("ABC", "abc"),
        ("ΣΑΣ", "σασ"),
        ("Straße", "strasse"),
    ];
    for (text, expected) in cases {
        assert_eq!(fold_case(text), expected, "folding {text:?}");
    }
}

#[test]
fn borrows_text_that_folds_to_itself() {
    for text in ["", "abc", "set-car!", "x->y"] {
        assert!(
            matches!(fold_case(text), Cow::Borrowed(borrowed) if borrowed == text),
            "folding {text:?}"
        );
    }
    assert_eq!(fold_case("abcDEF"), "abcdef");
    assert_eq!(fold_case("abc\u{3A3}"), "abc\u{3C3}");
}

#[test]
fn table_is_sorted_and_minimal() {
    assert!(
        FOLD_EXCEPTIONS.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "keys must be strictly increasing"
    );
    for &(key, folded) in FOLD_EXCEPTIONS {
        assert!(!key.is_ascii(), "{key:?} is ASCII");
        let lowercase: String = key.to_lowercase().collect();
        assert_ne!(folded, lowercase, "{key:?} folds like its lowercase");
    }
}

#[test]
fn simple_fold_matches_unicode_for_every_scalar_value() {
    let mut changed = 0;
    for c in scalar_values() {
        let folded = simple_fold(c);
        let full = fold_case(&c.to_string()).into_owned();
        if full.chars().count() == 1 {
            assert_eq!(folded.to_string(), full, "folding {c:?}");
        } else if folded != c {
            changed += 1;
            assert_eq!(fold_case(&folded.to_string()), full, "folding {c:?}");
        }
    }
    assert_eq!(changed, 32);
}

#[test]
fn simple_fold_has_the_known_values() {
    let cases = [
        ('A', 'a'),
        ('a', 'a'),
        ('\u{39B}', '\u{3BB}'),
        ('\u{130}', '\u{130}'),
        ('\u{1E9E}', '\u{DF}'),
        ('\u{1FD3}', '\u{390}'),
        ('\u{FB05}', '\u{FB06}'),
        ('\u{13F8}', '\u{13F0}'),
        ('\u{3C2}', '\u{3C3}'),
        ('\u{DF}', '\u{DF}'),
    ];
    for (c, expected) in cases {
        assert_eq!(simple_fold(c), expected, "folding {c:?}");
    }
}

#[test]
fn simple_fold_exceptions_are_sorted_and_minimal() {
    assert!(
        SIMPLE_FOLD_EXCEPTIONS
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0),
        "keys must be strictly increasing"
    );
    for &(key, folded) in SIMPLE_FOLD_EXCEPTIONS {
        assert!(
            fold_case(&key.to_string()).chars().count() > 1,
            "{key:?} folds to one character"
        );
        assert_ne!(key, folded, "{key:?} folds to itself");
    }
}

#[test]
fn simple_case_mappings_match_unicode_for_every_scalar_value() {
    let (mut changed_up, mut changed_down) = (0, 0);
    for c in scalar_values() {
        let up = upcase(c);
        let down = downcase(c);
        let (full_up, full_down) = (full_upper(c), full_lower(c));
        if full_up.chars().count() == 1 {
            assert_eq!(up.to_string(), full_up, "upcase of {c:?}");
        } else if up != c {
            changed_up += 1;
            assert_eq!(full_upper(up), full_up, "upcase of {c:?}");
        }
        if full_down.chars().count() == 1 {
            assert_eq!(down.to_string(), full_down, "downcase of {c:?}");
        } else if down != c {
            changed_down += 1;
            assert_eq!((c, down), ('\u{130}', 'i'));
        }
    }
    assert_eq!((changed_up, changed_down), (27, 1));
}

#[test]
fn simple_case_mappings_have_the_known_values() {
    let cases = [
        ('a', 'A', 'a'),
        ('A', 'A', 'a'),
        ('\u{3BB}', '\u{39B}', '\u{3BB}'),
        ('\u{1F80}', '\u{1F88}', '\u{1F80}'),
        ('\u{1FB3}', '\u{1FBC}', '\u{1FB3}'),
        ('\u{DF}', '\u{DF}', '\u{DF}'),
        ('\u{130}', '\u{130}', 'i'),
        ('\u{1E9E}', '\u{1E9E}', '\u{DF}'),
        ('3', '3', '3'),
    ];
    for (c, up, down) in cases {
        assert_eq!(upcase(c), up, "upcase of {c:?}");
        assert_eq!(downcase(c), down, "downcase of {c:?}");
    }
}

#[test]
fn exception_tables_are_sorted_and_minimal() {
    for (name, table, full) in [
        (
            "UPCASE_EXCEPTIONS",
            UPCASE_EXCEPTIONS,
            full_upper as fn(char) -> String,
        ),
        ("DOWNCASE_EXCEPTIONS", DOWNCASE_EXCEPTIONS, full_lower),
    ] {
        assert!(
            table.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "{name}: keys must be strictly increasing"
        );
        for &(key, mapped) in table {
            assert!(
                full(key).chars().count() > 1,
                "{name}: {key:?} maps to one character"
            );
            assert_ne!(key, mapped, "{name}: {key:?} maps to itself");
        }
    }
}
