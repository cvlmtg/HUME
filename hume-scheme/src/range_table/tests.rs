use super::*;

const TABLE: RangeTable = RangeTable::new(&[('\u{A0}', '\u{A2}'), ('\u{100}', '\u{100}')]);

#[test]
fn contains_the_characters_of_its_ranges() {
    let cases = [
        ('\u{9F}', false),
        ('\u{A0}', true),
        ('\u{A1}', true),
        ('\u{A2}', true),
        ('\u{A3}', false),
        ('\u{FF}', false),
        ('\u{100}', true),
        ('\u{101}', false),
        ('a', false),
        (char::MAX, false),
    ];
    for (c, expected) in cases {
        assert_eq!(TABLE.contains(c), expected, "{c:?}");
    }
}

#[test]
#[should_panic(expected = "a range starts in ASCII")]
fn rejects_an_ascii_range() {
    RangeTable::new(&[('a', '\u{80}')]);
}

#[test]
#[should_panic(expected = "a range ends before it starts")]
fn rejects_a_reversed_range() {
    RangeTable::new(&[('\u{82}', '\u{81}')]);
}

#[test]
#[should_panic(expected = "a range overlaps or touches the one before it")]
fn rejects_overlapping_ranges() {
    RangeTable::new(&[('\u{80}', '\u{90}'), ('\u{90}', '\u{A0}')]);
}

#[test]
#[should_panic(expected = "a range overlaps or touches the one before it")]
fn rejects_touching_ranges() {
    RangeTable::new(&[('\u{80}', '\u{90}'), ('\u{91}', '\u{A0}')]);
}
