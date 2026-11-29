use crate::interpreter::Interpreter;
use crate::printer::PrintMode;
use crate::testing::{
    assert_allocation_independent_of_count, assert_raises, assert_values, datum_text, eval,
    eval_error, irritant_texts, printed, string_text,
};
use crate::value::Value;

/// The procedures every interpreter binds.
const PROCEDURES: &[&str] = &[
    "number?",
    "complex?",
    "real?",
    "rational?",
    "integer?",
    "exact?",
    "inexact?",
    "exact-integer?",
    "=",
    "<",
    ">",
    "<=",
    ">=",
    "zero?",
    "positive?",
    "negative?",
    "max",
    "min",
    "+",
    "*",
    "-",
    "/",
    "abs",
    "square",
    "inexact",
    "exact",
    "odd?",
    "even?",
    "quotient",
    "remainder",
    "modulo",
    "floor/",
    "floor-quotient",
    "floor-remainder",
    "truncate/",
    "truncate-quotient",
    "truncate-remainder",
    "gcd",
    "lcm",
    "numerator",
    "denominator",
    "floor",
    "ceiling",
    "truncate",
    "round",
    "rationalize",
    "expt",
    "exact-integer-sqrt",
    "number->string",
    "string->number",
    "finite?",
    "infinite?",
    "nan?",
    "exp",
    "log",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "sqrt",
];

/// Asserts that each source raises the message beside it, with irritants
/// whose `write` texts are those of the data listed.
fn assert_errors(interpreter: &mut Interpreter, cases: &[(&str, &str, &[&str])]) {
    for &(source, message, irritants) in cases {
        assert_raises(interpreter, source, message, irritants);
    }
}

/// Asserts that each source raises `message`.
fn assert_messages(interpreter: &mut Interpreter, message: &str, sources: &[&str]) {
    for source in sources {
        assert_eq!(
            eval_error(interpreter, source).message(),
            message,
            "{source}"
        );
    }
}

#[test]
fn every_numeric_procedure_is_bound() {
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for name in PROCEDURES {
            let value = eval(&mut interpreter, name);
            assert!(matches!(value, Value::Native(_)), "{name}: {value:?}");
        }
    }
}

#[test]
fn arithmetic_matches_the_report() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(+ 3 4)", "7"),
            ("(+ 3)", "3"),
            ("(+)", "0"),
            ("(* 4)", "4"),
            ("(*)", "1"),
            ("(- 3 4)", "-1"),
            ("(- 3 4 5)", "-6"),
            ("(- 3)", "-3"),
            ("(/ 6 3)", "2"),
            ("(/ 3)", "0.3333333333333333"),
            ("(/ 3 4 5)", "0.15"),
            ("(+ 1 2.0)", "3.0"),
            ("(max 3 4)", "4"),
            ("(max 3.9 4)", "4.0"),
            ("(max 1 +nan.0)", "+nan.0"),
            ("(abs -7)", "7"),
            ("(exact 3.0)", "3"),
            ("(inexact 3)", "3.0"),
            ("(exact? 3.0)", "#f"),
            ("(exact? #e3.0)", "#t"),
            ("(inexact? 3.)", "#t"),
            ("(exact-integer? 32)", "#t"),
            ("(exact-integer? 32.0)", "#f"),
            ("(integer? 3.0)", "#t"),
            ("(rational? +inf.0)", "#f"),
            ("(* 0 1.5)", "0.0"),
            ("(* 0 +inf.0)", "+nan.0"),
            ("(/ 0 2.0)", "0.0"),
            ("(expt 2 10)", "1024"),
            ("(expt 2 -1)", "0.5"),
            ("(expt 1 -5)", "1"),
            ("(expt 0 0)", "1"),
            ("(expt 0.0 0)", "1.0"),
            ("(round 2.5)", "2.0"),
            ("(round -3.5)", "-4.0"),
            ("(round 7)", "7"),
            ("(floor -4.3)", "-5.0"),
            ("(numerator 5.5)", "11.0"),
            ("(denominator 5.5)", "2.0"),
            ("(denominator 0)", "1"),
            ("(gcd 32 -36)", "4"),
            ("(gcd)", "0"),
            ("(lcm 32.0 -36)", "288.0"),
            ("(modulo -13 4)", "3"),
            ("(remainder -13 4)", "-1"),
            ("(remainder -13 -4.0)", "-1.0"),
            ("(floor-quotient -7 2)", "-4"),
            ("(odd? -1)", "#t"),
            ("(even? 4.0)", "#t"),
        ],
    );
    let value = eval(&mut interpreter, "(rationalize .3 (/ 1 10))");
    let Value::Flonum(third) = value else {
        panic!("(rationalize .3 (/ 1 10)) is {value:?}");
    };
    assert!((third - 1.0 / 3.0).abs() < 1e-15, "{third}");
}

#[test]
fn exact_overflow_raises() {
    let mut interpreter = Interpreter::new();
    assert_messages(
        &mut interpreter,
        "exact integer overflow",
        &[
            "(* 4294967296 4294967296)",
            "(exact 1e19)",
            "(/ -9223372036854775808 -1)",
            "(expt 2 63)",
            "(quotient -9223372036854775808 -1)",
            "(lcm 9223372036854775807 2)",
            "(floor-quotient -9223372036854775808 -1)",
            "(truncate-quotient -9223372036854775808 -1)",
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            (
                "(+ 9223372036854775807 1)",
                "exact integer overflow",
                &["9223372036854775807", "1"],
            ),
            (
                "(- -9223372036854775808)",
                "exact integer overflow",
                &["0", "-9223372036854775808"],
            ),
            (
                "(abs -9223372036854775808)",
                "exact integer overflow",
                &["-9223372036854775808"],
            ),
            (
                "(gcd -9223372036854775808)",
                "exact integer overflow",
                &["-9223372036854775808"],
            ),
            (
                "(quotient -9223372036854775808 -1)",
                "exact integer overflow",
                &["-9223372036854775808", "-1"],
            ),
            (
                "(floor/ -9223372036854775808 -1)",
                "exact integer overflow",
                &["-9223372036854775808", "-1"],
            ),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(- -9223372036854775807 1)", "-9223372036854775808"),
            ("(remainder -9223372036854775808 -1)", "0"),
            ("(modulo -9223372036854775808 -1)", "0"),
            ("(expt -2 63)", "-9223372036854775808"),
        ],
    );
}

#[test]
fn domain_errors_name_the_offending_value() {
    let mut interpreter = Interpreter::new();
    for (source, message, offending) in [
        ("(+ 'a 1)", "not a number", "a"),
        ("(/ 1 0)", "division by zero", "0"),
        ("(/ 1.0 0)", "division by zero", "0"),
        ("(exact 1.5)", "no exact representation", "1.5"),
        ("(exact +nan.0)", "no exact representation", "+nan.0"),
        ("(quotient 1 0)", "division by zero", "0"),
        ("(modulo 1 0.0)", "division by zero", "0.0"),
        ("(odd? 1.5)", "not an integer", "1.5"),
        ("(expt 0 -1)", "undefined power of zero", "-1"),
        ("(expt 0.0 -1)", "undefined power of zero", "-1"),
        ("(numerator +inf.0)", "not a rational number", "+inf.0"),
        ("(number->string 10 3)", "invalid radix", "3"),
        ("(string->number 'a)", "not a string", "a"),
        ("(string->number \"10\" 3)", "invalid radix", "3"),
        ("(finite? 'a)", "not a number", "a"),
        ("(infinite? 'a)", "not a number", "a"),
        ("(nan? 'a)", "not a number", "a"),
        ("(exp 'a)", "not a number", "a"),
        ("(log 'a)", "not a number", "a"),
        ("(log 1 'a)", "not a number", "a"),
        ("(sin 'a)", "not a number", "a"),
        ("(cos 'a)", "not a number", "a"),
        ("(tan 'a)", "not a number", "a"),
        ("(asin 'a)", "not a number", "a"),
        ("(acos 'a)", "not a number", "a"),
        ("(atan 'a)", "not a number", "a"),
        ("(atan 1 'a)", "not a number", "a"),
        ("(sqrt \"4\")", "not a number", "\"4\""),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        let irritants = irritant_texts(&interpreter, &error);
        assert!(
            irritants.contains(&datum_text(offending)),
            "{source}: {irritants:?}"
        );
    }
    assert_values(&mut interpreter, &[("(/ 1 0.0)", "+inf.0")]);
}

#[test]
fn comparisons_are_exact_and_transitive() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(= 9007199254740992.0 9007199254740993)", "#f"),
            ("(< 9007199254740992.0 9007199254740993)", "#t"),
            ("(< 1 2 3)", "#t"),
            ("(< 1 1 2)", "#f"),
            ("(< +nan.0 0)", "#f"),
            ("(= +nan.0 +nan.0)", "#f"),
            ("(= 0.0 -0.0)", "#t"),
            ("(< 9223372036854775807 9223372036854775808.0)", "#t"),
            ("(= -9223372036854775808 -9223372036854775808.0)", "#t"),
            ("(> 1 -inf.0)", "#t"),
            ("(< 1 +nan.0)", "#f"),
            ("(> 3 2 1)", "#t"),
            ("(> 3 3 1)", "#f"),
            ("(<= 1 1 2)", "#t"),
            ("(<= 2 1)", "#f"),
            ("(>= 2 2 1)", "#t"),
            ("(>= 1 2)", "#f"),
            ("(= 1 1.0 1)", "#t"),
            ("(< 1.5 2)", "#t"),
            ("(< 2 1.5)", "#f"),
            ("(< -1.5 -1)", "#t"),
            ("(= 2 2.5)", "#f"),
            ("(< -inf.0 -9223372036854775808)", "#t"),
            ("(> -9223372036854775809.0 -9223372036854775808)", "#f"),
            ("(< 1 +inf.0)", "#t"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(< 2 1 'a)", "not a number", &["a"]),
            ("(>= 1 \"s\")", "not a number", &["\"s\""]),
        ],
    );
}

#[test]
fn numeric_comparisons_take_two_or_more_arguments() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define less <)");
    let calls: Vec<String> = ["=", "<", ">", "<=", ">="]
        .into_iter()
        .flat_map(|name| [format!("({name})"), format!("({name} 1)")])
        .chain(
            [
                "(= 'a)",
                "(apply < '(1))",
                "(apply = '())",
                "(less 1)",
                "(let ((f >=)) (f 1))",
                "((lambda (x) (< x)) 1)",
            ]
            .map(str::to_owned),
        )
        .collect();
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    assert_messages(&mut interpreter, "wrong number of arguments", &calls);
    assert_values(
        &mut interpreter,
        &[
            ("(apply < '(1 2))", "#t"),
            ("(less 1 2 3)", "#t"),
            ("(let ((f >=)) (f 2 1))", "#t"),
            ("((lambda (x) (< x 2)) 1)", "#t"),
        ],
    );
}

#[test]
fn type_predicates_take_any_object_and_exactness_predicates_a_number() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(number? 1)", "#t"),
            ("(number? +nan.0)", "#t"),
            ("(number? 'a)", "#f"),
            ("(complex? 1.5)", "#t"),
            ("(complex? \"1\")", "#f"),
            ("(real? -inf.0)", "#t"),
            ("(real? #\\1)", "#f"),
            ("(rational? 1.5)", "#t"),
            ("(rational? 7)", "#t"),
            ("(rational? -inf.0)", "#f"),
            ("(rational? +nan.0)", "#f"),
            ("(rational? '(1))", "#f"),
            ("(integer? 7)", "#t"),
            ("(integer? -0.0)", "#t"),
            ("(integer? 1.5)", "#f"),
            ("(integer? +inf.0)", "#f"),
            ("(integer? +nan.0)", "#f"),
            ("(integer? #t)", "#f"),
            ("(exact? 3)", "#t"),
            ("(inexact? 3)", "#f"),
            ("(inexact? +nan.0)", "#t"),
            ("(exact-integer? -9223372036854775808)", "#t"),
            ("(exact-integer? 5)", "#t"),
            ("(exact-integer? 5.0)", "#f"),
            ("(exact-integer? 1/2)", "#f"),
            ("(exact-integer? 'a)", "#f"),
            ("(exact-integer? \"1\")", "#f"),
            ("(exact-integer? '())", "#f"),
            ("(exact-integer? #f)", "#f"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(exact? 'a)", "not a number", &["a"]),
            ("(inexact? \"1\")", "not a number", &["\"1\""]),
        ],
    );
}

#[test]
fn sign_predicates_compare_with_zero() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(zero? 0)", "#t"),
            ("(zero? 0.0)", "#t"),
            ("(zero? -0.0)", "#t"),
            ("(zero? 1)", "#f"),
            ("(zero? +nan.0)", "#f"),
            ("(positive? 1)", "#t"),
            ("(positive? 0)", "#f"),
            ("(positive? -0.0)", "#f"),
            ("(positive? +inf.0)", "#t"),
            ("(positive? +nan.0)", "#f"),
            ("(negative? -1)", "#t"),
            ("(negative? -0.0)", "#f"),
            ("(negative? -inf.0)", "#t"),
            ("(negative? +nan.0)", "#f"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(zero? 'a)", "not a number", &["a"]),
            ("(positive? #t)", "not a number", &["#t"]),
            ("(negative? '())", "not a number", &["()"]),
        ],
    );
}

#[test]
fn max_and_min_are_inexact_when_any_argument_is() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(max 7)", "7"),
            ("(min 1.5)", "1.5"),
            ("(max 1 5 3)", "5"),
            ("(min 4 -2 3)", "-2"),
            ("(min 1 2.0)", "1.0"),
            ("(max 1 2.0 3)", "3.0"),
            ("(max 9007199254740993 1.0)", "9007199254740992.0"),
            ("(min +nan.0)", "+nan.0"),
            ("(min +nan.0 1 2)", "+nan.0"),
            ("(max 1 +nan.0 2)", "+nan.0"),
            ("(max -inf.0 3)", "3.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(max 'a)", "not a number", &["a"]),
            ("(min 1 'a)", "not a number", &["a"]),
            ("(max +nan.0 'a)", "not a number", &["a"]),
        ],
    );
}

#[test]
fn addition_and_multiplication_fold_their_arguments() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(+ 1 2 3)", "6"),
            ("(+ 1.5 2)", "3.5"),
            ("(+ +inf.0 -inf.0)", "+nan.0"),
            ("(+ -0.0 -0.0)", "-0.0"),
            ("(* 2 3 4)", "24"),
            ("(* 2 1.5)", "3.0"),
            ("(* -1 0.0)", "-0.0"),
            ("(* 3037000499 3037000499)", "9223372030926249001"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(+ 'a)", "not a number", &["a"]),
            ("(* 'a)", "not a number", &["a"]),
            ("(+ 1 'a)", "not a number", &["a"]),
            ("(* \"2\" 3)", "not a number", &["\"2\""]),
            ("(+ 9223372036854775807 1 'a)", "not a number", &["a"]),
            (
                "(* 2 4611686018427387904)",
                "exact integer overflow",
                &["2", "4611686018427387904"],
            ),
            (
                "(+ 1 9223372036854775807 -1)",
                "exact integer overflow",
                &["1", "9223372036854775807"],
            ),
        ],
    );
}

#[test]
fn subtraction_negates_one_argument() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(- 7)", "-7"),
            ("(- -7)", "7"),
            ("(- 0.0)", "-0.0"),
            ("(- -0.0)", "0.0"),
            ("(- 1.5)", "-1.5"),
            ("(- -9223372036854775807)", "9223372036854775807"),
            ("(- 10 1 2)", "7"),
            ("(- 1.5 1)", "0.5"),
            ("(- 0 0.0)", "0.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(- 'a)", "not a number", &["a"]),
            ("(- 1 'a)", "not a number", &["a"]),
            (
                "(- -9223372036854775808 1)",
                "exact integer overflow",
                &["-9223372036854775808", "1"],
            ),
        ],
    );
}

/// `x`, finite, as `m · 2^e` with `m` an integer.
fn decompose(x: f64) -> (i128, i32) {
    let bits = x.to_bits();
    let sign = if bits >> 63 == 1 { -1 } else { 1 };
    let biased = i32::try_from((bits >> 52) & 0x7ff).expect("eleven bits");
    let fraction = i128::from(bits & ((1 << 52) - 1));
    let (m, e) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | 1 << 52, biased - 1075)
    };
    (sign * m, e)
}

/// How far `candidate` is from `a / b`, times `|b| · 2^-min(floor, 0)`, a
/// factor every candidate whose exponent is at least `floor` shares.
fn scaled_distance(a: i64, b: i64, candidate: f64, floor: i32) -> i128 {
    let (m, e) = decompose(candidate);
    let scale = floor.min(0);
    ((i128::from(a) << -scale) - ((m * i128::from(b)) << (e - scale))).abs()
}

#[test]
fn division_rounds_an_inexact_quotient_to_the_nearest_flonum() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(/ 7 2)", "3.5"),
            ("(/ -7 2)", "-3.5"),
            ("(/ 0 5)", "0"),
            ("(/ -12 4)", "-3"),
            ("(/ 9223372036854775807 -1)", "-9223372036854775807"),
            ("(/ 1.0 0.0)", "+inf.0"),
            ("(/ 0.0 0.0)", "+nan.0"),
            ("(/ 0.5)", "2.0"),
            ("(/ 12 2 3)", "2"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(/ 0)", "division by zero", &["1", "0"]),
            ("(/ 6 3 0)", "division by zero", &["2", "0"]),
            ("(/ 'a 0)", "not a number", &["a"]),
            ("(/ 1 'a)", "not a number", &["a"]),
        ],
    );
    for (a, b) in [
        (9_007_199_254_740_993, 2),
        (i64::MAX, 10),
        (1, i64::MAX),
        (2_681_770_801_958_898_423, 429),
        (-6_018_891_635_052_843_105, 874_709_080_445_262_125),
    ] {
        let value = eval(&mut interpreter, &format!("(/ {a} {b})"));
        let Value::Flonum(quotient) = value else {
            panic!("(/ {a} {b}) is {value:?}");
        };
        let neighbours = [quotient.next_up(), quotient.next_down()];
        let floor = neighbours
            .iter()
            .chain([&quotient])
            .map(|&x| decompose(x).1)
            .min()
            .expect("three candidates");
        let distance = scaled_distance(a, b, quotient, floor);
        for neighbour in neighbours {
            assert!(
                distance <= scaled_distance(a, b, neighbour, floor),
                "(/ {a} {b}) is {quotient}, farther than {neighbour}"
            );
        }
    }
}

#[test]
fn ratio_literals_read_as_division_returns() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(= 1740410960734034221/501 (/ 1740410960734034221 501))",
                "#t",
            ),
            (
                "(= 5258986265376043509/7408596316092197599 (/ 5258986265376043509 7408596316092197599))",
                "#t",
            ),
            (
                "(= (string->number \"-5258986265376043509/7408596316092197599\") (/ -5258986265376043509 7408596316092197599))",
                "#t",
            ),
        ],
    );
}

#[test]
fn abs_and_square() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(abs 7)", "7"),
            ("(abs -7.5)", "7.5"),
            ("(abs -0.0)", "0.0"),
            ("(abs -inf.0)", "+inf.0"),
            ("(abs -9223372036854775807)", "9223372036854775807"),
            ("(square 42)", "1764"),
            ("(square 2.0)", "4.0"),
            ("(square -3)", "9"),
            ("(square 3037000499)", "9223372030926249001"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(abs 'a)", "not a number", &["a"]),
            ("(square 'a)", "not a number", &["a"]),
            (
                "(square 4294967296)",
                "exact integer overflow",
                &["4294967296", "4294967296"],
            ),
        ],
    );
}

#[test]
fn exact_and_inexact_convert_at_the_fixnum_bounds() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(exact 5)", "5"),
            ("(exact -0.0)", "0"),
            ("(exact -9223372036854775808.0)", "-9223372036854775808"),
            ("(exact 9223372036854774784.0)", "9223372036854774784"),
            ("(inexact 1.5)", "1.5"),
            ("(inexact 9223372036854775807)", "9223372036854775808.0"),
            ("(inexact -9223372036854775808)", "-9223372036854775808.0"),
            ("(inexact 9007199254740993)", "9007199254740992.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            (
                "(exact 9223372036854775808.0)",
                "exact integer overflow",
                &["9223372036854775808.0"],
            ),
            (
                "(exact -9223372036854777856.0)",
                "exact integer overflow",
                &["-9223372036854777856.0"],
            ),
            ("(exact +inf.0)", "no exact representation", &["+inf.0"]),
            ("(exact -0.5)", "no exact representation", &["-0.5"]),
            ("(exact 'a)", "not a number", &["a"]),
            ("(inexact 'a)", "not a number", &["a"]),
        ],
    );
}

#[test]
fn integer_division_rounds_down_or_toward_zero() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(floor-quotient 5 2)", "2"),
            ("(floor-remainder 5 2)", "1"),
            ("(floor-quotient -5 2)", "-3"),
            ("(floor-remainder -5 2)", "1"),
            ("(floor-quotient 5 -2)", "-3"),
            ("(floor-remainder 5 -2)", "-1"),
            ("(floor-quotient -5 -2)", "2"),
            ("(floor-remainder -5 -2)", "-1"),
            ("(truncate-quotient 5 2)", "2"),
            ("(truncate-remainder 5 2)", "1"),
            ("(truncate-quotient -5 2)", "-2"),
            ("(truncate-remainder -5 2)", "-1"),
            ("(truncate-quotient 5 -2)", "-2"),
            ("(truncate-remainder 5 -2)", "1"),
            ("(truncate-quotient -5 -2)", "2"),
            ("(truncate-remainder -5 -2)", "-1"),
            ("(quotient -5 2)", "-2"),
            ("(remainder -5 2)", "-1"),
            ("(modulo -5 2)", "1"),
            ("(modulo 5 -2)", "-1"),
            ("(floor-quotient 6 3)", "2"),
            ("(floor-remainder -6 3)", "0"),
            ("(truncate-quotient -5.0 -2)", "2.0"),
            ("(truncate-remainder -5.0 -2)", "-1.0"),
            ("(floor-quotient -5.0 2)", "-3.0"),
            ("(floor-remainder -5 2.0)", "1.0"),
            ("(floor-quotient 5 -2.0)", "-3.0"),
            ("(floor-remainder 5.0 -2)", "-1.0"),
            ("(quotient 7.0 2)", "3.0"),
            ("(floor-remainder -4.0 2)", "0.0"),
            ("(floor-remainder 4.0 -2)", "-0.0"),
            ("(truncate-remainder -4.0 2)", "-0.0"),
            ("(remainder 9007199254740992.0 3)", "2.0"),
            ("(quotient 9007199254740992.0 3)", "3002399751580330.0"),
            (
                "(floor-quotient -9223372036854775808 3)",
                "-3074457345618258603",
            ),
            ("(floor-remainder -9223372036854775808 3)", "1"),
            (
                "(truncate-quotient -9223372036854775808 3)",
                "-3074457345618258602",
            ),
            ("(truncate-remainder -9223372036854775808 3)", "-2"),
            (
                "(floor-quotient 9223372036854775807 -2)",
                "-4611686018427387904",
            ),
            ("(floor-remainder 9223372036854775807 -2)", "-1"),
            ("(floor-remainder -9223372036854775808 -1)", "0"),
            ("(truncate-remainder -9223372036854775808 -1)", "0"),
            (
                "(floor-quotient -9223372036854775807 -1)",
                "9223372036854775807",
            ),
            ("(quotient 24691201410031172.0 3)", "8230400470010390.0"),
            ("(quotient -24691201410031172.0 3)", "-8230400470010390.0"),
            (
                "(truncate-quotient 24691201410031172.0 -3.0)",
                "-8230400470010390.0",
            ),
            (
                "(floor-quotient 24691201410031172.0 3)",
                "8230400470010390.0",
            ),
            (
                "(floor-quotient -24691201410031172.0 3)",
                "-8230400470010391.0",
            ),
            (
                "(floor-quotient 24691201410031172.0 -3)",
                "-8230400470010391.0",
            ),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(floor-quotient 1 0)", "division by zero", &["1", "0"]),
            ("(remainder 1.0 -0.0)", "division by zero", &["1.0", "-0.0"]),
            (
                "(truncate-quotient 3 0.0)",
                "division by zero",
                &["3", "0.0"],
            ),
            ("(quotient 1.5 2)", "not an integer", &["1.5"]),
            ("(modulo 1 +inf.0)", "not an integer", &["+inf.0"]),
            ("(floor-remainder +nan.0 1)", "not an integer", &["+nan.0"]),
            ("(remainder 1 'a)", "not a number", &["a"]),
            ("(quotient 'a 0)", "not a number", &["a"]),
            ("(floor-quotient 1.5 0)", "not an integer", &["1.5"]),
        ],
    );
}

/// The truncated and floored quotients of `x` by `y`, by fixnum division.
fn integer_quotients(x: i64, y: i64) -> (i64, i64) {
    let truncated = x / y;
    let floored = if x % y != 0 && (x < 0) != (y < 0) {
        truncated - 1
    } else {
        truncated
    };
    (truncated, floored)
}

#[test]
fn inexact_quotients_past_two_to_the_53_match_fixnum_division() {
    let mut interpreter = Interpreter::new();
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..400 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // A multiple of 4 below 2^55 is a flonum, and past 2^53 its
        // quotient by 3 or more stays below 2^53, so it is one too.
        let magnitude = ((1_i64 << 51) + i64::try_from(state >> 13).expect("51 bits")) * 4;
        for (x, y) in [
            (magnitude, 3),
            (-magnitude, 7),
            (magnitude, -11),
            (-magnitude, -5),
        ] {
            let (truncated, floored) = integer_quotients(x, y);
            for (procedure, expected) in [("quotient", truncated), ("floor-quotient", floored)] {
                let source = format!("({procedure} {:?} {y})", x as f64);
                let value = eval(&mut interpreter, &source);
                let Value::Flonum(quotient) = value else {
                    panic!("{source} is {value:?}");
                };
                assert_eq!(quotient, expected as f64, "{source}");
            }
        }
    }
}

#[test]
fn parity_takes_any_integer() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(odd? 3)", "#t"),
            ("(odd? -3)", "#t"),
            ("(odd? 2)", "#f"),
            ("(even? 0)", "#t"),
            ("(even? -2)", "#t"),
            ("(even? 7)", "#f"),
            ("(odd? -9223372036854775808)", "#f"),
            ("(even? -9223372036854775808)", "#t"),
            ("(odd? 9223372036854775807)", "#t"),
            ("(odd? 3.0)", "#t"),
            ("(even? -0.0)", "#t"),
            ("(odd? 1e300)", "#f"),
            ("(even? 9007199254740994.0)", "#t"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(even? 1.5)", "not an integer", &["1.5"]),
            ("(odd? +inf.0)", "not an integer", &["+inf.0"]),
            ("(even? +nan.0)", "not an integer", &["+nan.0"]),
            ("(odd? 'a)", "not a number", &["a"]),
        ],
    );
}

#[test]
fn gcd_and_lcm_are_non_negative() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(gcd 0 5)", "5"),
            ("(gcd -4)", "4"),
            ("(gcd 0 0)", "0"),
            ("(gcd 12 18 -8)", "2"),
            ("(gcd 4.0 6)", "2.0"),
            ("(gcd -4.0)", "4.0"),
            ("(gcd 0.0)", "0.0"),
            ("(gcd -9223372036854775808 6)", "2"),
            ("(gcd 9223372036854775807 -9223372036854775808)", "1"),
            ("(lcm)", "1"),
            ("(lcm 4 6)", "12"),
            ("(lcm -3)", "3"),
            ("(lcm 0 5)", "0"),
            ("(lcm 4 0.0)", "0.0"),
            ("(lcm 32 -36)", "288"),
            ("(lcm -9223372036854775807 1)", "9223372036854775807"),
            ("(lcm -9223372036854775808 0)", "0"),
            ("(lcm 9223372036854775807 2 0.0)", "0.0"),
            ("(gcd 6 -9223372036854775808 2.0)", "2.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(gcd 1.5)", "not an integer", &["1.5"]),
            ("(gcd 1 +inf.0)", "not an integer", &["+inf.0"]),
            ("(lcm 2 'a)", "not a number", &["a"]),
            ("(lcm 2 1.5 'a)", "not an integer", &["1.5"]),
            (
                "(lcm 4611686018427387904 3)",
                "exact integer overflow",
                &["4611686018427387904", "3"],
            ),
            (
                "(gcd 0 -9223372036854775808)",
                "exact integer overflow",
                &["0", "-9223372036854775808"],
            ),
            (
                "(gcd -9223372036854775808 0 -9223372036854775808)",
                "exact integer overflow",
                &["-9223372036854775808", "0", "-9223372036854775808"],
            ),
        ],
    );
}

#[test]
fn numerator_and_denominator_are_in_lowest_terms() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(numerator 0)", "0"),
            ("(numerator 7)", "7"),
            ("(numerator -7)", "-7"),
            ("(denominator -7)", "1"),
            ("(numerator 0.75)", "3.0"),
            ("(denominator 0.75)", "4.0"),
            ("(numerator -0.75)", "-3.0"),
            ("(denominator -0.75)", "4.0"),
            ("(numerator -0.0)", "-0.0"),
            ("(denominator -0.0)", "1.0"),
            ("(numerator 6.0)", "6.0"),
            ("(denominator 6.0)", "1.0"),
            ("(numerator 0.1)", "3602879701896397.0"),
            ("(denominator 0.1)", "36028797018963968.0"),
            (
                "(denominator 1.1125369292536007e-308)",
                "8.98846567431158e307",
            ),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(denominator +nan.0)", "not a rational number", &["+nan.0"]),
            (
                "(denominator 1e-300)",
                "denominator not representable",
                &["1e-300"],
            ),
            (
                "(denominator 5e-324)",
                "denominator not representable",
                &["5e-324"],
            ),
            (
                "(denominator -5e-324)",
                "denominator not representable",
                &["-5e-324"],
            ),
            ("(numerator -inf.0)", "not a rational number", &["-inf.0"]),
            ("(numerator 'a)", "not a number", &["a"]),
        ],
    );
}

#[test]
fn rounding_keeps_exactness_and_rounds_half_to_even() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(floor 3.5)", "3.0"),
            ("(ceiling 3.5)", "4.0"),
            ("(truncate 3.5)", "3.0"),
            ("(round 3.5)", "4.0"),
            ("(ceiling -4.3)", "-4.0"),
            ("(truncate -4.3)", "-4.0"),
            ("(round -4.3)", "-4.0"),
            ("(round 0.5)", "0.0"),
            ("(round 1.5)", "2.0"),
            ("(round -2.5)", "-2.0"),
            ("(truncate -0.5)", "-0.0"),
            ("(floor 7)", "7"),
            ("(ceiling -7)", "-7"),
            ("(truncate 9223372036854775807)", "9223372036854775807"),
            ("(floor +inf.0)", "+inf.0"),
            ("(round -inf.0)", "-inf.0"),
            ("(ceiling +nan.0)", "+nan.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(floor 'a)", "not a number", &["a"]),
            ("(round \"1\")", "not a number", &["\"1\""]),
        ],
    );
}

#[test]
fn rationalize_finds_the_simplest_rational_in_range() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(rationalize 3 1)", "2"),
            ("(rationalize -3 1)", "-2"),
            ("(rationalize 1 2)", "0"),
            ("(rationalize 7 0)", "7"),
            ("(rationalize 10 -3)", "7"),
            (
                "(rationalize -9223372036854775808 9223372036854775807)",
                "-1",
            ),
            ("(rationalize 9223372036854775807 3)", "9223372036854775804"),
            (
                "(rationalize -9223372036854775808 -9223372036854775808)",
                "0",
            ),
            ("(rationalize .3 .1)", "0.3333333333333333"),
            ("(rationalize -.3 .1)", "-0.3333333333333333"),
            ("(rationalize .21 .01)", "0.2"),
            ("(rationalize .85 .05)", "0.8"),
            ("(rationalize .42 .02)", "0.4"),
            ("(rationalize .105 .005)", "0.1"),
            ("(rationalize 1.9 .1)", "1.8"),
            ("(rationalize 1e-300 1e-301)", "1.1e-300"),
            ("(rationalize 1e-17 1e-18)", "1.1e-17"),
            ("(rationalize 3 1.0)", "2.0"),
            ("(rationalize 3 0.0)", "3.0"),
            ("(rationalize 1.5 0)", "1.5"),
            ("(rationalize -0.0 0)", "-0.0"),
            ("(rationalize -0.25 0.5)", "0.0"),
            ("(rationalize +nan.0 1)", "+nan.0"),
            ("(rationalize 1 +nan.0)", "+nan.0"),
            ("(rationalize 1.5 +inf.0)", "0.0"),
            ("(rationalize +inf.0 -inf.0)", "+nan.0"),
            ("(rationalize -inf.0 3)", "-inf.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(rationalize 'a 1)", "not a number", &["a"]),
            ("(rationalize 1 'a)", "not a number", &["a"]),
        ],
    );
}

/// The simplest rational in `[low/64, high/64]`, `0 < low <= high`: the
/// one with the smallest denominator, and the smallest numerator for it.
fn simplest_sixty_fourths(low: i64, high: i64) -> f64 {
    (1..)
        .find_map(|q: i64| {
            let p = (low * q + 63) / 64;
            (p * 64 <= high * q).then(|| p as f64 / q as f64)
        })
        .expect("the denominator 64 always fits")
}

#[test]
fn inexact_rationalize_matches_a_search_by_denominator() {
    let mut interpreter = Interpreter::new();
    for n in -70_i64..=70 {
        for m in 0_i64..=20 {
            let (x, y) = (n as f64 / 64.0, m as f64 / 64.0);
            let (low, high) = (n - m, n + m);
            let expected = if low <= 0 && high >= 0 {
                0.0
            } else if low > 0 {
                simplest_sixty_fourths(low, high)
            } else {
                -simplest_sixty_fourths(-high, -low)
            };
            let source = format!("(rationalize {x:?} {y:?})");
            let value = eval(&mut interpreter, &source);
            let Value::Flonum(result) = value else {
                panic!("{source} is {value:?}");
            };
            assert_eq!(result, expected, "{source}");
        }
    }
}

#[test]
fn inexact_rationalize_stays_within_the_tolerance_of_narrow_ranges() {
    let mut interpreter = Interpreter::new();
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    for _ in 0..300 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mantissa = (state >> 12) as f64 / (1_u64 << 52) as f64 + 1.0;
        let exponent = i32::try_from(state % 1200).expect("below 1200") - 600;
        let x = mantissa * 2.0_f64.powi(exponent);
        for factor in [1e-17, 2.2e-16, 4.4e-16, 1e-15, 1e-12, 1e-8] {
            let y = x * factor;
            let source = format!("(rationalize {x:?} {y:?})");
            let value = eval(&mut interpreter, &source);
            let Value::Flonum(result) = value else {
                panic!("{source} is {value:?}");
            };
            assert!(
                (result - x).abs() <= y + x * 4.0 * f64::EPSILON,
                "{source} is {result}"
            );
        }
    }
}

/// Whether `|r - x| <= y`, compared as integers scaled by the smallest
/// exponent among the nonzero operands.
fn within_exact(x: f64, y: f64, r: f64) -> bool {
    let parts = [x, y, r].map(decompose);
    let Some(floor) = parts.iter().filter(|(m, _)| *m != 0).map(|(_, e)| *e).min() else {
        return true;
    };
    let [x, y, r] = parts.map(|(m, e)| {
        if m == 0 {
            0
        } else {
            assert!(e - floor <= 72, "the exponents span more than i128 holds");
            m << (e - floor)
        }
    });
    (r - x).abs() <= y
}

/// The simplest rational whose flonum is within `y` of `x`, for an `x`
/// that is the flonum of a fraction with a denominator of at most 1000:
/// by denominator from 1, and for each the numerator nearest zero.
fn simplest_by_denominator(x: f64, y: f64) -> f64 {
    if within_exact(x, y, 0.0) {
        return 0.0;
    }
    let magnitude = x.abs();
    let simplest = (1..=1000_i64)
        .find_map(|q| {
            let least = ((magnitude - y) * q as f64).ceil() as i64;
            (least - 1..=least + 1)
                .filter(|&p| p > 0)
                .map(|p| p as f64 / q as f64)
                .find(|&r| within_exact(magnitude, y, r))
        })
        .expect("x itself has a denominator of at most 1000");
    simplest.copysign(x)
}

#[test]
fn inexact_rationalize_of_a_decimal_matches_a_search_by_denominator() {
    let mut interpreter = Interpreter::new();
    for k in -3000_i32..=3000 {
        let x = f64::from(k) / 1000.0;
        for y in [0.5, 0.1, 0.05, 0.01, 0.005, 0.001, 1e-4, 1e-5, 1e-6] {
            let source = format!("(rationalize {x:?} {y:?})");
            assert_eq!(
                flonum(&mut interpreter, &source),
                simplest_by_denominator(x, y),
                "{source}"
            );
        }
    }
}

#[test]
fn inexact_rationalize_stays_within_the_exact_tolerance() {
    let mut interpreter = Interpreter::new();
    for (x, y) in [
        (9_007_199_254_740_996.0, 1.5),
        (2.077_074_480_155_078_8e16, 3.359_203_724_799_588),
        (2.181_075_391_214_36e-88, 5.888_195_235_430_17e-104),
        (-9_007_199_254_740_996.0, 1.5),
        (-2.181_075_391_214_36e-88, 5.888_195_235_430_17e-104),
        (9_007_199_254_740_992.0, 0.75),
        (9_007_199_254_740_991.0, 0.5),
        (4_503_599_627_370_497.5, 0.25),
        (4_503_599_627_370_495.5, 0.3),
        (1e-300, 1e-310),
        (5e-324, 5e-324),
        (1e-320, 3e-323),
        (f64::MAX, 1e300),
        (f64::MAX, 1e308),
        (1e20, 1e5),
        (1e20, 0.5),
        (7.0, 0.5),
        (-7.0, 0.25),
        (0.1, 0.0),
        (-3.5, 0.0),
        (0.3, 0.1),
        (-0.3, 0.1),
        (std::f64::consts::PI, 1e-10),
        (std::f64::consts::E, 1e-15),
        (0.1, 1e-17),
        (1.0 / 3.0, 1e-16),
        (-1.0 / 7.0, 2e-17),
    ] {
        let source = format!("(rationalize {x:?} {y:?})");
        let result = flonum(&mut interpreter, &source);
        assert!(within_exact(x, y, result), "{source} is {result}");
    }
}

#[test]
fn expt_raises_zero_only_to_a_zero_or_positive_power() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(expt 0 0)", "1"),
            ("(expt 0 0.0)", "1.0"),
            ("(expt -0.0 0)", "1.0"),
            ("(expt 0 5)", "0"),
            ("(expt 0 2.5)", "0.0"),
            ("(expt 0.0 3)", "0.0"),
            ("(expt -0.0 3)", "0.0"),
            ("(expt 3 4)", "81"),
            ("(expt -3 3)", "-27"),
            ("(expt 7 0)", "1"),
            ("(expt -1 9223372036854775807)", "-1"),
            ("(expt -1 -9223372036854775808)", "1"),
            ("(expt 1 9223372036854775807)", "1"),
            ("(expt -1 -3)", "-1"),
            ("(expt 2 62)", "4611686018427387904"),
            ("(expt 3 39)", "4052555153018976267"),
            ("(expt 2 -2)", "0.25"),
            ("(expt -2 -3)", "-0.125"),
            ("(expt 3 -1)", "0.3333333333333333"),
            ("(expt 2 -64)", "5.421010862427522e-20"),
            ("(expt 2.0 3)", "8.0"),
            ("(expt -2.0 3)", "-8.0"),
            ("(expt 4 0.5)", "2.0"),
            ("(expt 2 0.5)", "1.4142135623730951"),
            ("(expt -8.0 0.5)", "+nan.0"),
            ("(expt -8 0.5)", "+nan.0"),
        ],
    );
    assert_errors(
        &mut interpreter,
        &[
            ("(expt 0 -1)", "undefined power of zero", &["0", "-1"]),
            ("(expt 0 -0.5)", "undefined power of zero", &["0", "-0.5"]),
            (
                "(expt 0.0 +nan.0)",
                "undefined power of zero",
                &["0.0", "+nan.0"],
            ),
            (
                "(expt -0.0 -inf.0)",
                "undefined power of zero",
                &["-0.0", "-inf.0"],
            ),
            ("(expt 2 64)", "exact integer overflow", &["2", "64"]),
            ("(expt 3 40)", "exact integer overflow", &["3", "40"]),
            (
                "(expt 2 4294967296)",
                "exact integer overflow",
                &["2", "4294967296"],
            ),
            ("(expt 'a 2)", "not a number", &["a"]),
            ("(expt 2 'a)", "not a number", &["a"]),
        ],
    );
}

/// The flonum `source` evaluates to.
fn flonum(interpreter: &mut Interpreter, source: &str) -> f64 {
    match eval(interpreter, source) {
        Value::Flonum(x) => x,
        other => panic!("{source} evaluates to {other:?}"),
    }
}

#[test]
fn inexact_procedures_follow_ieee() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(sqrt 9)", "3"),
            ("(sqrt 0)", "0"),
            ("(sqrt 9223372030926249001)", "3037000499"),
            ("(sqrt 9223372036854775807)", "3037000499.97605"),
            ("(sqrt 2)", "1.4142135623730951"),
            ("(sqrt 2.25)", "1.5"),
            ("(sqrt 16.0)", "4.0"),
            ("(sqrt -0.0)", "-0.0"),
            ("(atan -0.0 -1.0)", "-3.141592653589793"),
            ("(atan 1)", "0.7853981633974483"),
            ("(atan 0 0)", "0.0"),
            ("(log 100 10)", "2.0"),
            ("(log 8 2)", "3.0"),
            ("(log 0.0)", "-inf.0"),
            ("(log 0)", "-inf.0"),
            ("(log 1)", "0.0"),
            ("(exp 0)", "1.0"),
            ("(exp 1)", "2.718281828459045"),
            ("(sin 0)", "0.0"),
            ("(cos 0)", "1.0"),
            ("(tan 0)", "0.0"),
            ("(asin 1)", "1.5707963267948966"),
            ("(acos 1)", "0.0"),
            ("(finite? 3)", "#t"),
            ("(finite? 3.5)", "#t"),
            ("(finite? -inf.0)", "#f"),
            ("(finite? +nan.0)", "#f"),
            ("(infinite? 3)", "#f"),
            ("(infinite? -inf.0)", "#t"),
            ("(infinite? +nan.0)", "#f"),
            ("(nan? 32)", "#f"),
            ("(nan? 1.5)", "#f"),
            ("(nan? +nan.0)", "#t"),
        ],
    );
    let negative_zero = flonum(&mut interpreter, "(atan -0.0 1.0)");
    assert!(
        negative_zero == 0.0 && negative_zero.is_sign_negative(),
        "{negative_zero}"
    );
    for source in [
        "(sqrt -4)",
        "(sqrt -1.0)",
        "(log -1)",
        "(asin 2)",
        "(acos 2)",
        "(expt -8 0.5)",
    ] {
        let value = flonum(&mut interpreter, source);
        assert!(value.is_nan(), "{source}: {value}");
    }
}

#[test]
fn number_to_string_writes_each_radix() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        ("(number->string 255 16)", "ff"),
        ("(number->string -255 2)", "-11111111"),
        (
            "(number->string -9223372036854775808 16)",
            "-8000000000000000",
        ),
        ("(number->string 0 8)", "0"),
        ("(number->string 64 8)", "100"),
        ("(number->string 255 10)", "255"),
        ("(number->string -7 10)", "-7"),
        (
            "(number->string -9223372036854775808)",
            "-9223372036854775808",
        ),
        (
            "(number->string 9223372036854775807 2)",
            "111111111111111111111111111111111111111111111111111111111111111",
        ),
        (
            "(number->string -9223372036854775808 2)",
            "-1000000000000000000000000000000000000000000000000000000000000000",
        ),
        ("(number->string 1.5)", "1.5"),
        ("(number->string 1.5 16)", "#i3/2"),
        ("(number->string 1.5 2)", "#i11/10"),
        ("(number->string 1024.0 16)", "#i400"),
        ("(number->string -0.0 2)", "#i-0"),
        ("(number->string -inf.0 8)", "-inf.0"),
    ] {
        let value = eval(&mut interpreter, source);
        assert_eq!(string_text(&interpreter, value), expected, "{source}");
    }
    let value = eval(&mut interpreter, "1e21");
    let written = printed(
        interpreter.heap(),
        interpreter.symbols(),
        value,
        PrintMode::Write,
    );
    let value = eval(&mut interpreter, "(number->string 1e21)");
    assert_eq!(string_text(&interpreter, value), written);
    for x in [
        "0.5", "-2.0", "1e300", "+inf.0", "+nan.0", "-0.0", "1e-300", "1e-308", "5e-324",
    ] {
        let Value::Flonum(expected) = eval(&mut interpreter, x) else {
            panic!("{x} reads as a flonum");
        };
        for radix in [2, 8, 16] {
            let value = eval(&mut interpreter, &format!("(number->string {x} {radix})"));
            let text = string_text(&interpreter, value);
            for prefix in ["#b", "#o", "#d", "#x"] {
                assert!(!text.contains(prefix), "{x} in radix {radix}: {text}");
            }
            let read_back = flonum(
                &mut interpreter,
                &format!("(string->number (number->string {x} {radix}) {radix})"),
            );
            if expected.is_nan() {
                assert!(read_back.is_nan(), "{x} in radix {radix}: {text}");
            } else {
                assert_eq!(
                    read_back.to_bits(),
                    expected.to_bits(),
                    "{x} in radix {radix}: {text}"
                );
            }
        }
    }
    assert_errors(
        &mut interpreter,
        &[
            ("(number->string 255 10.0)", "invalid radix", &["10.0"]),
            ("(number->string 255 'a)", "invalid radix", &["a"]),
            ("(number->string 'a 3)", "not a number", &["a"]),
        ],
    );
}

#[test]
fn string_to_number_shares_the_reader() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(string->number \"100\")", "100"),
            ("(string->number \"100\" 16)", "256"),
            ("(string->number \"#o17\" 16)", "15"),
            ("(string->number \"1e2\")", "100.0"),
            ("(string->number \"1e2\" 16)", "482"),
            ("(string->number \"1/2\")", "0.5"),
            ("(string->number \"#e1.5\")", "1.5"),
            ("(string->number \"-17\" 8)", "-15"),
            ("(string->number \"#i10\" 2)", "2.0"),
            ("(string->number \"-nan.0\" 2)", "-nan.0"),
            ("(string->number \"1 2\")", "#f"),
            ("(string->number \"abc\")", "#f"),
            ("(string->number \"\")", "#f"),
            ("(string->number \"1+2i\")", "#f"),
            ("(string->number \"99999999999999999999\")", "#f"),
            ("(string->number \"#e+inf.0\")", "#f"),
            ("(string->number \"1.5\" 16)", "#f"),
            ("(string->number \"12\" 2)", "#f"),
        ],
    );
}

#[test]
fn numeric_procedures_allocate_nothing() {
    for call in [
        "(number? 1)",
        "(complex? 1.5)",
        "(real? 'a)",
        "(rational? 1.5)",
        "(integer? 2.0)",
        "(exact? 1)",
        "(inexact? 1.0)",
        "(exact-integer? 1)",
        "(= 1 1.0 1 1.0 1 1.0 1 1.0)",
        "(< 1 2.0 3 4.0 5 6.0 7 8.0)",
        "(> 8 7.0 6 5.0 4 3.0 2 1.0)",
        "(<= 1 2.0 3)",
        "(>= 3 2.0 1)",
        "(zero? 0.0)",
        "(positive? 1)",
        "(negative? -1.0)",
        "(max 1 2.0 3)",
        "(min 1 2.0 3)",
        "(+ 1 2.5 3)",
        "(* 2 3.5 4)",
        "(- 7)",
        "(- 1 2.0 3)",
        "(/ 1 3)",
        "(/ 9007199254740993 2)",
        "(/ 6 3 2.0)",
        "(abs -1.5)",
        "(square 3)",
        "(inexact 3)",
        "(exact 3.0)",
        "(odd? 3)",
        "(even? 4.0)",
        "(quotient 7 2)",
        "(remainder -7 2.0)",
        "(modulo -7 2)",
        "(floor-quotient -7 2.0)",
        "(floor-remainder 7 -2)",
        "(truncate-quotient 7 -2)",
        "(truncate-remainder -7.0 2)",
        "(gcd 12 18 8.0)",
        "(lcm 4 6 10)",
        "(numerator 0.75)",
        "(denominator 0.75)",
        "(floor 1.5)",
        "(ceiling 1.5)",
        "(truncate -1.5)",
        "(round 2.5)",
        "(rationalize 3 1)",
        "(rationalize 9223372036854775807 3)",
        "(rationalize .3 .1)",
        "(expt 2 10)",
        "(expt 2 -3)",
        "(expt -1 9223372036854775807)",
        "(expt 3 39)",
        "(expt 1.0000001 1000000000)",
        "(string->number \"100\" 16)",
        "(string->number \"1/3\")",
        "(finite? 1.0)",
        "(infinite? 1)",
        "(nan? +nan.0)",
        "(exp 1)",
        "(log 2)",
        "(log 100 10)",
        "(sin 1)",
        "(cos 1)",
        "(tan 1)",
        "(asin 0.5)",
        "(acos 0.5)",
        "(atan 1)",
        "(atan 1 2)",
        "(sqrt 16)",
        "(sqrt 2)",
        "(sqrt -4)",
    ] {
        let mut interpreter = Interpreter::new();
        assert_allocation_independent_of_count(&mut interpreter, call);
    }
}

/// The `write` text of the list of the values `call` delivers.
fn delivered(interpreter: &mut Interpreter, call: &str) -> String {
    let value = eval(
        interpreter,
        &format!("(call-with-values (lambda () {call}) list)"),
    );
    printed(
        interpreter.heap(),
        interpreter.symbols(),
        value,
        PrintMode::Write,
    )
}

#[test]
fn floor_and_truncate_division_deliver_quotient_then_remainder() {
    let mut interpreter = Interpreter::new();
    for (call, expected) in [
        ("(floor/ 5 2)", "(2 1)"),
        ("(floor/ -5 2)", "(-3 1)"),
        ("(floor/ 5 -2)", "(-3 -1)"),
        ("(floor/ -5 -2)", "(2 -1)"),
        ("(truncate/ 5 2)", "(2 1)"),
        ("(truncate/ -5 2)", "(-2 -1)"),
        ("(truncate/ 5 -2)", "(-2 1)"),
        ("(truncate/ -5 -2)", "(2 -1)"),
        ("(truncate/ -5.0 2)", "(-2.0 -1.0)"),
    ] {
        assert_eq!(
            delivered(&mut interpreter, call),
            datum_text(expected),
            "{call}"
        );
    }
    let operand = |n: i64, inexact: bool| {
        if inexact {
            format!("{n}.0")
        } else {
            n.to_string()
        }
    };
    for n1 in -7..=7 {
        for n2 in [-3, -2, -1, 1, 2, 3] {
            for (inexact1, inexact2) in [(false, false), (true, false), (false, true), (true, true)]
            {
                let (a, b) = (operand(n1, inexact1), operand(n2, inexact2));
                for rounding in ["floor", "truncate"] {
                    let call = format!("({rounding}/ {a} {b})");
                    let pair = eval(
                        &mut interpreter,
                        &format!(
                            "(list ({rounding}-quotient {a} {b}) ({rounding}-remainder {a} {b}))"
                        ),
                    );
                    let expected = printed(
                        interpreter.heap(),
                        interpreter.symbols(),
                        pair,
                        PrintMode::Write,
                    );
                    assert_eq!(delivered(&mut interpreter, &call), expected, "{call}");
                }
            }
        }
    }
    assert_raises(
        &mut interpreter,
        "(floor/ 1 0)",
        "division by zero",
        &["1", "0"],
    );
    assert_raises(
        &mut interpreter,
        "(truncate/ 1 0)",
        "division by zero",
        &["1", "0"],
    );
    assert_raises(
        &mut interpreter,
        "(floor/ 1.5 1)",
        "not an integer",
        &["1.5"],
    );
    assert_raises(
        &mut interpreter,
        "(truncate/ -9223372036854775808 -1)",
        "exact integer overflow",
        &["-9223372036854775808", "-1"],
    );
}

#[test]
fn exact_integer_sqrt_delivers_root_and_rest() {
    let mut interpreter = Interpreter::new();
    let cases: [(i64, i64, i64); 5] = [
        (0, 0, 0),
        (4, 2, 0),
        (5, 2, 1),
        (17, 4, 1),
        (i64::MAX, 3_037_000_499, 5_928_526_806),
    ];
    for (k, root, rest) in cases {
        let (k, root, rest) = (i128::from(k), i128::from(root), i128::from(rest));
        assert_eq!(k, root * root + rest, "{k}");
        assert!(k < (root + 1) * (root + 1), "{k}");
        assert_eq!(
            delivered(&mut interpreter, &format!("(exact-integer-sqrt {k})")),
            format!("({root} {rest})"),
            "{k}"
        );
    }
    for k in ["-1", "4.0", "2.5"] {
        assert_raises(
            &mut interpreter,
            &format!("(exact-integer-sqrt {k})"),
            "not an exact non-negative integer",
            &[k],
        );
    }
}
