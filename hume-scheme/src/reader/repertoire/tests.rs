use super::*;

#[test]
fn roles_follow_the_general_category() {
    let cases = [
        ("Lu", '\u{C9}', Some(Role::Initial)),
        ("Ll", '\u{3BB}', Some(Role::Initial)),
        ("Lt", '\u{1C5}', Some(Role::Initial)),
        ("Lm", '\u{2B0}', Some(Role::Initial)),
        ("Lo", '\u{4E2D}', Some(Role::Initial)),
        ("Mn", '\u{301}', Some(Role::Initial)),
        ("Nl", '\u{2160}', Some(Role::Initial)),
        ("No", '\u{BD}', Some(Role::Initial)),
        ("Pd", '\u{2010}', Some(Role::Initial)),
        ("Pc", '\u{203F}', Some(Role::Initial)),
        ("Po", '\u{B7}', Some(Role::Initial)),
        ("Sc", '\u{20AC}', Some(Role::Initial)),
        ("Sm", '\u{2212}', Some(Role::Initial)),
        ("Sk", '\u{2C2}', Some(Role::Initial)),
        ("So", '\u{2603}', Some(Role::Initial)),
        ("Co", '\u{E000}', Some(Role::Initial)),
        ("Co", '\u{10FFFD}', Some(Role::Initial)),
        ("ZWNJ", '\u{200C}', Some(Role::Initial)),
        ("ZWJ", '\u{200D}', Some(Role::Initial)),
        ("Nd", '\u{664}', Some(Role::Subsequent)),
        ("Mc", '\u{903}', Some(Role::Subsequent)),
        ("Me", '\u{20DD}', Some(Role::Subsequent)),
        ("Cc", '\u{85}', None),
        ("Cf", '\u{AD}', None),
        ("Cf", '\u{200B}', None),
        ("Cf", '\u{FEFF}', None),
        ("Zs", '\u{A0}', None),
        ("Zs", '\u{3000}', None),
        ("Zl", '\u{2028}', None),
        ("Zp", '\u{2029}', None),
        ("Ps", '\u{F3A}', None),
        ("Pe", '\u{300D}', None),
        ("Pi", '\u{AB}', None),
        ("Pf", '\u{BB}', None),
        ("Cn", '\u{378}', None),
        ("Cn", '\u{10FFFF}', None),
    ];
    for (category, c, expected) in cases {
        assert_eq!(role(c), expected, "{category} {c:?}");
    }
}

#[test]
fn agrees_with_the_standard_library_properties() {
    for c in '\u{80}'..=char::MAX {
        if c.is_alphabetic() || c.is_numeric() {
            assert!(role(c).is_some(), "{c:?} is alphabetic or numeric");
        }
        if c.is_whitespace() || c.is_control() {
            assert_eq!(role(c), None, "{c:?} is whitespace or a control");
        }
    }
}

#[test]
fn table_is_sorted_and_minimal() {
    for &(start, end, _) in EXTENDED {
        assert!(!start.is_ascii(), "{start:?} is ASCII");
        assert!(start <= end, "{start:?} is past {end:?}");
    }
    for pair in EXTENDED.windows(2) {
        let [(_, end, role), (start, _, next_role)] = pair else {
            unreachable!("windows of two");
        };
        assert!(end < start, "{end:?} overlaps {start:?}");
        assert!(
            role != next_role || u32::from(*end) + 1 != u32::from(*start),
            "{end:?} and {start:?} could be one range"
        );
    }
}
