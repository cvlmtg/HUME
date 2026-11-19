use std::borrow::Cow;

use super::*;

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
fn table_matches_the_toolchain_unicode_version() {
    assert_eq!(char::UNICODE_VERSION, (18, 0, 0));
}
