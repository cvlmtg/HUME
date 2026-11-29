use std::iter;

use crate::heap::Units;
use crate::interpreter::Interpreter;
use crate::testing::{
    as_fixnum, assert_allocation_independent_of_count, assert_bound, assert_values, eval,
    eval_error, irritant_texts, string_text, wide_string_source,
};
use crate::value::Value;

const COMPARISONS: &[&str] = &[
    "string=?",
    "string<?",
    "string>?",
    "string<=?",
    "string>=?",
    "string-ci=?",
    "string-ci<?",
    "string-ci>?",
    "string-ci<=?",
    "string-ci>=?",
];

/// Each procedure with the fewest and the most arguments it accepts.
const ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("string?", 1, Some(1)),
    ("make-string", 1, Some(2)),
    ("string", 0, None),
    ("string-length", 1, Some(1)),
    ("string-ref", 2, Some(2)),
    ("string-upcase", 1, Some(1)),
    ("string-downcase", 1, Some(1)),
    ("string-foldcase", 1, Some(1)),
    ("string-copy", 1, Some(3)),
    ("substring", 3, Some(3)),
    ("string-append", 0, None),
    ("string->list", 1, Some(3)),
    ("list->string", 1, Some(1)),
    ("string-set!", 3, Some(3)),
    ("string-fill!", 2, Some(4)),
    ("string-copy!", 3, Some(5)),
];

#[test]
fn string_procedures_are_bound() {
    let comparisons = COMPARISONS.iter().map(|&name| (name, 2, None));
    let procedures: Vec<_> = ARITIES.iter().copied().chain(comparisons).collect();
    let names: Vec<&str> = procedures.iter().map(|&(name, ..)| name).collect();
    assert_eq!(names.len(), 26);
    assert_bound(&names);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for &(name, min, max) in &procedures {
            let too_few = min.checked_sub(1);
            let too_many = max.map(|max| max + 1);
            for count in too_few.into_iter().chain(too_many) {
                let source = format!("({name}{})", " \"a\"".repeat(count));
                let error = eval_error(&mut interpreter, &source);
                assert_eq!(error.message(), "wrong number of arguments", "{source}");
            }
        }
    }
}

#[test]
fn strings_follow_section_6_7() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(string? \"\")", "#t"),
            ("(string? #\\a)", "#f"),
            ("(string? 'a)", "#f"),
            ("(make-string 0)", "\"\""),
            ("(make-string 2)", "\"  \""),
            ("(make-string 3 #\\λ)", "\"λλλ\""),
            ("(string)", "\"\""),
            ("(string #\\a #\\λ #\\x1D538)", "\"aλ𝔸\""),
            ("(string-length \"\")", "0"),
            ("(string-length \"abc\")", "3"),
            ("(string-length \"aλ€𝔸\")", "4"),
            ("(string-ref \"abc\" 0)", "#\\a"),
            ("(string-ref \"aλ€𝔸\" 1)", "#\\λ"),
            ("(string-ref \"aλ€𝔸\" 2)", "#\\x20AC"),
            ("(string-ref \"aλ€𝔸\" 3)", "#\\x1D538"),
            ("(string=? \"a\" \"a\")", "#t"),
            ("(string=? \"a\" \"a\" \"b\")", "#f"),
            ("(string=? \"\" \"\" \"\")", "#t"),
            ("(string<? \"a\" \"b\" \"c\")", "#t"),
            ("(string<? \"a\" \"a\")", "#f"),
            ("(string<? \"ab\" \"abc\")", "#t"),
            ("(string<? \"abc\" \"ab\")", "#f"),
            ("(string>? \"b\" \"a\")", "#t"),
            ("(string<=? \"a\" \"a\" \"b\")", "#t"),
            ("(string>=? \"b\" \"b\" \"a\")", "#t"),
            ("(string>=? \"a\" \"b\")", "#f"),
            ("(string<? \"a\" \"λ\" \"𝔸\")", "#t"),
            ("(string<? \"€\" \"λ\")", "#f"),
            ("(string-append)", "\"\""),
            ("(string-append \"ab\")", "\"ab\""),
            ("(string-append \"ab\" \"λ\" \"\" \"c\")", "\"abλc\""),
            ("(string->list \"\")", "()"),
            ("(string->list \"abc\")", "(#\\a #\\b #\\c)"),
            ("(string->list \"aλ€c\" 1)", "(#\\λ #\\x20AC #\\c)"),
            ("(string->list \"aλ€c\" 1 3)", "(#\\λ #\\x20AC)"),
            ("(string->list \"abc\" 3)", "()"),
            ("(list->string '())", "\"\""),
            ("(list->string (list #\\a #\\λ #\\b))", "\"aλb\""),
            ("(string-copy \"abc\")", "\"abc\""),
            ("(string-copy \"abc\" 1)", "\"bc\""),
            ("(string-copy \"abc\" 1 2)", "\"b\""),
            ("(string-copy \"abc\" 3)", "\"\""),
            ("(substring \"aλb€c\" 1 4)", "\"λb€\""),
            ("(substring \"abc\" 1 1)", "\"\""),
            ("(let ((s \"abc\")) (eq? s (string-copy s)))", "#f"),
            ("(let ((s \"abc\")) (eq? s (string-copy s 0)))", "#f"),
            ("(let ((s \"abc\")) (eq? s (string-append s)))", "#f"),
            ("(let ((s \"abc\")) (eq? s (substring s 0 3)))", "#f"),
        ],
    );
}

#[test]
fn equal_texts_compare_equal_at_any_width() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        r#"(define (written-back text c) (let ((s (string-copy text))) (string-set! s 0 c) s))
           (define ab-bmp (written-back "λb" #\a))
           (define ab-wide (written-back "\x1F700;b" #\a))
           (define a-lambda-wide (written-back "\x1F700;λ" #\a))"#,
    );
    let width = |interpreter: &mut Interpreter, source: &str| {
        let Value::String(string) = eval(interpreter, source) else {
            panic!("{source} is a string");
        };
        match interpreter.heap().string(string).0 {
            Units::Ascii(_) => "ascii",
            Units::Bmp(_) => "bmp",
            Units::Wide(_) => "wide",
        }
    };
    let mut cases = Vec::new();
    for (widened, narrower) in [
        ("ab-bmp", "\"ab\""),
        ("ab-wide", "\"ab\""),
        ("ab-wide", "ab-bmp"),
        ("a-lambda-wide", "\"aλ\""),
    ] {
        assert_ne!(
            width(&mut interpreter, widened),
            width(&mut interpreter, narrower),
            "{widened} and {narrower} are stored at different widths"
        );
        for (a, b) in [(widened, narrower), (narrower, widened)] {
            cases.push((format!("(string=? {a} {b})"), "#t"));
            cases.push((format!("(equal? {a} {b})"), "#t"));
            cases.push((format!("(string<? {a} {b})"), "#f"));
            cases.push((format!("(string>? {a} {b})"), "#f"));
            cases.push((format!("(string-ci=? {a} {b})"), "#t"));
        }
    }
    for widened in ["ab-bmp", "ab-wide"] {
        cases.push((format!("(string<? \"aa\" {widened})"), "#t"));
        cases.push((format!("(string<? {widened} \"aa\")"), "#f"));
        cases.push((format!("(string>? {widened} \"aa\")"), "#t"));
        cases.push((format!("(equal? {widened} \"aa\")"), "#f"));
    }
    let cases: Vec<(&str, &str)> = cases
        .iter()
        .map(|(source, expected)| (source.as_str(), *expected))
        .collect();
    assert_values(&mut interpreter, &cases);
}

#[test]
fn string_procedures_narrow_every_argument() {
    const NOT_A_STRING: &str = "not a string";
    const NOT_A_CHARACTER: &str = "not a character";
    const NOT_AN_INDEX: &str = "not an exact non-negative integer";
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define circular (list #\\a #\\b)) (set-cdr! (cdr circular) circular) \
         (define s (make-string 3 #\\a))",
    );
    let mut cases: Vec<(String, &str, &str)> = Vec::new();
    for name in [
        "string-length",
        "string-upcase",
        "string-downcase",
        "string-foldcase",
        "string->list",
        "string-copy",
    ] {
        cases.push((format!("({name} 1)"), NOT_A_STRING, "1"));
    }
    for name in COMPARISONS {
        cases.push((format!("({name} 1 \"a\")"), NOT_A_STRING, "1"));
        cases.push((format!("({name} \"a\" 1)"), NOT_A_STRING, "1"));
        cases.push((format!("({name} \"a\" \"b\" 1)"), NOT_A_STRING, "1"));
    }
    cases.push(("(string<? \"b\" \"a\" 1)".to_owned(), NOT_A_STRING, "1"));
    cases.push(("(string=? \"a\" \"b\" 1)".to_owned(), NOT_A_STRING, "1"));
    for (source, message, irritant) in [
        ("(string-ref 1 0)", NOT_A_STRING, "1"),
        ("(string-append 1 \"a\")", NOT_A_STRING, "1"),
        ("(string-append \"a\" 1)", NOT_A_STRING, "1"),
        ("(substring 1 0 1)", NOT_A_STRING, "1"),
        ("(string-set! 1 0 #\\a)", NOT_A_STRING, "1"),
        ("(string-fill! 1 #\\a)", NOT_A_STRING, "1"),
        ("(string-copy! 1 0 \"a\")", NOT_A_STRING, "1"),
        ("(string-copy! s 0 1)", NOT_A_STRING, "1"),
        ("(string-set! s 0 1)", NOT_A_CHARACTER, "1"),
        ("(string-fill! s 1)", NOT_A_CHARACTER, "1"),
        ("(string #\\a 1)", NOT_A_CHARACTER, "1"),
        ("(string 1)", NOT_A_CHARACTER, "1"),
        ("(make-string 2 1)", NOT_A_CHARACTER, "1"),
        ("(make-string 'a 1)", NOT_AN_INDEX, "a"),
        ("(list->string '(#\\a 1))", NOT_A_CHARACTER, "1"),
        ("(list->string 5)", "not a list", "5"),
        (
            "(list->string '(#\\a . #\\b))",
            "not a list",
            "(#\\a . #\\b)",
        ),
    ] {
        cases.push((source.to_owned(), message, irritant));
    }
    for index in ["'a", "-1", "1.0"] {
        let irritant = index.trim_start_matches('\'');
        for source in [
            format!("(make-string {index})"),
            format!("(make-string {index} #\\a)"),
            format!("(string-ref \"abc\" {index})"),
            format!("(substring \"abc\" {index} 1)"),
            format!("(substring \"abc\" 0 {index})"),
            format!("(string-copy \"abc\" {index})"),
            format!("(string-copy \"abc\" 0 {index})"),
            format!("(string->list \"abc\" {index})"),
            format!("(string->list \"abc\" 0 {index})"),
            format!("(string-set! s {index} #\\a)"),
            format!("(string-fill! s #\\a {index})"),
            format!("(string-fill! s #\\a 0 {index})"),
            format!("(string-copy! s {index} \"a\")"),
            format!("(string-copy! s 0 \"a\" {index})"),
            format!("(string-copy! s 0 \"a\" 0 {index})"),
        ] {
            cases.push((source, NOT_AN_INDEX, irritant));
        }
    }
    for (source, message, irritant) in &cases {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), *message, "{source}");
        assert_eq!(
            irritant_texts(&interpreter, &error),
            [*irritant],
            "{source}"
        );
    }
    let error = eval_error(&mut interpreter, "(list->string circular)");
    assert_eq!(error.message(), "circular list");
}

#[test]
fn case_procedures_return_new_strings() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(string-upcase \"ßa\")", "\"SSA\""),
            ("(string-downcase \"ΜΈΛΟΣ\")", "\"μέλος\""),
            ("(string-foldcase \"ΜΈΛΟΣ\")", "\"μέλοσ\""),
            ("(string-upcase \"ǰ\")", "\"J\u{30C}\""),
            ("(string-downcase \"İ\")", "\"i\u{307}\""),
            ("(string-downcase \"ΑΣ Σ\")", "\"ας σ\""),
            ("(string-foldcase \"Straße\")", "\"strasse\""),
            ("(string-upcase \"\")", "\"\""),
            ("(let ((s \"ABC\")) (eq? s (string-upcase s)))", "#f"),
            ("(let ((s \"abc\")) (eq? s (string-downcase s)))", "#f"),
            ("(let ((s \"abc\")) (eq? s (string-foldcase s)))", "#f"),
        ],
    );
}

#[test]
fn case_insensitive_comparisons_fold_fully() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(string-ci<? \"ΑΒΓ\" \"αβγδ\")", "#t"),
            ("(string-ci=? \"Strasse\" \"Straße\")", "#t"),
            ("(string-ci=? \"ΣΑΣ\" \"σας\")", "#t"),
            ("(string-ci=? \"abc\" \"ABC\" \"aBc\")", "#t"),
            ("(string-ci=? \"abc\" \"ABD\")", "#f"),
            ("(string-ci>? \"B\" \"a\")", "#t"),
            ("(string-ci<=? \"A\" \"a\" \"B\")", "#t"),
            ("(string-ci>=? \"A\" \"b\")", "#f"),
        ],
    );
}

#[test]
fn ranges_follow_section_1_3_3() {
    let mut interpreter = Interpreter::new();
    for (source, irritants) in [
        ("(substring \"abc\" 2 1)", ["2", "\"abc\""]),
        ("(substring \"abc\" 0 4)", ["4", "\"abc\""]),
        ("(string-copy \"abc\" 0 4)", ["4", "\"abc\""]),
        ("(string-copy \"abc\" 4)", ["4", "\"abc\""]),
        ("(string->list \"abc\" 4)", ["4", "\"abc\""]),
        ("(string->list \"abc\" 2 4)", ["4", "\"abc\""]),
        ("(string->list \"abc\" 3 2)", ["3", "\"abc\""]),
        ("(string-ref \"abc\" 3)", ["3", "\"abc\""]),
        ("(string-ref \"\" 0)", ["0", "\"\""]),
        ("(string-ref \"aλ\" 2)", ["2", "\"aλ\""]),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "index out of range", "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), irritants, "{source}");
    }
    let error = eval_error(&mut interpreter, "(string-ref \"abc\" -1)");
    assert_eq!(error.message(), "not an exact non-negative integer");
    assert_eq!(irritant_texts(&interpreter, &error), ["-1"]);
}

#[test]
fn the_first_offending_argument_is_the_one_reported() {
    const NOT_A_STRING: &str = "not a string";
    const NOT_AN_INDEX: &str = "not an exact non-negative integer";
    const OUT_OF_RANGE: &str = "index out of range";
    let mut interpreter = Interpreter::new();
    for (source, message, irritant) in [
        ("(string-copy 1 'a 'b)", NOT_A_STRING, "1"),
        ("(string-copy \"abc\" 'a 'b)", NOT_AN_INDEX, "a"),
        ("(string-copy \"abc\" 9 'b)", NOT_AN_INDEX, "b"),
        ("(substring \"abc\" 2 'b)", NOT_AN_INDEX, "b"),
        ("(substring 1 'a 'b)", NOT_A_STRING, "1"),
        ("(string->list \"abc\" -1 9)", NOT_AN_INDEX, "-1"),
        ("(string->list \"abc\" 9 -1)", NOT_AN_INDEX, "-1"),
        ("(string-copy \"abc\" 3 9)", OUT_OF_RANGE, "9"),
        ("(string->list \"abc\" 4 9)", OUT_OF_RANGE, "9"),
        ("(string-ref 1 'a)", NOT_A_STRING, "1"),
        ("(string-ref \"abc\" 'a)", NOT_AN_INDEX, "a"),
        ("(make-string 'a 'b)", NOT_AN_INDEX, "a"),
        ("(string-append 1 'a)", NOT_A_STRING, "1"),
        ("(string #\\a 1 'a)", "not a character", "1"),
        ("(string<? 1 2)", NOT_A_STRING, "1"),
        ("(string-ci<? \"a\" 'a 1)", NOT_A_STRING, "a"),
        ("(string-set! \"abc\" 5 #\\x)", OUT_OF_RANGE, "5"),
        ("(string-set! \"abc\" 0 1)", "not a character", "1"),
        ("(string-fill! \"abc\" #\\x 4)", OUT_OF_RANGE, "4"),
        ("(string-copy! \"abc\" 0 'x)", NOT_A_STRING, "x"),
        ("(string-copy! 1 'a 'x)", NOT_A_STRING, "1"),
        ("(string-copy! \"abc\" 'a 'x)", NOT_AN_INDEX, "a"),
        ("(string-fill! 1 'a 'b)", NOT_A_STRING, "1"),
        ("(string-fill! \"abc\" 'a 'b)", "not a character", "a"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert_eq!(
            irritant_texts(&interpreter, &error)[0],
            irritant,
            "{source}"
        );
    }
}

/// What calling the global thunk `name` returns, and how many characters
/// widening strings converted during the call.
fn widen_steps(interpreter: &mut Interpreter, name: &str) -> (Value, usize) {
    let thunk = eval(interpreter, name);
    let before = interpreter.heap().stats.widen_steps.get();
    let result = interpreter
        .call(thunk, &[])
        .unwrap_or_else(|error| panic!("{name}: {error:?}"));
    (result, interpreter.heap().stats.widen_steps.get() - before)
}

#[test]
fn widening_a_string_takes_one_conversion_per_width() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (set-every s c)
           (let loop ((i 0))
             (if (< i (string-length s))
                 (begin (string-set! s i c) (loop (+ i 1)))))
           s)",
    );
    for n in [1000, 10_000] {
        eval(
            &mut interpreter,
            &format!(
                "(define s{n} (make-string {n} #\\a)) \
                 (define (to-bmp{n}) (set-every s{n} #\\λ)) \
                 (define (to-wide{n}) (set-every s{n} #\\x1F700))"
            ),
        );
        let (value, to_bmp) = widen_steps(&mut interpreter, &format!("to-bmp{n}"));
        assert_eq!(string_text(&interpreter, value), "λ".repeat(n));
        let (value, to_wide) = widen_steps(&mut interpreter, &format!("to-wide{n}"));
        assert_eq!(string_text(&interpreter, value), "\u{1F700}".repeat(n));
        assert!(to_bmp + to_wide <= 2 * n, "{n}: {to_bmp} + {to_wide}");
    }
}

#[test]
fn writes_that_fit_the_width_never_widen() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define ascii (make-string 100 #\\a)) \
         (define bmp (make-string 100 #\\λ)) \
         (define (ascii-set) (string-set! ascii 99 #\\b)) \
         (define (ascii-fill) (string-fill! ascii #\\c 10 90)) \
         (define (ascii-copy) (string-copy! ascii 5 \"xyz\")) \
         (define (bmp-set) (string-set! bmp 99 #\\a)) \
         (define (bmp-fill) (string-fill! bmp #\\€ 10 90)) \
         (define (bmp-copy) (string-copy! bmp 5 \"aλ€\"))",
    );
    for name in [
        "ascii-set",
        "ascii-fill",
        "ascii-copy",
        "bmp-set",
        "bmp-fill",
        "bmp-copy",
    ] {
        assert_eq!(widen_steps(&mut interpreter, name).1, 0, "{name}");
    }
}

#[test]
fn an_indexed_loop_reads_every_character() {
    let mut interpreter = Interpreter::new();
    for n in [1000, 10_000] {
        let read = eval(
            &mut interpreter,
            &format!(
                "(let ((s {}))
                   (let loop ((i (- (string-length s) 1)) (read '()))
                     (if (< i 0) (list->string read) (loop (- i 1) (cons (string-ref s i) read)))))",
                wide_string_source(n)
            ),
        );
        let expected: String = iter::once('λ').chain(iter::repeat_n('a', n - 1)).collect();
        assert_eq!(string_text(&interpreter, read), expected, "{n}");
    }
}

#[test]
fn list_to_string_walks_its_list_once() {
    let mut interpreter = Interpreter::new();
    let mut walks = Vec::new();
    for n in [1000, 10_000] {
        eval(
            &mut interpreter,
            &format!(
                "(define chars{n} (make-list {n} #\\a)) \
                 (define (from-list{n}) (list->string chars{n}))"
            ),
        );
        let thunk = eval(&mut interpreter, &format!("from-list{n}"));
        let before = interpreter.heap().stats.walk_steps.get();
        interpreter.call(thunk, &[]).expect("list->string returns");
        walks.push(interpreter.heap().stats.walk_steps.get() - before);
    }
    assert!(walks[1] <= 10 * walks[0] + 10, "{walks:?}");
}

#[test]
fn string_procedures_allocate_nothing() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define global (make-string 3 #\\a))");
    let comparisons = COMPARISONS
        .iter()
        .map(|name| format!("({name} \"a\" \"B\" \"λ\")"));
    for call in [
        "(string-ref \"aλb\" 1)".to_owned(),
        "(string-length \"aλb\")".to_owned(),
        "(string? \"a\")".to_owned(),
        "(string-set! global 1 #\\λ)".to_owned(),
    ]
    .into_iter()
    .chain(comparisons)
    {
        assert_allocation_independent_of_count(&mut interpreter, &call);
    }
}

#[test]
fn mutators_follow_section_6_7() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((s (make-string 3 #\\a))) (string-set! s 1 #\\b) s)",
                "\"aba\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-set! s 2 #\\λ) s)",
                "\"aaλ\"",
            ),
            (
                "(let ((s (string-copy \"λβγ\"))) (string-set! s 0 #\\a) s)",
                "\"aβγ\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-fill! s #\\b) s)",
                "\"bbb\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-fill! s #\\b 1) s)",
                "\"abb\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-fill! s #\\b 1 2) s)",
                "\"aba\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-fill! s #\\b 3) s)",
                "\"aaa\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-fill! s #\\λ 0 2) s)",
                "\"λλa\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-copy! s 0 \"xy\") s)",
                "\"xya\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-copy! s 1 \"xyz\" 1) s)",
                "\"ayz\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-copy! s 2 \"xyz\" 1 2) s)",
                "\"aay\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-copy! s 3 \"\") s)",
                "\"aaa\"",
            ),
            (
                "(let ((s (make-string 3 #\\a))) (string-copy! s 0 \"λ€\") s)",
                "\"λ€a\"",
            ),
        ],
    );
    for source in [
        "(string-set! (make-string 1) 0 #\\a)",
        "(string-fill! (make-string 1) #\\a)",
        "(string-copy! (make-string 1) 0 \"a\")",
    ] {
        let value = eval(&mut interpreter, source);
        assert!(matches!(value, Value::Unspecified), "{source}");
    }
}

#[test]
fn mutators_raise_on_literal_strings() {
    let mut interpreter = Interpreter::new();
    for source in [
        "(string-set! \"abc\" 0 #\\x)",
        "(string-fill! \"abc\" #\\x)",
        "(string-copy! \"abc\" 0 \"x\")",
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "immutable object", "{source}");
        assert_eq!(
            irritant_texts(&interpreter, &error),
            ["\"abc\""],
            "{source}"
        );
    }
    for builder in [
        "(make-string 3 #\\*)",
        "(string-copy \"abc\")",
        "(substring \"abc\" 0 3)",
        "(string-append \"ab\" \"c\")",
        "(string #\\a #\\b #\\c)",
        "(list->string (list #\\a #\\b #\\c))",
        "(string-downcase \"abc\")",
        "(string-upcase \"abc\")",
        "(string-foldcase \"abc\")",
    ] {
        let source = format!("(let ((s {builder})) (string-set! s 0 #\\?) (string-ref s 0))");
        assert_values(&mut interpreter, &[(&source, "#\\?")]);
    }
}

#[test]
fn string_copy_into_itself_handles_overlap() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((s (string-copy \"abcde\"))) (string-copy! s 1 s 0 2) s)",
                "\"aabde\"",
            ),
            (
                "(let ((s (string-copy \"abcde\"))) (string-copy! s 0 s 1 3) s)",
                "\"bccde\"",
            ),
            (
                "(let ((s (string-copy \"λβγδε\"))) (string-copy! s 1 s 0 2) s)",
                "\"λλβδε\"",
            ),
            (
                "(let ((s (string-copy \"λβγδε\"))) (string-copy! s 0 s 1 3) s)",
                "\"βγγδε\"",
            ),
        ],
    );
}

#[test]
fn width_changing_writes_keep_strings_exact() {
    let mut interpreter = Interpreter::new();
    for (source, expected) in [
        (
            "(let ((s (make-string 3 #\\a))) (string-set! s 1 #\\x1F700) s)",
            "a\u{1F700}a",
        ),
        (
            "(let ((s (string-copy \"λβγ\"))) (string-set! s 1 #\\a) s)",
            "λaγ",
        ),
        (
            "(let ((s (make-string 4 #\\a))) (string-fill! s #\\λ 1 3) s)",
            "aλλa",
        ),
        (
            "(let ((s (string-copy \"λλλ\"))) (string-fill! s #\\a) s)",
            "aaa",
        ),
        (
            "(let ((s (make-string 4 #\\a))) (string-copy! s 1 \"λ€\") s)",
            "aλ€a",
        ),
        (
            "(let ((s (string-copy \"λβγδ\"))) (string-copy! s 1 \"ab\") s)",
            "λabδ",
        ),
    ] {
        eval(&mut interpreter, &format!("(define s {source})"));
        let Value::String(handle) = eval(&mut interpreter, "s") else {
            panic!("{source} returns a string");
        };
        let heap = interpreter.heap();
        assert_eq!(heap.string(handle).to_str(), expected, "{source}");
        assert_eq!(
            heap.string(handle).is_ascii(),
            expected.is_ascii(),
            "{source}"
        );
        let length = as_fixnum(eval(&mut interpreter, "(string-length s)"));
        assert_eq!(length, expected.chars().count() as i64, "{source}");
        for (k, c) in expected.chars().enumerate() {
            let Value::Char(read) = eval(&mut interpreter, &format!("(string-ref s {k})")) else {
                panic!("string-ref returns a character");
            };
            assert_eq!(read, c, "{source} at {k}");
        }
    }
}

#[test]
fn failed_mutators_change_nothing() {
    const OUT_OF_RANGE: &str = "index out of range";
    const NOT_AN_INDEX: &str = "not an exact non-negative integer";
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define s (make-string 2 #\\a))");
    for (source, message, irritant) in [
        ("(string-copy! s 1 \"abc\")", OUT_OF_RANGE, "1"),
        ("(string-copy! s 3 \"\")", OUT_OF_RANGE, "3"),
        ("(string-copy! s 3 'x)", OUT_OF_RANGE, "3"),
        ("(string-copy! s 0 \"abc\" 0 4)", OUT_OF_RANGE, "4"),
        ("(string-fill! s #\\x 0 3)", OUT_OF_RANGE, "3"),
        ("(string-fill! s #\\x 2 1)", OUT_OF_RANGE, "2"),
        ("(string-set! s 5 1)", OUT_OF_RANGE, "5"),
        ("(string-copy! s 0 \"ab\" 0 'x)", NOT_AN_INDEX, "x"),
        ("(string-fill! s #\\x 0 'y)", NOT_AN_INDEX, "y"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert_eq!(
            irritant_texts(&interpreter, &error)[0],
            irritant,
            "{source}"
        );
        assert_values(&mut interpreter, &[("s", "\"aa\"")]);
    }
}
