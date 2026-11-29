use crate::heap::Census;
use crate::interpreter::Interpreter;
use crate::testing::{
    as_bytevector, assert_bound, assert_raises, assert_values, call_growth, eval, eval_error,
    new_objects, string_text,
};

/// Each procedure with the fewest and the most arguments it accepts.
const ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("bytevector?", 1, Some(1)),
    ("make-bytevector", 1, Some(2)),
    ("bytevector", 0, None),
    ("bytevector-length", 1, Some(1)),
    ("bytevector-u8-ref", 2, Some(2)),
    ("bytevector-u8-set!", 3, Some(3)),
    ("bytevector-copy", 1, Some(3)),
    ("bytevector-copy!", 3, Some(5)),
    ("bytevector-append", 0, None),
    ("utf8->string", 1, Some(3)),
    ("string->utf8", 1, Some(3)),
];

#[test]
fn bytevector_procedures_are_bound() {
    let names: Vec<&str> = ARITIES.iter().map(|&(name, ..)| name).collect();
    assert_eq!(names.len(), 11);
    assert_bound(&names);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for &(name, min, max) in ARITIES {
            let too_few = min.checked_sub(1);
            let too_many = max.map(|max| max + 1);
            for count in too_few.into_iter().chain(too_many) {
                let source = format!("({name}{})", " #u8(1)".repeat(count));
                let error = eval_error(&mut interpreter, &source);
                assert_eq!(error.message(), "wrong number of arguments", "{source}");
            }
        }
    }
}

#[test]
fn bytevector_procedures_follow_section_6_9() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(bytevector? #u8())", "#t"),
            ("(bytevector? #u8(0 1 2))", "#t"),
            ("(bytevector? #(0 1 2))", "#f"),
            ("(bytevector? '())", "#f"),
            ("(bytevector? (make-bytevector 0))", "#t"),
            ("(make-bytevector 3)", "#u8(0 0 0)"),
            ("(make-bytevector 2 12)", "#u8(12 12)"),
            ("(make-bytevector 0 12)", "#u8()"),
            ("(bytevector-length (make-bytevector 1024 255))", "1024"),
            ("(bytevector 0 1 255)", "#u8(0 1 255)"),
            ("(bytevector)", "#u8()"),
            ("(bytevector-length (bytevector 0 1 2))", "3"),
            ("(bytevector-u8-ref (bytevector 0 1 2) 2)", "2"),
            ("(bytevector-u8-ref #u8(255) 0)", "255"),
            (
                "(let ((bv (bytevector 0 1 2))) (bytevector-u8-set! bv 1 255) bv)",
                "#u8(0 255 2)",
            ),
            ("(bytevector-copy #u8())", "#u8()"),
            ("(bytevector-copy #u8(0 1 2))", "#u8(0 1 2)"),
            ("(bytevector-copy #u8(0 1 2) 1)", "#u8(1 2)"),
            ("(bytevector-copy #u8(0 1 2) 1 2)", "#u8(1)"),
            (
                "(let ((b (bytevector 1))) (eq? b (bytevector-copy b)))",
                "#f",
            ),
            (
                "(let ((bv (bytevector 1 2 3 4 5))) \
                   (bytevector-copy! bv 1 #u8(6 7 8 9 10) 0 2) bv)",
                "#u8(1 6 7 4 5)",
            ),
            (
                "(let ((bv (bytevector 1 2 3 4 5))) \
                   (bytevector-copy! bv 0 #u8(6 7 8 9 10)) bv)",
                "#u8(6 7 8 9 10)",
            ),
            (
                "(let ((bv (bytevector 1 2 3 4 5))) \
                   (bytevector-copy! bv 0 #u8(6 7 8 9 10) 2) bv)",
                "#u8(8 9 10 4 5)",
            ),
            (
                "(let ((bv (bytevector 1 2 3 4 5))) \
                   (bytevector-copy! bv 2 #u8(6 7 8 9 10) 0 3) bv)",
                "#u8(1 2 6 7 8)",
            ),
            (
                "(let ((bv (bytevector 1 2 3 4 5))) \
                   (bytevector-copy! bv 2 #u8(6 7 8 9 10) 2 3) bv)",
                "#u8(1 2 8 4 5)",
            ),
            ("(bytevector-append)", "#u8()"),
            ("(bytevector-append #u8())", "#u8()"),
            ("(bytevector-append #u8() #u8(0 1 2))", "#u8(0 1 2)"),
            ("(bytevector-append #u8(0 1 2) #u8())", "#u8(0 1 2)"),
            ("(bytevector-append #u8(0 1 2) #u8(3 4))", "#u8(0 1 2 3 4)"),
            (
                "(bytevector-append #u8(0 1 2) #u8(3 4) #u8(5))",
                "#u8(0 1 2 3 4 5)",
            ),
            (
                "(let ((b (bytevector 1))) (eq? b (bytevector-append b)))",
                "#f",
            ),
            ("(utf8->string #u8(#x41 #x42 #x43))", "\"ABC\""),
            ("(utf8->string #u8(0 #x41 #x42 #x43) 1)", "\"ABC\""),
            ("(utf8->string #u8(0 #x41 #x42 #x43 0) 1 4)", "\"ABC\""),
            ("(utf8->string #u8())", "\"\""),
            ("(string->utf8 \"ABC\")", "#u8(65 66 67)"),
            ("(string->utf8 \"ABC\" 1)", "#u8(66 67)"),
            ("(string->utf8 \"ABC\" 1 2)", "#u8(66)"),
            ("(string->utf8 \"\")", "#u8()"),
            ("(string->utf8 \"λ\")", "#u8(206 187)"),
        ],
    );
}

#[test]
fn bytevector_arguments_are_narrowed_in_order() {
    const NOT_AN_INDEX: &str = "not an exact non-negative integer";
    const OUT_OF_RANGE: &str = "index out of range";
    let mut interpreter = Interpreter::new();
    for source in [
        "(bytevector-length 'x)",
        "(bytevector-u8-ref 'x 0)",
        "(bytevector-u8-set! 'x 0 0)",
        "(bytevector-copy 'x)",
        "(bytevector-copy! 'x 0 #u8(1))",
        "(bytevector-copy! (bytevector 1) 0 'x)",
        "(bytevector-append #u8(1) 'x)",
        "(utf8->string 'x)",
    ] {
        assert_raises(&mut interpreter, source, "not a bytevector", &["x"]);
    }
    assert_raises(
        &mut interpreter,
        "(string->utf8 'x)",
        "not a string",
        &["x"],
    );
    for (source, value) in [
        ("(bytevector 1 256)", "256"),
        ("(bytevector -1)", "-1"),
        ("(bytevector 1.0)", "1.0"),
        ("(bytevector #\\a)", "#\\a"),
        ("(make-bytevector 2 256)", "256"),
        ("(make-bytevector 2 -1)", "-1"),
        ("(make-bytevector 2 1.0)", "1.0"),
        ("(make-bytevector 2 #\\a)", "#\\a"),
        ("(bytevector-u8-set! (bytevector 1 2) 0 256)", "256"),
        ("(bytevector-u8-set! (bytevector 1 2) 0 -1)", "-1"),
        ("(bytevector-u8-set! (bytevector 1 2) 0 1.0)", "1.0"),
        ("(bytevector-u8-set! (bytevector 1 2) 0 #\\a)", "#\\a"),
    ] {
        assert_raises(&mut interpreter, source, "not a byte", &[value]);
    }
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "(bytevector-u8-ref (bytevector 1 2 3) 3)",
            OUT_OF_RANGE,
            &["3", "#u8(1 2 3)"],
        ),
        (
            "(bytevector-u8-ref (bytevector 1 2 3) -1)",
            NOT_AN_INDEX,
            &["-1"],
        ),
        (
            "(bytevector-u8-ref (bytevector 1 2 3) 1.5)",
            NOT_AN_INDEX,
            &["1.5"],
        ),
        (
            "(bytevector-u8-set! (bytevector 1 2 3) 3 0)",
            OUT_OF_RANGE,
            &["3", "#u8(1 2 3)"],
        ),
        (
            "(bytevector-u8-set! (bytevector 1 2 3) 3 256)",
            OUT_OF_RANGE,
            &["3", "#u8(1 2 3)"],
        ),
        (
            "(bytevector-copy (bytevector 1 2 3) 2 1)",
            OUT_OF_RANGE,
            &["2", "#u8(1 2 3)"],
        ),
        (
            "(bytevector-copy (bytevector 1 2 3) 0 9)",
            OUT_OF_RANGE,
            &["9", "#u8(1 2 3)"],
        ),
        (
            "(vector-copy (vector 1 2 3) 2 1)",
            OUT_OF_RANGE,
            &["2", "#(1 2 3)"],
        ),
        (
            "(vector-copy (vector 1 2 3) 0 9)",
            OUT_OF_RANGE,
            &["9", "#(1 2 3)"],
        ),
        (
            "(string-copy (string #\\a #\\b #\\c) 2 1)",
            OUT_OF_RANGE,
            &["2", "\"abc\""],
        ),
        (
            "(string-copy (string #\\a #\\b #\\c) 0 9)",
            OUT_OF_RANGE,
            &["9", "\"abc\""],
        ),
        (
            "(bytevector-copy (bytevector 1 2 3) 'a 9)",
            NOT_AN_INDEX,
            &["a"],
        ),
        (
            "(bytevector-copy (bytevector 1 2 3) 9 'b)",
            NOT_AN_INDEX,
            &["b"],
        ),
        (
            "(bytevector-copy! (bytevector 1 2 3) 4 'x)",
            OUT_OF_RANGE,
            &["4", "#u8(1 2 3)"],
        ),
        (
            "(bytevector-copy! (bytevector 1 2 3) 2 (bytevector 1 2) 0 9)",
            OUT_OF_RANGE,
            &["9", "#u8(1 2)"],
        ),
        (
            "(bytevector-copy! (bytevector 1 2 3) 2 (bytevector 1 2))",
            OUT_OF_RANGE,
            &["2", "#u8(1 2 3)"],
        ),
        ("(make-bytevector 'x 300)", NOT_AN_INDEX, &["x"]),
        ("(make-bytevector -1)", NOT_AN_INDEX, &["-1"]),
        (
            "(make-bytevector (expt 2 62))",
            "out of memory",
            &["4611686018427387904"],
        ),
        (
            "(utf8->string #u8(65 66) 1 0)",
            OUT_OF_RANGE,
            &["1", "#u8(65 66)"],
        ),
        ("(string->utf8 \"ab\" 0 3)", OUT_OF_RANGE, &["3", "\"ab\""]),
    ];
    for &(source, message, irritants) in cases {
        assert_raises(&mut interpreter, source, message, irritants);
    }
    assert_values(
        &mut interpreter,
        &[(
            "(let ((t (bytevector 1 2 3))) (bytevector-copy! t 3 (bytevector)) t)",
            "#u8(1 2 3)",
        )],
    );
}

#[test]
fn utf8_conversions_follow_their_ranges() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(utf8->string #u8(0 #xCE #xBB 0) 1 3)", "\"λ\""),
            ("(utf8->string #u8(#xF0 #x9D #x84 #x9E))", "\"𝄞\""),
        ],
    );
    let bytevector = eval(&mut interpreter, "(string->utf8 \"aλ𝄞\" 1)");
    let expected = "λ𝄞".as_bytes();
    assert_eq!(
        interpreter.heap().bytevector(as_bytevector(bytevector)),
        expected
    );
    assert_eq!(expected, [0xCE, 0xBB, 0xF0, 0x9D, 0x84, 0x9E]);
    for (source, bytes) in [
        ("(utf8->string #u8(#xCE #xBB) 0 1)", "#u8(#xCE #xBB)"),
        ("(utf8->string #u8(#xFF))", "#u8(#xFF)"),
        ("(utf8->string #u8(#xC0 #x80))", "#u8(#xC0 #x80)"),
        ("(utf8->string #u8(#xED #xA0 #x80))", "#u8(#xED #xA0 #x80)"),
    ] {
        assert_raises(&mut interpreter, source, "invalid UTF-8", &[bytes]);
    }
    assert_raises(
        &mut interpreter,
        "(utf8->string #u8(65 #xCE #xBB 66) 2 4)",
        "invalid UTF-8",
        &["#u8(65 #xCE #xBB 66)"],
    );
}

#[test]
fn bytevector_mutators_refuse_constants() {
    let mut interpreter = Interpreter::new();
    for constant in ["'#u8(1 2 3)", "#u8(1 2 3)"] {
        eval(&mut interpreter, &format!("(define c {constant})"));
        for source in [
            "(bytevector-u8-set! c 0 9)",
            "(bytevector-copy! c 0 #u8(9))",
            "(bytevector-copy! c 0 #u8())",
            "(bytevector-copy! c 0 c 1 3)",
            "(bytevector-copy! c 3 #u8(1 2) 1 1)",
        ] {
            assert_raises(
                &mut interpreter,
                source,
                "immutable object",
                &["#u8(1 2 3)"],
            );
            assert_values(&mut interpreter, &[("c", "#u8(1 2 3)")]);
        }
        for (source, index) in [
            ("(bytevector-u8-set! c 3 0)", "3"),
            ("(bytevector-copy! c 4 #u8())", "4"),
        ] {
            assert_raises(
                &mut interpreter,
                source,
                "index out of range",
                &[index, "#u8(1 2 3)"],
            );
        }
    }
}

#[test]
fn bytevector_copy_within_one_bytevector_copies_through_a_temporary() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((bv (bytevector 1 2 3 4 5))) (bytevector-copy! bv 1 bv 0 2) bv)",
                "#u8(1 1 2 4 5)",
            ),
            (
                "(let ((bv (bytevector 1 2 3 4 5))) (bytevector-copy! bv 3 bv 0 2) bv)",
                "#u8(1 2 3 1 2)",
            ),
        ],
    );
    let counting = "(define bv (make-bytevector 1000)) \
                    (do ((i 0 (+ i 1))) ((= i 1000)) (bytevector-u8-set! bv i (modulo i 256)))";
    let counted: Vec<u8> = (0..1000).map(|i: usize| (i % 256) as u8).collect();
    let mut shifted_up = counted.clone();
    shifted_up.copy_within(0..999, 1);
    let mut shifted_down = counted;
    shifted_down.copy_within(1..1000, 0);
    for (copy, expected) in [
        ("(bytevector-copy! bv 1 bv 0 999)", shifted_up),
        ("(bytevector-copy! bv 0 bv 1 1000)", shifted_down),
    ] {
        eval(&mut interpreter, counting);
        eval(&mut interpreter, copy);
        let bytevector = as_bytevector(eval(&mut interpreter, "bv"));
        assert_eq!(
            interpreter.heap().bytevector(bytevector),
            expected,
            "{copy}"
        );
    }
}

#[test]
fn bytevector_procedures_allocate_what_they_return() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define b (bytevector 1 2 3 4 5 6 7)) (define c (bytevector 8 9)) \
         (define s \"aλ𝔸\") (define u (string->utf8 s))",
    );
    let one_bytevector = Census {
        bytevectors: new_objects(1),
        ..Census::default()
    };
    let one_string = Census {
        strings: new_objects(1),
        ..Census::default()
    };
    let none = Census::default();
    for (call, expected) in [
        ("(bytevector-copy! b 0 c)", &none),
        ("(bytevector-copy! b 1 b 0 3)", &none),
        ("(bytevector-u8-set! b 0 9)", &none),
        ("(make-bytevector 3)", &one_bytevector),
        ("(make-bytevector 3 7)", &one_bytevector),
        ("(bytevector 1 2)", &one_bytevector),
        ("(bytevector-copy b 1 4)", &one_bytevector),
        ("(bytevector-append b c b)", &one_bytevector),
        ("(string->utf8 s)", &one_bytevector),
        ("(utf8->string u)", &one_string),
    ] {
        let thunk = eval(&mut interpreter, &format!("(lambda () {call})"));
        let widen_before = interpreter.heap().stats.widen_steps.get();
        let (_, growth) = call_growth(&mut interpreter, thunk, &[]);
        assert_eq!(&growth, expected, "{call}");
        assert_eq!(
            interpreter.heap().stats.widen_steps.get(),
            widen_before,
            "{call}"
        );
    }
    let text = eval(&mut interpreter, "(utf8->string u)");
    assert_eq!(string_text(&interpreter, text), "aλ𝔸");
}
