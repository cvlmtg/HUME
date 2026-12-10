use super::libraries::assert_programs;
use super::*;
use crate::heap::Collection;
use crate::probes::{self, Probe};
use crate::testing::{
    SRFI_152_BUILDER_NAMES, SRFI_152_CALLBACK_FREE_NAMES, SRFI_152_SCAN_NAMES, assert_raises,
    defined, serve_libraries, string_text,
};

/// An interpreter that has imported `(srfi 152)`.
fn strings() -> Interpreter {
    defined("(import (srfi 152))")
}

#[test]
fn the_takes_and_drops_name_the_ends_of_a_string() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-take \"Pete Szilagyi\" 6)", "\"Pete S\""),
            ("(string-drop \"Pete Szilagyi\" 6)", "\"zilagyi\""),
            ("(string-take-right \"Beta rules\" 5)", "\"rules\""),
            ("(string-drop-right \"Beta rules\" 5)", "\"Beta \""),
            ("(string-take \"ab\" 0)", "\"\""),
            ("(string-drop \"ab\" 2)", "\"\""),
            ("(string-take-right \"ab\" 0)", "\"\""),
            ("(string-drop-right \"ab\" 2)", "\"\""),
            ("(string-take \"aλ😀b\" 3)", "\"aλ😀\""),
            ("(string-drop \"aλ😀b\" 2)", "\"😀b\""),
            ("(string-take-right \"aλ😀b\" 2)", "\"😀b\""),
            ("(string-drop-right \"aλ😀b\" 2)", "\"aλ\""),
        ],
    );
    for call in [
        "string-take",
        "string-drop",
        "string-take-right",
        "string-drop-right",
    ] {
        assert_raises(
            &mut interpreter,
            &format!("({call} \"foo\" 37)"),
            "index out of range",
            &["37", "\"foo\""],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} \"foo\" -1)"),
            "not an exact non-negative integer",
            &["-1"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} 'foo 1)"),
            "not a string",
            &["foo"],
        );
    }
}

#[test]
fn string_null_and_reverse_list_to_string_follow_the_text() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-null? \"\")", "#t"),
            ("(string-null? \"a\")", "#f"),
            ("(reverse-list->string '(#\\a #\\B #\\c))", "\"cBa\""),
            ("(reverse-list->string '())", "\"\""),
            ("(reverse-list->string '(#\\😀 #\\λ #\\a))", "\"aλ😀\""),
        ],
    );
    assert_raises(&mut interpreter, "(string-null? 1)", "not a string", &["1"]);
    assert_raises(
        &mut interpreter,
        "(reverse-list->string '(#\\a 1))",
        "not a character",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(reverse-list->string '(#\\a . #\\b))",
        "not a list",
        &["(#\\a . #\\b)"],
    );
}

#[test]
fn the_pads_fill_or_truncate_to_a_length() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-pad \"325\" 5)", "\"  325\""),
            ("(string-pad \"71325\" 5)", "\"71325\""),
            ("(string-pad \"8871325\" 5)", "\"71325\""),
            ("(string-pad-right \"325\" 5)", "\"325  \""),
            ("(string-pad-right \"71325\" 5)", "\"71325\""),
            ("(string-pad-right \"8871325\" 5)", "\"88713\""),
            ("(string-pad \"325\" 5 #\\0)", "\"00325\""),
            ("(string-pad-right \"325\" 5 #\\0)", "\"32500\""),
            ("(string-pad \"abcdef\" 5 #\\- 1 3)", "\"---bc\""),
            ("(string-pad-right \"abcdef\" 5 #\\- 1 3)", "\"bc---\""),
            ("(string-pad \"abcdef\" 1 #\\- 1 4)", "\"d\""),
            ("(string-pad-right \"abcdef\" 1 #\\- 1 4)", "\"b\""),
            ("(string-pad \"abc\" 0)", "\"\""),
            ("(string-pad-right \"abc\" 0)", "\"\""),
            ("(string-pad \"abcdef\" 2 #\\- 3)", "\"ef\""),
            ("(string-pad \"λ\" 3 #\\😀)", "\"😀😀λ\""),
            ("(string-pad-right \"λ\" 3 #\\😀)", "\"λ😀😀\""),
            ("(string-pad \"a😀b\" 2)", "\"😀b\""),
            ("(string-pad-right \"a😀b\" 2)", "\"a😀\""),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-pad \"ab\" 2 #\\x 3 1)",
        "index out of range",
        &["3", "\"ab\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-pad-right \"ab\" 2 #\\x 0 3)",
        "index out of range",
        &["3", "\"ab\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-pad \"ab\" 2 \"x\")",
        "not a character",
        &["\"x\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-pad \"ab\" -1)",
        "not an exact non-negative integer",
        &["-1"],
    );
    for call in ["string-pad", "string-pad-right"] {
        assert_raises(
            &mut interpreter,
            &format!("({call} \"a\" (expt 2 60))"),
            "out of memory",
            &["1152921504606846976"],
        );
    }
}

#[test]
fn a_join_and_a_pad_take_spare_storage_for_their_result_alone() {
    let mut interpreter = strings();
    eval(
        &mut interpreter,
        "(define long (make-string 5000 #\\a))
         (define parts (list long long))
         (define comma \", \")",
    );
    // Each result is past the largest class, so it takes no spare storage.
    for call in [
        "(string-join parts)",
        "(string-join parts comma)",
        "(string-pad long 5010)",
        "(string-pad-right long 5010)",
    ] {
        eval(&mut interpreter, "(make-string 10 #\\a)");
        interpreter.collect();
        let spare = interpreter.heap().spare_storage_bytes();
        eval(&mut interpreter, call);
        assert_eq!(interpreter.heap().spare_storage_bytes(), spare, "{call}");
    }
}

#[test]
fn replace_splices_a_range_of_the_second_string_over_a_range_of_the_first() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(string-replace \"The TCL programmer endured daily ridicule.\"
                                 \"another miserable perl drone\" 4 7 8 22)",
                "\"The miserable perl programmer endured daily ridicule.\"",
            ),
            (
                "(string-replace \"It's easy to code it up in Scheme.\" \"lots of fun\" 5 9)",
                "\"It's lots of fun to code it up in Scheme.\"",
            ),
            (
                "(string-replace \"It's easy to code it up in Scheme.\" \"really \" 5 5)",
                "\"It's really easy to code it up in Scheme.\"",
            ),
            (
                "(string-replace \"String-ref runs in O(n) time.\" (string #\\1) 21 22)",
                "\"String-ref runs in O(1) time.\"",
            ),
            ("(string-replace \"abc\" \"\" 0 3)", "\"\""),
            ("(string-replace \"abc\" \"xyz\" 0 0 3 3)", "\"abc\""),
            ("(string-replace \"aλc\" \"😀\" 1 2)", "\"a😀c\""),
            ("(string-replace \"a😀c\" \"λ\" 1 2)", "\"aλc\""),
        ],
    );
    for source in [
        "(string-replace \"abc\" \"d\" 2 1)",
        "(string-replace \"abc\" \"d\" 0 4)",
        "(string-replace \"abc\" \"d\" 0 1 2)",
        "(string-replace \"abc\" \"d\" 0 1 0 2)",
        "(string-replace \"abc\" \"d\" 0 1 1 0)",
    ] {
        assert_eq!(
            eval_error(&mut interpreter, source).message(),
            "index out of range",
            "{source}"
        );
    }
    assert_raises(
        &mut interpreter,
        "(string-replace \"abc\" 'd 0 1)",
        "not a string",
        &["d"],
    );
}

#[test]
fn prefix_and_suffix_lengths_and_tests_compare_ranges() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-prefix-length \"abcde\" \"abxyz\")", "2"),
            ("(string-prefix-length \"abc\" \"abcde\")", "3"),
            ("(string-prefix-length \"abc\" \"xyz\")", "0"),
            ("(string-prefix-length \"\" \"xyz\")", "0"),
            ("(string-prefix-length \"xabc\" \"abd\" 1 4 0 3)", "2"),
            ("(string-prefix-length \"xabc\" \"yabc\" 1)", "0"),
            ("(string-prefix-length \"xabc\" \"yabc\" 1 4 1)", "3"),
            ("(string-prefix-length \"aλ😀b\" \"aλ😀c\")", "3"),
            ("(string-suffix-length \"abcde\" \"xxcde\")", "3"),
            ("(string-suffix-length \"cde\" \"abcde\")", "3"),
            ("(string-suffix-length \"abc\" \"xyz\")", "0"),
            ("(string-suffix-length \"abcxx\" \"zbc\" 0 3 0 3)", "2"),
            ("(string-suffix-length \"b😀λ\" \"c😀λ\")", "2"),
            ("(string-prefix? \"ab\" \"abc\")", "#t"),
            ("(string-prefix? \"abc\" \"ab\")", "#f"),
            ("(string-prefix? \"\" \"ab\")", "#t"),
            ("(string-prefix? \"xab\" \"abc\" 1 3)", "#t"),
            ("(string-prefix? \"λ😀\" \"λ😀b\")", "#t"),
            ("(string-suffix? \"bc\" \"abc\")", "#t"),
            ("(string-suffix? \"ab\" \"abc\")", "#f"),
            ("(string-suffix? \"abc\" \"bc\")", "#f"),
            ("(string-suffix? \"\" \"\")", "#t"),
            ("(string-suffix? \"bcx\" \"abc\" 0 2)", "#t"),
        ],
    );
    for call in [
        "string-prefix-length",
        "string-suffix-length",
        "string-prefix?",
        "string-suffix?",
    ] {
        for source in [
            format!("({call} \"ab\" \"ab\" 3)"),
            format!("({call} \"ab\" \"ab\" 0 3)"),
            format!("({call} \"ab\" \"ab\" 0 2 3)"),
            format!("({call} \"ab\" \"ab\" 0 2 0 3)"),
            format!("({call} \"ab\" \"ab\" 1 0)"),
        ] {
            assert_eq!(
                eval_error(&mut interpreter, &source).message(),
                "index out of range",
                "{source}"
            );
        }
        assert_raises(
            &mut interpreter,
            &format!("({call} \"ab\" 1)"),
            "not a string",
            &["1"],
        );
    }
}

#[test]
fn contains_finds_the_leftmost_and_the_rightmost_match() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(string-contains \"eek -- what a geek.\" \"ee\" 12 18)",
                "15",
            ),
            ("(string-contains \"abcabc\" \"bc\")", "1"),
            ("(string-contains-right \"abcabc\" \"bc\")", "4"),
            ("(string-contains \"abc\" \"d\")", "#f"),
            ("(string-contains-right \"abc\" \"d\")", "#f"),
            ("(string-contains \"abc\" \"abcd\")", "#f"),
            ("(string-contains \"abc\" \"abc\")", "0"),
            ("(string-contains-right \"abc\" \"abc\")", "0"),
            ("(string-contains \"abc\" \"\")", "0"),
            ("(string-contains \"abc\" \"\" 1)", "1"),
            ("(string-contains-right \"abc\" \"\")", "3"),
            ("(string-contains-right \"abc\" \"\" 0 2)", "2"),
            ("(string-contains \"abc\" \"xbx\" 0 3 1 2)", "1"),
            ("(string-contains \"abc\" \"xyz\" 0 3 1 1)", "0"),
            ("(string-contains-right \"abcd\" \"xbcx\" 0 4 1 3)", "1"),
            ("(string-contains \"abcd\" \"cd\" 0 3)", "#f"),
            ("(string-contains \"abcd\" \"ab\" 1)", "#f"),
            ("(string-contains \"aaa\" \"aa\")", "0"),
            ("(string-contains-right \"aaa\" \"aa\")", "1"),
            ("(string-contains \"aabaab\" \"aab\")", "0"),
            ("(string-contains-right \"aabaab\" \"aab\")", "3"),
            ("(string-contains \"aaabaaab\" \"aaab\" 1)", "4"),
            ("(string-contains \"aλ😀λ😀\" \"λ😀\")", "1"),
            ("(string-contains-right \"aλ😀λ😀\" \"λ😀\")", "3"),
            ("(string-contains \"abab\" \"λ\")", "#f"),
            ("(string-contains \"0123456789abcdefghij\" \"7\")", "7"),
            ("(string-contains \"0123456789abcdefghij\" \"8\")", "8"),
            ("(string-contains \"0123456789abcdefghij\" \"9a\" 3)", "9"),
            ("(string-contains \"0123456789abcdefghij\" \"ij\")", "18"),
            ("(string-contains \"0123456789abcdefghij\" \"k\")", "#f"),
            ("(string-contains \"0123456789abcdefghij\" \"1\" 2)", "#f"),
            ("(string-contains \"aλbλ\" \"λb\")", "1"),
            ("(string-contains-right \"aλbλ\" \"λ\")", "3"),
            ("(string-contains-right \"λaλb\" \"λc\")", "#f"),
            ("(string-contains \"aλb\" \"😀\")", "#f"),
            ("(string-contains \"\" \"\")", "0"),
            ("(string-contains-right \"\" \"\")", "0"),
        ],
    );
    for call in ["string-contains", "string-contains-right"] {
        for source in [
            format!("({call} \"ab\" \"ab\" 3)"),
            format!("({call} \"ab\" \"ab\" 0 3)"),
            format!("({call} \"ab\" \"ab\" 0 2 3)"),
            format!("({call} \"ab\" \"ab\" 0 2 0 3)"),
        ] {
            assert_eq!(
                eval_error(&mut interpreter, &source).message(),
                "index out of range",
                "{source}"
            );
        }
    }
}

#[test]
fn a_search_finds_text_stored_wider_than_its_characters_need() {
    let mut interpreter = strings();
    eval(
        &mut interpreter,
        "(define (stored-wider text wide)
           (let ((copy (string-copy text)))
             (string-set! copy 0 wide)
             (string-set! copy 0 (string-ref text 0))
             copy))
         (define bmp-ascii (stored-wider \"ab\" #\\λ))
         (define wide-bmp (stored-wider \"λb\" #\\😀))
         (define bmp-haystack (stored-wider \"xxabxxab\" #\\λ))",
    );
    for (name, width) in [
        ("bmp-ascii", "bmp"),
        ("wide-bmp", "wide"),
        ("bmp-haystack", "bmp"),
    ] {
        let Value::String(handle) = eval(&mut interpreter, name) else {
            panic!("{name} is no string");
        };
        let stored = interpreter.heap().string(handle).storage_width();
        assert_eq!(stored, width, "{name}");
    }
    assert_values(
        &mut interpreter,
        &[
            ("(string-contains \"xxabxxab\" bmp-ascii)", "2"),
            ("(string-contains-right \"xxabxxab\" bmp-ascii)", "6"),
            (
                "(string-split \"1ab2ab3\" bmp-ascii)",
                "(\"1\" \"2\" \"3\")",
            ),
            ("(string-contains \"xλbλb\" wide-bmp)", "1"),
            ("(string-contains-right \"xλbλb\" wide-bmp)", "3"),
            ("(string-split \"1λb2\" wide-bmp)", "(\"1\" \"2\")"),
            ("(string-contains bmp-haystack \"ab\")", "2"),
            ("(string-contains-right bmp-haystack \"ab\")", "6"),
            ("(string-split bmp-haystack \"ab\")", "(\"xx\" \"xx\" \"\")"),
            ("(string-contains \"aλ😀b\" \"b\")", "3"),
            ("(string-contains \"aλ😀b\" bmp-ascii)", "#f"),
        ],
    );
}

#[test]
fn a_search_answers_alike_at_every_storage_width() {
    let mut interpreter = strings();
    // `x` and `y` stand for two characters of one storage width.
    let cases = [
        (r#"(string-contains "xxx" "xx")"#, "0"),
        (r#"(string-contains-right "xxx" "xx")"#, "1"),
        (r#"(string-contains "xxyxxy" "xxy")"#, "0"),
        (r#"(string-contains-right "xxyxxy" "xxy")"#, "3"),
        (r#"(string-contains "xxxyxxxy" "xxxy" 1)"#, "4"),
        (r#"(string-contains-right "xxxyxxxy" "xxxy" 0 7)"#, "0"),
        (r#"(string-contains "xyxyxyxyy" "xyxyy")"#, "4"),
        (r#"(string-contains-right "xyyxyxyxy" "yyxyx")"#, "1"),
        (r#"(string-contains "xyxy" "yy")"#, "#f"),
        (r#"(string-contains-right "xyxy" "yy")"#, "#f"),
        (r#"(string-split "xxyxxy" "xy")"#, r#"("x" "x" "")"#),
        (r#"(string-split "xxx" "xx")"#, r#"("" "x")"#),
    ];
    for (x, y) in [("a", "b"), ("λ", "μ"), ("😀", "🙂")] {
        for (source, expected) in cases {
            let at_width = |text: &str| text.replace('x', x).replace('y', y);
            assert_values(
                &mut interpreter,
                &[(&at_width(source), &at_width(expected))],
            );
        }
    }
}

#[test]
fn a_search_makes_a_number_of_comparisons_linear_in_its_inputs() {
    let mut interpreter = strings();
    eval(
        &mut interpreter,
        "(define haystack (make-string 100000 #\\λ))
         (define needle (string-append (make-string 1000 #\\λ) \"b\"))",
    );
    for call in ["string-contains", "string-contains-right"] {
        let before = probes::taken(Probe::Match);
        assert_values(
            &mut interpreter,
            &[(&format!("({call} haystack needle)"), "#f")],
        );
        let steps = probes::taken(Probe::Match) - before;
        assert!(
            0 < steps && steps <= 4 * (100_000 + 1001),
            "{call} made {steps} comparisons"
        );
    }
    let before = probes::taken(Probe::Match);
    assert_values(
        &mut interpreter,
        &[(
            "(length (string-split (string-append haystack \"b\" haystack) needle))",
            "2",
        )],
    );
    let steps = probes::taken(Probe::Match) - before;
    assert!(
        0 < steps && steps <= 4 * (200_001 + 1001),
        "split made {steps}"
    );
}

#[test]
fn concatenations_append_the_strings_of_a_list() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-concatenate '(\"ab\" \"\" \"cd\"))", "\"abcd\""),
            ("(string-concatenate '())", "\"\""),
            ("(string-concatenate '(\"a\" \"λ\" \"😀\"))", "\"aλ😀\""),
            ("(string-concatenate-reverse '(\"b\" \"a\"))", "\"ab\""),
            ("(string-concatenate-reverse '())", "\"\""),
            (
                "(string-concatenate-reverse '(\" must be\" \"Hello, I\") \" going.XXXX\" 7)",
                "\"Hello, I must be going.\"",
            ),
            ("(string-concatenate-reverse '(\"b\") \"cd\")", "\"bcd\""),
            ("(string-concatenate-reverse '() \"xyz\" 2)", "\"xy\""),
            ("(string-concatenate-reverse '(\"λ\") \"😀a\" 1)", "\"λ😀\""),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-concatenate '(\"a\" . \"b\"))",
        "not a list",
        &["(\"a\" . \"b\")"],
    );
    assert_raises(
        &mut interpreter,
        "(string-concatenate '(\"a\" 1))",
        "not a string",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-concatenate-reverse '(\"a\" 1))",
        "not a string",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-concatenate-reverse '(\"a\") \"xy\" 3)",
        "index out of range",
        &["3", "\"xy\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-concatenate-reverse '(\"a\") 'xy 1)",
        "not a string",
        &["xy"],
    );
}

#[test]
fn join_pastes_strings_by_each_grammar() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(string-join '(\"foo\" \"bar\" \"baz\"))",
                "\"foo bar baz\"",
            ),
            (
                "(string-join '(\"foo\" \"bar\" \"baz\") \"\")",
                "\"foobarbaz\"",
            ),
            (
                "(string-join '(\"foo\" \"bar\" \"baz\") \":\")",
                "\"foo:bar:baz\"",
            ),
            (
                "(string-join '(\"foo\" \"bar\" \"baz\") \":\" 'suffix)",
                "\"foo:bar:baz:\"",
            ),
            (
                "(string-join '(\"foo\" \"bar\" \"baz\") \":\" 'prefix)",
                "\":foo:bar:baz\"",
            ),
            (
                "(string-join '(\"foo\" \"bar\" \"baz\") \":\" 'infix)",
                "\"foo:bar:baz\"",
            ),
            (
                "(string-join '(\"foo\" \"bar\" \"baz\") \", \" 'strict-infix)",
                "\"foo, bar, baz\"",
            ),
            ("(string-join '() \":\")", "\"\""),
            ("(string-join '(\"\") \":\")", "\"\""),
            ("(string-join '() \":\" 'suffix)", "\"\""),
            ("(string-join '(\"\") \":\" 'suffix)", "\":\""),
            ("(string-join '() \":\" 'prefix)", "\"\""),
            ("(string-join '(\"\") \":\" 'prefix)", "\":\""),
            ("(string-join '(\"\") \":\" 'strict-infix)", "\"\""),
            ("(string-join '(\"a\" \"b\") \"λ😀\")", "\"aλ😀b\""),
            ("(string-join '(\"λ\" \"😀\"))", "\"λ 😀\""),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-join '() \":\" 'strict-infix)",
        "empty input under the strict-infix grammar",
        &["()"],
    );
    assert_raises(
        &mut interpreter,
        "(string-join '(\"a\") \":\" 'middle)",
        "invalid grammar",
        &["middle"],
    );
    assert_raises(
        &mut interpreter,
        "(string-join '(\"a\") \":\" \"infix\")",
        "invalid grammar",
        &["\"infix\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-join '(\"a\" . \"b\"))",
        "not a list",
        &["(\"a\" . \"b\")"],
    );
    assert_raises(
        &mut interpreter,
        "(string-join '(\"a\" 1))",
        "not a string",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-join '(\"a\" \"b\") 1)",
        "not a string",
        &["1"],
    );
}

#[test]
fn split_cuts_a_string_at_each_delimiter_by_each_grammar() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-split \"a:b:c\" \":\")", "(\"a\" \"b\" \"c\")"),
            ("(string-split \"abc\" \":\")", "(\"abc\")"),
            ("(string-split \":a:\" \":\")", "(\"\" \"a\" \"\")"),
            ("(string-split \"a::b\" \":\")", "(\"a\" \"\" \"b\")"),
            (
                "(string-split \"a:b:c\" \":\" 'infix)",
                "(\"a\" \"b\" \"c\")",
            ),
            (
                "(string-split \"a:b:c\" \":\" 'strict-infix)",
                "(\"a\" \"b\" \"c\")",
            ),
            ("(string-split \"\" \":\")", "()"),
            ("(string-split \"\" \":\" 'prefix)", "()"),
            ("(string-split \"\" \":\" 'suffix)", "()"),
            ("(string-split \":\" \":\")", "(\"\" \"\")"),
            ("(string-split \":\" \":\" 'prefix)", "(\"\")"),
            ("(string-split \":\" \":\" 'suffix)", "(\"\")"),
            ("(string-split \":a:b\" \":\" 'prefix)", "(\"a\" \"b\")"),
            ("(string-split \"a:b\" \":\" 'prefix)", "(\"a\" \"b\")"),
            ("(string-split \"a:\" \":\" 'prefix)", "(\"a\" \"\")"),
            ("(string-split \"a:b:\" \":\" 'suffix)", "(\"a\" \"b\")"),
            ("(string-split \"a:b\" \":\" 'suffix)", "(\"a\" \"b\")"),
            ("(string-split \":a\" \":\" 'suffix)", "(\"\" \"a\")"),
            (
                "(string-split \"a:b:c\" \":\" 'infix #f)",
                "(\"a\" \"b\" \"c\")",
            ),
            ("(string-split \"a:b:c\" \":\" 'infix 0)", "(\"a:b:c\")"),
            ("(string-split \"a:b:c\" \":\" 'infix 1)", "(\"a\" \"b:c\")"),
            (
                "(string-split \"a:b:c\" \":\" 'infix 2)",
                "(\"a\" \"b\" \"c\")",
            ),
            (
                "(string-split \"a:b:c\" \":\" 'infix 5)",
                "(\"a\" \"b\" \"c\")",
            ),
            ("(string-split \":a:b:c\" \":\" 'prefix 1)", "(\"a:b:c\")"),
            (
                "(string-split \"a:b:c:\" \":\" 'suffix 2)",
                "(\"a\" \"b\" \"c:\")",
            ),
            ("(string-split \"a--b--c\" \"--\")", "(\"a\" \"b\" \"c\")"),
            ("(string-split \"aaa\" \"aa\")", "(\"\" \"a\")"),
            ("(string-split \"aaaa\" \"aa\")", "(\"\" \"\" \"\")"),
            (
                "(string-split \"a\\r\\nb\\r\\n\" \"\\r\\n\")",
                "(\"a\" \"b\" \"\")",
            ),
            (
                "(string-split \"a\\r\\nb\\r\\n\" \"\\r\\n\" 'suffix)",
                "(\"a\" \"b\")",
            ),
            ("(string-split \"abc\" \"\")", "(\"a\" \"b\" \"c\")"),
            ("(string-split \"abc\" \"\" 'infix 1)", "(\"a\" \"bc\")"),
            ("(string-split \"abc\" \"\" 'prefix)", "(\"a\" \"b\" \"c\")"),
            ("(string-split \"abc\" \"\" 'suffix)", "(\"a\" \"b\" \"c\")"),
            ("(string-split \"abc\" \"\" 'infix 0)", "(\"abc\")"),
            (
                "(string-split \"abc\" \"\" 'infix 2)",
                "(\"a\" \"b\" \"c\")",
            ),
            ("(string-split \"\" \"\")", "()"),
            ("(string-split \"aλ😀\" \"\")", "(\"a\" \"λ\" \"😀\")"),
            (
                "(string-split \"xa:by\" \":\" 'infix #f 1 4)",
                "(\"a\" \"b\")",
            ),
            (
                "(string-split \"a:b:c\" \":\" 'infix #f 2)",
                "(\"b\" \"c\")",
            ),
            (
                "(string-split \"a:b:c\" \":\" 'infix #f 0 3)",
                "(\"a\" \"b\")",
            ),
            ("(string-split \"a:b:c\" \":\" 'infix #f 2 2)", "()"),
            ("(string-split \"aλ:😀:b\" \":\")", "(\"aλ\" \"😀\" \"b\")"),
            ("(string-split \"aλ😀λ\" \"😀\")", "(\"aλ\" \"λ\")"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-split \"\" \":\" 'strict-infix)",
        "empty input under the strict-infix grammar",
        &["\"\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-split \"abc\" \":\" 'strict-infix #f 1 1)",
        "empty input under the strict-infix grammar",
        &["\"abc\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-split \"a\" \":\" 'middle)",
        "invalid grammar",
        &["middle"],
    );
    for (limit, written) in [
        ("-1", "-1"),
        ("'x", "x"),
        ("1.5", "1.5"),
        ("\"1\"", "\"1\""),
    ] {
        assert_raises(
            &mut interpreter,
            &format!("(string-split \"a\" \":\" 'infix {limit})"),
            "invalid limit",
            &[written],
        );
    }
    for source in [
        "(string-split \"ab\" \":\" 'infix #f 3)",
        "(string-split \"ab\" \":\" 'infix #f 0 3)",
        "(string-split \"ab\" \":\" 'infix #f 2 1)",
    ] {
        assert_eq!(
            eval_error(&mut interpreter, source).message(),
            "index out of range",
            "{source}"
        );
    }
    assert_raises(
        &mut interpreter,
        "(string-split \"a\" 1)",
        "not a string",
        &["1"],
    );
}

#[test]
fn replicate_reads_a_string_as_endless_in_both_directions() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-replicate \"abcdef\" 2 8)", "\"cdefab\""),
            ("(string-replicate \"abcdef\" -2 4)", "\"efabcd\""),
            ("(string-replicate \"abc\" 0 7)", "\"abcabca\""),
            ("(string-replicate \"abcdefg\" 0 7 3 6)", "\"defdefd\""),
            ("(string-replicate \"abcdefg\" -3 3 3 6)", "\"defdef\""),
            ("(string-replicate \"abcdefg\" 3 5 3 6)", "\"de\""),
            ("(string-replicate \"abc\" 3 3)", "\"\""),
            ("(string-replicate \"abc\" 1 2)", "\"b\""),
            ("(string-replicate \"abc\" -7 -6)", "\"c\""),
            ("(string-replicate \"abc\" 5 5 1 1)", "\"\""),
            ("(string-replicate \"\" 5 5)", "\"\""),
            ("(string-replicate \"λ😀\" 1 5)", "\"😀λ😀λ\""),
            ("(string-replicate \"ab\" 0 5 1)", "\"bbbbb\""),
            ("(string-replicate \"abc\" 0 2 0 1)", "\"aa\""),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"abc\" 3 1)",
        "replication range reversed",
        &["3", "1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"\" 0 2)",
        "replication of an empty substring",
        &["\"\"", "0", "2"],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"abc\" 0 2 1 1)",
        "replication of an empty substring",
        &["\"abc\"", "0", "2"],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"abc\" 0 4 0 4)",
        "index out of range",
        &["4", "\"abc\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"abc\" 'x 2)",
        "not an exact integer",
        &["x"],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"abc\" 0 1.5)",
        "not an exact integer",
        &["1.5"],
    );
    assert_raises(
        &mut interpreter,
        "(string-replicate \"ab\" 0 (expt 2 60))",
        "out of memory",
        &["1152921504606846976"],
    );
}

#[test]
fn segment_cuts_a_string_into_pieces_of_a_length() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-segment \"abcde\" 2)", "(\"ab\" \"cd\" \"e\")"),
            ("(string-segment \"abcd\" 2)", "(\"ab\" \"cd\")"),
            ("(string-segment \"abc\" 3)", "(\"abc\")"),
            ("(string-segment \"abc\" 5)", "(\"abc\")"),
            ("(string-segment \"abc\" 1)", "(\"a\" \"b\" \"c\")"),
            ("(string-segment \"\" 3)", "()"),
            ("(string-segment \"aλ😀b\" 3)", "(\"aλ😀\" \"b\")"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-segment \"ab\" 0)",
        "zero segment length",
        &["0"],
    );
    assert_raises(
        &mut interpreter,
        "(string-segment \"\" 0)",
        "zero segment length",
        &["0"],
    );
    assert_raises(
        &mut interpreter,
        "(string-segment \"ab\" -1)",
        "not an exact non-negative integer",
        &["-1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-segment 'ab 1)",
        "not a string",
        &["ab"],
    );
}

#[test]
fn every_string_a_procedure_returns_is_a_new_one() {
    let mut interpreter = strings();
    eval(&mut interpreter, "(define s \"ab\") (define e \"\")");
    for source in [
        "(string-pad s 2)",
        "(string-pad-right s 2)",
        "(string-take s 2)",
        "(string-drop s 0)",
        "(string-take-right s 2)",
        "(string-drop-right s 0)",
        "(string-concatenate (list s))",
        "(string-concatenate-reverse (list s))",
        "(string-join (list s))",
        "(string-replace s e 0 0)",
        "(string-replicate s 0 2)",
        "(car (string-segment s 2))",
        "(car (string-split s \":\"))",
        "(car (string-split s \"\" 'infix 0))",
    ] {
        assert_values(
            &mut interpreter,
            &[
                (&format!("(eq? {source} s)"), "#f"),
                (&format!("(equal? {source} s)"), "#t"),
            ],
        );
    }
    for source in [
        "(string-take e 0)",
        "(string-drop e 0)",
        "(string-concatenate '())",
        "(string-join '())",
        "(string-pad e 0)",
        "(string-replicate e 0 0)",
    ] {
        assert_values(&mut interpreter, &[(&format!("(eq? {source} e)"), "#f")]);
        let value = eval(&mut interpreter, source);
        assert_eq!(string_text(&interpreter, value), "", "{source}");
    }
}

#[test]
fn results_keep_the_width_their_characters_need() {
    let mut interpreter = strings();
    for (source, text) in [
        ("(string-take \"ab\" 2)", "ab"),
        ("(string-take \"aλ😀\" 1)", "a"),
        ("(string-drop \"aλ😀\" 2)", "😀"),
        ("(string-pad \"λ\" 2)", " λ"),
        ("(string-replicate \"😀\" 0 2)", "😀😀"),
        ("(string-join '(\"λ\" \"😀\") \"\")", "λ😀"),
    ] {
        let value = eval(&mut interpreter, source);
        assert_eq!(string_text(&interpreter, value), text, "{source}");
    }
    for (source, width) in [
        ("(string-drop \"aλ😀\" 1)", "wide"),
        ("(string-drop \"aλ😀\" 2)", "wide"),
        ("(string-take \"aλ😀\" 2)", "bmp"),
        ("(string-take \"aλ😀\" 1)", "ascii"),
        ("(string-concatenate '(\"a\" \"λ\"))", "bmp"),
    ] {
        let Value::String(handle) = eval(&mut interpreter, source) else {
            panic!("{source} is no string");
        };
        let stored = interpreter.heap().string(handle).storage_width();
        assert_eq!(stored, width, "{source}");
    }
}

#[test]
fn srfi_152_exports_the_standard_bindings_it_shares() {
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[(
            "(import (only (scheme base) quote lambda let begin set! list cons
                           open-input-string open-output-string get-output-string)
                     (srfi 152))
             (let ((out (open-output-string))
                   (seen '())
                   (buf (make-string 3 #\\a))
                   (target (make-string 4 #\\-)))
               (write-string \"xyz\" out 1)
               (string-set! buf 1 #\\b)
               (string-fill! buf #\\c 2)
               (string-copy! target 1 \"ab\")
               (string-for-each (lambda (c) (set! seen (cons c seen))) \"abc\")
               (list (string? \"a\")
                     (make-string 2 #\\x)
                     (string #\\a #\\b)
                     (string->vector \"ab\")
                     (string->list \"abc\" 1)
                     (vector->string #(#\\a #\\b))
                     (list->string '(#\\a #\\b))
                     (string-length \"abc\")
                     (string-ref \"abc\" 1)
                     (substring \"abcd\" 1 3)
                     (string-copy \"abcd\" 2)
                     (list (string=? \"a\" \"a\") (string<? \"a\" \"b\") (string>? \"a\" \"b\")
                           (string<=? \"a\" \"a\") (string>=? \"a\" \"b\"))
                     (list (string-ci=? \"aB\" \"Ab\") (string-ci<? \"a\" \"B\")
                           (string-ci>? \"a\" \"B\") (string-ci<=? \"A\" \"a\")
                           (string-ci>=? \"a\" \"B\"))
                     (string-append \"a\" \"bc\")
                     (string-map (lambda (a b) a) \"ab\" \"cd\")
                     seen
                     (read-string 2 (open-input-string \"hello\"))
                     (get-output-string out)
                     buf
                     target))",
            "(#t \"xx\" \"ab\" #(#\\a #\\b) (#\\b #\\c) \"ab\" \"ab\" 3 #\\b \"bc\" \"cd\"
              (#t #t #f #t #f) (#t #t #f #t #f) \"abc\" \"ab\" (#\\c #\\b #\\a) \"he\" \"yz\"
              \"abc\" \"-ab-\")",
        )],
    );
}

#[test]
fn a_program_importing_every_provided_library_raises_nothing() {
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (scheme char) (scheme write) (srfi 1) (srfi 111)
                         (srfi 132) (srfi 152) (srfi 128) (srfi 146) (srfi 113))
                 (list (string-join '(\"a\" \"b\")) (map char-upcase '(#\\a)) (box? 1))",
                "(\"a b\" (#\\A) #f)",
            ),
            (
                "(import (scheme base) (scheme char) (prefix (srfi 152) p:))
                 (list (eq? p:string-map string-map) (eq? p:string-ci=? string-ci=?)
                       (eq? p:string-append string-append))",
                "(#t #t #t)",
            ),
            (
                "(import (scheme base) (scheme char) (srfi 152) (srfi 1))
                 (list (string-join (map string-upcase '(\"a\" \"b\")) \"-\"))",
                "(\"A-B\")",
            ),
        ],
    );
}

#[test]
fn srfi_152_is_provided_and_binds_only_its_names_once_imported() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[("(cond-expand ((library (srfi 152)) 'y) (else 'n))", "y")],
    );
    for name in SRFI_152_CALLBACK_FREE_NAMES
        .iter()
        .chain(SRFI_152_SCAN_NAMES)
        .chain(SRFI_152_BUILDER_NAMES)
    {
        assert_eq!(
            eval_error(&mut interpreter, name).message(),
            "unbound variable",
            "{name} is unbound before the import"
        );
    }
    eval(&mut interpreter, "(import (srfi 152))");
    assert!(calls.borrow().is_empty());
    for name in SRFI_152_CALLBACK_FREE_NAMES
        .iter()
        .chain(SRFI_152_SCAN_NAMES)
        .chain(SRFI_152_BUILDER_NAMES)
    {
        assert_values(&mut interpreter, &[(&format!("(procedure? {name})"), "#t")]);
    }
}

#[test]
fn the_searches_name_the_first_or_the_last_character_that_satisfies_or_fails() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-index \"hello world\" char-whitespace?)", "5"),
            ("(string-index \"hello\" char-numeric?)", "#f"),
            ("(string-index-right \"a b c\" char-whitespace?)", "3"),
            ("(string-index-right \"abc\" char-numeric?)", "#f"),
            ("(string-skip \"  ab\" char-whitespace?)", "2"),
            ("(string-skip \"   \" char-whitespace?)", "#f"),
            ("(string-skip-right \"ab  \" char-whitespace?)", "1"),
            ("(string-skip-right \"   \" char-whitespace?)", "#f"),
            ("(string-index \"a1b2\" char-numeric? 2)", "3"),
            ("(string-index \"a1b2\" char-numeric? 0 1)", "#f"),
            ("(string-index-right \"a1b2c\" char-numeric? 0 3)", "1"),
            ("(string-skip \"112ab\" char-numeric? 1)", "3"),
            ("(string-skip-right \"ab112\" char-numeric? 0 4)", "1"),
            ("(string-index \"abc\" char-alphabetic? 2 2)", "#f"),
            ("(string-index-right \"abc\" char-alphabetic? 1 1)", "#f"),
            (
                "(string-index \"aλ😀b\" (lambda (c) (char=? c #\\😀)))",
                "2",
            ),
            (
                "(string-index-right \"aλ😀b\" (lambda (c) (char=? c #\\λ)))",
                "1",
            ),
            ("(string-skip \"😀😀b\" (lambda (c) (char=? c #\\😀)))", "2"),
            ("(string-index \"ab\" (lambda (c) 'yes))", "0"),
            ("(string-skip \"ab\" (lambda (c) #f))", "0"),
        ],
    );
}

#[test]
fn every_and_any_answer_with_the_witness_of_the_text() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-every char-alphabetic? \"abc\")", "#t"),
            ("(string-every char-alphabetic? \"ab1\")", "#f"),
            ("(string-every char-numeric? \"\")", "#t"),
            ("(string-every char-numeric? \"a\" 0 0)", "#t"),
            ("(string-every char-alphabetic? \"1ab\" 1)", "#t"),
            ("(string-every char-alphabetic? \"ab1\" 0 2)", "#t"),
            ("(string-every (lambda (c) (char->integer c)) \"ab\")", "98"),
            (
                "(string-every (lambda (c) (and (char<? c #\\c) c)) \"ab\")",
                "#\\b",
            ),
            ("(string-any char-numeric? \"ab1\")", "#t"),
            ("(string-any char-numeric? \"abc\")", "#f"),
            ("(string-any char-numeric? \"\")", "#f"),
            ("(string-any char-numeric? \"1ab\" 1)", "#f"),
            ("(string-any char-numeric? \"ab1\" 0 2)", "#f"),
            (
                "(string-any (lambda (c) (and (char-numeric? c) (char->integer c))) \"a1b2\")",
                "49",
            ),
            ("(string-any (lambda (c) c) \"λ😀\")", "#\\λ"),
        ],
    );
}

#[test]
fn the_cuts_and_trims_keep_or_drop_the_run_that_satisfies_the_predicate() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-take-while \"123abc\" char-numeric?)", "\"123\""),
            (
                "(string-take-while-right \"abc123\" char-numeric?)",
                "\"123\"",
            ),
            ("(string-drop-while \"123abc\" char-numeric?)", "\"abc\""),
            (
                "(string-drop-while-right \"abc123\" char-numeric?)",
                "\"abc\"",
            ),
            ("(string-take-while \"abc\" char-alphabetic?)", "\"abc\""),
            ("(string-drop-while \"abc\" char-alphabetic?)", "\"\""),
            (
                "(string-take-while-right \"abc\" char-alphabetic?)",
                "\"abc\"",
            ),
            ("(string-drop-while-right \"abc\" char-alphabetic?)", "\"\""),
            ("(string-take-while \"abc\" char-numeric?)", "\"\""),
            ("(string-drop-while \"abc\" char-numeric?)", "\"abc\""),
            ("(string-take-while-right \"abc\" char-numeric?)", "\"\""),
            ("(string-drop-while-right \"abc\" char-numeric?)", "\"abc\""),
            (
                "(string-take-while \"ab123cd\" char-numeric? 2 6)",
                "\"123\"",
            ),
            (
                "(string-drop-while \"ab123cd\" char-alphabetic? 0 5)",
                "\"123\"",
            ),
            (
                "(string-take-while-right \"ab123cd\" char-alphabetic? 0 4)",
                "\"\"",
            ),
            (
                "(string-take-while-right \"ab123cd\" char-alphabetic? 3)",
                "\"cd\"",
            ),
            (
                "(string-drop-while-right \"ab123cd\" char-alphabetic? 1)",
                "\"b123\"",
            ),
            ("(string-take-while \"\" char-numeric?)", "\"\""),
            (
                "(string-take-while \"😀😀a\" (lambda (c) (char>? c #\\z)))",
                "\"😀😀\"",
            ),
            (
                "(string-drop-while-right \"a😀😀\" (lambda (c) (char>? c #\\z)))",
                "\"a\"",
            ),
            (
                "(call-with-values (lambda () (string-span \"abc123\" char-alphabetic?)) list)",
                "(\"abc\" \"123\")",
            ),
            (
                "(call-with-values (lambda () (string-span \"abc\" char-alphabetic?)) list)",
                "(\"abc\" \"\")",
            ),
            (
                "(call-with-values (lambda () (string-span \"123\" char-alphabetic?)) list)",
                "(\"\" \"123\")",
            ),
            (
                "(call-with-values (lambda () (string-span \"xabc123y\" char-alphabetic? 1 7)) list)",
                "(\"abc\" \"123\")",
            ),
            (
                "(call-with-values (lambda () (string-break \"abc123\" char-numeric?)) list)",
                "(\"abc\" \"123\")",
            ),
            (
                "(call-with-values (lambda () (string-break \"abc\" char-numeric?)) list)",
                "(\"abc\" \"\")",
            ),
            (
                "(call-with-values (lambda () (string-break \"ab,cd\" (lambda (c) (char=? c #\\,)))) list)",
                "(\"ab\" \",cd\")",
            ),
            (
                "(call-with-values (lambda () (string-break \"a,b,c\" (lambda (c) (char=? c #\\,)) 2)) list)",
                "(\"b\" \",c\")",
            ),
        ],
    );
}

#[test]
fn the_trims_skip_whitespace_or_what_the_predicate_accepts() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(string-trim-both \"  The outlook wasn't brilliant,  \\n\\r\")",
                "\"The outlook wasn't brilliant,\"",
            ),
            ("(string-trim \"  ab  \")", "\"ab  \""),
            ("(string-trim-right \"  ab  \")", "\"  ab\""),
            ("(string-trim-both \"  ab  \")", "\"ab\""),
            ("(string-trim \"   \")", "\"\""),
            ("(string-trim-right \"   \")", "\"\""),
            ("(string-trim-both \"   \")", "\"\""),
            ("(string-trim-both \"\")", "\"\""),
            (
                "(equal? (string-trim \"\\x3000;a\\x3000;\") (string #\\a #\\x3000))",
                "#t",
            ),
            (
                "(string-trim \"00120\" (lambda (c) (char=? c #\\0)))",
                "\"120\"",
            ),
            (
                "(string-trim-right \"00120\" (lambda (c) (char=? c #\\0)))",
                "\"0012\"",
            ),
            (
                "(string-trim-both \"00120\" (lambda (c) (char=? c #\\0)))",
                "\"12\"",
            ),
            ("(string-trim-both \"aaa\" (lambda (c) #t))", "\"\""),
            (
                "(string-trim-both \"xx  ab  yy\" char-whitespace? 2 8)",
                "\"ab\"",
            ),
            (
                "(string-trim \"xx  ab  yy\" char-whitespace? 2 8)",
                "\"ab  \"",
            ),
            (
                "(string-trim-right \"xx  ab  yy\" char-whitespace? 2 8)",
                "\"  ab\"",
            ),
            ("(string-trim \"   ab\" char-whitespace? 1)", "\"ab\""),
            ("(string-trim-both \"x \" char-whitespace? 1)", "\"\""),
            ("(string-trim-both \"  a\" char-alphabetic?)", "\"  \""),
        ],
    );
}

#[test]
fn count_tallies_the_characters_the_predicate_is_true_of() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-count \"a1b2c3\" char-numeric?)", "3"),
            ("(string-count \"a1b2c3\" char-numeric? 2 5)", "1"),
            ("(string-count \"a1b2c3\" char-numeric? 4)", "1"),
            ("(string-count \"\" char-numeric?)", "0"),
            ("(string-count \"abc\" char-numeric?)", "0"),
            ("(string-count \"abc\" (lambda (c) 'yes))", "3"),
            ("(string-count \"aλ😀\" (lambda (c) (char>? c #\\a)))", "2"),
        ],
    );
}

/// The characters `call` shows a recording predicate, which answers as `stop`
/// does, in the order it is called with them.
fn calls_of(interpreter: &mut Interpreter, call: &str, stop: &str) -> String {
    let source = format!(
        "(let ((seen '())) \
           ({call} (lambda (c) (set! seen (cons c seen)) ({stop} c))) \
           (reverse seen))"
    );
    eval_written(interpreter, &source)
}

#[test]
fn a_predicate_sees_each_character_once_in_the_order_of_the_text_and_none_past_the_answer() {
    let mut interpreter = strings();
    let is = |letter: &str| format!("(lambda (c) (char=? c #\\{letter}))");
    let is_not = |letter: &str| format!("(lambda (c) (not (char=? c #\\{letter})))");
    let always = "(lambda (c) #t)";
    let cases: Vec<(String, String, &str)> = vec![
        (
            "(lambda (p) (string-index \"abcd\" p))".into(),
            is("c"),
            "(#\\a #\\b #\\c)",
        ),
        (
            "(lambda (p) (string-index \"abcd\" p 1 3))".into(),
            is("d"),
            "(#\\b #\\c)",
        ),
        (
            "(lambda (p) (string-index-right \"abcd\" p))".into(),
            is("b"),
            "(#\\d #\\c #\\b)",
        ),
        (
            "(lambda (p) (string-index-right \"abcd\" p 1 3))".into(),
            is("a"),
            "(#\\c #\\b)",
        ),
        (
            "(lambda (p) (string-skip \"aabc\" p))".into(),
            is("a"),
            "(#\\a #\\a #\\b)",
        ),
        (
            "(lambda (p) (string-skip-right \"abcc\" p))".into(),
            is("c"),
            "(#\\c #\\c #\\b)",
        ),
        (
            "(lambda (p) (string-every p \"abc\"))".into(),
            is_not("b"),
            "(#\\a #\\b)",
        ),
        (
            "(lambda (p) (string-any p \"abc\"))".into(),
            is("b"),
            "(#\\a #\\b)",
        ),
        (
            "(lambda (p) (string-take-while \"aabb\" p))".into(),
            is("a"),
            "(#\\a #\\a #\\b)",
        ),
        (
            "(lambda (p) (string-take-while-right \"aabb\" p))".into(),
            is("b"),
            "(#\\b #\\b #\\a)",
        ),
        (
            "(lambda (p) (string-drop-while \"aabb\" p))".into(),
            is("a"),
            "(#\\a #\\a #\\b)",
        ),
        (
            "(lambda (p) (string-drop-while-right \"aabb\" p))".into(),
            is("b"),
            "(#\\b #\\b #\\a)",
        ),
        (
            "(lambda (p) (call-with-values (lambda () (string-span \"aab\" p)) list))".into(),
            is("a"),
            "(#\\a #\\a #\\b)",
        ),
        (
            "(lambda (p) (call-with-values (lambda () (string-break \"aab\" p)) list))".into(),
            is("b"),
            "(#\\a #\\a #\\b)",
        ),
        (
            "(lambda (p) (string-trim \"aab\" p))".into(),
            is("a"),
            "(#\\a #\\a #\\b)",
        ),
        (
            "(lambda (p) (string-trim-right \"abb\" p))".into(),
            is("b"),
            "(#\\b #\\b #\\a)",
        ),
        (
            "(lambda (p) (string-trim-both \"aabcc\" p 0 5))".into(),
            "(lambda (c) (or (char=? c #\\a) (char=? c #\\c)))".into(),
            "(#\\a #\\a #\\b #\\c #\\c #\\b)",
        ),
        (
            "(lambda (p) (string-trim-both \"aa\" p))".into(),
            always.into(),
            "(#\\a #\\a)",
        ),
        (
            "(lambda (p) (string-count \"abc\" p))".into(),
            always.into(),
            "(#\\a #\\b #\\c)",
        ),
        (
            "(lambda (p) (string-count \"abc\" p 1 2))".into(),
            always.into(),
            "(#\\b)",
        ),
    ];
    for (call, stop, expected) in cases {
        assert_eq!(
            calls_of(&mut interpreter, &call, &stop),
            expected,
            "{call} with {stop}"
        );
    }
}

#[test]
fn a_predicate_that_changes_the_string_is_read_at_each_index_once() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[(
            "(let ((s (string-copy \"abcd\")) (seen '())) \
               (list (string-count s \
                       (lambda (c) (set! seen (cons c seen)) (string-set! s 2 #\\λ) #t)) \
                     (reverse seen) \
                     s))",
            "(4 (#\\a #\\b #\\λ #\\d) \"abλd\")",
        )],
    );
    assert_values(
        &mut interpreter,
        &[(
            "(let ((s (string-copy \"abcd\"))) \
               (string-take-while s (lambda (c) (string-set! s 3 #\\z) (not (char=? c #\\z)))))",
            "\"abc\"",
        )],
    );
}

#[test]
fn the_cuts_and_trims_return_new_strings() {
    let mut interpreter = strings();
    eval(&mut interpreter, "(define s \"ab\") (define e \"\")");
    for source in [
        "(string-trim s)",
        "(string-trim-right s)",
        "(string-trim-both s)",
        "(string-drop-while s char-numeric?)",
        "(string-drop-while-right s char-numeric?)",
        "(string-take-while s char-alphabetic?)",
        "(string-take-while-right s char-alphabetic?)",
        "(call-with-values (lambda () (string-span s char-alphabetic?)) (lambda (a b) a))",
        "(call-with-values (lambda () (string-break s char-numeric?)) (lambda (a b) a))",
    ] {
        assert_values(
            &mut interpreter,
            &[
                (&format!("(eq? {source} s)"), "#f"),
                (&format!("(equal? {source} s)"), "#t"),
            ],
        );
    }
    for source in [
        "(string-trim e)",
        "(string-take-while s char-numeric?)",
        "(string-drop-while s char-alphabetic?)",
        "(call-with-values (lambda () (string-span s char-numeric?)) (lambda (a b) a))",
    ] {
        assert_values(&mut interpreter, &[(&format!("(eq? {source} e)"), "#f")]);
        let value = eval(&mut interpreter, source);
        assert_eq!(string_text(&interpreter, value), "", "{source}");
    }
}

#[test]
fn a_search_raises_where_its_procedure_or_string_or_range_is_wrong() {
    let mut interpreter = strings();
    for call in [
        "string-index",
        "string-index-right",
        "string-skip",
        "string-skip-right",
        "string-take-while",
        "string-take-while-right",
        "string-drop-while",
        "string-drop-while-right",
        "string-span",
        "string-break",
        "string-trim",
        "string-trim-right",
        "string-trim-both",
        "string-count",
    ] {
        assert_raises(
            &mut interpreter,
            &format!("({call} \"abc\" 'x)"),
            "not a procedure",
            &["x"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} 'abc char-alphabetic?)"),
            "not a string",
            &["abc"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} \"abc\" char-alphabetic? 2 1)"),
            "index out of range",
            &["2", "\"abc\""],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} \"abc\" char-alphabetic? 0 4)"),
            "index out of range",
            &["4", "\"abc\""],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} \"abc\" char-alphabetic? -1)"),
            "not an exact non-negative integer",
            &["-1"],
        );
    }
    for call in ["string-every", "string-any"] {
        assert_raises(
            &mut interpreter,
            &format!("({call} 'x \"abc\")"),
            "not a procedure",
            &["x"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} char-alphabetic? 'abc)"),
            "not a string",
            &["abc"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} char-alphabetic? \"abc\" 2 1)"),
            "index out of range",
            &["2", "\"abc\""],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} char-alphabetic? \"abc\" 0 4)"),
            "index out of range",
            &["4", "\"abc\""],
        );
    }
    assert_values(
        &mut interpreter,
        &[(
            "(let ((calls 0)) \
               (guard (e (#t #f)) \
                 (string-count \"abc\" (lambda (c) (set! calls (+ calls 1)) #t) 2 1)) \
               calls)",
            "0",
        )],
    );
    for call in [
        "(string-index \"abc\" (lambda (c) (values 1 2)))",
        "(string-every (lambda (c) (values)) \"abc\")",
        "(string-trim \"abc\" (lambda (c) (values 1 2)))",
        "(string-count \"abc\" (lambda (c) (values)))",
    ] {
        assert_eq!(
            eval_error(&mut interpreter, call).message(),
            "wrong number of values",
            "{call}"
        );
    }
}

/// The calls of the search procedures on a string of 50 letters then 50
/// digits, each with the value it gives and how many times `callee`, a
/// predicate that is true of letters, is called.
fn collection_cases(callee: &str) -> Vec<(String, &'static str, usize)> {
    vec![
        (format!("(string-count s {callee})"), "50", 100),
        (format!("(string-skip s {callee})"), "50", 51),
        (format!("(string-index-right s {callee})"), "49", 51),
        (format!("(string-every {callee} s)"), "#f", 51),
        (format!("(string-any {callee} s)"), "#t", 1),
        (
            format!("(string-length (string-trim-both s {callee}))"),
            "50",
            52,
        ),
        (
            format!("(string-length (string-take-while-right s {callee}))"),
            "0",
            1,
        ),
        (
            format!(
                "(call-with-values (lambda () (string-span s {callee})) \
                   (lambda (a b) (list (string-length a) (string-length b))))"
            ),
            "(50 50)",
            51,
        ),
    ]
}

#[test]
fn a_string_operation_keeps_its_values_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        for callee in ["char-alphabetic?", "(lambda (c) (char-alphabetic? c))"] {
            let mut interpreter = strings();
            eval(
                &mut interpreter,
                "(define s (string-append (make-string 50 #\\a) (make-string 50 #\\1)))",
            );
            interpreter.heap.collect_always = Some(collection);
            for (source, expected, calls) in collection_cases(callee) {
                let before = interpreter.heap.stats.collections;
                assert_eq!(
                    eval_written(&mut interpreter, &source),
                    expected,
                    "{collection:?}: {source}"
                );
                assert!(
                    interpreter.heap.stats.collections - before >= calls,
                    "{collection:?}: {source} collects between its calls"
                );
            }
        }
    }
}

#[test]
fn string_map_turns_each_result_into_a_string_and_joins_them() {
    for mut interpreter in [Interpreter::new(), strings()] {
        assert_values(
            &mut interpreter,
            &[
                ("(string-map (lambda (c) (string c c)) \"ab\")", "\"aabb\""),
                ("(string-map char-upcase \"abc\")", "\"ABC\""),
                ("(string-map (lambda (c) \"\") \"abc\")", "\"\""),
                (
                    "(string-map (lambda (c) (string c #\\λ)) \"a😀\")",
                    "\"aλ😀λ\"",
                ),
                (
                    "(string-map (lambda (a b) (if (char=? a #\\x) \"--\" b)) \"axb\" \"12345\")",
                    "\"1--3\"",
                ),
                ("(string-map (lambda (a b) a) \"abc\" \"de\")", "\"ab\""),
                (
                    "(string-map (lambda (c0 c1 c2)
                                   (case c0
                                     ((#\\1) c1)
                                     ((#\\2) (string c2))
                                     ((#\\-) (string #\\- c1))))
                                 \"1222-1111-2222\"
                                 \"Hi There!\"
                                 \"Dear John\")",
                    "\"Hear-here!\"",
                ),
            ],
        );
        for source in [
            "(string-map (lambda (c) 1) \"a\")",
            "(string-map (lambda (c) 'x) \"a\")",
            "(string-map (lambda (c) (list c)) \"a\")",
        ] {
            assert_eq!(
                eval_error(&mut interpreter, source).message(),
                "not a character or string",
                "{source}"
            );
        }
        assert_raises(
            &mut interpreter,
            "(string-map (lambda (c) 1) \"a\")",
            "not a character or string",
            &["1"],
        );
    }
}

#[test]
fn string_map_copies_each_string_when_the_procedure_returns_it() {
    for mut interpreter in [Interpreter::new(), strings()] {
        assert_values(
            &mut interpreter,
            &[(
                "(let ((t (make-string 2 #\\x)))
                   (string-map (lambda (c) (string-set! t 0 c) t) \"ab\"))",
                "\"axbx\"",
            )],
        );
    }
}

#[test]
fn tabulate_calls_its_procedure_on_each_index_in_order() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(string-tabulate (lambda (i) (integer->char (+ 65 i))) 4)",
                "\"ABCD\"",
            ),
            ("(string-tabulate (lambda (i) #\\a) 0)", "\"\""),
            ("(string-tabulate integer->char 0)", "\"\""),
            (
                "(string-tabulate (lambda (i) (if (= i 1) #\\λ #\\😀)) 3)",
                "\"😀λ😀\"",
            ),
            (
                "(let ((seen '()))
                   (string-tabulate (lambda (i) (set! seen (cons i seen)) #\\a) 4)
                   (reverse seen))",
                "(0 1 2 3)",
            ),
            ("(eq? (string-tabulate (lambda (i) #\\a) 0) \"\")", "#f"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(string-tabulate (lambda (i) \"a\") 2)",
        "not a character",
        &["\"a\""],
    );
    assert_raises(
        &mut interpreter,
        "(string-tabulate (lambda (i) 1) 2)",
        "not a character",
        &["1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-tabulate (lambda (i) #\\a) -1)",
        "not an exact non-negative integer",
        &["-1"],
    );
    assert_raises(
        &mut interpreter,
        "(string-tabulate 1 2)",
        "not a procedure",
        &["1"],
    );
    assert_values(
        &mut interpreter,
        &[(
            "(let ((calls 0))
               (guard (e (#t #f)) (string-tabulate (lambda (i) (set! calls (+ calls 1)) #\\a) 'x))
               calls)",
            "0",
        )],
    );
}

#[test]
fn unfold_assembles_the_results_of_its_mapper_from_the_left() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-unfold null? car cdr '(#\\a #\\b #\\c))", "\"abc\""),
            ("(string-unfold null? car cdr '())", "\"\""),
            (
                "(string-unfold (lambda (n) (= n 3))
                                (lambda (n) (string (integer->char (+ 97 n)) #\\-))
                                (lambda (n) (+ n 1))
                                0)",
                "\"a-b-c-\"",
            ),
            (
                "(string-unfold null? car cdr '(#\\a #\\b) \"<\" (lambda (s) \">\"))",
                "\"<ab>\"",
            ),
            (
                "(string-unfold null? car cdr '(#\\a #\\b) #\\< (lambda (s) #\\>))",
                "\"<ab>\"",
            ),
            (
                "(string-unfold (lambda (n) (> n 3))
                                (lambda (n) (integer->char (+ 48 n)))
                                (lambda (n) (+ n 1))
                                0 \"\" number->string)",
                "\"01234\"",
            ),
            (
                "(string-unfold null? (lambda (x) (string #\\[ (car x) #\\])) cdr '(#\\a #\\b #\\c))",
                "\"[a][b][c]\"",
            ),
            (
                "(string-unfold null? car cdr (list #\\a #\\λ #\\😀))",
                "\"aλ😀\"",
            ),
            (
                "(let ((s (make-string 1 #\\x)))
                   (string-unfold (lambda (n) (= n 2))
                                  (lambda (n) (string-set! s 0 (integer->char (+ 48 n))) s)
                                  (lambda (n) (+ n 1))
                                  0))",
                "\"01\"",
            ),
        ],
    );
}

#[test]
fn unfold_right_assembles_the_results_of_its_mapper_from_the_right() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            (
                "(string-unfold-right (lambda (n) (< n (char->integer #\\A)))
                                      (lambda (n) (char-downcase (integer->char n)))
                                      (lambda (n) (- n 1))
                                      (char->integer #\\Z)
                                      #\\space
                                      (lambda (n) \" The English alphabet: \"))",
                "\" The English alphabet: abcdefghijklmnopqrstuvwxyz \"",
            ),
            (
                "(string-unfold-right null? (lambda (x) (string #\\[ (car x) #\\])) cdr '(#\\a #\\b #\\c))",
                "\"[c][b][a]\"",
            ),
            (
                "(string-unfold-right null? car cdr '(#\\a #\\b #\\c))",
                "\"cba\"",
            ),
            ("(string-unfold-right null? car cdr '())", "\"\""),
            (
                "(string-unfold-right null? car cdr '(#\\a #\\b) \">\" (lambda (s) \"<\"))",
                "\"<ba>\"",
            ),
            (
                "(string-unfold-right null? car cdr '(#\\a #\\b) #\\> (lambda (s) #\\<))",
                "\"<ba>\"",
            ),
            (
                "(string-unfold-right null? car cdr (list #\\a #\\λ #\\😀))",
                "\"😀λa\"",
            ),
            (
                "(string-unfold-right null? (lambda (x) (string (car x) #\\!)) cdr '(#\\a #\\λ))",
                "\"λ!a!\"",
            ),
        ],
    );
}

/// The calls `procedure` makes of its four procedures on a seed that runs
/// from 0 to 2, with the base `"<"` and a `make-final` that gives `">"`.
fn unfold_calls(interpreter: &mut Interpreter, procedure: &str) -> String {
    let source = format!(
        "(let ((seen '()))
           (define (note name n) (set! seen (cons (list name n) seen)))
           ({procedure} (lambda (n) (note 'stop n) (= n 2))
                        (lambda (n) (note 'map n) #\\a)
                        (lambda (n) (note 'next n) (+ n 1))
                        0 \"<\" (lambda (n) (note 'final n) \">\"))
           (reverse seen))"
    );
    eval_written(interpreter, &source)
}

#[test]
fn unfold_asks_its_procedures_in_the_order_of_the_text() {
    let mut interpreter = strings();
    for procedure in ["string-unfold", "string-unfold-right"] {
        assert_eq!(
            unfold_calls(&mut interpreter, procedure),
            "((stop 0) (map 0) (next 0) (stop 1) (map 1) (next 1) (stop 2) (final 2))",
            "{procedure}"
        );
    }
}

#[test]
fn unfold_raises_where_a_result_is_neither_a_character_nor_a_string() {
    let mut interpreter = strings();
    for procedure in ["string-unfold", "string-unfold-right"] {
        for (source, irritant) in [
            (format!("({procedure} null? (lambda (x) 1) cdr '(a))"), "1"),
            (format!("({procedure} null? car cdr '(#\\a) 7)"), "7"),
            (
                format!("({procedure} null? car cdr '(#\\a) \"\" (lambda (s) 'z))"),
                "z",
            ),
            (
                format!("({procedure} null? car cdr '(#\\a) \"\" (lambda (s) (list 1)))"),
                "(1)",
            ),
        ] {
            assert_raises(
                &mut interpreter,
                &source,
                "not a character or string",
                &[irritant],
            );
        }
        for (source, irritant) in [
            (format!("({procedure} 1 car cdr '())"), "1"),
            (format!("({procedure} null? 2 cdr '())"), "2"),
            (format!("({procedure} null? car 3 '())"), "3"),
            (format!("({procedure} null? car cdr '() \"\" 4)"), "4"),
        ] {
            assert_raises(&mut interpreter, &source, "not a procedure", &[irritant]);
        }
    }
    assert_values(
        &mut interpreter,
        &[(
            "(let ((calls 0))
               (guard (e (#t #f))
                 (string-unfold (lambda (s) (set! calls (+ calls 1)) #t) car cdr '() 7))
               calls)",
            "0",
        )],
    );
}

#[test]
fn unfold_returns_a_million_characters_under_the_default_recursion_limit() {
    let mut interpreter = strings();
    for procedure in ["string-unfold", "string-unfold-right"] {
        assert_values(
            &mut interpreter,
            &[(
                &format!(
                    "(string-length ({procedure} (lambda (n) (= n {MILLION}))
                                                 (lambda (n) #\\a)
                                                 (lambda (n) (+ n 1))
                                                 0))"
                ),
                "1000000",
            )],
        );
    }
}

#[test]
fn folds_combine_the_characters_of_a_range_from_either_end() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-fold cons '() \"abc\")", "(#\\c #\\b #\\a)"),
            ("(string-fold-right cons '() \"abc\")", "(#\\a #\\b #\\c)"),
            ("(string-fold cons '() \"abcde\" 1 3)", "(#\\c #\\b)"),
            ("(string-fold-right cons '() \"abcde\" 1 3)", "(#\\b #\\c)"),
            ("(string-fold cons 'k \"abcde\" 3)", "(#\\e #\\d . k)"),
            ("(string-fold-right cons 'k \"abcde\" 3)", "(#\\d #\\e . k)"),
            ("(string-fold cons 'k \"abc\" 2 2)", "k"),
            ("(string-fold-right cons 'k \"abc\" 2 2)", "k"),
            ("(string-fold cons 'k \"\")", "k"),
            (
                "(string-fold (lambda (c n) (if (char-lower-case? c) (+ n 1) n)) 0 \"aBcDe\")",
                "3",
            ),
            ("(string-fold-right cons '() \"aλ😀\")", "(#\\a #\\λ #\\😀)"),
            (
                "(let ((seen '()))
                   (string-fold (lambda (c acc) (set! seen (cons (list c acc) seen)) (+ acc 1))
                                0 \"abc\")
                   (reverse seen))",
                "((#\\a 0) (#\\b 1) (#\\c 2))",
            ),
            (
                "(let ((seen '()))
                   (string-fold-right (lambda (c acc) (set! seen (cons (list c acc) seen)) (+ acc 1))
                                      0 \"abc\")
                   (reverse seen))",
                "((#\\c 0) (#\\b 1) (#\\a 2))",
            ),
            (
                "(let ((s (string-copy \"abc\")))
                   (string-fold (lambda (c acc) (string-set! s 2 #\\z) (cons c acc)) '() s))",
                "(#\\z #\\b #\\a)",
            ),
        ],
    );
    for call in ["string-fold", "string-fold-right"] {
        assert_raises(
            &mut interpreter,
            &format!("({call} 1 '() \"abc\")"),
            "not a procedure",
            &["1"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} cons '() 'abc)"),
            "not a string",
            &["abc"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} cons '() \"abc\" 2 1)"),
            "index out of range",
            &["2", "\"abc\""],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} cons '() \"abc\" 0 4)"),
            "index out of range",
            &["4", "\"abc\""],
        );
    }
}

#[test]
fn filter_and_remove_keep_the_characters_the_predicate_accepts_or_refuses() {
    let mut interpreter = strings();
    assert_values(
        &mut interpreter,
        &[
            ("(string-filter char-alphabetic? \"a1b2c3\")", "\"abc\""),
            ("(string-remove char-alphabetic? \"a1b2c3\")", "\"123\""),
            ("(string-filter char-alphabetic? \"a1b2c3\" 1 5)", "\"bc\""),
            ("(string-remove char-alphabetic? \"a1b2c3\" 2)", "\"23\""),
            ("(string-filter char-alphabetic? \"\")", "\"\""),
            ("(string-filter char-alphabetic? \"123\")", "\"\""),
            ("(string-remove (lambda (c) #t) \"abc\")", "\"\""),
            (
                "(string-filter (lambda (c) (char>? c #\\a)) \"aλ😀b\")",
                "\"λ😀b\"",
            ),
            ("(eq? (string-filter char? \"ab\") \"ab\")", "#f"),
            ("(equal? (string-filter char? \"ab\") \"ab\")", "#t"),
            ("(eq? (string-remove char? \"ab\") \"\")", "#f"),
            (
                "(let ((seen '()))
                   (string-filter (lambda (c) (set! seen (cons c seen)) (char=? c #\\b)) \"abc\")
                   (reverse seen))",
                "(#\\a #\\b #\\c)",
            ),
            (
                "(let ((s (string-copy \"abc\")))
                   (string-filter (lambda (c) (string-set! s 2 #\\z) #t) s))",
                "\"abz\"",
            ),
        ],
    );
    for call in ["string-filter", "string-remove"] {
        assert_raises(
            &mut interpreter,
            &format!("({call} 1 \"abc\")"),
            "not a procedure",
            &["1"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} char? 'abc)"),
            "not a string",
            &["abc"],
        );
        assert_raises(
            &mut interpreter,
            &format!("({call} char? \"abc\" 2 1)"),
            "index out of range",
            &["2", "\"abc\""],
        );
    }
}

/// The calls of the builders and folds on a string `s` of 50 letters then 50
/// digits and the list `cs` of its characters, with the value each gives and
/// how many calls of a callee it makes. A native callee runs in place, a
/// closure in a frame.
fn builder_cases(closure: bool) -> Vec<(String, &'static str, usize)> {
    let (predicate, empty, to_string, take, step, tabulate, final_) = if closure {
        (
            "(lambda (c) (char-alphabetic? c))",
            "(lambda (l) (null? l))",
            "(lambda (c) (string c c))",
            "(lambda (l) (car l))",
            "(lambda (l) (cdr l))",
            "(lambda (i) (integer->char (+ 65 (modulo i 26))))",
            "(lambda (l) \"..\")",
        )
    } else {
        (
            "char-alphabetic?",
            "null?",
            "string",
            "car",
            "cdr",
            "integer->char",
            "",
        )
    };
    let (unfold_right_length, map_length) = if closure {
        ("104", "200")
    } else {
        ("102", "100")
    };
    vec![
        (
            format!("(string-length (string-tabulate {tabulate} 100))"),
            "100",
            100,
        ),
        (
            format!("(string-length (string-unfold {empty} {take} {step} cs))"),
            "100",
            300,
        ),
        (
            format!(
                "(string-length (string-unfold-right {empty} {take} {step} cs \"ab\" {final_}))"
            ),
            unfold_right_length,
            300,
        ),
        ("(length (string-fold cons '() s))".into(), "100", 100),
        (
            "(length (string-fold-right (lambda (c a) (cons c a)) '() s))".into(),
            "100",
            100,
        ),
        (
            format!("(string-length (string-filter {predicate} s))"),
            "50",
            100,
        ),
        (
            format!("(string-length (string-remove {predicate} s))"),
            "50",
            100,
        ),
        (
            format!("(string-length (string-map {to_string} s))"),
            map_length,
            100,
        ),
    ]
}

#[test]
fn a_string_builder_keeps_its_values_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        for closure in [false, true] {
            let mut interpreter = strings();
            eval(
                &mut interpreter,
                "(define s (string-append (make-string 50 #\\a) (make-string 50 #\\1)))
                 (define cs (string->list s))",
            );
            interpreter.heap.collect_always = Some(collection);
            for (source, expected, calls) in builder_cases(closure) {
                let before = interpreter.heap.stats.collections;
                assert_eq!(
                    eval_written(&mut interpreter, &source),
                    expected,
                    "{collection:?}: {source}"
                );
                assert!(
                    interpreter.heap.stats.collections - before >= calls,
                    "{collection:?}: {source} collects between its calls"
                );
            }
        }
    }
}
