use super::*;
use crate::testing::scalar_values;

#[test]
fn decimal_digits_are_general_category_nd() {
    assert!(DECIMAL_ZEROS.windows(2).all(|pair| pair[0] < pair[1]));
    for &zero in DECIMAL_ZEROS {
        for digit in 0..10 {
            let c = char::from_u32(zero as u32 + digit).expect("a run of ten is of characters");
            assert!(c.is_numeric(), "{c:?}");
            assert_eq!(decimal_digit(c), Some(digit), "{c:?}");
        }
    }
    let mut count = 0;
    for c in scalar_values() {
        let Some(digit) = decimal_digit(c) else {
            continue;
        };
        count += 1;
        assert!(c.is_numeric(), "{c:?}");
        assert!(digit < 10, "{c:?}");
        match char::from_u32(c as u32 - 1).and_then(decimal_digit) {
            Some(before) => assert_eq!(digit, (before + 1) % 10, "{c:?}"),
            None => assert_eq!(digit, 0, "{c:?}"),
        }
    }
    assert_eq!(count, 10 * (DECIMAL_ZEROS.len() + 1));
    for c in '0'..='9' {
        assert_eq!(decimal_digit(c), c.to_digit(10));
    }
}

#[test]
fn decimal_digits_have_the_known_values() {
    let cases = [
        ('3', Some(3)),
        ('\u{664}', Some(4)),
        ('\u{AE6}', Some(0)),
        ('\u{E50}', Some(0)),
        ('\u{1D7CE}', Some(0)),
        ('\u{1D7D8}', Some(0)),
        ('\u{1D7FF}', Some(9)),
        ('\u{EA6}', None),
        ('\u{B2}', None),
        ('\u{BD}', None),
        ('\u{2160}', None),
        ('a', None),
    ];
    for (c, expected) in cases {
        assert_eq!(decimal_digit(c), expected, "{c:?}");
    }
}
