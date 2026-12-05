use super::libraries::assert_programs;
use super::*;
use crate::testing::{assert_raises, defined};

/// The import of `(srfi 1)` with the syntax and the numeric procedures the
/// programs below need, none of which `(srfi 1)` exports.
const IMPORT: &str = "(import (only (scheme base) quote lambda let set! + = equal?) (srfi 1))";

/// An interpreter that has imported `(srfi 1)`.
fn listing() -> Interpreter {
    defined("(import (srfi 1))")
}

/// Asserts that each source raises the message beside it.
fn assert_messages(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    for &(source, message) in cases {
        assert_eq!(
            eval_error(interpreter, source).message(),
            message,
            "{source}"
        );
    }
}

/// The pair tree `depth` deep whose leaf at each path of `a` and `d` is the
/// symbol that spells the path.
fn tree(depth: usize, path: &str) -> String {
    if depth == 0 {
        return format!("p{path}");
    }
    format!(
        "({} . {})",
        tree(depth - 1, &format!("{path}a")),
        tree(depth - 1, &format!("{path}d"))
    )
}

#[test]
fn the_standard_names_srfi_1_shares_give_their_r7rs_values() {
    let mut interpreter = Interpreter::new();
    let cases = [
        ("(cons 1 2)", "(1 . 2)"),
        ("(list 1 2)", "(1 2)"),
        ("(make-list 2 'x)", "(x x)"),
        ("(list-copy '(1 2))", "(1 2)"),
        ("(pair? '(1))", "#t"),
        ("(null? '())", "#t"),
        ("(car '(1 2))", "1"),
        ("(cdr '(1 2))", "(2)"),
        ("(list-ref '(a b c) 1)", "b"),
        ("(length '(1 2 3))", "3"),
        ("(append '(1) '(2 3) 4)", "(1 2 3 . 4)"),
        ("(reverse '(1 2 3))", "(3 2 1)"),
        ("(map + '(1 2) '(10 20))", "(11 22)"),
        (
            "(let ((s 0)) (for-each (lambda (x) (set! s (+ s x))) '(1 2 3)) s)",
            "6",
        ),
        ("(member 2.0 '(1 2 3) =)", "(2 3)"),
        ("(memq 'b '(a b c))", "(b c)"),
        ("(memv 2 '(1 2 3))", "(2 3)"),
        ("(assoc 2.0 '((1 a) (2 b)) =)", "(2 b)"),
        ("(assq 'b '((a 1) (b 2)))", "(b 2)"),
        ("(assv 2 '((1 a) (2 b)))", "(2 b)"),
        (
            "(let ((p (cons 1 2))) (set-car! p 3) (set-cdr! p 4) p)",
            "(3 . 4)",
        ),
    ];
    for (expression, expected) in cases {
        assert_programs(
            &mut interpreter,
            &[(&format!("{IMPORT} {expression}"), expected)],
        );
    }
    let tree = tree(4, "");
    let compositions = [
        ("(caar t)", "(car (car t))"),
        ("(cdar t)", "(cdr (car t))"),
        ("(cadr t)", "(car (cdr t))"),
        ("(cddr t)", "(cdr (cdr t))"),
        ("(caaar t)", "(car (car (car t)))"),
        ("(cdaar t)", "(cdr (car (car t)))"),
        ("(cadar t)", "(car (cdr (car t)))"),
        ("(cddar t)", "(cdr (cdr (car t)))"),
        ("(caadr t)", "(car (car (cdr t)))"),
        ("(cdadr t)", "(cdr (car (cdr t)))"),
        ("(caddr t)", "(car (cdr (cdr t)))"),
        ("(cdddr t)", "(cdr (cdr (cdr t)))"),
        ("(caaaar t)", "(car (car (car (car t))))"),
        ("(cdaaar t)", "(cdr (car (car (car t))))"),
        ("(cadaar t)", "(car (cdr (car (car t))))"),
        ("(cddaar t)", "(cdr (cdr (car (car t))))"),
        ("(caadar t)", "(car (car (cdr (car t))))"),
        ("(cdadar t)", "(cdr (car (cdr (car t))))"),
        ("(caddar t)", "(car (cdr (cdr (car t))))"),
        ("(cdddar t)", "(cdr (cdr (cdr (car t))))"),
        ("(caaadr t)", "(car (car (car (cdr t))))"),
        ("(cdaadr t)", "(cdr (car (car (cdr t))))"),
        ("(cadadr t)", "(car (cdr (car (cdr t))))"),
        ("(cddadr t)", "(cdr (cdr (car (cdr t))))"),
        ("(caaddr t)", "(car (car (cdr (cdr t))))"),
        ("(cdaddr t)", "(cdr (car (cdr (cdr t))))"),
        ("(cadddr t)", "(car (cdr (cdr (cdr t))))"),
        ("(cddddr t)", "(cdr (cdr (cdr (cdr t))))"),
    ];
    for (call, expansion) in compositions {
        let program = format!("{IMPORT} (let ((t '{tree})) (equal? {call} {expansion}))");
        assert_programs(&mut interpreter, &[(&program, "#t")]);
    }
}

#[test]
fn srfi_1_constructors_build_the_lists_of_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(xcons '(b c) 'a)", "(a b c)"),
            ("(cons* 1 2 '(3 4))", "(1 2 3 4)"),
            ("(cons* 1)", "1"),
            ("(cons* 1 2)", "(1 . 2)"),
            ("(circular-list)", "()"),
            (
                "(let ((c (circular-list 1 2))) (list (car c) (cadr c) (eq? (cddr c) c)))",
                "(1 2 #t)",
            ),
            ("(iota 5)", "(0 1 2 3 4)"),
            ("(iota 5 1)", "(1 2 3 4 5)"),
            ("(iota 5 0 -1)", "(0 -1 -2 -3 -4)"),
            ("(iota 3 0 -0.5)", "(0 -0.5 -1.0)"),
            ("(exact? (car (iota 3 0 -0.5)))", "#t"),
            ("(iota 0)", "()"),
            ("(iota 3 1.5)", "(1.5 2.5 3.5)"),
            ("(alist-cons 'a 1 '((b . 2)))", "((a . 1) (b . 2))"),
            (
                "(let* ((a (list (cons 1 2) (cons 3 4))) (c (alist-copy a))) \
                 (list c (eq? (car a) (car c)) (eq? (cadr a) (cadr c)) (eq? a c)))",
                "(((1 . 2) (3 . 4)) #f #f #f)",
            ),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(iota -1)", "not an exact non-negative integer"),
            ("(iota 'a)", "not an exact non-negative integer"),
            ("(iota 2 'a)", "not a number"),
            ("(iota 2 0 'a)", "not a number"),
            ("(alist-copy '(1))", "not an association list"),
        ],
    );
}

#[test]
fn a_count_iota_cannot_have_raises_out_of_memory() {
    let mut interpreter = listing();
    assert_raises(
        &mut interpreter,
        "(iota (expt 2 60))",
        "out of memory",
        &["1152921504606846976"],
    );
    assert_values(&mut interpreter, &[("(length (iota 100))", "100")]);
}

#[test]
fn srfi_1_predicates_tell_the_shape_of_a_list() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(proper-list? '())", "#t"),
            ("(proper-list? '(1 2))", "#t"),
            ("(proper-list? '(1 . 2))", "#f"),
            ("(proper-list? (circular-list 1 2))", "#f"),
            ("(proper-list? 5)", "#f"),
            ("(proper-list? (cons 1 (circular-list 2)))", "#f"),
            ("(circular-list? '())", "#f"),
            ("(circular-list? '(1 2))", "#f"),
            ("(circular-list? '(1 . 2))", "#f"),
            ("(circular-list? (circular-list 1 2))", "#t"),
            ("(circular-list? 5)", "#f"),
            ("(circular-list? (cons 1 (circular-list 2)))", "#t"),
            ("(dotted-list? '())", "#f"),
            ("(dotted-list? '(1 2))", "#f"),
            ("(dotted-list? '(1 . 2))", "#t"),
            ("(dotted-list? (circular-list 1 2))", "#f"),
            ("(dotted-list? 5)", "#t"),
            ("(dotted-list? (cons 1 (circular-list 2)))", "#f"),
            ("(not-pair? '())", "#t"),
            ("(not-pair? '(1 2))", "#f"),
            ("(not-pair? '(1 . 2))", "#f"),
            ("(not-pair? (circular-list 1 2))", "#f"),
            ("(not-pair? 5)", "#t"),
            ("(not-pair? (cons 1 (circular-list 2)))", "#f"),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(length+ '(1 2 3))", "3"),
            ("(length+ '())", "0"),
            ("(length+ (circular-list 1))", "#f"),
            ("(null-list? '())", "#t"),
            ("(null-list? '(1))", "#f"),
            ("(null-list? (circular-list 1))", "#f"),
            ("(null-list? '(1 . 2))", "#f"),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(length+ '(1 . 2))", "not a list"),
            ("(null-list? 1)", "not a list"),
        ],
    );
}

#[test]
fn first_to_tenth_select_by_position() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((l '(1 2 3 4 5 6 7 8 9 10))) \
                 (list (first l) (second l) (third l) (fourth l) (fifth l) \
                       (sixth l) (seventh l) (eighth l) (ninth l) (tenth l)))",
                "(1 2 3 4 5 6 7 8 9 10)",
            ),
            ("(first (circular-list 1))", "1"),
            ("(third (circular-list 1 2))", "1"),
            ("(first '(1 . 2))", "1"),
            (
                "(call-with-values (lambda () (car+cdr '(1 . 2))) list)",
                "(1 2)",
            ),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(third '(1 2))",
        "index out of range",
        &["2", "(1 2)"],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(first '())", "index out of range"),
            ("(tenth '(1 2 3))", "index out of range"),
            ("(car+cdr 1)", "not a pair"),
        ],
    );
}

#[test]
fn take_and_drop_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(take '(a b c d e) 2)", "(a b)"),
            ("(take '(1 2 3 . d) 2)", "(1 2)"),
            ("(take '(1 2) 0)", "()"),
            ("(take! (circular-list 1 3 5) 8)", "(1 3 5 1 3 5 1 3)"),
            ("(take (circular-list 1) 3)", "(1 1 1)"),
            ("(let ((l (list 1 2 3))) (take! l 2) l)", "(1 2 3)"),
            ("(drop '(a b c d e) 2)", "(c d e)"),
            ("(drop '(1 2 . d) 2)", "d"),
            ("(take-right '(a b c d e) 2)", "(d e)"),
            ("(take-right '(1 2 3 . d) 2)", "(2 3 . d)"),
            ("(take-right '(1 2 3) 0)", "()"),
            ("(drop-right '(a b c d e) 2)", "(a b c)"),
            ("(drop-right '(1 2 3 . d) 1)", "(1 2)"),
            ("(drop-right '(1 2) 2)", "()"),
            ("(drop-right! (list 1 2 3) 1)", "(1 2)"),
            (
                "(call-with-values (lambda () (split-at '(a b c d e f g h) 3)) list)",
                "((a b c) (d e f g h))",
            ),
            (
                "(call-with-values (lambda () (split-at! (list 1 2) 2)) list)",
                "((1 2) ())",
            ),
            (
                "(call-with-values (lambda () (split-at (circular-list 1 2) 3)) \
                 (lambda (prefix rest) (list prefix (car rest))))",
                "((1 2 1) 2)",
            ),
            ("(last '(1 2 3))", "3"),
            ("(last '(1 2 . 3))", "2"),
            ("(last-pair '(a b c))", "(c)"),
            ("(last-pair '(1 2 . 3))", "(2 . 3)"),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let* ((l (list 1 2 3)) (t (take l 2))) \
                 (or (eq? t l) (eq? (cdr t) (cdr l))))",
                "#f",
            ),
            (
                "(let* ((l (list 1 2 3)) (t (drop-right l 1))) \
                 (or (eq? t l) (eq? (cdr t) (cdr l))))",
                "#f",
            ),
            ("(let ((l (list 1 2 3))) (eq? (drop l 1) (cdr l)))", "#t"),
            (
                "(let ((l (list 1 2 3))) (eq? (take-right l 2) (cdr l)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn take_and_drop_raise_where_the_list_is_too_short_or_never_ends() {
    let mut interpreter = listing();
    for source in [
        "(take '(1 2) 3)",
        "(drop '(1 2) 3)",
        "(take-right '(1 2) 3)",
        "(drop-right '(1 2) 3)",
        "(split-at '(1 2) 3)",
    ] {
        assert_raises(
            &mut interpreter,
            source,
            "index out of range",
            &["3", "(1 2)"],
        );
    }
    assert_raises(
        &mut interpreter,
        "(take (circular-list 1) (expt 2 40))",
        "out of memory",
        &["1099511627776"],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(take '(1 2) -1)", "not an exact non-negative integer"),
            ("(last '())", "not a pair"),
            ("(last 5)", "not a pair"),
            ("(last (circular-list 1))", "circular list"),
            ("(last-pair (circular-list 1))", "circular list"),
            ("(take-right (circular-list 1) 1)", "circular list"),
            ("(drop-right (circular-list 1) 1)", "circular list"),
        ],
    );
}

#[test]
fn srfi_1_joins_and_reverses_lists() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(concatenate '((1 2) (3) () (4 5)))", "(1 2 3 4 5)"),
            ("(concatenate '())", "()"),
            ("(concatenate! (list (list 1) (list 2 3)))", "(1 2 3)"),
            ("(append! (list 1 2) (list 3))", "(1 2 3)"),
            ("(append!)", "()"),
            ("(append! '() '(1))", "(1)"),
            ("(reverse! '(1 2))", "(2 1)"),
            ("(let ((l '(1 2))) (list (reverse! l) l))", "((2 1) (1 2))"),
            ("(append-reverse '(3 2 1) '(4 5))", "(1 2 3 4 5)"),
            ("(append-reverse! (list 3 2 1) '(4 5))", "(1 2 3 4 5)"),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(concatenate '((1) . 2))", "not a list"),
            ("(reverse! '(1 . 2))", "not a list"),
            ("(append-reverse (circular-list 1) '())", "circular list"),
        ],
    );
}

#[test]
fn zip_and_unzip_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(zip '(one two three) '(1 2 3) '(odd even odd even odd even odd even))",
                "((one 1 odd) (two 2 even) (three 3 odd))",
            ),
            ("(zip '(1 2 3))", "((1) (2) (3))"),
            (
                "(zip '(3 1 4 1) (circular-list #f #t))",
                "((3 #f) (1 #t) (4 #f) (1 #t))",
            ),
            ("(zip '() '(1))", "()"),
            ("(unzip1 '((1) (2) (3)))", "(1 2 3)"),
            ("(unzip1 '())", "()"),
            (
                "(call-with-values (lambda () (unzip2 '((1 one) (2 two) (3 three)))) list)",
                "((1 2 3) (one two three))",
            ),
            (
                "(call-with-values (lambda () (unzip3 '((1 one unos) (2 two dos)))) list)",
                "((1 2) (one two) (unos dos))",
            ),
            (
                "(call-with-values (lambda () (unzip4 '((1 2 3 4) (5 6 7 8)))) list)",
                "((1 5) (2 6) (3 7) (4 8))",
            ),
            (
                "(call-with-values (lambda () (unzip5 '((1 2 3 4 5) (6 7 8 9 10)))) list)",
                "((1 6) (2 7) (3 8) (4 9) (5 10))",
            ),
            (
                "(call-with-values (lambda () (unzip2 '())) list)",
                "(() ())",
            ),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(unzip2 '((1)))",
        "index out of range",
        &["1", "(1)"],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(zip (circular-list 1) (circular-list 2))", "circular list"),
            ("(zip '(1 . 2))", "not a list"),
            ("(unzip1 '((1) . 2))", "not a list"),
        ],
    );
}

#[test]
fn counts_and_folds_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(count even? '(3 1 4 1 5 9 2 5 6))", "3"),
            ("(count < '(1 2 4 8) '(2 4 6 8 10 12 14 16))", "3"),
            ("(count < '(3 1 4 1) (circular-list 1 10))", "2"),
            ("(count even? '())", "0"),
            ("(fold + 0 '(1 2 3))", "6"),
            ("(fold + 0 '())", "0"),
            ("(fold cons '() '(1 2 3))", "(3 2 1)"),
            ("(fold cons* '() '(a b c) '(1 2 3 4 5))", "(c 3 b 2 a 1)"),
            ("(fold cons* '() (circular-list 1) '(2 3))", "(1 3 1 2)"),
            (
                "(fold (lambda (x count) (if (symbol? x) (+ count 1) count)) 0 '(a 1 b))",
                "2",
            ),
            ("(fold-right cons '() '(1 2 3))", "(1 2 3)"),
            (
                "(fold-right cons* '() '(a b c) '(1 2 3 4 5))",
                "(a 1 b 2 c 3)",
            ),
            (
                "(fold-right (lambda (x l) (if (even? x) (cons x l) l)) '() '(1 2 3 4))",
                "(2 4)",
            ),
            ("(fold-right + 0 '())", "0"),
            ("(pair-fold cons '() '(a b c))", "((c) (b c) (a b c))"),
            (
                "(pair-fold list '() '(1 2) '(a b c))",
                "((2) (b c) ((1 2) (a b c) ()))",
            ),
            (
                "(pair-fold (lambda (pair tail) (set-cdr! pair tail) pair) '() (list 1 2 3))",
                "(3 2 1)",
            ),
            ("(pair-fold-right cons '() '(a b c))", "((a b c) (b c) (c))"),
            (
                "(pair-fold-right list '() '(1 2) '(a b c))",
                "((1 2) (a b c) ((2) (b c) ()))",
            ),
            ("(pair-fold-right cons '() '())", "()"),
        ],
    );
}

#[test]
fn reduce_puts_the_element_first_and_the_accumulator_second() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(reduce + 0 '(1 2 3))", "6"),
            ("(reduce list 0 '(1 2 3))", "(3 (2 1))"),
            ("(reduce max 0 '(3 9 2))", "9"),
            ("(reduce + 0 '())", "0"),
            ("(reduce car 0 '(5))", "5"),
            ("(reduce car 0 '())", "0"),
            (
                "(reduce-right append '() '((1 2) (3) (4 5)))",
                "(1 2 3 4 5)",
            ),
            ("(reduce-right list '() '(1 2 3))", "(1 (2 3))"),
            ("(reduce-right + 0 '())", "0"),
            ("(reduce-right car 0 '(7))", "7"),
            ("(reduce-right car 0 '())", "0"),
        ],
    );
}

#[test]
fn unfolds_and_tabulations_follow_the_text() {
    let mut interpreter = listing();
    let squares = "(1 4 9 16 25 36 49 64 81 100)";
    assert_values(
        &mut interpreter,
        &[
            (
                "(unfold (lambda (x) (> x 10)) (lambda (x) (* x x)) (lambda (x) (+ x 1)) 1)",
                squares,
            ),
            ("(unfold null? car cdr '(1 2 3))", "(1 2 3)"),
            ("(unfold not-pair? car cdr '(1 2 . 3) values)", "(1 2 . 3)"),
            ("(unfold null? car cdr '(1 2) (lambda (x) '(t)))", "(1 2 t)"),
            ("(unfold (lambda (x) #t) car cdr 0)", "()"),
            (
                "(unfold-right zero? (lambda (x) (* x x)) (lambda (x) (- x 1)) 10)",
                squares,
            ),
            ("(unfold-right null? car cdr '(1 2 3))", "(3 2 1)"),
            (
                "(unfold-right null? car cdr '(3 2 1) '(4 5))",
                "(1 2 3 4 5)",
            ),
            ("(unfold-right (lambda (x) #t) car cdr 0 'tail)", "tail"),
            ("(list-tabulate 4 values)", "(0 1 2 3)"),
            ("(list-tabulate 3 (lambda (i) (* i i)))", "(0 1 4)"),
            ("(list-tabulate 0 values)", "()"),
        ],
    );
}

#[test]
fn a_fold_calls_its_procedure_in_the_order_the_text_gives() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((log '())) \
                 (fold (lambda (x acc) (set! log (cons x log)) acc) 0 '(1 2 3)) (reverse log))",
                "(1 2 3)",
            ),
            (
                "(let ((log '())) \
                 (fold-right (lambda (x acc) (set! log (cons x log)) acc) 0 '(1 2 3)) (reverse log))",
                "(3 2 1)",
            ),
            (
                "(let ((log '())) \
                 (count (lambda (x y) (set! log (cons (list x y) log)) #t) '(1 2 3) '(a b)) \
                 (reverse log))",
                "((1 a) (2 b))",
            ),
            (
                "(let ((log '())) \
                 (list-tabulate 4 (lambda (i) (set! log (cons i log)) i)) (reverse log))",
                "(0 1 2 3)",
            ),
            (
                "(let ((log '())) \
                 (unfold (lambda (s) (set! log (cons 'p log)) (> s 1)) \
                         (lambda (s) (set! log (cons 'f log)) s) \
                         (lambda (s) (set! log (cons 'g log)) (+ s 1)) \
                         0 (lambda (s) (set! log (cons 't log)) '())) \
                 (reverse log))",
                "(p f g p f g p t)",
            ),
            (
                "(let ((log '())) \
                 (unfold-right (lambda (s) (set! log (cons 'p log)) (> s 1)) \
                               (lambda (s) (set! log (cons 'f log)) s) \
                               (lambda (s) (set! log (cons 'g log)) (+ s 1)) \
                               0) \
                 (reverse log))",
                "(p f g p f g p)",
            ),
        ],
    );
}

#[test]
fn a_fold_raises_where_its_lists_or_procedures_are_wrong() {
    let mut interpreter = listing();
    assert_messages(
        &mut interpreter,
        &[
            ("(fold + 0 (circular-list 1))", "circular list"),
            ("(fold + 0 '(1 2 . 3))", "not a list"),
            (
                "(count = (circular-list 1) (circular-list 2))",
                "circular list",
            ),
            ("(count even? '(1 . 2))", "not a list"),
            ("(pair-fold cons '() (circular-list 1))", "circular list"),
            ("(fold-right + 0 (circular-list 1))", "circular list"),
            ("(fold-right + 0 '(1 . 2))", "not a list"),
            (
                "(pair-fold-right cons '() (circular-list 1))",
                "circular list",
            ),
            ("(reduce + 0 (circular-list 1))", "circular list"),
            ("(reduce + 0 '(1 . 2))", "not a list"),
            ("(reduce + 0 5)", "not a list"),
            ("(reduce-right + 0 (circular-list 1))", "circular list"),
            ("(reduce-right + 0 '(1 . 2))", "not a list"),
            ("(fold 1 0 '(1))", "not a procedure"),
            ("(fold-right 1 0 '(1))", "not a procedure"),
            ("(count 1 '(1))", "not a procedure"),
            ("(reduce 1 0 '())", "not a procedure"),
            ("(unfold 1 car cdr '(1))", "not a procedure"),
            ("(unfold null? car cdr '(1) 5)", "not a procedure"),
            ("(unfold-right null? 1 cdr '(1))", "not a procedure"),
            (
                "(list-tabulate -1 list)",
                "not an exact non-negative integer",
            ),
            ("(list-tabulate 2 1)", "not a procedure"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(fold (lambda (x acc) (values 1 2)) 0 '(1))",
        "wrong number of values",
        &["2"],
    );
}

#[test]
fn a_fold_lets_a_procedure_run_a_fold_or_escape() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(fold (lambda (x acc) (+ acc (fold + x '(1 2)))) 0 '(10 20))",
                "36",
            ),
            (
                "(call/cc (lambda (k) \
                   (fold (lambda (x acc) (if (= x 3) (k acc) (+ x acc))) 0 '(1 2 3 4))))",
                "3",
            ),
            ("(fold + 0 '(1 2 3))", "6"),
            (
                "(call/cc (lambda (k) (fold-right (lambda (x acc) (if (= x 2) (k acc) (+ x acc))) 0 '(1 2 3))))",
                "3",
            ),
            ("(fold-right + 0 '(1 2 3))", "6"),
        ],
    );
}

#[test]
fn maps_and_filters_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(append-map (lambda (x) (list x (- x))) '(1 3 8))",
                "(1 -1 3 -3 8 -8)",
            ),
            (
                "(append-map! (lambda (x) (list x (- x))) '(1 3 8))",
                "(1 -1 3 -3 8 -8)",
            ),
            ("(append-map list '(1 2) '(a b c))", "(1 a 2 b)"),
            ("(append-map list '())", "()"),
            ("(append-map list (circular-list 1) '(a b))", "(1 a 1 b)"),
            ("(map! + '(1 2 3) '(10 20 30))", "(11 22 33)"),
            ("(map! (lambda (x) (* x x)) '(1 2 3))", "(1 4 9)"),
            ("(map! + '(1 2) '(10 20 30))", "(11 22)"),
            ("(map! list '())", "()"),
            ("(map-in-order + '(1 2) '(10 20 30))", "(11 22)"),
            ("(map-in-order (lambda (x) (* x x)) '(1 2 3))", "(1 4 9)"),
            (
                "(filter-map (lambda (x) (and (number? x) (* x x))) '(a 1 b 3 c 7))",
                "(1 9 49)",
            ),
            (
                "(filter-map (lambda (x y) (and (< x y) (+ x y))) '(1 5 3) '(2 4 6))",
                "(3 9)",
            ),
            ("(filter-map values '())", "()"),
            ("(filter even? '(0 7 8 8 43 -4))", "(0 8 8 -4)"),
            ("(filter! even? '(0 7 8 8 43 -4))", "(0 8 8 -4)"),
            ("(filter even? '())", "()"),
            ("(filter even? '(1 3))", "()"),
            ("(remove even? '(0 7 8 8 43 -4))", "(7 43)"),
            ("(remove! even? '(0 7 8 8 43 -4))", "(7 43)"),
            (
                "(call-with-values (lambda () (partition symbol? '(one 2 3 four five 6))) list)",
                "((one four five) (2 3 6))",
            ),
            (
                "(call-with-values (lambda () (partition! symbol? '(one 2 3 four five 6))) list)",
                "((one four five) (2 3 6))",
            ),
            (
                "(call-with-values (lambda () (partition even? '())) list)",
                "(() ())",
            ),
            (
                "(let ((log '())) \
                   (pair-for-each (lambda (p) (set! log (cons p log))) '(a b c)) \
                   (reverse log))",
                "((a b c) (b c) (c))",
            ),
            (
                "(let ((log '())) \
                   (pair-for-each (lambda (p q) (set! log (cons (list p q) log))) '(1 2) '(a b c)) \
                   (reverse log))",
                "(((1 2) (a b c)) ((2) (b c)))",
            ),
            (
                "(let ((n 0)) \
                   (pair-for-each (lambda (p) (set! n (+ n 1)) (values 1 2)) '(a b c)) n)",
                "3",
            ),
            (
                "(let ((n 0)) \
                   (pair-for-each (lambda (p) (set! n (+ n 1)) (set-cdr! p '())) (list 1 2 3)) n)",
                "3",
            ),
            (
                "(let ((n 0)) (pair-for-each (lambda (p) (set! n (+ n 1))) '()) n)",
                "0",
            ),
        ],
    );
}

#[test]
fn append_map_ends_with_its_last_result_as_it_is() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(append-map (lambda (x) x) '(1))", "1"),
            ("(append-map (lambda (x) x) '((1) 2))", "(1 . 2)"),
            ("(append-map (lambda (x) x) '((1) (2 3) (4)))", "(1 2 3 4)"),
            ("(append-map (lambda (x) x) '(() () a))", "a"),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(append-map (lambda (x) x) '(1 (2)))", "not a list"),
            ("(append-map (lambda (x) x) '((1 . 2) (3)))", "not a list"),
        ],
    );
}

#[test]
fn the_linear_twins_of_the_maps_and_filters_change_no_argument() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((l (list 1 2 3 4))) (list (filter! even? l) l))",
                "((2 4) (1 2 3 4))",
            ),
            (
                "(let ((l (list 1 2 3 4))) (list (remove! even? l) l))",
                "((1 3) (1 2 3 4))",
            ),
            (
                "(let ((l (list 1 2 3 4))) \
                   (call-with-values (lambda () (partition! even? l)) (lambda (a b) (list a b l))))",
                "((2 4) (1 3) (1 2 3 4))",
            ),
            (
                "(let ((l (list 1 2 3))) (list (map! (lambda (x) (* x x)) l) l))",
                "((1 4 9) (1 2 3))",
            ),
            (
                "(let ((l (list 1 2))) (list (append-map! (lambda (x) (list x x)) l) l))",
                "((1 1 2 2) (1 2))",
            ),
            ("(filter! even? '(1 2 3 4))", "(2 4)"),
            ("(map! (lambda (x) x) '(1 2))", "(1 2)"),
        ],
    );
}

#[test]
fn the_maps_and_filters_call_their_procedure_from_left_to_right() {
    let mut interpreter = listing();
    for call in [
        "(map-in-order f '(1 2 3))",
        "(map! f '(1 2 3))",
        "(append-map (lambda (x) (f x) '()) '(1 2 3))",
        "(filter-map f '(1 2 3))",
        "(filter f '(1 2 3))",
        "(remove f '(1 2 3))",
        "(partition f '(1 2 3))",
    ] {
        let source = format!(
            "(let ((log '())) \
               (define (f x) (set! log (cons x log)) x) \
               {call} \
               (reverse log))"
        );
        assert_values(&mut interpreter, &[(&source, "(1 2 3)")]);
    }
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((log '())) \
                   (map! (lambda (x y) (set! log (cons (list x y) log)) x) '(1 2 3) '(a b c)) \
                   (reverse log))",
                "((1 a) (2 b) (3 c))",
            ),
            (
                "(let ((log '())) \
                   (filter-map (lambda (x y) (set! log (cons (list x y) log)) x) '(1 2) '(a b c)) \
                   (reverse log))",
                "((1 a) (2 b))",
            ),
        ],
    );
}

#[test]
fn a_map_or_filter_raises_where_its_lists_or_procedures_are_wrong() {
    let mut interpreter = listing();
    assert_messages(
        &mut interpreter,
        &[
            ("(map! + '(1 2 3) '(1))", "list shorter than the first list"),
            (
                "(map! + (circular-list 1) '(1 2))",
                "list shorter than the first list",
            ),
            ("(filter even? '(1 2 . 3))", "not a list"),
            ("(filter even? (circular-list 1))", "circular list"),
            ("(remove even? '(1 2 . 3))", "not a list"),
            ("(remove even? (circular-list 1))", "circular list"),
            ("(partition even? '(1 2 . 3))", "not a list"),
            ("(partition even? (circular-list 1))", "circular list"),
            (
                "(append-map list (circular-list 1) (circular-list 2))",
                "circular list",
            ),
            ("(append-map list '(1 . 2))", "not a list"),
            ("(filter-map list '(1 . 2))", "not a list"),
            ("(filter-map list (circular-list 1))", "circular list"),
            ("(map! list '(1 . 2))", "not a list"),
            ("(map! list (circular-list 1))", "circular list"),
            ("(pair-for-each list '(1 . 2))", "not a list"),
            ("(pair-for-each list (circular-list 1))", "circular list"),
            ("(map-in-order list '(1 . 2))", "not a list"),
            ("(map-in-order list (circular-list 1))", "circular list"),
            ("(append-map 1 '(1))", "not a procedure"),
            ("(append-map! 1 '(1))", "not a procedure"),
            ("(map! 1 '(1))", "not a procedure"),
            ("(filter-map 1 '(1))", "not a procedure"),
            ("(pair-for-each 1 '(1))", "not a procedure"),
            ("(map-in-order 1 '(1))", "not a procedure"),
            ("(filter 1 '(1))", "not a procedure"),
            ("(filter! 1 '(1))", "not a procedure"),
            ("(remove 1 '(1))", "not a procedure"),
            ("(remove! 1 '(1))", "not a procedure"),
            ("(partition 1 '(1))", "not a procedure"),
            ("(partition! 1 '(1))", "not a procedure"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(filter (lambda (x) (values 1 2)) '(1))",
        "wrong number of values",
        &["2"],
    );
    assert_raises(
        &mut interpreter,
        "(append-map (lambda (x) (values)) '(1))",
        "wrong number of values",
        &["0"],
    );
}

#[test]
fn a_map_or_filter_lets_a_procedure_run_one_or_escape() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(filter (lambda (x) (= 2 (length (filter odd? (list x 1 3))))) '(1 2 4))",
                "(2 4)",
            ),
            (
                "(call/cc (lambda (k) (append-map (lambda (x) (if (= x 2) (k 'escaped) (list x))) '(1 2 3))))",
                "escaped",
            ),
            (
                "(call/cc (lambda (k) (partition (lambda (x) (if (= x 2) (k 'escaped) #t)) '(1 2 3))))",
                "escaped",
            ),
        ],
    );
}

#[test]
fn fold_is_unbound_until_srfi_1_is_imported() {
    let mut interpreter = Interpreter::new();
    assert_raises(&mut interpreter, "fold", "unbound variable", &["fold"]);
}

#[test]
fn the_folds_and_unfolds_do_not_depend_on_the_length_of_their_lists() {
    let mut interpreter = listing();
    let million = MILLION;
    let sum = (million - 1) * million / 2;
    let long = format!("(iota {million})");
    assert_values(
        &mut interpreter,
        &[
            (&format!("(length (fold-right cons '() {long}))"), "1000000"),
            (
                &format!("(length (pair-fold-right cons '() {long}))"),
                "1000000",
            ),
            (&format!("(reduce-right + 0 {long})"), &sum.to_string()),
            (&format!("(reduce + 0 {long})"), &sum.to_string()),
            (&format!("(fold + 0 {long})"), &sum.to_string()),
            (&format!("(count even? {long})"), "500000"),
            (
                &format!(
                    "(length (unfold (lambda (i) (= i {million})) values (lambda (i) (+ i 1)) 0))"
                ),
                "1000000",
            ),
            (
                &format!(
                    "(length (unfold-right (lambda (i) (= i {million})) values (lambda (i) (+ i 1)) 0))"
                ),
                "1000000",
            ),
            (
                &format!("(length (list-tabulate {million} values))"),
                "1000000",
            ),
        ],
    );
}

#[test]
fn the_maps_and_filters_do_not_depend_on_the_length_of_their_lists() {
    let mut interpreter = listing();
    let long = format!("(iota {MILLION})");
    assert_values(
        &mut interpreter,
        &[
            (&format!("(length (append-map list {long}))"), "1000000"),
            (&format!("(length (append-map! list {long}))"), "1000000"),
            (&format!("(length (filter even? {long}))"), "500000"),
            (&format!("(length (filter! even? {long}))"), "500000"),
            (&format!("(length (remove even? {long}))"), "500000"),
            (&format!("(length (filter-map values {long}))"), "1000000"),
            (&format!("(length (map! values {long}))"), "1000000"),
            (&format!("(length (map-in-order values {long}))"), "1000000"),
            (
                &format!(
                    "(call-with-values (lambda () (partition even? {long})) \
                       (lambda (a b) (list (length a) (length b))))"
                ),
                "(500000 500000)",
            ),
            (
                &format!("(let ((n 0)) (pair-for-each (lambda (p) (set! n (+ n 1))) {long}) n)"),
                "1000000",
            ),
        ],
    );
}

#[test]
fn a_filter_whose_procedure_allocates_collects_between_its_calls() {
    let mut interpreter = listing();
    eval(&mut interpreter, &format!("(define long (iota {MILLION}))"));
    let before = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[("(equal? (filter (lambda (x) (cons x x)) long) long)", "#t")],
    );
    assert!(interpreter.heap.stats.collections > before);
}

/// How many elements the collection tests fold.
const ELEMENTS: usize = 200;

/// Each case is an expression over `xs`, the integers below [`ELEMENTS`],
/// its value, and the fewest calls it makes of its procedure argument.
fn collection_cases() -> Vec<(&'static str, String, usize)> {
    let sum = ((ELEMENTS - 1) * ELEMENTS / 2).to_string();
    let cases: Vec<(&str, &str, usize)> = vec![
        ("(fold + 0 xs)", &sum, ELEMENTS),
        ("(fold (lambda (x acc) (+ x acc)) 0 xs)", &sum, ELEMENTS),
        ("(equal? (fold-right cons '() xs) xs)", "#t", ELEMENTS),
        (
            "(equal? (fold-right (lambda (x acc) (cons x acc)) '() xs) xs)",
            "#t",
            ELEMENTS,
        ),
        (
            "(eq? (car (pair-fold-right cons '() xs)) xs)",
            "#t",
            ELEMENTS,
        ),
        (
            "(length (pair-fold-right (lambda (p acc) (cons p acc)) '() xs))",
            "200",
            ELEMENTS,
        ),
        ("(reduce-right + 0 xs)", &sum, ELEMENTS - 1),
        (
            "(reduce-right (lambda (x acc) (+ x acc)) 0 xs)",
            &sum,
            ELEMENTS - 1,
        ),
        ("(reduce + 0 xs)", &sum, ELEMENTS - 1),
        ("(count even? xs)", "100", ELEMENTS),
        ("(count (lambda (x) (even? x)) xs)", "100", ELEMENTS),
        ("(equal? (unfold null? car cdr xs) xs)", "#t", ELEMENTS),
        (
            "(equal? (unfold (lambda (s) (null? s)) (lambda (s) (car s)) (lambda (s) (cdr s)) xs) xs)",
            "#t",
            ELEMENTS,
        ),
        (
            "(equal? (unfold-right null? car cdr xs) (reverse xs))",
            "#t",
            ELEMENTS,
        ),
        (
            "(equal? (unfold-right (lambda (s) (null? s)) (lambda (s) (car s)) (lambda (s) (cdr s)) xs) (reverse xs))",
            "#t",
            ELEMENTS,
        ),
        ("(equal? (append-map list xs) xs)", "#t", ELEMENTS),
        (
            "(equal? (append-map (lambda (x) (list x)) xs) xs)",
            "#t",
            ELEMENTS,
        ),
        ("(equal? (filter-map values xs) xs)", "#t", ELEMENTS),
        (
            "(equal? (filter-map (lambda (x) (cons x x)) xs) (map (lambda (x) (cons x x)) xs))",
            "#t",
            ELEMENTS,
        ),
        ("(equal? (map! values xs) xs)", "#t", ELEMENTS),
        (
            "(equal? (map! (lambda (x) (cons x x)) xs) (map (lambda (x) (cons x x)) xs))",
            "#t",
            ELEMENTS,
        ),
        ("(equal? (filter number? xs) xs)", "#t", ELEMENTS),
        (
            "(length (filter (lambda (x) (even? x)) xs))",
            "100",
            ELEMENTS,
        ),
        ("(length (remove even? xs))", "100", ELEMENTS),
        (
            "(length (remove (lambda (x) (even? x)) xs))",
            "100",
            ELEMENTS,
        ),
        (
            "(call-with-values (lambda () (partition even? xs)) (lambda (a b) (list (length a) (length b))))",
            "(100 100)",
            ELEMENTS,
        ),
        (
            "(call-with-values (lambda () (partition (lambda (x) (even? x)) xs)) (lambda (a b) (list (length a) (length b))))",
            "(100 100)",
            ELEMENTS,
        ),
        (
            "(let ((n 0)) (pair-for-each (lambda (p) (set! n (+ n 1))) xs) n)",
            "200",
            ELEMENTS,
        ),
        ("(any negative? xs)", "#f", ELEMENTS - 1),
        ("(any (lambda (x) (negative? x)) xs)", "#f", ELEMENTS - 1),
        ("(every number? xs)", "#t", ELEMENTS - 1),
        ("(every (lambda (x) (number? x)) xs)", "#t", ELEMENTS - 1),
        ("(list-index negative? xs)", "#f", ELEMENTS),
        ("(list-index (lambda (x) (= x 199)) xs)", "199", ELEMENTS),
        ("(list-index > xs xs)", "#f", ELEMENTS),
        ("(find negative? xs)", "#f", ELEMENTS),
        ("(find (lambda (x) (= x 199)) xs)", "199", ELEMENTS),
        (
            "(car (find-tail (lambda (x) (= x 199)) xs))",
            "199",
            ELEMENTS,
        ),
        ("(find-tail negative? xs)", "#f", ELEMENTS),
        ("(length (take-while number? xs))", "200", ELEMENTS),
        (
            "(length (take-while (lambda (x) (< x 100)) xs))",
            "100",
            ELEMENTS / 2 + 1,
        ),
        ("(length (take-while! number? xs))", "200", ELEMENTS),
        ("(length (drop-while number? xs))", "0", ELEMENTS),
        (
            "(length (drop-while (lambda (x) (< x 100)) xs))",
            "100",
            ELEMENTS / 2 + 1,
        ),
        (
            "(call-with-values (lambda () (span number? xs)) (lambda (a b) (list (length a) (length b))))",
            "(200 0)",
            ELEMENTS,
        ),
        (
            "(call-with-values (lambda () (span (lambda (x) (< x 100)) xs)) (lambda (a b) (list (length a) (length b))))",
            "(100 100)",
            ELEMENTS / 2 + 1,
        ),
        (
            "(call-with-values (lambda () (break negative? xs)) (lambda (a b) (list (length a) (length b))))",
            "(200 0)",
            ELEMENTS,
        ),
        (
            "(call-with-values (lambda () (break! (lambda (x) (> x 99)) xs)) (lambda (a b) (list (length a) (length b))))",
            "(100 100)",
            ELEMENTS / 2 + 1,
        ),
        ("(length (delete 5 xs =))", "199", ELEMENTS),
        (
            "(length (delete 5 xs (lambda (a b) (= a b))))",
            "199",
            ELEMENTS,
        ),
        ("(length (delete 5 xs))", "199", 0),
        (
            "(length (alist-delete 5 (map (lambda (x) (cons x x)) xs) =))",
            "199",
            ELEMENTS,
        ),
        (
            "(length (alist-delete 5 (map (lambda (x) (cons x x)) xs) (lambda (a b) (= a b))))",
            "199",
            ELEMENTS,
        ),
        ("(length (delete-duplicates xs))", "200", ELEMENTS),
        (
            "(length (delete-duplicates (map (lambda (i) (modulo i 10)) xs) =))",
            "10",
            ELEMENTS - 1,
        ),
        (
            "(length (delete-duplicates (map (lambda (i) (modulo i 10)) xs) (lambda (a b) (= a b))))",
            "10",
            ELEMENTS - 1,
        ),
        ("(length (lset-union = xs '(1000)))", "201", ELEMENTS),
        (
            "(length (lset-union (lambda (a b) (= a b)) xs '(1000)))",
            "201",
            ELEMENTS,
        ),
        ("(length (lset-intersection = xs '(5 7)))", "2", ELEMENTS),
        (
            "(length (lset-intersection (lambda (a b) (= a b)) xs '(5 7)))",
            "2",
            ELEMENTS,
        ),
        ("(length (lset-difference = xs '(5 7)))", "198", ELEMENTS),
        (
            "(length (lset-difference (lambda (a b) (= a b)) xs '(5 7)))",
            "198",
            ELEMENTS,
        ),
        ("(length (lset-xor = xs '(5 1000)))", "200", ELEMENTS),
        (
            "(length (lset-xor (lambda (a b) (= a b)) xs '(5 1000)))",
            "200",
            ELEMENTS,
        ),
        ("(list= = xs xs)", "#t", ELEMENTS),
        ("(list= (lambda (a b) (= a b)) xs xs)", "#t", ELEMENTS),
        ("(equal? (list-tabulate 200 values) xs)", "#t", ELEMENTS),
        (
            "(equal? (list-tabulate 200 (lambda (i) i)) xs)",
            "#t",
            ELEMENTS,
        ),
    ];
    cases
        .into_iter()
        .map(|(source, expected, calls)| (source, expected.to_owned(), calls))
        .collect()
}

#[test]
fn a_list_operation_keeps_its_values_across_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = listing();
        eval(&mut interpreter, "(define xs (iota 200))");
        interpreter.heap.collect_always = Some(collection);
        for (source, expected, calls) in collection_cases() {
            let before = interpreter.heap.stats.collections;
            assert_eq!(
                eval_written(&mut interpreter, source),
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

#[test]
fn the_rest_only_a_walk_holds_survives_collections() {
    for collection in [Collection::Full, Collection::Young] {
        let mut interpreter = listing();
        eval(
            &mut interpreter,
            "(define xs (do ((i 199 (- i 1)) (acc '() (cons i acc))) ((< i 0) acc)))",
        );
        interpreter.heap.collect_always = Some(collection);
        let before = interpreter.heap.stats.collections;
        assert_eq!(
            eval_written(
                &mut interpreter,
                "(let ((l (list-copy xs))) \
                   (fold (lambda (x acc) (set-cdr! l '()) (+ x acc)) 0 l))"
            ),
            "19900",
            "{collection:?}"
        );
        assert!(
            interpreter.heap.stats.collections - before >= 200,
            "{collection:?}: a collection at each call"
        );
        assert_values(
            &mut interpreter,
            &[(
                "(let ((l (list 1 2 3 4))) (map (lambda (x) (set-cdr! l '()) (* x 2)) l))",
                "(2 4 6 8)",
            )],
        );
    }
}

#[test]
fn the_searches_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(find even? '(1 2 3))", "2"),
            ("(find even? '(1 7 3))", "#f"),
            ("(find even? (circular-list 1 6 3))", "6"),
            ("(find even? '())", "#f"),
            ("(find-tail even? '(3 1 37 -8 -5 0 0))", "(-8 -5 0 0)"),
            ("(find-tail even? '(3 1 37 -5))", "#f"),
            ("(car (find-tail even? (circular-list 1 2)))", "2"),
            ("(any even? '(1 2 3))", "#t"),
            ("(any even? '(1 7 3))", "#f"),
            ("(any even? (circular-list 1 6 3))", "#t"),
            ("(any integer? '(a 3 b 2.7))", "#t"),
            ("(any integer? '(a 3.1 b 2.7))", "#f"),
            ("(any < '(3 1 4 1 5) '(2 7 1 8 2))", "#t"),
            ("(any even? '())", "#f"),
            ("(any (lambda (x) (and (even? x) (* x x))) '(1 2 3))", "4"),
            (
                "(any (lambda (x y) (and (< x y) (list x y))) '(5 1 9) '(2 3))",
                "(1 3)",
            ),
            ("(every even? '(2 4 6))", "#t"),
            ("(every even? '(2 3 6))", "#f"),
            ("(every even? '())", "#t"),
            ("(every (lambda (x) (and (even? x) (* x x))) '(2 4))", "16"),
            (
                "(every (lambda (x y) (and (< x y) (+ x y))) '(1 2 9) '(2 3))",
                "5",
            ),
            ("(every even? (circular-list 2 3))", "#f"),
            ("(list-index even? '(3 1 4 1 5 9))", "2"),
            ("(list-index < '(3 1 4 1 5 9 2 5 6) '(2 7 1 8 2))", "1"),
            ("(list-index = '(3 1 4 1 5 9 2 5 6) '(2 7 1 8 2))", "#f"),
            ("(list-index even? '())", "#f"),
            ("(list-index even? (circular-list 1 3 6))", "2"),
            ("(take-while even? '(2 18 3 10 22 9))", "(2 18)"),
            ("(take-while even? '())", "()"),
            ("(take-while even? '(2 4))", "(2 4)"),
            ("(take-while! even? (list 2 18 3 10 22 9))", "(2 18)"),
            ("(drop-while even? '(2 18 3 10 22 9))", "(3 10 22 9)"),
            ("(drop-while even? '(2 4))", "()"),
            (
                "(call-with-values (lambda () (span even? '(2 18 3 10 22 9))) list)",
                "((2 18) (3 10 22 9))",
            ),
            (
                "(call-with-values (lambda () (span! even? (list 2 18 3 10 22 9))) list)",
                "((2 18) (3 10 22 9))",
            ),
            (
                "(call-with-values (lambda () (span even? '(2 4))) list)",
                "((2 4) ())",
            ),
            (
                "(call-with-values (lambda () (break even? '(3 1 4 1 5 9))) list)",
                "((3 1) (4 1 5 9))",
            ),
            (
                "(call-with-values (lambda () (break! even? (list 3 1 4 1 5 9))) list)",
                "((3 1) (4 1 5 9))",
            ),
            (
                "(call-with-values (lambda () (break even? '(3 1))) list)",
                "((3 1) ())",
            ),
        ],
    );
}

#[test]
fn a_search_calls_its_procedure_on_each_item_from_left_to_right() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((log '())) \
                 (find (lambda (x) (set! log (cons x log)) (> x 2)) '(1 2 3 4)) (reverse log))",
                "(1 2 3)",
            ),
            (
                "(let ((log '())) \
                 (any (lambda (x y) (set! log (cons (list x y) log)) #f) '(1 2 3) '(a b)) \
                 (reverse log))",
                "((1 a) (2 b))",
            ),
            (
                "(let ((log '())) \
                 (list-index (lambda (x) (set! log (cons x log)) (= x 2)) '(1 2 3)) (reverse log))",
                "(1 2)",
            ),
            (
                "(let ((log '())) \
                 (span (lambda (x) (set! log (cons x log)) (< x 3)) '(1 2 3 4)) (reverse log))",
                "(1 2 3)",
            ),
        ],
    );
}

#[test]
fn a_search_ends_where_the_text_says_a_dotted_or_circular_list_does() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(find even? '(1 2 . x))", "2"),
            ("(find even? (circular-list 1 2))", "2"),
            ("(any even? '(1 2 . x))", "#t"),
            ("(find-tail even? '(1 2 . x))", "(2 . x)"),
            ("(take-while odd? '(1 2 . x))", "(1)"),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            ("(every odd? '(1 3 . x))", "not a list"),
            ("(find even? '(1 3 . x))", "not a list"),
            ("(find-tail even? '(1 3 . x))", "not a list"),
            ("(any even? '(1 3 . x))", "not a list"),
            ("(list-index even? '(1 3 . x))", "not a list"),
            ("(take-while odd? '(1 3 . x))", "not a list"),
            ("(drop-while odd? '(1 3 . x))", "not a list"),
            ("(span odd? '(1 3 . x))", "not a list"),
            ("(break even? '(1 3 . x))", "not a list"),
            ("(find even? 5)", "not a list"),
            ("(find even? (circular-list 1 3))", "circular list"),
            ("(find-tail even? (circular-list 1 3))", "circular list"),
            ("(any even? (circular-list 1 3))", "circular list"),
            ("(every odd? (circular-list 1 3))", "circular list"),
            ("(list-index even? (circular-list 1 3))", "circular list"),
            ("(take-while odd? (circular-list 1 3))", "circular list"),
            ("(drop-while odd? (circular-list 1 3))", "circular list"),
            ("(span odd? (circular-list 1 3))", "circular list"),
            ("(break even? (circular-list 1 3))", "circular list"),
            ("(find 1 '(1))", "not a procedure"),
            ("(any 1 '(1))", "not a procedure"),
            ("(span 1 '(1))", "not a procedure"),
        ],
    );
}

#[test]
fn a_search_of_circular_lists_tries_every_tuple_before_it_raises() {
    let mut interpreter = listing();
    let periods = "(circular-list 1 2) (circular-list 1 2 3)";
    assert_values(
        &mut interpreter,
        &[
            (
                &format!("(any (lambda (a b) (and (= a 2) (= b 3) 'found)) {periods})"),
                "found",
            ),
            (
                &format!("(list-index (lambda (a b) (and (= a 2) (= b 3))) {periods})"),
                "5",
            ),
            (
                &format!("(every (lambda (a b) (not (and (= a 2) (= b 3)))) {periods})"),
                "#f",
            ),
        ],
    );
    assert_messages(
        &mut interpreter,
        &[
            (
                &format!("(any (lambda (a b) #f) {periods})"),
                "circular list",
            ),
            (
                &format!("(every (lambda (a b) #t) {periods})"),
                "circular list",
            ),
            (
                &format!("(list-index (lambda (a b) #f) {periods})"),
                "circular list",
            ),
        ],
    );
    assert_values(
        &mut interpreter,
        &[(
            &format!(
                "(let ((n 0)) \
                 (guard (condition (#t (>= n 6))) \
                   (any (lambda (a b) (set! n (+ n 1)) #f) {periods})))"
            ),
            "#t",
        )],
    );
}

#[test]
fn any_and_every_call_their_procedure_on_the_last_tuple_as_a_tail_call() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            (
                "(call-with-values (lambda () (any (lambda (x) (values 1 2)) '(1))) list)",
                "(1 2)",
            ),
            (
                "(call-with-values (lambda () (every (lambda (x) (values 1 2)) '(1))) list)",
                "(1 2)",
            ),
            (
                "(call-with-values (lambda () (any (lambda (x y) (values x y)) '(1 2) '(3))) list)",
                "(1 3)",
            ),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(any (lambda (x) (values 1 2)) '(1 2))",
        "wrong number of values",
        &["2"],
    );
}

#[test]
fn the_deletions_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(delete 5 '(1 5 2 5 3))", "(1 2 3)"),
            ("(delete 5 '(1 7 3 9) <)", "(1 3)"),
            ("(delete! 5 (list 1 5 2))", "(1 2)"),
            ("(delete 5 '())", "()"),
            ("(delete \"a\" '(\"a\" \"b\"))", "(\"b\")"),
            ("(delete-duplicates '(a b a c a b c z))", "(a b c z)"),
            (
                "(delete-duplicates '((a . 3) (b . 7) (a . 9) (c . 1)) \
                   (lambda (x y) (eq? (car x) (car y))))",
                "((a . 3) (b . 7) (c . 1))",
            ),
            ("(delete-duplicates! (list 1 2 1 3))", "(1 2 3)"),
            ("(delete-duplicates '())", "()"),
            ("(alist-delete 'a '((a . 1) (b . 2) (a . 3)))", "((b . 2))"),
            (
                "(alist-delete 5 '((3 . x) (7 . y) (5 . z)) <)",
                "((3 . x) (5 . z))",
            ),
            (
                "(alist-delete! 'a (list (cons 'a 1) (cons 'b 2)))",
                "((b . 2))",
            ),
            ("(list= eq?)", "#t"),
            ("(list= eq? '(a))", "#t"),
            ("(list= eq? '() '())", "#t"),
            ("(list= = '(1 2) '(1 2))", "#t"),
            ("(list= = '(1 2) '(1 3))", "#f"),
            ("(list= eq? '(a) '(a b))", "#f"),
            ("(list= eq? '(a b) '(a))", "#f"),
            ("(list= eq? '(a) '(a) '(a))", "#t"),
            ("(list= eq? '(a) '(a) '(b))", "#f"),
            ("(list= eq? '(a) '(a) '(a b))", "#f"),
        ],
    );
}

#[test]
fn the_deletions_compare_by_equal_without_an_equality_procedure() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(delete '(1) '((1) (2) (1)))", "((2))"),
            ("(delete '(1) '((1) (2) (1)) equal?)", "((2))"),
            (
                "(delete-duplicates '((1) (2) (1) \"a\" \"a\"))",
                "((1) (2) \"a\")",
            ),
            (
                "(delete-duplicates '((1) (2) (1) \"a\" \"a\") equal?)",
                "((1) (2) \"a\")",
            ),
            ("(alist-delete '(1) '(((1) . a) ((2) . b)))", "(((2) . b))"),
            (
                "(alist-delete '(1) '(((1) . a) ((2) . b)) equal?)",
                "(((2) . b))",
            ),
            ("(delete #(1) (list #(1) #(2)))", "(#(2))"),
            ("(delete-duplicates (list 1.5 1.5 2))", "(1.5 2)"),
            ("(delete 'a '(a b a))", "(b)"),
            ("(delete-duplicates '(1 2 1 2))", "(1 2)"),
        ],
    );
}

#[test]
fn the_deletions_call_their_equality_as_the_text_gives() {
    let mut interpreter = listing();
    let logged = |call: &str| {
        format!(
            "(let ((log '())) \
             (define (= x y) (set! log (cons (list x y) log)) (eq? x y)) \
             {call} (reverse log))"
        )
    };
    assert_values(
        &mut interpreter,
        &[
            (&logged("(delete 2 '(1 2 3) =)"), "((2 1) (2 2) (2 3))"),
            (
                &logged("(delete-duplicates '(a b a c) =)"),
                "((a b) (a a) (a c) (b c))",
            ),
            (
                &logged("(alist-delete 'a '((a . 1) (b . 2)) =)"),
                "((a a) (a b))",
            ),
            (
                "(let ((log '())) \
                 (define (before? x y) (set! log (cons (list x y) log)) (< x y)) \
                 (list= before? '(1 2) '(2 3) '(3 4)) (reverse log))",
                "((1 2) (2 3) (2 3) (3 4))",
            ),
            (&logged("(list= = '(1 2) '(1 3) '(1 2))"), "((1 1) (2 3))"),
        ],
    );
}

#[test]
fn a_deletion_raises_where_its_lists_or_procedures_are_wrong() {
    let mut interpreter = listing();
    assert_messages(
        &mut interpreter,
        &[
            ("(delete 1 '(1 . 2))", "not a list"),
            ("(delete 1 (circular-list 1))", "circular list"),
            ("(delete 1 '(1 . 2) =)", "not a list"),
            ("(delete 1 (circular-list 1) =)", "circular list"),
            ("(delete 1 '(1) 5)", "not a procedure"),
            ("(delete-duplicates '(1 . 2))", "not a list"),
            ("(delete-duplicates (circular-list 1 2))", "circular list"),
            ("(delete-duplicates '(1 . 2) =)", "not a list"),
            ("(delete-duplicates (circular-list 1 2) =)", "circular list"),
            ("(delete-duplicates '(1) 5)", "not a procedure"),
            ("(alist-delete 1 '(1))", "not an association list"),
            ("(alist-delete 1 '(1) =)", "not an association list"),
            ("(alist-delete 1 (circular-list '(2 . 3)))", "circular list"),
            ("(alist-delete 1 '() 5)", "not a procedure"),
            ("(list= eq? '(1) '(1 . 2))", "not a list"),
            ("(list= eq? '(1) 5)", "not a list"),
            ("(list= eq? (circular-list 1) '(1))", "circular list"),
            ("(list= eq? '(1) (circular-list 1))", "circular list"),
            ("(list= eq? '(1 . 2))", "not a list"),
            ("(list= eq? (circular-list 1))", "circular list"),
            ("(list= 1 '(1) '(1))", "not a procedure"),
            ("(list= 1)", "not a procedure"),
        ],
    );
}

#[test]
fn the_set_operations_follow_the_text() {
    let mut interpreter = listing();
    assert_values(
        &mut interpreter,
        &[
            ("(lset<= eq?)", "#t"),
            ("(lset<= eq? '(a))", "#t"),
            ("(lset<= eq? '(a) '(a b a) '(a b c c))", "#t"),
            ("(lset<= eq? '(a b) '(a))", "#f"),
            ("(lset<= eq? '(a) '(a b) '(b))", "#f"),
            ("(lset= eq?)", "#t"),
            ("(lset= eq? '(a))", "#t"),
            ("(lset= eq? '(b e a) '(a e b) '(e e b a))", "#t"),
            ("(lset= eq? '(a b) '(a))", "#f"),
            ("(lset= eq? '(a) '(a b))", "#f"),
            (
                "(lset= (lambda (a b) (= (exact (round a)) b)) '(1.2 0.1 2.3) '(2 1 0))",
                "#t",
            ),
            (
                "(lset-adjoin eq? '(a b c d c e) 'a 'e 'i 'o 'u)",
                "(u o i a b c d c e)",
            ),
            ("(lset-adjoin eq? '(a b))", "(a b)"),
            ("(lset-adjoin eq? '(a) 'x 'x 'y)", "(y x a)"),
            (
                "(let ((l '(a b))) (eq? (cdr (lset-adjoin eq? l 'z)) l))",
                "#t",
            ),
            ("(lset-union eq?)", "()"),
            ("(lset-union eq? '(a b))", "(a b)"),
            (
                "(lset-union eq? '(a b c d e) '(a e i o u))",
                "(u o i a b c d e)",
            ),
            ("(lset-union eq? '(a a c) '(x a x))", "(x a a c)"),
            ("(lset-union eq? '() '(a b))", "(a b)"),
            ("(lset-union eq? '(a) '() '(b))", "(b a)"),
            ("(let ((l '(a))) (eq? (lset-union eq? '() l) l))", "#t"),
            ("(lset-intersection eq? '(a b c d e) '(a e i o u))", "(a e)"),
            ("(lset-intersection eq? '(a x y a) '(x a x z))", "(a x a)"),
            ("(lset-intersection eq? '(a b c))", "(a b c)"),
            ("(lset-intersection eq? '(a b c) '(a b) '(b c))", "(b)"),
            ("(lset-intersection eq? '(a b) '())", "()"),
            (
                "(lset-difference eqv? '(a b c d e) '(a e i o u))",
                "(b c d)",
            ),
            ("(lset-difference eqv? '(a b c))", "(a b c)"),
            ("(lset-difference eqv? '(a b c) '(a) '(c))", "(b)"),
            ("(lset-xor eq?)", "()"),
            ("(lset-xor eq? '(a b))", "(a b)"),
            ("(lset-xor < '(1) '(2))", "(2)"),
            (
                "(lset= eq? (lset-xor eq? '(a b c d e) '(a e i o u)) '(d c b i o u))",
                "#t",
            ),
            ("(lset-xor eq? '(a b c d e) '(a e i o u))", "(b c d i o u)"),
            ("(lset-xor eq? '(a b) '(b c) '(c d))", "(a d)"),
            (
                "(call-with-values (lambda () (lset-diff+intersection eq? '(a b c d e) '(a e i o u))) list)",
                "((b c d) (a e))",
            ),
            (
                "(call-with-values (lambda () (lset-diff+intersection eq? '(a b c) '(a) '(c))) list)",
                "((b) (a c))",
            ),
            (
                "(call-with-values (lambda () (lset-diff+intersection eq? '(a b))) list)",
                "((a b) ())",
            ),
            ("(lset-union! eq? (list 'a 'b) (list 'c 'a))", "(c a b)"),
            ("(lset-intersection! eq? (list 'a 'b) (list 'b))", "(b)"),
            ("(lset-difference! eq? (list 'a 'b) (list 'b))", "(a)"),
            ("(lset-xor! eq? (list 'a 'b) (list 'b 'c))", "(a c)"),
            (
                "(call-with-values (lambda () (lset-diff+intersection! eq? (list 'a 'b) (list 'b))) list)",
                "((a) (b))",
            ),
        ],
    );
}

/// The arguments the equality of each set operation is called with, in
/// order, when it answers `answer`.
#[test]
fn a_set_operation_calls_its_equality_with_the_arguments_the_text_gives() {
    let mut interpreter = listing();
    let cases = [
        ("(lset<= F '(1) '(2))", "#t", "((1 2))"),
        ("(lset<= F '(a b) '(b c))", "#f", "((a b) (a c))"),
        ("(lset= F '(a) '(b))", "#t", "((a b) (a b))"),
        ("(lset-adjoin F '(1) 2)", "#f", "((1 2))"),
        ("(lset-union F '(1) '(2))", "#f", "((1 2))"),
        (
            "(lset-union F '(1 2) '(3 4))",
            "#f",
            "((1 3) (2 3) (3 4) (1 4) (2 4))",
        ),
        ("(lset-intersection F '(1) '(2))", "#f", "((1 2))"),
        ("(lset-difference F '(1) '(2))", "#f", "((1 2))"),
        ("(lset-diff+intersection F '(1) '(2))", "#f", "((1 2))"),
        ("(lset-xor F '(1) '(2))", "#f", "((1 2) (2 1))"),
        ("(lset-intersection F '(1) '(2) '(3))", "#f", "((1 2))"),
        ("(lset-difference F '(1) '(2) '(3))", "#f", "((1 2) (1 3))"),
        ("(lset-difference F '(1) '(2) '(3))", "#t", "((1 2))"),
    ];
    for (call, answer, expected) in cases {
        let equality = format!("(lambda (a b) (set! log (cons (list a b) log)) {answer})");
        let source = format!(
            "(let ((log '())) {} (reverse log))",
            call.replace('F', &equality)
        );
        assert_values(&mut interpreter, &[(&source, expected)]);
    }
}

#[test]
fn a_set_operation_raises_where_its_lists_or_procedures_are_wrong() {
    let mut interpreter = listing();
    assert_messages(
        &mut interpreter,
        &[
            ("(lset<= eq? '(1 . 2))", "not a list"),
            ("(lset<= eq? (circular-list 1))", "circular list"),
            ("(lset<= eq? '(1) 5)", "not a list"),
            ("(lset<= 1)", "not a procedure"),
            ("(lset= eq? '(1) (circular-list 1))", "circular list"),
            ("(lset-adjoin eq? '(1 . 2) 3)", "not a list"),
            ("(lset-adjoin 1 '(1) 2)", "not a procedure"),
            ("(lset-union eq? '(1 . 2) '(3))", "not a list"),
            ("(lset-union eq? '(1) (circular-list 2))", "circular list"),
            ("(lset-union 1)", "not a procedure"),
            ("(lset-intersection eq? '(1 . 2) '(1))", "not a list"),
            ("(lset-intersection eq? '(1) '(2 . 3))", "not a list"),
            (
                "(lset-difference eq? (circular-list 1) '(2))",
                "circular list",
            ),
            ("(lset-diff+intersection eq? '(1) 5)", "not a list"),
            ("(lset-xor eq? '(1) '(2 . 3))", "not a list"),
            ("(lset-xor 1 '(1) '(2))", "not a procedure"),
        ],
    );
}
