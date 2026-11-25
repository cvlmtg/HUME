use super::*;
use crate::testing::assert_raises;

const NOT_AN_INDEX: &str = "not an exact non-negative integer";
const OUT_OF_RANGE: &str = "index out of range";

/// Each procedure that takes an optional `start` and `end`, as a call with
/// `{range}` where those go, and the `write` text of the three-element object
/// the range indexes. The ones marked `false` take no `start` alone.
const RANGED: &[(&str, &str, bool)] = &[
    (
        "(substring (string #\\a #\\b #\\c) {range})",
        "\"abc\"",
        false,
    ),
    ("(string-copy \"abc\" {range})", "\"abc\"", true),
    ("(string->list \"abc\" {range})", "\"abc\"", true),
    ("(string->vector \"abc\" {range})", "\"abc\"", true),
    ("(string->utf8 \"abc\" {range})", "\"abc\"", true),
    (
        "(string-fill! (string #\\a #\\b #\\c) #\\z {range})",
        "\"abc\"",
        true,
    ),
    (
        "(string-copy! (make-string 5) 0 \"abc\" {range})",
        "\"abc\"",
        true,
    ),
    (
        "(write-string \"abc\" (open-output-string) {range})",
        "\"abc\"",
        true,
    ),
    ("(vector-copy (vector 1 2 3) {range})", "#(1 2 3)", true),
    ("(vector->list (vector 1 2 3) {range})", "#(1 2 3)", true),
    ("(vector-fill! (vector 1 2 3) 0 {range})", "#(1 2 3)", true),
    (
        "(vector-copy! (make-vector 5) 0 (vector 1 2 3) {range})",
        "#(1 2 3)",
        true,
    ),
    (
        "(vector->string (vector #\\a #\\b #\\c) {range})",
        "#(#\\a #\\b #\\c)",
        true,
    ),
    (
        "(bytevector-copy (bytevector 1 2 3) {range})",
        "#u8(1 2 3)",
        true,
    ),
    (
        "(bytevector-copy! (make-bytevector 5) 0 (bytevector 1 2 3) {range})",
        "#u8(1 2 3)",
        true,
    ),
    (
        "(utf8->string (bytevector 65 66 67) {range})",
        "#u8(65 66 67)",
        true,
    ),
    (
        "(write-bytevector (bytevector 1 2 3) (open-output-bytevector) {range})",
        "#u8(1 2 3)",
        true,
    ),
    (
        "(read-bytevector! (make-bytevector 3 0) (open-input-bytevector #u8(9 9 9)) {range})",
        "#u8(0 0 0)",
        true,
    ),
];

#[test]
fn every_ranged_procedure_rejects_a_bad_range() {
    let mut interpreter = Interpreter::new();
    for &(call, object, takes_start_alone) in RANGED {
        let mut ranges = vec![
            ("0 4", OUT_OF_RANGE, vec!["4", object]),
            ("2 1", OUT_OF_RANGE, vec!["2", object]),
            ("-1 2", NOT_AN_INDEX, vec!["-1"]),
            ("0 -1", NOT_AN_INDEX, vec!["-1"]),
            ("1.0 2", NOT_AN_INDEX, vec!["1.0"]),
            ("0 'a", NOT_AN_INDEX, vec!["a"]),
        ];
        if takes_start_alone {
            ranges.push(("4", OUT_OF_RANGE, vec!["4", object]));
            ranges.push(("'a", NOT_AN_INDEX, vec!["a"]));
        }
        for (range, message, irritants) in ranges {
            let source = call.replace("{range}", range);
            assert_raises(&mut interpreter, &source, message, &irritants);
        }
    }
    assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);
}

#[test]
fn copies_and_counted_reads_reject_a_bad_position() {
    let mut interpreter = Interpreter::new();
    for at in ["-1", "1.0", "'a"] {
        let irritant = at.trim_start_matches('\'');
        for call in [
            "(string-copy! (make-string 3) {at} \"a\")",
            "(vector-copy! (make-vector 3) {at} (vector 1))",
            "(bytevector-copy! (make-bytevector 3) {at} (bytevector 1))",
            "(read-string {at} (open-input-string \"abc\"))",
            "(read-bytevector {at} (open-input-bytevector #u8(1 2 3)))",
        ] {
            let source = call.replace("{at}", at);
            assert_raises(&mut interpreter, &source, NOT_AN_INDEX, &[irritant]);
        }
    }
    assert_values(&mut interpreter, &[("(+ 1 2)", "3")]);
}
