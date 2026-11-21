use crate::interpreter::Interpreter;
use crate::testing::{assert_bound, assert_values, eval_error, irritant_texts};

#[test]
fn boolean_procedures_are_bound() {
    assert_bound(&["not", "boolean?", "boolean=?"]);
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for source in [
            "(not)",
            "(not #t #t)",
            "(boolean?)",
            "(boolean? #t #t)",
            "(boolean=?)",
            "(boolean=? #t)",
        ] {
            let error = eval_error(&mut interpreter, source);
            assert_eq!(error.message(), "wrong number of arguments", "{source}");
        }
    }
}

#[test]
fn booleans_follow_section_6_3() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("#t", "#t"),
            ("#f", "#f"),
            ("'#f", "#f"),
            ("(not #t)", "#f"),
            ("(not 3)", "#f"),
            ("(not (list 3))", "#f"),
            ("(not #f)", "#t"),
            ("(not '())", "#f"),
            ("(not (list))", "#f"),
            ("(not 'nil)", "#f"),
            ("(boolean? #f)", "#t"),
            ("(boolean? 0)", "#f"),
            ("(boolean? '())", "#f"),
            ("(boolean=? #t #t)", "#t"),
            ("(boolean=? #f #f)", "#t"),
            ("(boolean=? #t #f)", "#f"),
            ("(boolean=? #f #f #f)", "#t"),
            ("(boolean=? #t #t #f)", "#f"),
        ],
    );
    for (source, irritant) in [("(boolean=? #t 1)", "1"), ("(boolean=? #t #f 'a)", "a")] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "not a boolean", "{source}");
        assert_eq!(irritant_texts(&interpreter, &error), [irritant], "{source}");
    }
}
