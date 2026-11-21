//! The cases the conformance run does not evaluate, each with its reason.

/// A top-level form of a section file that the run skips.
pub struct Skip {
    /// The section file's number: `"4.1"` for `r7rs/4.1.scm`.
    pub section: &'static str,
    /// The form as `write` prints it, on one line.
    pub form: &'static str,
    pub reason: &'static str,
}

/// A top-level form of a section file that the reader rejects, so the run
/// cuts its text out instead of evaluating it.
pub struct Unreadable {
    /// The section file's number, as in [`Skip::section`].
    pub section: &'static str,
    /// The form's source text exactly as the section file has it, which
    /// must occur in the file once.
    pub source: &'static str,
    pub reason: &'static str,
}

pub const UNREADABLE: &[Unreadable] = &[Unreadable {
    section: "4.2",
    source: "(test '(31622776601683793319 62545769258890964239)
    (let*-values (((root rem) (exact-integer-sqrt (expt 10 39))))
      (list root rem)))
",
    reason: "bignum literals: exact integers past 64 bits do not read",
}];

pub const SKIPS: &[Skip] = &[
    Skip {
        section: "4.1",
        form: "(test 7 (+ 3 4))",
        reason: "needs step 6: +",
    },
    Skip {
        section: "4.1",
        form: "(test 12 ((if #f + *) 3 4))",
        reason: "needs step 6: *",
    },
    Skip {
        section: "4.1",
        form: "(test 8 ((lambda (x) (+ x x)) 4))",
        reason: "needs step 6: +",
    },
    Skip {
        section: "4.1",
        form: "(test 3 (reverse-subtract 7 10))",
        reason: "needs step 6: -",
    },
    Skip {
        section: "4.1",
        form: "(test 10 (add4 6))",
        reason: "needs step 6: +",
    },
    Skip {
        section: "4.1",
        form: "(test (quote yes) (if (> 3 2) (quote yes) (quote no)))",
        reason: "needs step 6: >",
    },
    Skip {
        section: "4.1",
        form: "(test (quote no) (if (> 2 3) (quote yes) (quote no)))",
        reason: "needs step 6: >",
    },
    Skip {
        section: "4.1",
        form: "(test 1 (if (> 3 2) (- 3 2) (+ 3 2)))",
        reason: "needs step 6: > and -",
    },
    Skip {
        section: "4.1",
        form: "(let () (define x 2) (test 3 (+ x 1)))",
        reason: "needs step 6: +",
    },
    Skip {
        section: "4.2",
        form: "(test (quote greater) (cond ((> 3 2) (quote greater)) ((< 3 2) (quote less))))",
        reason: "needs step 6: >",
    },
    Skip {
        section: "4.2",
        form: "(test (quote equal) (cond ((> 3 3) (quote greater)) ((< 3 3) (quote less)) (else (quote equal))))",
        reason: "needs step 6: <, >",
    },
    Skip {
        section: "4.2",
        form: "(test 2 (cond ((assv (quote b) (quote ((a 1) (b 2)))) => cadr) (else #f)))",
        reason: "needs step 7: assv, cadr",
    },
    Skip {
        section: "4.2",
        form: "(test (quote composite) (case (* 2 3) ((2 3 5 7) (quote prime)) ((1 4 6 8 9) (quote composite))))",
        reason: "needs step 6: *; step 7: memv",
    },
    Skip {
        section: "4.2",
        form: "(test (quote c) (case (car (quote (c d))) ((a e i o u) (quote vowel)) ((w y) (quote semivowel)) (else => (lambda (x) x))))",
        reason: "needs step 7: car, memv",
    },
    Skip {
        section: "4.2",
        form: "(test (quote ((other . z) (semivowel . y) (other . x) (semivowel . w) (vowel . u))) (map (lambda (x) (case x ((a e i o u) => (lambda (w) (cons (quote vowel) w))) ((w y) (cons (quote semivowel) x)) (else => (lambda (w) (cons (quote other) w))))) (quote (z y x w u))))",
        reason: "needs step 7: cons, map, memv",
    },
    Skip {
        section: "4.2",
        form: "(test #t (and (= 2 2) (> 2 1)))",
        reason: "needs step 6: =, >",
    },
    Skip {
        section: "4.2",
        form: "(test #f (and (= 2 2) (< 2 1)))",
        reason: "needs step 6: <, =",
    },
    Skip {
        section: "4.2",
        form: "(test #t (or (= 2 2) (> 2 1)))",
        reason: "needs step 6: =",
    },
    Skip {
        section: "4.2",
        form: "(test #t (or (= 2 2) (< 2 1)))",
        reason: "needs step 6: =",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (b c)) (or (memq (quote b) (quote (a b c))) (/ 3 0)))",
        reason: "needs step 7: memq",
    },
    Skip {
        section: "4.2",
        form: "(test 6 (let ((x 2) (y 3)) (* x y)))",
        reason: "needs step 6: *",
    },
    Skip {
        section: "4.2",
        form: "(test 35 (let ((x 2) (y 3)) (let ((x 7) (z (+ x y))) (* z x))))",
        reason: "needs step 6: *, +",
    },
    Skip {
        section: "4.2",
        form: "(test 70 (let ((x 2) (y 3)) (let* ((x 7) (z (+ x y))) (* z x))))",
        reason: "needs step 6: *, +",
    },
    Skip {
        section: "4.2",
        form: "(test #t (letrec ((even? (lambda (n) (if (zero? n) #t (odd? (- n 1))))) (odd? (lambda (n) (if (zero? n) #f (even? (- n 1)))))) (even? 88)))",
        reason: "needs step 6: -, zero?",
    },
    Skip {
        section: "4.2",
        form: "(test 5 (letrec* ((p (lambda (x) (+ 1 (q (- x 1))))) (q (lambda (y) (if (zero? y) 0 (+ 1 (p (- y 1)))))) (x (p 5)) (y x)) y))",
        reason: "needs step 6: +, -, zero?",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((a b c) (means (quote (8 5 99 1 22))))) (test 27 a) (test 9.728 b) (test 3.6217303822937628 c))",
        reason: "needs step 6: +, /, exp, log, number?; step 7: car, cdr, null?; step 10: let*-values, values",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((root rem) (exact-integer-sqrt 32))) (test 35 (* root rem)))",
        reason: "needs step 6: *, exact-integer-sqrt; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1073741824 0)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 60)))) (list root rem)))",
        reason: "needs step 6: exact-integer-sqrt, expt; step 7: list; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1518500249 3000631951)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 61)))) (list root rem)))",
        reason: "needs step 6: exact-integer-sqrt, expt; step 7: list; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (815238614083298888 443242361398135744)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 119)))) (list root rem)))",
        reason: "needs step 6: exact-integer-sqrt, expt; step 7: list; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1152921504606846976 0)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 120)))) (list root rem)))",
        reason: "needs step 6: exact-integer-sqrt, expt; step 7: list; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1630477228166597776 1772969445592542976)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 121)))) (list root rem)))",
        reason: "needs step 6: exact-integer-sqrt, expt; step 7: list; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((root rem) (exact-integer-sqrt (expt 2 140)))) (test 0 rem) (test (expt 2 140) (square root)))",
        reason: "needs step 6: exact-integer-sqrt, expt, square; step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (x y x y)) (let ((a (quote a)) (b (quote b)) (x (quote x)) (y (quote y))) (let*-values (((a b) (values x y)) ((x y) (values a b))) (list a b x y))))",
        reason: "needs step 7: list; step 10: let*-values, values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote ok) (let-values () (quote ok)))",
        reason: "needs step 10: let-values",
    },
    Skip {
        section: "4.2",
        form: "(test 1 (let ((x 1)) (let*-values () (define x 2) #f) x))",
        reason: "needs step 10: let*-values",
    },
    Skip {
        section: "4.2",
        form: "(let () (define x 0) (set! x 5) (test 6 (+ x 1)))",
        reason: "needs step 6: +",
    },
    Skip {
        section: "4.2",
        form: "(test #(0 1 2 3 4) (do ((vec (make-vector 5)) (i 0 (+ i 1))) ((= i 5) vec) (vector-set! vec i i)))",
        reason: "needs step 6: +, =; step 9: make-vector, vector-set!",
    },
    Skip {
        section: "4.2",
        form: "(test 25 (let ((x (quote (1 3 5 7 9)))) (do ((x x (cdr x)) (sum 0 (+ sum (car x)))) ((null? x) sum))))",
        reason: "needs step 6: +; step 7: car, cdr, null?",
    },
    Skip {
        section: "4.2",
        form: "(test (quote ((6 1 3) (-5 -2))) (let loop ((numbers (quote (3 -2 1 6 -5))) (nonneg (quote ())) (neg (quote ()))) (cond ((null? numbers) (list nonneg neg)) ((>= (car numbers) 0) (loop (cdr numbers) (cons (car numbers) nonneg) neg)) ((< (car numbers) 0) (loop (cdr numbers) nonneg (cons (car numbers) neg))))))",
        reason: "needs step 6: <, >=; step 7: car, cdr, cons, list, null?",
    },
    Skip {
        section: "4.2",
        form: "(test 3 (force (delay (+ 1 2))))",
        reason: "needs step 6: +; step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (3 3)) (let ((p (delay (+ 1 2)))) (list (force p) (force p))))",
        reason: "needs step 6: +; step 7: list; step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(define integers (letrec ((next (lambda (n) (delay (cons n (next (+ n 1))))))) (next 0)))",
        reason: "needs step 10: delay",
    },
    Skip {
        section: "4.2",
        form: "(test 2 (head (tail (tail integers))))",
        reason: "needs step 6: +; step 7: car, cdr, cons; step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(test 5 (head (tail (tail (stream-filter odd? integers)))))",
        reason: "needs step 6: +, odd?; step 7: car, cdr, cons, null?; step 10: delay, delay-force, force",
    },
    Skip {
        section: "4.2",
        form: "(let () (define x 5) (define count 0) (define p (delay (begin (set! count (+ count 1)) (if (> count x) count (force p))))) (test 6 (force p)) (test 6 (begin (set! x 10) (force p))))",
        reason: "needs step 6: +, >; step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(test #t (promise? (delay (+ 2 2))))",
        reason: "needs step 10: delay, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test #t (promise? (make-promise (+ 2 2))))",
        reason: "needs step 6: +; step 10: make-promise, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test #t (let ((x (delay (+ 2 2)))) (force x) (promise? x)))",
        reason: "needs step 6: +; step 10: delay, force, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test #t (let ((x (make-promise (+ 2 2)))) (force x) (promise? x)))",
        reason: "needs step 6: +; step 10: force, make-promise, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test 4 (force (make-promise (+ 2 2))))",
        reason: "needs step 6: +; step 10: force, make-promise",
    },
    Skip {
        section: "4.2",
        form: "(test 4 (force (make-promise (make-promise (+ 2 2)))))",
        reason: "needs step 6: +; step 10: force, make-promise",
    },
    Skip {
        section: "4.2",
        form: r#"(define radix (make-parameter 10 (lambda (x) (if (and (integer? x) (<= 2 x 16)) x (error "invalid radix")))))"#,
        reason: "needs step 6: <=, integer?; step 10: make-parameter",
    },
    Skip {
        section: "4.2",
        form: r#"(test "12" (f 12))"#,
        reason: "needs step 6: number->string; step 10: make-parameter",
    },
    Skip {
        section: "4.2",
        form: r#"(test "1100" (parameterize ((radix 2)) (f 12)))"#,
        reason: "needs step 6: <=, integer?, number->string; step 10: make-parameter, parameterize",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (list 3 4)) (quasiquote (list (unquote (+ 1 2)) 4)))",
        reason: "needs step 6: +; step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(let ((name (quote a))) (test (quote (list a (quote a))) (quasiquote (list (unquote name) (quote (unquote name))))))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (a 3 4 5 6 b)) (quasiquote (a (unquote (+ 1 2)) (unquote-splicing (map abs (quote (4 -5 6)))) b)))",
        reason: "needs step 6: +, abs; step 7: append, cons, map",
    },
    Skip {
        section: "4.2",
        form: "(test #(10 5 4 16 9 8) (quasiquote #(10 5 (unquote (square 2)) (unquote-splicing (map square (quote (4 3)))) 8)))",
        reason: "needs step 6: square; step 7: append, cons, map; step 9: list->vector",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (a (quasiquote (b (unquote (+ 1 2)) (unquote (foo 4 d)) e)) f)) (quasiquote (a (quasiquote (b (unquote (+ 1 2)) (unquote (foo (unquote (+ 1 3)) d)) e)) f)))",
        reason: "needs step 6: +; step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(let ((name1 (quote x)) (name2 (quote y))) (test (quote (a (quasiquote (b (unquote x) (unquote (quote y)) d)) e)) (quasiquote (a (quasiquote (b (unquote (unquote name1)) (unquote (quote (unquote name2))) d)) e))))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quasiquote (list (unquote (+ 1 2)) 4)) (quasiquote (list (unquote (+ 1 2)) 4)))",
        reason: "needs step 6: +; step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1 . 2)) (any-arity 1 2))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1 2 3)) (any-arity 1 2 3))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (many 1 2 3 4)) (any-arity 1 2 3 4))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (one 1)) (rest-arity 1))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (two 1 2)) (rest-arity 1 2))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (more 1 2 (3))) (rest-arity 1 2 3))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "4.3",
        form: "(test 7 (letrec-syntax ((my-or (syntax-rules () ((my-or) #f) ((my-or e) e) ((my-or e1 e2 ...) (let ((temp e1)) (if temp temp (my-or e2 ...))))))) (let ((x #f) (y 7) (temp 8) (let odd?) (if even?)) (my-or x (let temp) (if y) y))))",
        reason: "needs step 6: even?, odd?",
    },
    Skip {
        section: "4.3",
        form: "(test (quote #((10 43) (31 41 51) (32 42 52) (63 77))) (part-2 10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77))",
        reason: "needs step 6: +; step 7: list; step 9: vector",
    },
    Skip {
        section: "4.3",
        form: r#"(test (quote #((10 43) (31 41 51) (32 42 52) (63 77) ("rest:"))) (part-2x (10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77)))"#,
        reason: "needs step 6: +; step 7: cons, list; step 9: vector",
    },
    Skip {
        section: "4.3",
        form: r#"(test (quote #((10 43) (31 41 51) (32 42 52) (63 77) ("rest:" . "tail"))) (part-2x (10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77 . "tail")))"#,
        reason: "needs step 6: +; step 7: cons, list; step 9: vector",
    },
    Skip {
        section: "4.3",
        form: "(test (quote (2 0 many)) (list (count-to-2 a b) (count-to-2) (count-to-2 a b c d)))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "4.3",
        form: "(test (quote (2 0 fail fail)) (list (count-to-2_ _ _) (count-to-2_) (count-to-2_ a b) (count-to-2_ a b c d)))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "4.3",
        form: "(begin (define-syntax ffoo (syntax-rules () ((ffoo ff) (begin (define (ff x) (gg x)) (define (gg x) (* x x)))))) (ffoo ff) (test 100 (ff 10)))",
        reason: "needs step 6: *",
    },
];
