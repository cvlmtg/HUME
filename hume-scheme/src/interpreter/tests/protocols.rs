use super::*;
use crate::heap::{Census, Count};
use crate::testing::{
    assert_allocation_independent_of_count, assert_bound, call_growth, new_pairs, string_text,
    wide_string_source,
};

#[test]
fn protocol_procedures_are_bound() {
    assert_bound(&[
        "apply",
        "map",
        "for-each",
        "member",
        "assoc",
        "string-map",
        "string-for-each",
    ]);
    let mut interpreter = Interpreter::new();
    for source in ["(string-map char-upcase)", "(string-for-each char-upcase)"] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
    }
}

#[test]
fn apply_follows_section_6_10() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(apply + (list 3 4))", "7"),
            (
                "(define compose (lambda (f g) (lambda args (f (apply g args))))) \
                 ((compose sqrt *) 12 75)",
                "30",
            ),
            ("(apply + 1 2 '(3))", "6"),
            ("(apply list '())", "()"),
            ("(apply apply (list + (list 1 2)))", "3"),
            ("(let ((l (list 1 2))) (eq? l (apply list l)))", "#f"),
            ("(apply car '((1 2)))", "1"),
            ("(define (f) (apply + '(1 2 3))) (f)", "6"),
            ("(+ 1 (apply (lambda (a b c) (+ a b c)) '(1 2 3)))", "7"),
            (
                "(apply (case-lambda ((a) 'one) ((a b) 'two)) '(1 2))",
                "two",
            ),
        ],
    );
}

#[test]
fn apply_errors_carry_the_offending_value() {
    let mut interpreter = Interpreter::new();
    let Value::Native(apply) = eval(&mut interpreter, "apply") else {
        panic!("apply is a native");
    };
    for (source, count) in [("(apply +)", 1), ("(apply)", 0)] {
        let error = eval_error(&mut interpreter, source);
        assert_eq!(error.message(), "wrong number of arguments", "{source}");
        let [Value::Native(procedure), Value::Fixnum(reported)] = *error.irritants() else {
            panic!("{source}: irritants {:?}", error.irritants());
        };
        assert_eq!(procedure, apply, "{source}");
        assert_eq!(reported, count, "{source}");
    }
    error_about_form(&mut interpreter, "(apply + 1)", "not a list", "1");
    error_about_form(
        &mut interpreter,
        "(apply + '(1 . 2))",
        "not a list",
        "(1 . 2)",
    );
    error_about_form(&mut interpreter, "(apply 5 '())", "not a procedure", "5");

    let c = eval(
        &mut interpreter,
        "(define c (list 1 2)) (set-cdr! (cdr c) c) c",
    );
    let error = eval_error(&mut interpreter, "(apply + c)");
    assert_eq!(error.message(), "circular list");
    let &[irritant] = error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    assert_eq!(as_pair(irritant), as_pair(c));

    let source = "(apply + 1)";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(
        error.backtrace().first(),
        Some(&at(Some(span_of(source, source))))
    );
}

#[test]
fn apply_is_reachable_from_call() {
    let mut interpreter = Interpreter::new();
    let [apply, add, list] =
        ["apply", "+", "(list 1 2)"].map(|source| eval(&mut interpreter, source));
    let value = interpreter
        .call(apply, &[add, list])
        .expect("apply accepts a procedure and a list");
    assert_eq!(as_fixnum(value), 3);
}

#[test]
fn a_tail_apply_runs_in_its_callers_frame() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (loop n) (if (= n 0) 'done (apply loop (list (- n 1)))))",
    );
    let value = eval(&mut interpreter, &format!("(loop {MILLION})"));
    assert_eq!(written(&interpreter, value), "done");
    // The top-level form's frame, and the one frame the loop runs in.
    assert_eq!(interpreter.vm.frame_peak, 2);
}

#[test]
fn apply_spreads_on_the_stack() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define l (make-list 1000 1)) (define (id . args) args) \
         (define (sum) (apply + l)) (define (rest) (apply id l))",
    );
    let [l, sum, rest] = ["l", "sum", "rest"].map(|name| eval(&mut interpreter, name));

    let (value, growth) = call_growth(&mut interpreter, sum, &[]);
    assert_eq!(as_fixnum(value), 1000);
    assert_eq!(growth, Census::default());

    let (value, growth) = call_growth(&mut interpreter, rest, &[]);
    assert_eq!(growth, new_pairs(1000));
    assert_ne!(as_pair(value), as_pair(l));
}

#[test]
fn nested_apply_resolves_in_constant_rust_stack() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (nest n acc) (if (= n 0) acc (nest (- n 1) (list apply acc))))",
    );
    let value = eval(
        &mut interpreter,
        &format!("(apply apply (nest {MILLION} (list + (list 1 2))))"),
    );
    assert_eq!(as_fixnum(value), 3);
}

#[test]
fn a_loop_keeps_its_values_across_collections() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    eval(
        &mut interpreter,
        "(define l (do ((i 999 (- i 1)) (acc '() (cons i acc))) ((< i 0) acc)))",
    );
    let mut rest = eval_collecting(&mut interpreter, "(map (lambda (x) (churn) (pair x x)) l)");
    for i in 0..1000 {
        let pair = as_pair(rest);
        let item = interpreter.heap.car(pair);
        assert_eq!(written(&interpreter, item), format!("({i} . {i})"));
        rest = interpreter.heap.cdr(pair);
    }
    assert!(matches!(rest, Value::EmptyList), "{rest:?}");
}

/// The most frames active at once while a fresh interpreter evaluates
/// `source`, with the value of its last form.
fn frame_peak(source: &str) -> (usize, String) {
    let mut interpreter = Interpreter::new();
    let value = eval(&mut interpreter, source);
    (interpreter.vm.frame_peak, written(&interpreter, value))
}

#[test]
fn a_tail_called_loop_replaces_its_callers_frame() {
    assert_eq!(
        frame_peak("(define (g) (for-each car '((1)))) (g)"),
        frame_peak("(for-each car '((1)))"),
    );
    assert_eq!(
        frame_peak("(define (g) (string-for-each char-upcase \"a\")) (g)"),
        frame_peak("(string-for-each char-upcase \"a\")"),
    );
}

#[test]
fn a_spread_loop_call_keeps_tail_position() {
    let tail = frame_peak("(define (g) (apply map + '((1 2) (10 20)))) (g)");
    let top = frame_peak("(apply map + '((1 2) (10 20)))");
    assert_eq!(tail, top);
    assert_eq!(top.1, "(11 22)");

    let tail = frame_peak("(define (g) (apply string-map char-upcase '(\"ab\"))) (g)");
    let top = frame_peak("(apply string-map char-upcase '(\"ab\"))");
    assert_eq!(tail, top);
    assert_eq!(top.1, "\"AB\"");
}

#[test]
fn loop_frames_count_against_the_recursion_limit() {
    let mut interpreter = Interpreter::new();
    let error = eval_error(
        &mut interpreter,
        "(define (deep n) (if (= n 0) '() (map (lambda (x) (deep (- n 1))) '(1)))) \
         (deep 200000)",
    );
    assert_eq!(error.message(), "recursion limit exceeded");
    assert_eq!(as_fixnum(eval(&mut interpreter, "(+ 1 2)")), 3);

    let error = eval_error(
        &mut interpreter,
        "(define (deep n) \
           (if (= n 0) #\\a (string-ref (string-map (lambda (c) (deep (- n 1))) \"a\") 0))) \
         (deep 200000)",
    );
    assert_eq!(error.message(), "recursion limit exceeded");
}

#[test]
fn loops_are_reachable_from_call() {
    let mut interpreter = Interpreter::new();
    let add1 = add1(&mut interpreter);
    let [map, apply, list, lists] = ["map", "apply", "(list 1 2)", "(list (list 1 2))"]
        .map(|source| eval(&mut interpreter, source));
    let value = interpreter
        .call(map, &[add1, list])
        .expect("map accepts a procedure and a list");
    assert_eq!(written(&interpreter, value), "(2 3)");
    let value = interpreter
        .call(apply, &[map, add1, lists])
        .expect("apply accepts map, its procedure and its lists");
    assert_eq!(written(&interpreter, value), "(2 3)");

    let [string_map, char_upcase, string, strings] = [
        "string-map",
        "char-upcase",
        "(string #\\a #\\b)",
        "(list (string #\\a #\\b))",
    ]
    .map(|source| eval(&mut interpreter, source));
    let value = interpreter
        .call(string_map, &[char_upcase, string])
        .expect("string-map accepts a procedure and a string");
    assert_eq!(written(&interpreter, value), "\"AB\"");
    let value = interpreter
        .call(apply, &[string_map, char_upcase, strings])
        .expect("apply accepts string-map, its procedure and its strings");
    assert_eq!(written(&interpreter, value), "\"AB\"");
}

#[test]
fn a_tail_called_loop_keeps_its_call_site() {
    let mut interpreter = Interpreter::new();
    let define = "(define (firsts l) (map car l))";
    eval(&mut interpreter, define);
    let map_call = at(Some(span_of(define, "(map car l)")));
    let call = "(firsts '(5))";
    let error = eval_error(&mut interpreter, call);
    assert_eq!(error.message(), "not a pair");
    assert_eq!(
        error.backtrace(),
        [map_call.clone(), at(Some(span_of(call, call)))]
    );

    let improper = "(firsts '((1) . 2))";
    let error = eval_error(&mut interpreter, improper);
    assert_eq!(error.message(), "not a list");
    assert_eq!(
        error.backtrace(),
        [map_call.clone(), at(Some(span_of(improper, improper)))]
    );

    let [firsts, list] = ["firsts", "(list 5)"].map(|source| eval(&mut interpreter, source));
    let error = interpreter
        .call(firsts, &[list])
        .expect_err("car raises on 5");
    assert_eq!(error.backtrace(), [map_call]);

    let define = "(define (firsts l) (map (lambda (x) (car x)) l))";
    eval(&mut interpreter, define);
    let error = eval_error(&mut interpreter, call);
    assert_eq!(error.message(), "not a pair");
    assert_eq!(
        error.backtrace(),
        [
            at(Some(span_of(define, "(car x)"))),
            at(Some(span_of(define, "(map (lambda (x) (car x)) l)"))),
            at(Some(span_of(call, call))),
        ]
    );

    let top = "(map car '(5))";
    let error = eval_error(&mut interpreter, top);
    assert_eq!(error.backtrace(), [at(Some(span_of(top, top)))]);

    let define = "(define (f s) (string-map (lambda (c) 1) s))";
    eval(&mut interpreter, define);
    let call = "(f \"a\")";
    let error = eval_error(&mut interpreter, call);
    assert_eq!(error.message(), "not a character");
    assert_eq!(
        error.backtrace(),
        [
            at(Some(span_of(define, "(string-map (lambda (c) 1) s)"))),
            at(Some(span_of(call, call))),
        ]
    );
}

#[test]
fn an_error_in_a_callback_is_traced_through_the_loop() {
    let mut interpreter = Interpreter::new();
    let source = "(map (lambda (x) (car x)) '(1))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "not a pair");
    let backtrace = error.backtrace();
    assert_eq!(
        backtrace.first(),
        Some(&at(Some(span_of(source, "(car x)"))))
    );
    assert!(
        backtrace[1..].contains(&at(Some(span_of(source, source)))),
        "{backtrace:?}"
    );
    assert_eq!(as_fixnum(eval(&mut interpreter, "(+ 1 2)")), 3);
}

/// `count` elements, each `1`, as the source of a list.
fn ones(count: usize) -> String {
    format!("(make-list {count} 1)")
}

#[test]
fn loops_run_in_frames_independent_of_length() {
    for call in ["(for-each p l)", "(length (map p l))"] {
        let run = |count: usize| {
            frame_peak(&format!(
                "(define (p x) x) (define l {}) {call}",
                ones(count)
            ))
        };
        let (short, _) = run(1000);
        let (long, value) = run(MILLION);
        assert_eq!(long, short, "{call}");
        if call.starts_with("(length") {
            assert_eq!(value, MILLION.to_string());
        }
    }
    for call in ["(string-for-each p s)", "(string-length (string-map p s))"] {
        let run = |count: usize| {
            frame_peak(&format!(
                "(define (p c) c) (define s (make-string {count} #\\a)) {call}"
            ))
        };
        let (short, _) = run(1000);
        let (long, value) = run(MILLION);
        assert_eq!(long, short, "{call}");
        if call.starts_with("(string-length") {
            assert_eq!(value, MILLION.to_string());
        }
    }
}

#[test]
fn a_loop_calls_its_procedure_once_per_element() {
    let mut interpreter = Interpreter::new();
    let calls = Rc::new(Cell::new(0));
    let counted = Rc::clone(&calls);
    interpreter.define_native("count", Arity::Exactly(1), move |_, _, arguments| {
        counted.set(counted.get() + 1);
        Ok(arguments[0])
    });
    eval(&mut interpreter, &format!("(define l {})", ones(MILLION)));
    for call in ["(for-each count l)", "(map count l)"] {
        calls.set(0);
        eval(&mut interpreter, call);
        assert_eq!(calls.get(), MILLION, "{call}");
    }
}

#[test]
fn loops_pass_elements_on_the_stack() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        &format!(
            "(define l {}) (define (p1 x) x) (define (p3 x y z) x) \
             (define (each1) (for-each p1 l)) (define (each3) (for-each p3 l l l)) \
             (define (map1) (map p1 l)) (define (map3) (map p3 l l l))",
            ones(100)
        ),
    );
    for (thunk, pairs) in [("each1", 0), ("each3", 0), ("map1", 100), ("map3", 100)] {
        let thunk_value = eval(&mut interpreter, thunk);
        let (_, growth) = call_growth(&mut interpreter, thunk_value, &[]);
        assert_eq!(growth, new_pairs(pairs), "{thunk}");
    }
}

#[test]
fn two_argument_member_and_assoc_take_no_frame_and_allocate_nothing() {
    assert_eq!(frame_peak("(member 'c '(a b c))").0, 1);
    assert_eq!(frame_peak("(assoc 'b '((a 1) (b 2)))").0, 1);
    for call in ["(member 'c l)", "(assoc 'c al)"] {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            "(define l (list 'a 'b 'c)) (define al '((a 1) (b 2) (c 3)))",
        );
        assert_allocation_independent_of_count(&mut interpreter, call);
    }
}

#[test]
fn member_and_assoc_keep_tail_position() {
    let (plain, _) = frame_peak("(define (g x) x) (g 1)");
    assert_eq!(
        frame_peak("(define (f x l) (member x l)) (f 'c '(a b c))"),
        (plain, "(c)".to_owned()),
    );
    assert_eq!(
        frame_peak("(define (h x l) (assoc x l)) (h 'b '((a 1) (b 2)))"),
        (plain, "(b 2)".to_owned()),
    );
    let (top, value) = frame_peak("(member 2 '(1 2 3) =)");
    assert_eq!(value, "(2 3)");
    assert_eq!(
        frame_peak("(define (f) (member 2 '(1 2 3) =)) (f)"),
        (top, value),
    );
}

#[test]
fn three_argument_member_runs_in_one_frame() {
    let run = |count: usize| {
        frame_peak(&format!(
            "(define l {}) (member 0 l (lambda (a b) #f))",
            ones(count)
        ))
    };
    let (short, value) = run(1000);
    assert_eq!(value, "#f");
    assert_eq!(run(MILLION), (short, value));
}

#[test]
fn a_compare_loop_keeps_its_values_across_collections() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    for (source, expected) in [
        (
            "(member 2 (list 1 2 3) (lambda (a b) (churn) (= a b)))",
            "(2 3)",
        ),
        (
            "(assoc 2 (list (list 1 'a) (list 2 'b) (list 3 'c)) (lambda (a b) (churn) (= a b)))",
            "(2 b)",
        ),
    ] {
        let value = eval_collecting(&mut interpreter, source);
        assert_eq!(written(&interpreter, value), expected, "{source}");
    }
}

#[test]
fn string_loops_follow_section_6_10() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (r#"(string-map char-foldcase "AbdEgH")"#, r#""abdegh""#),
            (
                r#"(string-map (lambda (c) (integer->char (+ 1 (char->integer c)))) "HAL")"#,
                r#""IBM""#,
            ),
            (
                r#"(string-map
                     (lambda (c k) ((if (eqv? k #\u) char-upcase char-downcase) c))
                     "studlycaps xxx"
                     "ululululul")"#,
                r#""StUdLyCaPs""#,
            ),
            (
                r#"(let ((v '()))
                     (string-for-each (lambda (c) (set! v (cons (char->integer c) v))) "abcde")
                     v)"#,
                "(101 100 99 98 97)",
            ),
            (
                r#"(string-map (lambda (a b) b) "abcdef" "xyz")"#,
                r#""xyz""#,
            ),
            (
                r#"(let ((v '()))
                     (string-for-each (lambda (a b) (set! v (cons a v))) "abcdef" "xyz")
                     v)"#,
                r"(#\c #\b #\a)",
            ),
            (r#"(string-map char-upcase "")"#, r#""""#),
        ],
    );
}

#[test]
fn string_loops_narrow_before_any_call() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        r"(define called #f) (define (record . arguments) (set! called #t) #\a)",
    );
    for (source, message, irritant) in [
        (r#"(string-map 1 "a")"#, "not a procedure", "1"),
        (r#"(string-for-each record "abc" 'x)"#, "not a string", "x"),
        (r"(string-for-each record 'x)", "not a string", "x"),
        (r#"(string-map (lambda (c) 1) "a")"#, "not a character", "1"),
    ] {
        error_about_form(&mut interpreter, source, message, irritant);
        assert!(
            matches!(eval(&mut interpreter, "called"), Value::Bool(false)),
            "{source}"
        );
    }
}

#[test]
fn string_loops_read_each_round_from_the_current_text() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define (seen-by s trigger change)
           (let ((seen '()) (pending #t))
             (string-for-each
               (lambda (c)
                 (set! seen (cons c seen))
                 (if (and pending (char=? c trigger))
                     (begin (set! pending #f) (change))))
               s)
             (list->string (reverse seen))))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                r#"(let ((s (string-copy "abcd"))) (seen-by s #\a (lambda () (string-set! s 0 #\λ))))"#,
                r#""abcd""#,
            ),
            (
                r#"(let ((s (string-copy "abcd"))) (seen-by s #\a (lambda () (string-set! s 2 #\λ))))"#,
                r#""abλd""#,
            ),
            (
                r#"(let ((s (string-copy "aλbλc")))
                     (seen-by s #\λ (lambda () (string-set! s 0 #\λ) (string-set! s 3 #\a))))"#,
                r#""aλbac""#,
            ),
            (
                r#"(let ((s (string-copy "aλbc")) (i 0))
                     (string-map
                       (lambda (x y)
                         (string-set! s i (if (char=? x #\λ) #\a #\λ))
                         (set! i (+ i 1))
                         (if (eqv? x y) x #\?))
                       s
                       s))"#,
                r#""aλbc""#,
            ),
            (
                r#"(let ((s (string-copy "aλbcλd")) (i 0))
                     (string-map
                       (lambda (x)
                         (string-set! s i (if (char=? x #\λ) #\a #\λ))
                         (string-for-each (lambda (c d) #t) s "x")
                         (set! i (+ i 1))
                         x)
                       s))"#,
                r#""aλbcλd""#,
            ),
            (
                r#"(let ((s (string-copy "aλbc"))) (seen-by s #\a (lambda () (string-copy! s 0 "λa"))))"#,
                r#""aabc""#,
            ),
            (
                r#"(let ((s (string-copy "abλc"))) (seen-by s #\b (lambda () (string-copy! s 0 "λab"))))"#,
                r#""abbc""#,
            ),
            (
                r#"(let ((s (string-copy "€abc"))) (seen-by s #\x20AC (lambda () (string-fill! s #\λ 0 2))))"#,
                r#""€λbc""#,
            ),
        ],
    );
}

#[test]
fn a_string_loop_keeps_its_values_across_collections() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    let (wide, short) = ("λaéñωxyz", "abcd");
    let expected: String = wide
        .chars()
        .take(short.chars().count())
        .map(|c| {
            let mut upper = c.to_uppercase();
            let first = upper.next().expect("a character has an uppercase");
            assert!(upper.next().is_none(), "{c} uppercases to one character");
            first
        })
        .collect();
    let value = eval_collecting(
        &mut interpreter,
        &format!(
            r#"(string-map (lambda (a b) (churn) (char-upcase a)) (string-copy "{wide}") (string-copy "{short}"))"#
        ),
    );
    assert_eq!(string_text(&interpreter, value), expected);

    let value = eval_collecting(
        &mut interpreter,
        &format!(
            r#"(let ((v '()))
                 (string-for-each (lambda (c) (churn) (set! v (cons c v))) (string-copy "{wide}"))
                 (list->string (reverse v)))"#
        ),
    );
    assert_eq!(string_text(&interpreter, value), wide);
}

/// The text `string-map` returns in a fresh interpreter where `s` is the
/// string `string` makes, `n` its length, `flag` is `#t` and `i` is 0.
fn mapped(n: usize, string: &str, call: &str) -> String {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        &format!("(define n {n}) (define s {string}) (define flag #t) (define i 0)"),
    );
    let value = eval(&mut interpreter, call);
    string_text(&interpreter, value)
}

#[test]
fn string_loops_allocate_one_string_with_no_spare_capacity() {
    let one_string = Census {
        strings: Count { live: 1, slots: 1 },
        ..Census::default()
    };
    for n in [1000, 10_000] {
        let mut interpreter = Interpreter::new();
        eval(
            &mut interpreter,
            &format!(
                "(define s {}) (define t {}) (define (upcase-first a b) (char-upcase a))",
                wide_string_source(n),
                wide_string_source(n)
            ),
        );
        let thunk = eval(
            &mut interpreter,
            "(lambda () (string-map upcase-first s t))",
        );
        let (value, growth) = call_growth(&mut interpreter, thunk, &[]);
        assert_eq!(growth, one_string, "{n}");
        let Value::String(result) = value else {
            panic!("string-map returns a string");
        };
        assert_eq!(interpreter.heap.string_spare_bytes(result), 0, "{n}");
    }
}

#[test]
fn string_loops_read_writes_of_earlier_rounds() {
    let last_index = r"(string-set! s (- n 1) (if flag #\λ #\a)) (set! flag (not flag))";
    let behind =
        r"(string-set! s i (if flag #\x1F700 #\a)) (set! flag (not flag)) (set! i (+ i 1))";
    let inner = r#"(string-for-each (lambda (c d) #t) s "x")"#;
    for n in [1000, 10_000] {
        let original: String = std::iter::once('λ')
            .chain(std::iter::repeat_n('a', n - 1))
            .collect();
        // The last round reads character n - 1 as round n - 2 set it: `λ`
        // when n - 2 is even. Every other round reads the original.
        let mut last_set = original.clone();
        last_set.pop();
        last_set.push(if (n - 2) % 2 == 0 { 'λ' } else { 'a' });

        let value = mapped(
            n,
            &wide_string_source(n),
            &format!("(string-map (lambda (c) {last_index} c) s)"),
        );
        assert_eq!(value, last_set, "last index, {n}");

        let value = mapped(
            n,
            &wide_string_source(n),
            &format!("(string-map (lambda (c) {behind} c) s)"),
        );
        assert_eq!(value, original, "behind, {n}");

        // Only the first two characters change: round k reads the head
        // the rounds before it left.
        let mut head = ['a', 'λ'];
        let mut alternating = String::new();
        for k in 0..n {
            alternating.push(head.get(k).copied().unwrap_or('a'));
            head = if k % 2 == 0 { ['λ', 'a'] } else { ['a', 'λ'] };
        }
        let value = mapped(
            n,
            &format!(r#"(string-append "aλ" (make-string {} #\a))"#, n - 2),
            r#"(string-map
                 (lambda (c) (string-copy! s 0 (if flag "λa" "aλ")) (set! flag (not flag)) c)
                 s)"#,
        );
        assert_eq!(value, alternating, "same widths, {n}");

        let value = mapped(
            n,
            &wide_string_source(n),
            &format!("(string-map (lambda (c) {last_index} {inner} c) s)"),
        );
        assert_eq!(value, last_set, "nested, last index, {n}");

        let value = mapped(
            n,
            &wide_string_source(n),
            &format!("(string-map (lambda (c) {behind} {inner} c) s)"),
        );
        assert_eq!(value, original, "nested, behind, {n}");
    }
}
