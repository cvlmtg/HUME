use super::*;
use crate::heap::Heap;
use crate::library::provided_libraries;
use crate::testing::assert_raises;

/// An interpreter whose native `make-environment` returns a new
/// interaction environment, and whose include resolver supplies `files`.
fn making_interpreter(files: &[(&str, &str)]) -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new(
            "make-environment",
            Arity::Exactly(0),
            |_, heap, _| heap.alloc_interaction_environment(),
        )],
    );
    serve_loads(&mut interpreter, files);
    interpreter
}

#[test]
fn a_made_environment_has_definitions_of_its_own() {
    let mut interpreter = making_interpreter(&[]);
    eval(
        &mut interpreter,
        "(define a (make-environment)) \
         (define b (make-environment)) \
         (eval '(define x 1) a) \
         (define y 2)",
    );
    assert_values(&mut interpreter, &[("(eval 'x a)", "1")]);
    assert_raises(&mut interpreter, "x", "unbound variable", &["x"]);
    assert_raises(&mut interpreter, "(eval 'x b)", "unbound variable", &["x"]);
    assert_raises(&mut interpreter, "(eval 'y a)", "unbound variable", &["y"]);
}

#[test]
fn interaction_environment_returns_the_environment_it_is_called_in() {
    let mut interpreter = making_interpreter(&[]);
    eval(&mut interpreter, "(define a (make-environment))");
    assert_values(
        &mut interpreter,
        &[
            ("(eq? (eval '(interaction-environment) a) a)", "#t"),
            (
                "(eq? (eval '(interaction-environment) (interaction-environment)) \
                      (interaction-environment))",
                "#t",
            ),
            (
                "(eq? (eval '(interaction-environment) a) (interaction-environment))",
                "#f",
            ),
        ],
    );
}

#[test]
fn load_without_an_environment_loads_where_its_caller_was_compiled() {
    let mut interpreter = making_interpreter(&[
        ("outer.scm", "(define outer 1) (load \"inner.scm\")"),
        ("inner.scm", "(define inner 2)"),
        ("later.scm", "(define later 3)"),
    ]);
    eval(
        &mut interpreter,
        "(define a (make-environment)) \
         (load \"outer.scm\" a) \
         (eval '(define (load-later) (load \"later.scm\")) a) \
         ((eval 'load-later a))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eval 'outer a)", "1"),
            ("(eval 'inner a)", "2"),
            ("(eval 'later a)", "3"),
        ],
    );
    for name in ["outer", "inner", "later"] {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
    }
}

#[test]
fn a_made_environment_imports_and_binds_the_keyword_procedures() {
    let mut interpreter = making_interpreter(&[]);
    eval(
        &mut interpreter,
        "(define a (make-environment)) \
         (define b (make-environment)) \
         (eval '(import (srfi 1)) a)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eval '(fold + 0 '(1 2 3)) a)", "6"),
            ("(eval '(keyword? #:k) a)", "#t"),
        ],
    );
    assert_raises(&mut interpreter, "fold", "unbound variable", &["fold"]);
    assert_raises(
        &mut interpreter,
        "(eval 'fold b)",
        "unbound variable",
        &["fold"],
    );
}

#[test]
fn an_import_of_load_or_interaction_environment_into_a_made_environment_names_it() {
    let mut interpreter = making_interpreter(&[
        ("plain.scm", "(define plain 1)"),
        ("renamed.scm", "(define renamed 2)"),
    ]);
    eval(
        &mut interpreter,
        "(define a (make-environment)) \
         (eval '(import (scheme load) (scheme repl)) a) \
         (eval '(load \"plain.scm\") a) \
         (eval '(import (rename (scheme load) (load load-file)) \
                        (rename (scheme repl) (interaction-environment here))) \
               a) \
         (eval '(load-file \"renamed.scm\") a)",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eval 'plain a)", "1"),
            ("(eval 'renamed a)", "2"),
            ("(eq? (eval '(interaction-environment) a) a)", "#t"),
            ("(eq? (eval '(here) a) a)", "#t"),
            ("(eq? (eval 'load-file a) (eval 'load a))", "#t"),
            ("(eq? (eval 'load a) load)", "#f"),
        ],
    );
    for name in ["plain", "renamed"] {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
    }
}

#[test]
fn an_import_of_load_or_interaction_environment_into_the_interpreters_own_keeps_them() {
    let mut interpreter = making_interpreter(&[]);
    eval(
        &mut interpreter,
        "(define standard-load load) \
         (define standard-here interaction-environment) \
         (import (scheme load) (scheme repl) \
                 (rename (scheme load) (load load-file)) \
                 (rename (scheme repl) (interaction-environment here)))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(eq? load standard-load)", "#t"),
            ("(eq? load-file standard-load)", "#t"),
            ("(eq? interaction-environment standard-here)", "#t"),
            ("(eq? here standard-here)", "#t"),
        ],
    );
}

#[test]
fn provided_libraries_names_each_provided_library_in_table_order() {
    let names: Vec<String> = provided_libraries()
        .map(|name| {
            let parts: Vec<String> = name
                .iter()
                .map(|part| match part {
                    LibraryNamePart::Identifier(name) => name.to_string(),
                    LibraryNamePart::Integer(integer) => integer.to_string(),
                })
                .collect();
            format!("({})", parts.join(" "))
        })
        .collect();
    assert_eq!(
        names,
        [
            "(srfi 128)",
            "(srfi 146)",
            "(srfi 146 hash)",
            "(srfi 113)",
            "(srfi 111)",
            "(srfi 1)",
            "(srfi 132)",
            "(srfi 152)",
        ]
    );
    let mut interpreter = Interpreter::new();
    for name in names {
        eval(&mut interpreter, &format!("(import {name})"));
    }
}

#[test]
fn a_made_environment_lives_while_something_reaches_it() {
    let mut interpreter = making_interpreter(&[("late.scm", "(define late 4)")]);
    eval(
        &mut interpreter,
        "(define go \
           (let ((e (make-environment))) \
             (eval '(define (go) \
                      (load \"late.scm\") \
                      (eval 'late (interaction-environment))) \
                   e) \
             (eval 'go e)))",
    );
    interpreter.collect();
    assert_values(&mut interpreter, &[("(go)", "4")]);
    assert_raises(&mut interpreter, "late", "unbound variable", &["late"]);

    interpreter.collect();
    let before = interpreter.heap.census().environments.live;
    eval(
        &mut interpreter,
        "(do ((i 0 (+ i 1))) ((= i 10)) (make-environment))",
    );
    interpreter.collect();
    assert_eq!(interpreter.heap.census().environments.live, before);
}

#[test]
fn a_heap_no_interpreter_built_makes_no_interaction_environment() {
    let mut heap = Heap::default();
    let error = heap
        .alloc_interaction_environment()
        .expect_err("a heap without a standard environment");
    assert_eq!(error.message(), "the heap belongs to no interpreter");
    assert_eq!(heap.census().environments.live, 0);
}
