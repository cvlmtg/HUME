use super::*;

#[test]
fn invisible_follows_the_general_category() {
    let cases = [
        ("Cc", '\u{0}', true),
        ("Cc", '\u{1F}', true),
        ("Cc", '\u{7F}', true),
        ("Cc", '\u{85}', true),
        ("Cc", '\u{9F}', true),
        ("Cf", '\u{AD}', true),
        ("Cf", '\u{200B}', true),
        ("Cf", '\u{202E}', true),
        ("Cf", '\u{FEFF}', true),
        ("Cf", '\u{E0001}', true),
        ("Zs", '\u{A0}', true),
        ("Zs", '\u{2000}', true),
        ("Zs", '\u{3000}', true),
        ("Zl", '\u{2028}', true),
        ("Zp", '\u{2029}', true),
        ("space", ' ', false),
        ("letter", 'a', false),
        ("Lo", '\u{4E2D}', false),
        ("Ll", '\u{E9}', false),
        ("Mn", '\u{301}', false),
        ("Ps", '\u{F3A}', false),
        ("Pi", '\u{AB}', false),
        ("Co", '\u{E000}', false),
        ("Cn", '\u{378}', false),
        ("Cn", '\u{10FFFF}', false),
    ];
    for (category, c, expected) in cases {
        assert_eq!(is_invisible(c), expected, "{category} {c:?}");
    }
}

#[test]
fn agrees_with_the_standard_library_properties() {
    for c in '\0'..=char::MAX {
        if c.is_control() || (c.is_whitespace() && c != ' ') {
            assert!(is_invisible(c), "{c:?} is a control or whitespace");
        }
        if c.is_alphanumeric() {
            assert!(!is_invisible(c), "{c:?} is alphanumeric");
        }
    }
}

#[test]
fn table_is_sorted_and_minimal() {
    for &(start, end) in INVISIBLE {
        assert!(!start.is_ascii(), "{start:?} is ASCII");
        assert!(start <= end, "{start:?} is past {end:?}");
    }
    for pair in INVISIBLE.windows(2) {
        let [(_, end), (start, _)] = pair else {
            unreachable!("windows of two");
        };
        assert!(
            u32::from(*end) + 1 < u32::from(*start),
            "{end:?} and {start:?} overlap or could be one range"
        );
    }
}
