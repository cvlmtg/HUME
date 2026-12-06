use super::*;
use crate::ErrorKind;
use crate::library::LibraryNamePart;
use crate::testing::{assert_raises, recursion_at_depth, serve_libraries, serve_loads};

#[test]
fn auxiliary_syntax_matches_by_binding() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define else #f)");
    let value = eval(&mut interpreter, "(cond (else 1))");
    assert!(matches!(value, Value::Unspecified), "{value:?}");
    assert_values(
        &mut interpreter,
        &[("(let ((=> #f)) (cond (#t => 'ok)))", "ok")],
    );
}

#[test]
fn auxiliary_syntax_is_not_a_variable() {
    let mut interpreter = Interpreter::new();
    for (source, name) in [("else", "else"), ("(set! => 1)", "=>"), ("(car _)", "_")] {
        assert_raises(
            &mut interpreter,
            source,
            "keyword used as a variable",
            &[name],
        );
    }
}

#[test]
fn rewrites_reach_standard_procedures_whatever_the_repl_defines() {
    for (definition, form, expected) in [
        ("(define (cons a b) 'mine)", "`(1 ,2)", "(1 2)"),
        ("(define (append a b) 'mine)", "`(1 ,@(list 2))", "(1 2)"),
        ("(define (list->vector l) 'mine)", "`#(1 ,2)", "#(1 2)"),
        (
            "(define (memv x l) #f)",
            "(case 1 ((1) 'one) (else 'no))",
            "one",
        ),
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, definition);
        assert_values(&mut interpreter, &[(form, expected)]);
    }
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define (cons a b) 'mine)");
    assert_values(&mut interpreter, &[("(cons 1 2)", "mine")]);
}

#[test]
fn a_builtin_a_procedure_read_is_not_defined_afterwards() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define (old p) (car p))");
    assert_raises(
        &mut interpreter,
        "(set! car cdr)",
        "immutable binding",
        &["car"],
    );
    for definition in [
        "(define (car p) 'mine)",
        "(define-values (car) (values cdr))",
        "(import (scheme base)) (define car cdr)",
    ] {
        assert_raises(
            &mut interpreter,
            definition,
            "imported binding defined after its use",
            &["car"],
        );
    }
    assert_values(
        &mut interpreter,
        &[("(old '(1 2))", "1"), ("(car '(1 2))", "1")],
    );
}

#[test]
fn a_builtin_only_top_level_expressions_read_is_defined_afterwards() {
    let mut interpreter = Interpreter::new();
    assert_values(&mut interpreter, &[("(car '(1 2))", "1")]);
    eval(
        &mut interpreter,
        "(define (car p) 'mine) (define (new p) (car p))",
    );
    assert_values(
        &mut interpreter,
        &[("(new '(1 2))", "mine"), ("(car '(1 2))", "mine")],
    );
}

#[test]
fn a_procedure_follows_a_definition_of_a_provided_name_it_read() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 1)) (define (last-word words) (last words))",
    );
    assert_values(&mut interpreter, &[("(last-word '(1 2))", "2")]);
    eval(&mut interpreter, "(define (last items) 'mine)");
    assert_values(
        &mut interpreter,
        &[("(last-word '(1 2))", "mine"), ("(last '(1 2))", "mine")],
    );
    eval(&mut interpreter, "(set! last (lambda (items) 'assigned))");
    assert_values(&mut interpreter, &[("(last-word '(1 2))", "assigned")]);
}

#[test]
fn a_procedure_follows_a_definition_of_a_native_it_read() {
    let mut interpreter = Interpreter::new();
    add1(&mut interpreter);
    eval(&mut interpreter, "(define (bump n) (add1 n))");
    assert_values(&mut interpreter, &[("(bump 5)", "6")]);
    eval(&mut interpreter, "(define (add1 n) (- n 1))");
    assert_values(&mut interpreter, &[("(bump 5)", "4")]);
}

#[test]
fn a_procedure_follows_a_define_values_of_provided_names_it_read() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 1)) (define (ends items) (list (first items) (last items)))",
    );
    assert_values(&mut interpreter, &[("(ends '(1 2 3))", "(1 3)")]);
    eval(
        &mut interpreter,
        "(define-values (first last) (values (lambda (items) 'a) (lambda (items) 'b)))",
    );
    assert_values(&mut interpreter, &[("(ends '(1 2 3))", "(a b)")]);
}

#[test]
fn a_provided_name_a_procedure_read_is_unbound_while_its_definition_runs() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 1)) \
         (define (last-word words) (last words)) \
         (define (first-word words) (first words))",
    );
    // The expression of the first calls the procedure that read the name,
    // and that of the second reads the name itself.
    for definition in ["(define last (last-word '(1)))", "(define last last)"] {
        assert_raises(&mut interpreter, definition, "unbound variable", &["last"]);
    }
    assert_raises(
        &mut interpreter,
        "(last-word '(1))",
        "unbound variable",
        &["last"],
    );
    assert_raises(
        &mut interpreter,
        "(define-values (first other) (values first 1))",
        "unbound variable",
        &["first"],
    );
    assert_raises(
        &mut interpreter,
        "(first-word '(1))",
        "unbound variable",
        &["first"],
    );
}

#[test]
fn a_provided_name_a_procedure_read_is_not_assigned() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 1)) (define (last-word words) (last words))",
    );
    assert_raises(
        &mut interpreter,
        "(set! last car)",
        "immutable binding",
        &["last"],
    );
    assert_values(&mut interpreter, &[("(last-word '(1 2))", "2")]);
}

#[test]
fn a_repeated_import_keeps_how_procedures_read_a_name() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 1)) (define (last-word words) (last words)) \
         (import (srfi 1)) (define (last items) 'mine)",
    );
    assert_values(&mut interpreter, &[("(last-word '(1 2))", "mine")]);
}

#[test]
fn an_export_of_a_scheme_library_a_procedure_read_is_not_defined_afterwards() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(L)",
            "(define-library (L) (export x bump!) (import (scheme base)) \
             (begin (define x 3) (define (bump!) (set! x (+ x 1)))))",
        )],
    );
    eval(&mut interpreter, "(import (L)) (define (get) x) (bump!)");
    assert_values(&mut interpreter, &[("(get)", "4")]);
    assert_raises(
        &mut interpreter,
        "(define x 5)",
        "imported binding defined after its use",
        &["x"],
    );
    assert_values(&mut interpreter, &[("(bump!) (get)", "5")]);
}

#[test]
fn a_literal_matches_a_provided_name_a_procedure_read() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(M)",
            "(define-library (M) (export choose) (import (scheme base) (srfi 1)) \
             (begin (define-syntax choose \
               (syntax-rules (last) ((_ last) 'literal) ((_ form) 'other)))))",
        )],
    );
    eval(
        &mut interpreter,
        "(import (srfi 1) (M)) (define (last-word words) (last words))",
    );
    assert_values(&mut interpreter, &[("(choose last)", "literal")]);
    eval(&mut interpreter, "(define (last items) 'mine)");
    assert_values(&mut interpreter, &[("(choose last)", "other")]);
}

#[test]
fn an_expansion_of_a_library_macro_keeps_the_provided_name_it_inserts() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(H)",
            "(define-library (H) (export final) (import (scheme base) (srfi 1)) \
             (begin (define-syntax final (syntax-rules () ((_ items) (last items))))))",
        )],
    );
    eval(
        &mut interpreter,
        "(import (srfi 1) (H)) \
         (define (before items) (final items)) \
         (define (named items) (last items)) \
         (define (last items) 'mine) \
         (define (after items) (final items))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("(before '(1 2))", "2"),
            ("(after '(1 2))", "2"),
            ("(named '(1 2))", "mine"),
        ],
    );
}

#[test]
fn the_location_procedures_read_a_provided_name_at_outlives_them() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 1)) (define (last-word words) (last words)) (define last-word #f)",
    );
    interpreter.collect();
    eval(
        &mut interpreter,
        "(define a 1) (define b 2) (define (again words) (last words))",
    );
    assert_values(&mut interpreter, &[("(again '(1 2))", "2")]);
}

#[test]
fn a_definition_of_an_imported_variable_binds_before_its_expression_runs() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            // A body that called the builtin `length` would give 12.
            (
                "(define (length l) (if (null? l) 0 (+ 10 (length (cdr l))))) \
                 (length '(1 2 3))",
                "30",
            ),
            ("(begin (define (car p) 'mine) (car '(1)))", "mine"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(define cddr cddr)",
        "unbound variable",
        &["cddr"],
    );
    assert_raises(
        &mut interpreter,
        "(cddr '(1 2))",
        "unbound variable",
        &["cddr"],
    );
}

#[test]
fn a_call_of_a_builtin_through_a_variable_of_the_repl_is_a_native_call() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define add +)");
    let before = interpreter.vm.stats.native_calls;
    let value = eval(
        &mut interpreter,
        "(do ((i 0 (+ i 1))) ((= i 1000) i) (add i 1))",
    );
    assert_eq!(as_fixnum(value), 1000);
    assert_eq!(interpreter.vm.stats.native_calls - before, 1000);
}

#[test]
fn a_literal_matches_while_both_identifiers_share_a_binding() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax otherwise? \
           (syntax-rules (else) ((_ else) 'yes) ((_ other) 'no)))",
    );
    assert_values(&mut interpreter, &[("(otherwise? else)", "yes")]);
    eval(&mut interpreter, "(define else 1)");
    assert_values(
        &mut interpreter,
        &[
            ("(otherwise? else)", "yes"),
            ("(let ((else 1)) (otherwise? else))", "no"),
        ],
    );
}

#[test]
fn feature_requirement_operators_are_read_by_name() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define (not x) x) (define library 1)");
    assert_values(
        &mut interpreter,
        &[
            ("(cond-expand ((not r7rs) 1) (else 2))", "2"),
            ("(cond-expand ((library (scheme base)) 1) (else 2))", "1"),
            ("(let ((and 1)) (cond-expand ((and r7rs) 1)))", "1"),
        ],
    );
}

#[test]
fn an_inserted_definition_does_not_take_a_name_that_was_only_referenced() {
    const DEF_TMP: &str = "(define-syntax def-tmp (syntax-rules () ((_ v) (define tmp v))))";
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, DEF_TMP);
    eval(&mut interpreter, "(define (show) tmp) (def-tmp 1)");
    assert_raises(&mut interpreter, "(show)", "unbound variable", &["tmp"]);
    assert_raises(&mut interpreter, "tmp", "unbound variable", &["tmp"]);

    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, DEF_TMP);
    eval(&mut interpreter, "(define tmp 0) (def-tmp 1)");
    assert_values(&mut interpreter, &[("tmp", "1")]);
}

#[test]
fn an_inserted_definition_assigns_the_variable_an_earlier_definition_of_its_form_made() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax outer \
           (syntax-rules () \
             ((_ get) \
              (begin \
                (define tmp 1) \
                (define-syntax inner (syntax-rules () ((_) (define tmp 2)))) \
                (inner) \
                (define (get) tmp)))))",
    );
    eval(&mut interpreter, "(outer get)");
    assert_values(&mut interpreter, &[("(get)", "2")]);

    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-syntax outer \
           (syntax-rules () \
             ((_ get inner) \
              (begin \
                (define tmp 1) \
                (define-syntax inner (syntax-rules () ((_) (define tmp 2)))) \
                (define (get) tmp)))))",
    );
    eval(&mut interpreter, "(outer get in)");
    eval(&mut interpreter, "(in)");
    assert_values(&mut interpreter, &[("(get)", "2")]);
}

/// A top-level form changes its environment only once it has expanded:
/// one that raises during expansion leaves every binding, and every
/// location, as it found them.
#[test]
fn a_form_that_fails_to_expand_leaves_the_environment_as_it_was() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define x 1)");
    let live = live_locations(&mut interpreter);
    for form in [
        "(begin (define-syntax x (syntax-rules () ((_) 2))) (if))",
        "(begin (define-syntax car (syntax-rules () ((_ p) 'mine))) (if))",
        "(begin (define-syntax m (syntax-rules () ((_) 3))) (if))",
        "(begin (define y 4) (if))",
        "(begin (define (f) never-bound) (if))",
        "(begin (define-syntax d (syntax-rules () ((_) (define hidden 5)))) (d) (if))",
    ] {
        let error = eval_error(&mut interpreter, form);
        assert_eq!(error.message(), "malformed if", "{form}");
    }
    assert_eq!(live_locations(&mut interpreter), live);
    assert_values(&mut interpreter, &[("x", "1"), ("(car '(1 2))", "1")]);
    assert_raises(&mut interpreter, "(m)", "unbound variable", &["m"]);
}

/// How many locations are live after a collection.
fn live_locations(interpreter: &mut Interpreter) -> usize {
    interpreter.collect();
    interpreter.heap.locations().live()
}

/// The handle of the environment `source` evaluates to.
pub(super) fn environment_of(interpreter: &mut Interpreter, source: &str) -> EnvironmentHandle {
    match eval(interpreter, source) {
        Value::Environment(environment) => environment,
        other => panic!("{source}: {other:?} is no environment"),
    }
}

/// The most frames and the most runs active at once while a fresh
/// interpreter evaluates `source`.
fn peaks(source: &str) -> (usize, usize) {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, source);
    (
        interpreter.vm.stats.frame_peak,
        interpreter.vm.stats.run_peak,
    )
}

#[test]
fn eval_runs_in_the_environment_it_is_given() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[("(eval '(* 7 3) (environment '(scheme base)))", "21")],
    );
    eval(&mut interpreter, "(define + -)");
    assert_values(
        &mut interpreter,
        &[
            ("(eval '(+ 1 2) (environment '(scheme base)))", "3"),
            ("(eval '(+ 1 2) (interaction-environment))", "-1"),
        ],
    );
}

#[test]
fn an_environment_made_from_import_sets_is_immutable() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(eval '(define foo 32) (environment '(scheme base)))",
        "immutable environment",
        &["foo"],
    );
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e (#t (error-object-message e))) \
               (eval '(define foo 32) (environment '(scheme base))))",
            "\"immutable environment\"",
        )],
    );
    assert_raises(
        &mut interpreter,
        "(eval '(set! car cdr) (environment '(scheme base)))",
        "immutable binding",
        &["car"],
    );
    assert_raises(
        &mut interpreter,
        "(eval 1 'x)",
        "not an environment",
        &["x"],
    );
    assert_raises(
        &mut interpreter,
        "(eval 'car (environment))",
        "unbound variable",
        &["car"],
    );
    assert_raises(
        &mut interpreter,
        "(eval '(define-syntax m (syntax-rules () ((_) 1))) (environment '(scheme base)))",
        "immutable environment",
        &["m"],
    );
}

#[test]
fn eval_defines_in_the_interaction_environment() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(eval '(define z 3) (interaction-environment))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("z", "3"),
            (
                "(call-with-values \
                   (lambda () (eval '(values 1 2) (interaction-environment))) list)",
                "(1 2)",
            ),
            (
                "(guard (e (#t (error-object-message e))) \
                   (eval '(if) (interaction-environment)))",
                "\"malformed if\"",
            ),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(eval '(if) (interaction-environment))",
        "malformed if",
        &["(if)"],
    );
    eval(&mut interpreter, "(define l (list 1 2))");
    eval(
        &mut interpreter,
        "(eval (list 'quote l) (interaction-environment))",
    );
    eval(&mut interpreter, "(set-car! l 9)");
    assert_values(&mut interpreter, &[("l", "(9 2)")]);
}

#[test]
fn environments_are_objects() {
    let mut interpreter = Interpreter::new();
    let environment = eval_written(&mut interpreter, "(environment '(scheme base))");
    insta::assert_snapshot!(environment, @"#<environment>");
    assert_values(
        &mut interpreter,
        &[
            ("(let ((e (environment '(scheme base)))) (eqv? e e))", "#t"),
            (
                "(eqv? (environment '(scheme base)) (environment '(scheme base)))",
                "#f",
            ),
            (
                "(eq? (interaction-environment) (interaction-environment))",
                "#t",
            ),
        ],
    );
    interpreter.collect();
    let before = interpreter.heap.census().environments.live;
    eval(
        &mut interpreter,
        "(do ((i 0 (+ i 1))) ((= i 10)) (environment '(scheme base)) (environment))",
    );
    interpreter.collect();
    assert_eq!(interpreter.heap.census().environments.live, before);
}

#[test]
fn eval_runs_as_frames_of_the_running_vm() {
    let eval_at_bottom = |depth: usize| {
        peaks(&recursion_at_depth(
            0,
            depth,
            "(eval '1 (interaction-environment))",
        ))
    };
    let environment_at_bottom = |depth: usize| {
        peaks(&recursion_at_depth(
            0,
            depth,
            "(begin (environment '(scheme base)) 0)",
        ))
    };
    for at_bottom in [eval_at_bottom, environment_at_bottom] {
        let (shallow, deep) = (at_bottom(10), at_bottom(30));
        assert_eq!(deep.0 - shallow.0, 20);
        assert_eq!((shallow.1, deep.1), (1, 1));
    }
    let code_recursing = |depth: usize| {
        peaks(&format!(
            "(eval '(let f ((n 0)) (if (= n {depth}) 0 (+ 1 (f (+ n 1))))) \
               (interaction-environment))"
        ))
    };
    assert_eq!(code_recursing(30).0 - code_recursing(10).0, 20);

    let rounds = |count: usize| {
        peaks(&format!(
            "(define (loop n) \
               (if (= n 0) 'done \
                   (eval (list 'loop (- n 1)) (interaction-environment)))) \
             (loop {count})"
        ))
    };
    assert_eq!(rounds(100), rounds(10_000));
    assert_eq!(rounds(100).1, 1);
    let environments = |count: usize| {
        peaks(&format!(
            "(define (loop n) \
               (if (= n 0) 'done \
                   (begin (environment '(scheme base)) (loop (- n 1))))) \
             (loop {count})"
        ))
    };
    assert_eq!(environments(100), environments(1_000));
}

#[test]
fn eval_keeps_the_dynamic_environment_and_the_limit() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(define p (make-parameter 1))");
    assert_values(
        &mut interpreter,
        &[(
            "(parameterize ((p 2)) (eval '(p) (interaction-environment)))",
            "2",
        )],
    );
    eval(&mut interpreter, "(define out '()) (define escape #f)");
    assert_values(
        &mut interpreter,
        &[(
            "(call/cc (lambda (k) \
               (set! escape k) \
               (dynamic-wind \
                 (lambda () #f) \
                 (lambda () (eval '(escape 1) (interaction-environment))) \
                 (lambda () (set! out (cons 'after out))))))",
            "1",
        )],
    );
    assert_values(&mut interpreter, &[("out", "(after)")]);

    interpreter.set_recursion_limit(200);
    eval(
        &mut interpreter,
        "(define (down n) (+ 1 (eval (list 'down (- n 1)) (interaction-environment))))",
    );
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e (#t (error-object-message e))) (down 1000))",
            "\"recursion limit exceeded\"",
        )],
    );
}

#[test]
fn an_unbound_reference_in_a_sealed_environment_leaves_no_location() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e (#t (error-object-irritants e))) \
               (eval 'nope (environment '(scheme base))))",
            "(nope)",
        )],
    );
    let before = live_locations(&mut interpreter);
    eval(
        &mut interpreter,
        "(do ((i 0 (+ i 1))) ((= i 1000)) \
           (guard (e (#t 0)) (eval 'nope (environment '(scheme base)))))",
    );
    assert_eq!(live_locations(&mut interpreter), before);
}

#[test]
fn eval_compiles_only_its_datum() {
    let mut interpreter = Interpreter::new();
    let sealed = environment_of(
        &mut interpreter,
        "(define env (environment '(scheme base))) env",
    );
    let interaction = interpreter.top.interaction();
    let state = |interpreter: &Interpreter| {
        (
            interpreter.top.libraries.stats.loads,
            interpreter.heap.environment(sealed).stats.insertions,
            interpreter.heap.environment(interaction).stats.insertions,
            interpreter.heap.locations().live(),
        )
    };
    // The first expansion of the loop records where its body reads `+`,
    // `=` and `eval`.
    let evals = "(do ((i 0 (+ i 1))) ((= i 1000)) (eval '(+ 1 2) env))";
    eval(&mut interpreter, evals);
    let before = state(&interpreter);
    eval(&mut interpreter, evals);
    assert_eq!(state(&interpreter), before);

    eval(&mut interpreter, "(define here (interaction-environment))");
    let before = state(&interpreter);
    eval(
        &mut interpreter,
        "(do ((i 0 (+ i 1))) ((= i 1000)) (eval '(define z 1) here))",
    );
    let after = state(&interpreter);
    assert_eq!(after.0, before.0);
    assert_eq!(after.1, before.1);
    assert_eq!(after.2, before.2 + 1);
    assert_eq!(after.3, before.3 + 1);
}

#[test]
fn environment_inserts_only_what_it_yields() {
    let mut interpreter = Interpreter::new();
    let resolved = serve_libraries(&mut interpreter, &[]);
    let all = environment_of(&mut interpreter, "(environment '(scheme base))");
    let base = [
        LibraryNamePart::Identifier("scheme".into()),
        LibraryNamePart::Identifier("base".into()),
    ];
    let library = interpreter
        .top
        .libraries
        .loaded(&base)
        .expect("(scheme base) is loaded by its first import");
    let mut names: Vec<&str> = library
        .names()
        .map(|name| interpreter.heap.symbol_name(name))
        .collect();
    names.sort_unstable();
    let exported = names.len();
    assert_eq!(exported, 238);
    assert_eq!(interpreter.heap.environment(all).stats.insertions, exported);
    let listed: Vec<String> = names[..150]
        .iter()
        .map(|name| format!("s:{name}"))
        .collect();
    let except = format!(
        "(environment '(except (prefix (scheme base) s:) {}))",
        listed.join(" ")
    );

    let steps = |interpreter: &Interpreter| {
        let library = interpreter.top.libraries.loaded(&base).expect("loaded");
        (
            library.stats.steps.get(),
            interpreter.top.libraries.stats.loads,
        )
    };
    let (steps_before, loads_before) = steps(&interpreter);
    let modified = environment_of(&mut interpreter, &except);
    let (steps_after, loads_after) = steps(&interpreter);
    let yielded = exported - listed.len();
    let insertions = interpreter.heap.environment(modified).stats.insertions;
    assert_eq!(insertions, yielded);
    // A listed identifier passes the modifiers once to be found and once
    // more where the enumeration meets it.
    assert!(
        steps_after - steps_before <= (yielded + 2 * listed.len()) * 2,
        "{} steps",
        steps_after - steps_before
    );
    assert_eq!(loads_after, loads_before);

    let again = environment_of(&mut interpreter, "(environment '(scheme base))");
    assert_eq!(
        interpreter.heap.environment(again).stats.insertions,
        exported
    );
    assert_eq!(steps(&interpreter).1, loads_before);
    assert!(resolved.borrow().is_empty(), "{:?}", resolved.borrow());
}

#[test]
fn a_tail_call_of_eval_keeps_its_call_for_the_backtrace() {
    let mut interpreter = Interpreter::new();
    let source = "(define (h x) (eval '(if) (interaction-environment))) (h 1)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "malformed if");
    assert_eq!(
        error.backtrace(),
        [
            Location::new(Source::new("eval", ""), None),
            at(Some(span_of(
                source,
                "(eval '(if) (interaction-environment))"
            ))),
            at(Some(span_of(source, "(h 1)"))),
        ]
    );
}

#[test]
fn load_evaluates_a_file_form_by_form() {
    let mut interpreter = Interpreter::new();
    let bad = "(define ok 1)\n(1 2)";
    let calls = serve_loads(
        &mut interpreter,
        &[
            ("f.scm", "(define a 1) (define b (+ a 1))"),
            ("half.scm", "(define c 1) ("),
            (
                "fold.scm",
                "#!fold-case (define ABC 1) (define Def (+ abc 1))",
            ),
            ("bad.scm", bad),
        ],
    );
    let value = eval(&mut interpreter, "(load \"f.scm\")");
    assert!(matches!(value, Value::Unspecified), "{value:?}");
    assert_values(&mut interpreter, &[("b", "2")]);
    assert_eq!(*calls.borrow(), [None]);

    let error = eval_error(&mut interpreter, "(load \"half.scm\")");
    assert_eq!(
        error.message(),
        ReadErrorKind::Unterminated(Construct::List).to_string()
    );
    // The unterminated list opens after `(define c 1) `.
    assert_eq!(
        error.backtrace().first(),
        Some(&Location::new(Source::new("half.scm", ""), Some(13..13)))
    );
    assert_values(&mut interpreter, &[("c", "1")]);

    eval(&mut interpreter, "(load \"fold.scm\")");
    assert_values(&mut interpreter, &[("abc", "1"), ("def", "2")]);

    assert_raises(
        &mut interpreter,
        "(load \"f.scm\" (environment '(scheme base)))",
        "immutable environment",
        &["a"],
    );
    assert_raises(&mut interpreter, "(load 1)", "not a string", &["1"]);
    assert_raises(
        &mut interpreter,
        "(load \"f.scm\" 'x)",
        "not an environment",
        &["x"],
    );
    let error = eval_error(&mut interpreter, "(load \"nope.scm\")");
    assert_eq!(error.message(), "cannot load");
    assert_eq!(
        irritant_texts(&interpreter, &error),
        ["\"nope.scm\"", "\"no nope.scm\""]
    );
    assert_values(
        &mut interpreter,
        &[(
            "(guard (e (#t (error-object-message e))) (load \"nope.scm\"))",
            "\"cannot load\"",
        )],
    );

    let source = "(load \"bad.scm\")";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "not a procedure");
    assert_eq!(
        error.backtrace(),
        [
            Location::new(Source::new("bad.scm", ""), Some(span_of(bad, "(1 2)"))),
            at(Some(0..source.len())),
        ]
    );

    let mut bare = Interpreter::new();
    let error = eval_error(&mut bare, "(load \"a.scm\")");
    assert_eq!(error.message(), "cannot load");
    assert_eq!(
        irritant_texts(&bare, &error),
        ["\"a.scm\"", "\"no include resolver\""]
    );
}

#[test]
fn a_load_of_a_file_not_supplied_is_a_file_error_naming_the_file() {
    let mut interpreter = Interpreter::new();
    serve_loads(&mut interpreter, &[]);
    let mut bare = Interpreter::new();
    let source = "(guard (e (#t (list (file-error? e) (read-error? e) \
                                   (error-object-message e) \
                                   (car (error-object-irritants e))))) \
                    (load \"no-such-file.scm\"))";
    for interpreter in [&mut interpreter, &mut bare] {
        assert_values(
            interpreter,
            &[(source, "(#t #f \"cannot load\" \"no-such-file.scm\")")],
        );
        let error = eval_error(interpreter, "(load \"no-such-file.scm\")");
        assert_eq!(error.kind(), ErrorKind::File);
    }
}

#[test]
fn load_survives_a_collection_between_forms() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    serve_loads(
        &mut interpreter,
        &[(
            "f.scm",
            "(define kept (pair 1 2)) (churn) \
             (define-syntax twice (syntax-rules () ((_ e) (begin e e)))) \
             (define xs (list 1 2 3)) \
             (churn) \
             (define count 0) \
             (twice (set! count (+ count 1))) \
             (define total (apply + xs))",
        )],
    );
    eval_collecting(&mut interpreter, "(load \"f.scm\")");
    assert_values(
        &mut interpreter,
        &[
            ("kept", "(1 . 2)"),
            ("xs", "(1 2 3)"),
            ("count", "2"),
            ("total", "6"),
        ],
    );
}

#[test]
fn load_runs_as_frames_of_the_running_vm() {
    let load_peaks = |files: &[(&str, &str)], source: &str| {
        let mut interpreter = Interpreter::new();
        serve_loads(&mut interpreter, files);
        eval(&mut interpreter, source);
        (
            interpreter.vm.stats.frame_peak,
            interpreter.vm.stats.run_peak,
        )
    };
    let one = [("one.scm", "1")];
    let load_at_bottom = |depth: usize| {
        load_peaks(
            &one,
            &recursion_at_depth(0, depth, "(begin (load \"one.scm\") 0)"),
        )
    };
    let (shallow, deep) = (load_at_bottom(10), load_at_bottom(30));
    assert_eq!(deep.0 - shallow.0, 20);
    assert_eq!((shallow.1, deep.1), (1, 1));

    let code_recursing = |depth: usize| {
        let text = format!("(let f ((n 0)) (if (= n {depth}) 0 (+ 1 (f (+ n 1)))))");
        load_peaks(&[("rec.scm", &text)], "(load \"rec.scm\")")
    };
    assert_eq!(code_recursing(30).0 - code_recursing(10).0, 20);

    let rounds = |count: usize| {
        load_peaks(
            &one,
            &format!(
                "(define (loop n) \
                   (if (= n 0) 'done (begin (load \"one.scm\") (loop (- n 1))))) \
                 (loop {count})"
            ),
        )
    };
    assert_eq!(rounds(100), rounds(1_000));
    assert_eq!(rounds(100).1, 1);

    let forms = |count: usize| {
        let text = "(define x 1) ".repeat(count);
        load_peaks(&[("many.scm", &text)], "(load \"many.scm\")")
    };
    assert_eq!(forms(10), forms(1_000));
}

#[test]
fn load_and_eval_take_imports_in_the_interaction_environment() {
    let mut interpreter = Interpreter::new();
    serve_loads(
        &mut interpreter,
        &[(
            "imports.scm",
            "(import (prefix (scheme base) s:)) (define loaded (s:car '(1 2)))",
        )],
    );
    eval(&mut interpreter, "(load \"imports.scm\")");
    eval(
        &mut interpreter,
        "(eval '(import (prefix (scheme base) e:)) (interaction-environment))",
    );
    assert_values(
        &mut interpreter,
        &[
            ("loaded", "1"),
            ("(s:cdr '(1 2))", "(2)"),
            ("(e:cdr '(1 2))", "(2)"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(eval '(import (scheme char)) (environment '(scheme base)))",
        "unbound variable",
        &["import"],
    );
}

#[test]
fn an_include_in_data_given_to_eval_has_no_including_source() {
    let mut interpreter = Interpreter::new();
    let calls = serve_loads(&mut interpreter, &[("f.scm", "(define included 1)")]);
    eval(
        &mut interpreter,
        "(eval '(include \"f.scm\") (interaction-environment))",
    );
    assert_values(&mut interpreter, &[("included", "1")]);
    assert_eq!(*calls.borrow(), [None]);
}

#[test]
fn the_report_environments_hold_r5rs() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(eval '(* 7 3) (scheme-report-environment 5))", "21"),
            (
                "((eval '(lambda (f x) (f x x)) (null-environment 5)) + 10)",
                "20",
            ),
            ("(eval '(cond (else 1)) (scheme-report-environment 5))", "1"),
            ("(eval '(let ((x 1)) x) (null-environment 5))", "1"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(eval 'car (null-environment 5))",
        "unbound variable",
        &["car"],
    );
    assert_raises(
        &mut interpreter,
        "(eval '(set! car cdr) (scheme-report-environment 5))",
        "immutable binding",
        &["car"],
    );
    assert_raises(
        &mut interpreter,
        "(eval '(define foo 1) (scheme-report-environment 5))",
        "immutable environment",
        &["foo"],
    );
    for (source, version) in [
        ("(scheme-report-environment 4)", "4"),
        ("(null-environment 5.0)", "5.0"),
        ("(scheme-report-environment 'five)", "five"),
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "unsupported report version",
            &[version],
        );
    }
    assert_values(
        &mut interpreter,
        &[(
            "(eq? (scheme-report-environment 5) (scheme-report-environment 5))",
            "#t",
        )],
    );
}
