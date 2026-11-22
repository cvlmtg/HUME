use crate::interpreter::Interpreter;
use crate::testing::{
    assert_allocation_independent_of_count, assert_bound, assert_values, eval_error, irritant_texts,
};

const UNARY: &[&str] = &[
    "char?",
    "char-alphabetic?",
    "char-numeric?",
    "char-whitespace?",
    "char-upper-case?",
    "char-lower-case?",
    "digit-value",
    "char->integer",
    "integer->char",
    "char-upcase",
    "char-downcase",
    "char-foldcase",
];

const COMPARISONS: &[&str] = &[
    "char=?",
    "char<?",
    "char>?",
    "char<=?",
    "char>=?",
    "char-ci=?",
    "char-ci<?",
    "char-ci>?",
    "char-ci<=?",
    "char-ci>=?",
];

#[test]
fn character_procedures_are_bound() {
    let names: Vec<&str> = UNARY.iter().chain(COMPARISONS).copied().collect();
    assert_eq!(names.len(), 22);
    assert_bound(&names);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        let too_few_and_many = UNARY
            .iter()
            .flat_map(|name| [format!("({name})"), format!("({name} #\\a #\\a)")])
            .chain(
                COMPARISONS
                    .iter()
                    .flat_map(|name| [format!("({name})"), format!("({name} #\\a)")]),
            );
        for source in too_few_and_many {
            let error = eval_error(&mut interpreter, &source);
            assert_eq!(error.message(), "wrong number of arguments", "{source}");
        }
    }
}

#[test]
fn character_comparisons_follow_section_6_6() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(char? #\\a)", "#t"),
            ("(char? \"a\")", "#f"),
            ("(char? 97)", "#f"),
            ("(char=? #\\a #\\a)", "#t"),
            ("(char=? #\\a #\\A)", "#f"),
            ("(char=? #\\a #\\a #\\a)", "#t"),
            ("(char=? #\\a #\\a #\\b)", "#f"),
            ("(char<? #\\a #\\b)", "#t"),
            ("(char<? #\\a #\\a)", "#f"),
            ("(char<? #\\b #\\a)", "#f"),
            ("(char<? #\\a #\\b #\\c)", "#t"),
            ("(char<? #\\a #\\c #\\b)", "#f"),
            ("(char<? #\\a #\\b #\\b)", "#f"),
            ("(char<? #\\xFFFF #\\x10000 #\\x10FFFF)", "#t"),
            ("(char>? #\\b #\\a)", "#t"),
            ("(char>? #\\a #\\a)", "#f"),
            ("(char>? #\\a #\\b)", "#f"),
            ("(char>? #\\c #\\b #\\a)", "#t"),
            ("(char>? #\\c #\\a #\\b)", "#f"),
            ("(char<=? #\\a #\\a)", "#t"),
            ("(char<=? #\\b #\\a)", "#f"),
            ("(char<=? #\\a #\\b #\\b)", "#t"),
            ("(char<=? #\\a #\\c #\\b)", "#f"),
            ("(char>=? #\\b #\\b)", "#t"),
            ("(char>=? #\\a #\\b)", "#f"),
            ("(char>=? #\\c #\\b #\\b)", "#t"),
            ("(char>=? #\\c #\\a #\\b)", "#f"),
            ("(char-ci=? #\\a #\\A)", "#t"),
            ("(char-ci=? #\\a #\\A #\\a)", "#t"),
            ("(char-ci=? #\\a #\\b)", "#f"),
            ("(char-ci=? #\\a #\\A #\\b)", "#f"),
            ("(char-ci=? #\\x3C2 #\\x3C3 #\\x3A3)", "#t"),
            ("(char-ci=? #\\x1E9E #\\xDF)", "#t"),
            ("(char-ci=? #\\xDF #\\s)", "#f"),
            ("(char-ci=? #\\x130 #\\i)", "#f"),
            ("(char-ci<? #\\a #\\B #\\c)", "#t"),
            ("(char-ci<? #\\A #\\a)", "#f"),
            ("(char-ci<? #\\b #\\A)", "#f"),
            ("(char-ci>? #\\c #\\B #\\a)", "#t"),
            ("(char-ci>? #\\A #\\b)", "#f"),
            ("(char-ci>? #\\a #\\A)", "#f"),
            ("(char-ci<=? #\\a #\\B #\\b)", "#t"),
            ("(char-ci<=? #\\A #\\a)", "#t"),
            ("(char-ci<=? #\\b #\\A)", "#f"),
            ("(char-ci>=? #\\b #\\B #\\a)", "#t"),
            ("(char-ci>=? #\\a #\\A)", "#t"),
            ("(char-ci>=? #\\A #\\b)", "#f"),
        ],
    );
    for (source, irritant) in [
        ("(char<? #\\a #\\b 'x)", "x"),
        ("(char<? #\\b #\\a 'x)", "x"),
        ("(char-ci=? #\\a #\\b 'x)", "x"),
        ("(char>? 1 #\\a)", "1"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "not a character", "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), [irritant], "{source}");
    }
}

#[test]
fn character_classes_follow_unicode_properties() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(char-alphabetic? #\\a)", "#t"),
            ("(char-alphabetic? #\\x3BB)", "#t"),
            ("(char-alphabetic? #\\x0E50)", "#f"),
            ("(char-alphabetic? #\\space)", "#f"),
            ("(char-numeric? #\\0)", "#t"),
            ("(char-numeric? #\\x0664)", "#t"),
            ("(char-numeric? #\\x0E50)", "#t"),
            ("(char-numeric? #\\x1D7CE)", "#t"),
            ("(char-numeric? #\\xB2)", "#f"),
            ("(char-numeric? #\\xBD)", "#f"),
            ("(char-numeric? #\\x2160)", "#f"),
            ("(char-numeric? #\\a)", "#f"),
            ("(char-whitespace? #\\space)", "#t"),
            ("(char-whitespace? #\\tab)", "#t"),
            ("(char-whitespace? #\\x1680)", "#t"),
            ("(char-whitespace? #\\x3000)", "#t"),
            ("(char-whitespace? #\\_)", "#f"),
            ("(char-upper-case? #\\A)", "#t"),
            ("(char-upper-case? #\\x39B)", "#t"),
            ("(char-upper-case? #\\a)", "#f"),
            ("(char-upper-case? #\\3)", "#f"),
            ("(char-lower-case? #\\a)", "#t"),
            ("(char-lower-case? #\\x3BB)", "#t"),
            ("(char-lower-case? #\\A)", "#f"),
            ("(char-lower-case? #\\3)", "#f"),
            ("(digit-value #\\3)", "3"),
            ("(digit-value #\\x0664)", "4"),
            ("(digit-value #\\x0AE6)", "0"),
            ("(digit-value #\\x1D7FF)", "9"),
            ("(digit-value #\\x0EA6)", "#f"),
            ("(digit-value #\\xB2)", "#f"),
            ("(digit-value #\\a)", "#f"),
        ],
    );
}

#[test]
fn integers_convert_to_scalar_values_only() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(char->integer #\\a)", "97"),
            ("(char->integer #\\x10FFFF)", "1114111"),
            ("(char->integer #\\x0)", "0"),
            ("(integer->char 97)", "#\\a"),
            ("(integer->char #xD7FF)", "#\\xD7FF"),
            ("(integer->char #xE000)", "#\\xE000"),
            ("(integer->char #x10FFFF)", "#\\x10FFFF"),
            ("(integer->char 0)", "#\\x0"),
        ],
    );
    for (source, irritant) in [
        ("(integer->char -1)", "-1"),
        ("(integer->char #xD800)", "55296"),
        ("(integer->char #xDFFF)", "57343"),
        ("(integer->char #x110000)", "1114112"),
        ("(integer->char 65.0)", "65.0"),
        ("(integer->char 'a)", "a"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "not a Unicode scalar value", "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), [irritant], "{source}");
    }
}

#[test]
fn case_procedures_map_one_character_to_one() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(char-upcase #\\a)", "#\\A"),
            ("(char-upcase #\\A)", "#\\A"),
            ("(char-upcase #\\x3BB)", "#\\x39B"),
            ("(char-upcase #\\xDF)", "#\\xDF"),
            ("(char-upcase #\\x1F80)", "#\\x1F88"),
            ("(char-upcase #\\x1FB3)", "#\\x1FBC"),
            ("(char-upcase #\\3)", "#\\3"),
            ("(char-downcase #\\A)", "#\\a"),
            ("(char-downcase #\\a)", "#\\a"),
            ("(char-downcase #\\x39B)", "#\\x3BB"),
            ("(char-downcase #\\x130)", "#\\i"),
            ("(char-foldcase #\\A)", "#\\a"),
            ("(char-foldcase #\\x39B)", "#\\x3BB"),
            ("(char-foldcase #\\x1E9E)", "#\\xDF"),
            ("(char-foldcase #\\x3C2)", "#\\x3C3"),
            ("(char-foldcase #\\x130)", "#\\x130"),
        ],
    );
}

#[test]
fn character_procedures_reject_non_characters() {
    let mut interpreter = Interpreter::new();
    let one_character = UNARY
        .iter()
        .filter(|name| !matches!(**name, "char?" | "integer->char"));
    let sources = one_character.map(|name| format!("({name} 1)")).chain(
        COMPARISONS
            .iter()
            .flat_map(|name| [format!("({name} 1 #\\a)"), format!("({name} #\\a 1)")]),
    );
    for source in sources {
        let error = eval_error(&mut interpreter, &source);
        assert_eq!(error.message(), "not a character", "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), ["1"], "{source}");
    }
}

#[test]
fn character_procedures_allocate_nothing() {
    let mut interpreter = Interpreter::new();
    let calls = UNARY
        .iter()
        .map(|name| match *name {
            "integer->char" => format!("({name} 955)"),
            "digit-value" => format!("({name} #\\x0664)"),
            _ => format!("({name} #\\x3BB)"),
        })
        .chain(
            COMPARISONS
                .iter()
                .map(|name| format!("({name} #\\a #\\B #\\x3BB)")),
        );
    for call in calls {
        assert_allocation_independent_of_count(&mut interpreter, &call);
    }
}
