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

pub const UNREADABLE: &[Unreadable] = &[
    Unreadable {
        section: "4.2",
        source: "(test '(31622776601683793319 62545769258890964239)
    (let*-values (((root rem) (exact-integer-sqrt (expt 10 39))))
      (list root rem)))
",
        reason: "bignum literals: exact integers past 64 bits do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #t (complex? 3+4i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #t (real? -2.5+0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #f (real? -2.5+0.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #t (integer? 3+0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #f (finite? 3.0+inf.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #t (infinite? 3.0+inf.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #f (nan? 1+2i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #t (= 1 1.0 1.0+0.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #f (= 1.0 1.0+1.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test #t (zero? 0.0+0.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test -3/2-i (- 3/2+i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 0.0+1.0i (inexact (sqrt -1)))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 0.0+1.0i (sqrt -1.0-0.0i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 1+2i (make-rectangular 1 2))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 0.54030230586814+0.841470984807897i (make-polar 1 1))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 1 (real-part 1+2i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 2 (imag-part 1+2i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 2.23606797749979 (magnitude 1+2i))",
        reason: "complex literals: non-real numbers do not read",
    },
    Unreadable {
        section: "6.2",
        source: "(test 1.10714871779409 (angle 1+2i))",
        reason: "complex literals: non-real numbers do not read",
    },
];

pub const SKIPS: &[Skip] = &[
    Skip {
        section: "4.2",
        form: "(test 2 (cond ((assv (quote b) (quote ((a 1) (b 2)))) => cadr) (else #f)))",
        reason: "needs step 7: assv, cadr",
    },
    Skip {
        section: "4.2",
        form: "(test (quote composite) (case (* 2 3) ((2 3 5 7) (quote prime)) ((1 4 6 8 9) (quote composite))))",
        reason: "needs step 7: memv",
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
        form: "(test (quote (b c)) (or (memq (quote b) (quote (a b c))) (/ 3 0)))",
        reason: "needs step 7: memq",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((a b c) (means (quote (8 5 99 1 22))))) (test 27 a) (test 9.728 b) (test 3.6217303822937628 c))",
        reason: "needs step 7: car, cdr, null?; step 10: let*-values, values",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((root rem) (exact-integer-sqrt 32))) (test 35 (* root rem)))",
        reason: "needs step 10: exact-integer-sqrt, let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1073741824 0)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 60)))) (list root rem)))",
        reason: "needs step 7: list; step 10: exact-integer-sqrt, let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1518500249 3000631951)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 61)))) (list root rem)))",
        reason: "needs step 7: list; step 10: exact-integer-sqrt, let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (815238614083298888 443242361398135744)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 119)))) (list root rem)))",
        reason: "bignums: (expt 2 119); needs step 7: list; step 10: exact-integer-sqrt, let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1152921504606846976 0)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 120)))) (list root rem)))",
        reason: "bignums: (expt 2 120); needs step 7: list; step 10: exact-integer-sqrt, let*-values",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1630477228166597776 1772969445592542976)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 121)))) (list root rem)))",
        reason: "bignums: (expt 2 121); needs step 7: list; step 10: exact-integer-sqrt, let*-values",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((root rem) (exact-integer-sqrt (expt 2 140)))) (test 0 rem) (test (expt 2 140) (square root)))",
        reason: "bignums: (expt 2 140); needs step 10: exact-integer-sqrt, let*-values",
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
        form: "(test #(0 1 2 3 4) (do ((vec (make-vector 5)) (i 0 (+ i 1))) ((= i 5) vec) (vector-set! vec i i)))",
        reason: "needs step 9: make-vector, vector-set!",
    },
    Skip {
        section: "4.2",
        form: "(test 25 (let ((x (quote (1 3 5 7 9)))) (do ((x x (cdr x)) (sum 0 (+ sum (car x)))) ((null? x) sum))))",
        reason: "needs step 7: car, cdr, null?",
    },
    Skip {
        section: "4.2",
        form: "(test (quote ((6 1 3) (-5 -2))) (let loop ((numbers (quote (3 -2 1 6 -5))) (nonneg (quote ())) (neg (quote ()))) (cond ((null? numbers) (list nonneg neg)) ((>= (car numbers) 0) (loop (cdr numbers) (cons (car numbers) nonneg) neg)) ((< (car numbers) 0) (loop (cdr numbers) nonneg (cons (car numbers) neg))))))",
        reason: "needs step 7: car, cdr, cons, list, null?",
    },
    Skip {
        section: "4.2",
        form: "(test 3 (force (delay (+ 1 2))))",
        reason: "needs step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (3 3)) (let ((p (delay (+ 1 2)))) (list (force p) (force p))))",
        reason: "needs step 7: list; step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(define integers (letrec ((next (lambda (n) (delay (cons n (next (+ n 1))))))) (next 0)))",
        reason: "needs step 10: delay",
    },
    Skip {
        section: "4.2",
        form: "(test 2 (head (tail (tail integers))))",
        reason: "needs step 7: car, cdr, cons; step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(test 5 (head (tail (tail (stream-filter odd? integers)))))",
        reason: "needs step 7: car, cdr, cons, null?; step 10: delay, delay-force, force",
    },
    Skip {
        section: "4.2",
        form: "(let () (define x 5) (define count 0) (define p (delay (begin (set! count (+ count 1)) (if (> count x) count (force p))))) (test 6 (force p)) (test 6 (begin (set! x 10) (force p))))",
        reason: "needs step 10: delay, force",
    },
    Skip {
        section: "4.2",
        form: "(test #t (promise? (delay (+ 2 2))))",
        reason: "needs step 10: delay, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test #t (promise? (make-promise (+ 2 2))))",
        reason: "needs step 10: make-promise, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test #t (let ((x (delay (+ 2 2)))) (force x) (promise? x)))",
        reason: "needs step 10: delay, force, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test #t (let ((x (make-promise (+ 2 2)))) (force x) (promise? x)))",
        reason: "needs step 10: force, make-promise, promise?",
    },
    Skip {
        section: "4.2",
        form: "(test 4 (force (make-promise (+ 2 2))))",
        reason: "needs step 10: force, make-promise",
    },
    Skip {
        section: "4.2",
        form: "(test 4 (force (make-promise (make-promise (+ 2 2)))))",
        reason: "needs step 10: force, make-promise",
    },
    Skip {
        section: "4.2",
        form: r#"(define radix (make-parameter 10 (lambda (x) (if (and (integer? x) (<= 2 x 16)) x (error "invalid radix")))))"#,
        reason: "needs step 10: make-parameter",
    },
    Skip {
        section: "4.2",
        form: r#"(test "12" (f 12))"#,
        reason: "needs step 10: make-parameter",
    },
    Skip {
        section: "4.2",
        form: r#"(test "1100" (parameterize ((radix 2)) (f 12)))"#,
        reason: "needs step 10: make-parameter, parameterize",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (list 3 4)) (quasiquote (list (unquote (+ 1 2)) 4)))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(let ((name (quote a))) (test (quote (list a (quote a))) (quasiquote (list (unquote name) (quote (unquote name))))))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (a 3 4 5 6 b)) (quasiquote (a (unquote (+ 1 2)) (unquote-splicing (map abs (quote (4 -5 6)))) b)))",
        reason: "needs step 7: append, cons, map",
    },
    Skip {
        section: "4.2",
        form: "(test #(10 5 4 16 9 8) (quasiquote #(10 5 (unquote (square 2)) (unquote-splicing (map square (quote (4 3)))) 8)))",
        reason: "needs step 7: append, cons, map; step 9: list->vector",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (a (quasiquote (b (unquote (+ 1 2)) (unquote (foo 4 d)) e)) f)) (quasiquote (a (quasiquote (b (unquote (+ 1 2)) (unquote (foo (unquote (+ 1 3)) d)) e)) f)))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(let ((name1 (quote x)) (name2 (quote y))) (test (quote (a (quasiquote (b (unquote x) (unquote (quote y)) d)) e)) (quasiquote (a (quasiquote (b (unquote (unquote name1)) (unquote (quote (unquote name2))) d)) e))))",
        reason: "needs step 7: cons",
    },
    Skip {
        section: "4.2",
        form: "(test (quasiquote (list (unquote (+ 1 2)) 4)) (quasiquote (list (unquote (+ 1 2)) 4)))",
        reason: "needs step 7: cons",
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
        form: "(test (quote #((10 43) (31 41 51) (32 42 52) (63 77))) (part-2 10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77))",
        reason: "needs step 7: list; step 9: vector",
    },
    Skip {
        section: "4.3",
        form: r#"(test (quote #((10 43) (31 41 51) (32 42 52) (63 77) ("rest:"))) (part-2x (10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77)))"#,
        reason: "needs step 7: cons, list; step 9: vector",
    },
    Skip {
        section: "4.3",
        form: r#"(test (quote #((10 43) (31 41 51) (32 42 52) (63 77) ("rest:" . "tail"))) (part-2x (10 (+ 21 22) (31 32) (41 42) (51 52) (+ 61 2) 77 . "tail")))"#,
        reason: "needs step 7: cons, list; step 9: vector",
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
        section: "6.2",
        form: "(test (quote (#t #f)) (list (<= 1 1 2) (<= 2 1 3)))",
        reason: "needs step 7: list",
    },
    Skip {
        section: "6.2",
        form: "(let ((a (- (expt 2 1000) 1)) (b (inexact (expt 2 1000))) (c (+ (expt 2 1000) 1))) (test #t (if (and (= a b) (= b c)) (= a c) #t)))",
        reason: "bignums: (expt 2 1000)",
    },
    Skip {
        section: "6.2",
        form: "(let* ((a (/ 10.0 single-float-epsilon)) (j (exact a))) (test #t (if (and (<= a j) (< j (+ j 1))) (not (<= (+ j 1) a)) #t)))",
        reason: "rationals: (exact a) of a non-integral flonum",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values 2 1) (floor/ 5 2))",
        reason: "needs step 10: floor/, test-values, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values -3 1) (floor/ -5 2))",
        reason: "needs step 10: floor/, test-values, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values -3 -1) (floor/ 5 -2))",
        reason: "needs step 10: floor/, test-values, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values 2 -1) (floor/ -5 -2))",
        reason: "needs step 10: floor/, test-values, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values 2 1) (truncate/ 5 2))",
        reason: "needs step 10: test-values, truncate/, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values -2 -1) (truncate/ -5 2))",
        reason: "needs step 10: test-values, truncate/, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values -2 1) (truncate/ 5 -2))",
        reason: "needs step 10: test-values, truncate/, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values 2 -1) (truncate/ -5 -2))",
        reason: "needs step 10: test-values, truncate/, values",
    },
    Skip {
        section: "6.2",
        form: "(test-values (values 2.0 -1.0) (truncate/ -5.0 -2))",
        reason: "needs step 10: test-values, truncate/, values",
    },
    Skip {
        section: "6.2",
        form: "(test 3 (numerator (/ 6 4)))",
        reason: "rationals: (/ 6 4) is the exact 3/2",
    },
    Skip {
        section: "6.2",
        form: "(test 2 (denominator (/ 6 4)))",
        reason: "rationals: (/ 6 4) is the exact 3/2",
    },
    Skip {
        section: "6.2",
        form: "(test 4 (round 3.5))",
        reason: "rationals: the literal 7/2 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test 1 (round 0.7))",
        reason: "rationals: the literal 7/10 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test -4 (round -3.5))",
        reason: "rationals: the literal -7/2 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test -1 (round -0.7))",
        reason: "rationals: the literal -7/10 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test 0.3333333333333333 (rationalize (exact 0.3) 0.1))",
        reason: "rationals: (exact .3) of a non-integral flonum",
    },
    Skip {
        section: "6.2",
        form: "(test (quote (2 0)) (call-with-values (lambda () (exact-integer-sqrt 4)) list))",
        reason: "needs step 7: list; step 10: call-with-values, exact-integer-sqrt",
    },
    Skip {
        section: "6.2",
        form: "(test (quote (2 1)) (call-with-values (lambda () (exact-integer-sqrt 5)) list))",
        reason: "needs step 7: list; step 10: call-with-values, exact-integer-sqrt",
    },
];
