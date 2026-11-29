use crate::heap::Census;
use crate::interpreter::Interpreter;
use crate::testing::{
    as_fixnum, as_vector, assert_bound, assert_raises, assert_values, call_growth, eval,
    eval_error, new_objects, string_text,
};
use crate::value::Value;

/// Each procedure with the fewest and the most arguments it accepts.
const ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("vector?", 1, Some(1)),
    ("make-vector", 1, Some(2)),
    ("vector", 0, None),
    ("vector-length", 1, Some(1)),
    ("vector-ref", 2, Some(2)),
    ("vector-set!", 3, Some(3)),
    ("vector->list", 1, Some(3)),
    ("list->vector", 1, Some(1)),
    ("vector->string", 1, Some(3)),
    ("string->vector", 1, Some(3)),
    ("vector-copy", 1, Some(3)),
    ("vector-copy!", 3, Some(5)),
    ("vector-append", 0, None),
    ("vector-fill!", 2, Some(4)),
];

#[test]
fn vector_procedures_are_bound() {
    let names: Vec<&str> = ARITIES.iter().map(|&(name, ..)| name).collect();
    assert_eq!(names.len(), 14);
    assert_bound(&names);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for &(name, min, max) in ARITIES {
            let too_few = min.checked_sub(1);
            let too_many = max.map(|max| max + 1);
            for count in too_few.into_iter().chain(too_many) {
                let source = format!("({name}{})", " #(1)".repeat(count));
                let error = eval_error(&mut interpreter, &source);
                assert_eq!(error.message(), "wrong number of arguments", "{source}");
            }
        }
    }
}

#[test]
fn vector_procedures_follow_section_6_8() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(vector? #())", "#t"),
            ("(vector? #(1 2 3))", "#t"),
            ("(vector? '#(1 2 3))", "#t"),
            ("(vector? '(1 2 3))", "#f"),
            ("(vector? \"abc\")", "#f"),
            ("(vector-length (make-vector 0))", "0"),
            ("(vector-length (make-vector 1000))", "1000"),
            ("(make-vector 2 'a)", "#(a a)"),
            ("(make-vector 0 'a)", "#()"),
            ("'#(0 (2 2 2 2) \"Anna\")", "#(0 (2 2 2 2) \"Anna\")"),
            ("(vector 'a 'b 'c)", "#(a b c)"),
            ("(vector)", "#()"),
            ("(vector-length #(a b c))", "3"),
            ("(vector-ref '#(1 1 2 3 5 8 13 21) 5)", "8"),
            (
                "(vector-ref '#(1 1 2 3 5 8 13 21) (exact (round (* 2 (acos -1)))))",
                "13",
            ),
            (
                "(let ((vec (vector 0 '(2 2 2 2) \"Anna\"))) \
                   (vector-set! vec 1 '(\"Sue\" \"Sue\")) vec)",
                "#(0 (\"Sue\" \"Sue\") \"Anna\")",
            ),
            ("(vector->list '#(dah dah didah))", "(dah dah didah)"),
            ("(vector->list '#(dah dah didah) 1)", "(dah didah)"),
            ("(vector->list '#(dah dah didah) 1 2)", "(dah)"),
            ("(vector->list '#(dah dah didah) 3)", "()"),
            ("(list->vector '(dididit dah))", "#(dididit dah)"),
            ("(list->vector '())", "#()"),
            ("(string->vector \"\")", "#()"),
            ("(string->vector \"ABC\")", "#(#\\A #\\B #\\C)"),
            ("(string->vector \"ABC\" 1)", "#(#\\B #\\C)"),
            ("(string->vector \"ABC\" 1 2)", "#(#\\B)"),
            ("(string->vector \"aλ€𝔸\" 1)", "#(#\\λ #\\x20AC #\\x1D538)"),
            ("(vector->string #())", "\"\""),
            ("(vector->string #(#\\1 #\\2 #\\3))", "\"123\""),
            ("(vector->string #(#\\1 #\\2 #\\3) 1)", "\"23\""),
            ("(vector->string #(#\\1 #\\2 #\\3) 1 2)", "\"2\""),
            ("(vector->string #(#\\a #\\λ #\\x1D538))", "\"aλ𝔸\""),
            ("(vector-copy #())", "#()"),
            ("(vector-copy #(a b c))", "#(a b c)"),
            ("(vector-copy #(a b c) 1)", "#(b c)"),
            ("(vector-copy #(a b c) 1 2)", "#(b)"),
            (
                "(let* ((a #(1 8 2 8)) (b (vector-copy a))) (vector-set! b 0 3) b)",
                "#(3 8 2 8)",
            ),
            ("(vector-copy (vector 3 8 2 8) 1 3)", "#(8 2)"),
            ("(let ((v (vector 1 2))) (eq? v (vector-copy v)))", "#f"),
            (
                "(let ((a (vector 1 2 3 4 5)) (b (vector 10 20 30 40 50))) \
                   (vector-copy! b 1 a 0 2) b)",
                "#(10 1 2 40 50)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 1 #(a b c d e) 0 2) vec)",
                "#(1 a b 4 5)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 0 #(a b c d e)) vec)",
                "#(a b c d e)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 0 #(a b c d e) 2) vec)",
                "#(c d e 4 5)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 2 #(a b c d e) 0 3) vec)",
                "#(1 2 a b c)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 2 #(a b c d e) 2 3) vec)",
                "#(1 2 c 4 5)",
            ),
            ("(vector-append)", "#()"),
            ("(vector-append #())", "#()"),
            ("(vector-append #() #())", "#()"),
            ("(vector-append #() #(a b c))", "#(a b c)"),
            ("(vector-append #(a b c) #())", "#(a b c)"),
            ("(vector-append #(a b c) #(d e f))", "#(a b c d e f)"),
            ("(vector-append #(a b c) #(d e) #(f))", "#(a b c d e f)"),
            ("(let ((v (vector 1 2))) (eq? v (vector-append v)))", "#f"),
            (
                "(let ((a (vector 1 2 3 4 5))) (vector-fill! a 'smash 2 4) a)",
                "#(1 2 smash smash 5)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-fill! vec 'x) vec)",
                "#(x x x x x)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-fill! vec 'x 2) vec)",
                "#(1 2 x x x)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-fill! vec 'x 2 3) vec)",
                "#(1 2 x 4 5)",
            ),
        ],
    );
}

#[test]
fn make_vector_without_fill_holds_unspecified() {
    let mut interpreter = Interpreter::new();
    let vector = as_vector(eval(&mut interpreter, "(make-vector 3)"));
    let elements = interpreter.heap().vector(vector);
    assert_eq!(elements.len(), 3);
    assert!(
        elements
            .iter()
            .all(|element| matches!(element, Value::Unspecified)),
        "{elements:?}"
    );
}

#[test]
fn vector_arguments_are_narrowed_in_order() {
    const NOT_A_VECTOR: &str = "not a vector";
    const NOT_AN_INDEX: &str = "not an exact non-negative integer";
    const OUT_OF_RANGE: &str = "index out of range";
    let mut interpreter = Interpreter::new();
    for source in [
        "(vector-length 'x)",
        "(vector-ref 'x 0)",
        "(vector-set! 'x 0 0)",
        "(vector->list 'x)",
        "(vector->string 'x)",
        "(vector-copy 'x)",
        "(vector-copy! 'x 0 #(1))",
        "(vector-copy! (vector 1) 0 'x)",
        "(vector-append #(1) 'x)",
        "(vector-fill! 'x 0)",
    ] {
        assert_raises(&mut interpreter, source, NOT_A_VECTOR, &["x"]);
    }
    assert_raises(
        &mut interpreter,
        "(string->vector 'x)",
        "not a string",
        &["x"],
    );
    assert_raises(
        &mut interpreter,
        "(make-vector 'x 'y)",
        NOT_AN_INDEX,
        &["x"],
    );
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "(vector-ref (vector 1 2 3) 3)",
            OUT_OF_RANGE,
            &["3", "#(1 2 3)"],
        ),
        ("(vector-ref (vector 1 2 3) -1)", NOT_AN_INDEX, &["-1"]),
        ("(vector-ref (vector 1 2 3) 1.5)", NOT_AN_INDEX, &["1.5"]),
        (
            "(vector-set! (vector 1 2 3) 3 0)",
            OUT_OF_RANGE,
            &["3", "#(1 2 3)"],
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
        ("(vector-copy (vector 1 2 3) 'a 9)", NOT_AN_INDEX, &["a"]),
        ("(vector-copy (vector 1 2 3) 9 'b)", NOT_AN_INDEX, &["b"]),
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
            "(vector-fill! (vector 1 2 3) 0 4)",
            OUT_OF_RANGE,
            &["4", "#(1 2 3)"],
        ),
        (
            "(vector->list (vector 1 2 3) 3 2)",
            OUT_OF_RANGE,
            &["3", "#(1 2 3)"],
        ),
        (
            "(vector-copy! (vector 1 2 3) 4 'x)",
            OUT_OF_RANGE,
            &["4", "#(1 2 3)"],
        ),
        (
            "(string-copy! (string #\\a #\\b #\\c) 4 'x)",
            OUT_OF_RANGE,
            &["4", "\"abc\""],
        ),
        (
            "(vector-copy! (vector 1 2 3) 2 (vector 1 2) 0 9)",
            OUT_OF_RANGE,
            &["9", "#(1 2)"],
        ),
        (
            "(string-copy! (string #\\a #\\b #\\c) 2 (string #\\x #\\y) 0 9)",
            OUT_OF_RANGE,
            &["9", "\"xy\""],
        ),
        (
            "(vector-copy! (vector 1 2 3) 2 (vector 1 2))",
            OUT_OF_RANGE,
            &["2", "#(1 2 3)"],
        ),
        (
            "(string-copy! (string #\\a #\\b #\\c) 2 (string #\\x #\\y))",
            OUT_OF_RANGE,
            &["2", "\"abc\""],
        ),
    ];
    for &(source, message, irritants) in cases {
        assert_raises(&mut interpreter, source, message, irritants);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((t (vector 1 2 3))) (vector-copy! t 3 #()) t)",
                "#(1 2 3)",
            ),
            (
                "(let ((t (string #\\a #\\b #\\c))) (string-copy! t 3 \"\") t)",
                "\"abc\"",
            ),
        ],
    );
}

#[test]
fn vector_to_string_and_list_to_vector_reject_bad_input() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(vector->string #(#\\a 1 #\\b 2))",
        "not a character",
        &["1"],
    );
    assert_values(
        &mut interpreter,
        &[("(vector->string #(#\\a 1 #\\b) 2)", "\"b\"")],
    );
    assert_raises(
        &mut interpreter,
        "(list->vector '(1 . 2))",
        "not a list",
        &["(1 . 2)"],
    );
    let error = eval_error(
        &mut interpreter,
        "(let ((l (list 1 2))) (set-cdr! (cdr l) l) (list->vector l))",
    );
    assert_eq!(error.message(), "circular list");
}

#[test]
fn vector_mutators_refuse_constants() {
    let mut interpreter = Interpreter::new();
    for constant in ["'#(1 2 3)", "#(1 2 3)"] {
        eval(&mut interpreter, &format!("(define c {constant})"));
        for source in [
            "(vector-set! c 0 9)",
            "(vector-fill! c 0)",
            "(vector-fill! c 0 1 1)",
            "(vector-copy! c 0 #(9))",
            "(vector-copy! c 0 #())",
            "(vector-copy! c 0 c 1 3)",
        ] {
            assert_raises(&mut interpreter, source, "immutable object", &["#(1 2 3)"]);
            assert_values(&mut interpreter, &[("c", "#(1 2 3)")]);
        }
        for (source, index) in [
            ("(vector-set! c 3 0)", "3"),
            ("(vector-fill! c 0 0 4)", "4"),
            ("(vector-copy! c 4 #())", "4"),
        ] {
            assert_raises(
                &mut interpreter,
                source,
                "index out of range",
                &[index, "#(1 2 3)"],
            );
        }
    }
}

#[test]
fn vector_copy_within_one_vector_copies_through_a_temporary() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 1 vec 0 2) vec)",
                "#(1 1 2 4 5)",
            ),
            (
                "(let ((vec (vector 1 2 3 4 5))) (vector-copy! vec 3 vec 0 2) vec)",
                "#(1 2 3 1 2)",
            ),
        ],
    );
    let ascending = "(define v (make-vector 1000)) \
                     (do ((i 0 (+ i 1))) ((= i 1000)) (vector-set! v i i))";
    let shifted_up: Vec<i64> = (0..1000).map(|i: i64| (i - 1).max(0)).collect();
    let shifted_down: Vec<i64> = (0..1000).map(|i: i64| (i + 1).min(999)).collect();
    for (copy, expected) in [
        ("(vector-copy! v 1 v 0 999)", shifted_up),
        ("(vector-copy! v 0 v 1 1000)", shifted_down),
    ] {
        eval(&mut interpreter, ascending);
        eval(&mut interpreter, copy);
        let vector = as_vector(eval(&mut interpreter, "v"));
        let elements: Vec<i64> = interpreter
            .heap()
            .vector(vector)
            .iter()
            .map(|&element| as_fixnum(element))
            .collect();
        assert_eq!(elements, expected, "{copy}");
    }
}

#[test]
fn vector_procedures_allocate_what_they_return() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define v (vector 1 2 3 4 5 6 7)) (define w (vector 'a 'b)) \
         (define l (list 1 2 3 4 5)) (define s \"aλ𝔸\") \
         (define chars (vector #\\a #\\λ #\\x1D538))",
    );
    let one_vector = Census {
        vectors: new_objects(1),
        ..Census::default()
    };
    let one_string = Census {
        strings: new_objects(1),
        ..Census::default()
    };
    let none = Census::default();
    let five_pairs = Census {
        pairs: new_objects(5),
        ..Census::default()
    };
    for (call, expected) in [
        ("(vector-fill! v 0)", &none),
        ("(vector-fill! v 0 2 4)", &none),
        ("(vector-copy! v 0 w)", &none),
        ("(vector-copy! v 1 v 0 3)", &none),
        ("(make-vector 3)", &one_vector),
        ("(make-vector 3 'a)", &one_vector),
        ("(vector 1 2)", &one_vector),
        ("(vector-copy v 1 4)", &one_vector),
        ("(vector-append v w v)", &one_vector),
        ("(list->vector l)", &one_vector),
        ("(string->vector s)", &one_vector),
        ("(vector->list v 1 6)", &five_pairs),
        ("(vector->string chars)", &one_string),
    ] {
        let thunk = eval(&mut interpreter, &format!("(lambda () {call})"));
        let widen_before = interpreter.heap().stats.widen_steps.get();
        let walk_before = interpreter.heap().stats.walk_steps.get();
        let (_, growth) = call_growth(&mut interpreter, thunk, &[]);
        assert_eq!(&growth, expected, "{call}");
        assert_eq!(
            interpreter.heap().stats.widen_steps.get(),
            widen_before,
            "{call}"
        );
        let walked = interpreter.heap().stats.walk_steps.get() - walk_before;
        let expected_walk = if call == "(list->vector l)" { 5 } else { 0 };
        assert_eq!(walked, expected_walk, "{call}");
    }
    let wide = eval(&mut interpreter, "(vector->string chars)");
    assert_eq!(string_text(&interpreter, wide), "aλ𝔸");
}

#[test]
fn sized_constructors_raise_when_storage_cannot_be_had() {
    let mut interpreter = Interpreter::new();
    for name in ["make-vector", "make-string", "make-list"] {
        assert_raises(
            &mut interpreter,
            &format!("({name} (expt 2 62))"),
            "out of memory",
            &["4611686018427387904"],
        );
    }
    assert_values(
        &mut interpreter,
        &[
            ("(make-list 3 'a)", "(a a a)"),
            ("(make-string 3 #\\λ)", "\"λλλ\""),
        ],
    );
    let widen_before = interpreter.heap().stats.widen_steps.get();
    eval(&mut interpreter, "(make-string 3 #\\x1D538)");
    assert_eq!(interpreter.heap().stats.widen_steps.get(), widen_before);
}
