use crate::heap::{Census, Count};
use crate::interpreter::Interpreter;
use crate::testing::{assert_bound, assert_values, call_growth, eval, eval_error, irritant_texts};

#[test]
fn symbol_procedures_are_bound() {
    assert_bound(&["symbol?", "symbol=?", "symbol->string", "string->symbol"]);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for source in [
            "(symbol?)",
            "(symbol? 'a 'a)",
            "(symbol=?)",
            "(symbol=? 'a)",
            "(symbol->string)",
            "(symbol->string 'a 'a)",
            "(string->symbol)",
            "(string->symbol \"a\" \"a\")",
        ] {
            let error = eval_error(&mut interpreter, source);
            assert_eq!(error.message(), "wrong number of arguments", "{source}");
        }
    }
}

#[test]
fn symbols_follow_section_6_5() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(symbol? 'foo)", "#t"),
            ("(symbol? (car '(a b)))", "#t"),
            ("(symbol? \"bar\")", "#f"),
            ("(symbol? 'nil)", "#t"),
            ("(symbol? '())", "#f"),
            ("(symbol? #f)", "#f"),
            ("(symbol=? 'a 'a)", "#t"),
            ("(symbol=? 'a 'A)", "#f"),
            ("(symbol=? 'a 'a 'a)", "#t"),
            ("(symbol=? 'a 'a 'A)", "#f"),
            ("(symbol->string 'flying-fish)", "\"flying-fish\""),
            ("(symbol->string 'Martin)", "\"Martin\""),
            (
                "(symbol->string (string->symbol \"Malvina\"))",
                "\"Malvina\"",
            ),
            ("(symbol->string '|a b|)", "\"a b\""),
            ("(string->symbol \"mISSISSIppi\")", "mISSISSIppi"),
            ("(eq? 'bitBlt (string->symbol \"bitBlt\"))", "#t"),
            (
                "(eq? 'LollyPop (string->symbol (symbol->string 'LollyPop)))",
                "#t",
            ),
            ("(eq? 'x (string->symbol \"x\"))", "#t"),
            ("(eq? (string->symbol \"\") (string->symbol \"\"))", "#t"),
            (
                "(let ((s (symbol->string 'a))) (eq? s (symbol->string 'a)))",
                "#f",
            ),
        ],
    );
    for (source, message, irritant) in [
        ("(symbol->string \"a\")", "not a symbol", "\"a\""),
        ("(string->symbol 'a)", "not a string", "a"),
        ("(symbol=? 'a 1)", "not a symbol", "1"),
        ("(symbol=? 'a 'b 1)", "not a symbol", "1"),
    ] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), message, "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), [irritant], "{source}");
    }
}

#[test]
fn symbol_to_string_allocates_one_string() {
    let mut interpreter = Interpreter::new();
    let thunk = eval(&mut interpreter, "(define (name) (symbol->string 'a)) name");
    let (_, growth) = call_growth(&mut interpreter, thunk, &[]);
    assert_eq!(
        growth,
        Census {
            strings: Count { live: 1, slots: 1 },
            ..Census::default()
        }
    );
}

#[test]
fn symbol_names_are_immutable() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(&mut interpreter, "(string-set! (symbol->string 'a) 0 #\\x)");
    assert_eq!(error.message(), "immutable object");
    assert_eq!(irritant_texts(&interpreter, &error), ["\"a\""]);
}
