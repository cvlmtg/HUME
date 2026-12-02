//! The cases the conformance run expects to fail, each with the failure it
//! expects and its reason: the cases the interpreter's target excludes
//! (re-entrant continuations, rationals, bignums, complex numbers), the
//! twelve section 6.13 forms, and the tests of the SRFI files that name what
//! this crate does not define, call `set-map`, `set-unfold`, `bag-map` or
//! `bag-unfold` in SRFI 113's order, or read the argument of a linear update
//! after dropping its result.

/// A top-level form of a section file, or a test of an SRFI file, that the
/// run expects to fail.
pub struct Skip {
    /// The section file's number, `"4.1"` for `r7rs/4.1.scm`; or, for an SRFI
    /// file, its path under `srfi/` followed by the names of the groups
    /// that enclose the test, outermost first, each after `" > "`:
    /// `"128/test.sld > srfi-128: comparators"`.
    pub section: &'static str,
    /// The form or test as `write` prints it, on one line.
    pub form: &'static str,
    pub failure: Failure,
    pub reason: &'static str,
}

/// How a skipped form fails.
#[derive(Debug)]
pub enum Failure {
    /// Evaluating it raises an error with this message.
    Raises(&'static str),
    /// It evaluates, and a `test` or `test-assert` in it notes a mismatch.
    Mismatch,
}

/// A top-level form of a section file that the reader rejects, named by its
/// source text.
pub struct Unreadable {
    /// The section file's number, as in [`Skip::section`].
    pub section: &'static str,
    /// The form's source text as the section file has it.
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
        form: "(test (quote (815238614083298888 443242361398135744)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 119)))) (list root rem)))",
        failure: Failure::Raises("exact integer overflow"),
        reason: "bignums: (expt 2 119)",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1152921504606846976 0)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 120)))) (list root rem)))",
        failure: Failure::Raises("exact integer overflow"),
        reason: "bignums: (expt 2 120)",
    },
    Skip {
        section: "4.2",
        form: "(test (quote (1630477228166597776 1772969445592542976)) (let*-values (((root rem) (exact-integer-sqrt (expt 2 121)))) (list root rem)))",
        failure: Failure::Raises("exact integer overflow"),
        reason: "bignums: (expt 2 121)",
    },
    Skip {
        section: "4.2",
        form: "(let*-values (((root rem) (exact-integer-sqrt (expt 2 140)))) (test 0 rem) (test (expt 2 140) (square root)))",
        failure: Failure::Raises("exact integer overflow"),
        reason: "bignums: (expt 2 140)",
    },
    Skip {
        section: "6.2",
        form: "(let ((a (- (expt 2 1000) 1)) (b (inexact (expt 2 1000))) (c (+ (expt 2 1000) 1))) (test #t (if (and (= a b) (= b c)) (= a c) #t)))",
        failure: Failure::Raises("exact integer overflow"),
        reason: "bignums: (expt 2 1000)",
    },
    Skip {
        section: "6.2",
        form: "(let* ((a (/ 10.0 single-float-epsilon)) (j (exact a))) (test #t (if (and (<= a j) (< j (+ j 1))) (not (<= (+ j 1) a)) #t)))",
        failure: Failure::Raises("no exact representation"),
        reason: "rationals: (exact a) of a non-integral flonum",
    },
    Skip {
        section: "6.2",
        form: "(test 3 (numerator (/ 6 4)))",
        failure: Failure::Mismatch,
        reason: "rationals: (/ 6 4) is the exact 3/2",
    },
    Skip {
        section: "6.2",
        form: "(test 2 (denominator (/ 6 4)))",
        failure: Failure::Mismatch,
        reason: "rationals: (/ 6 4) is the exact 3/2",
    },
    Skip {
        section: "6.2",
        form: "(test 4 (round 3.5))",
        failure: Failure::Mismatch,
        reason: "rationals: the literal 7/2 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test 1 (round 0.7))",
        failure: Failure::Mismatch,
        reason: "rationals: the literal 7/10 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test -4 (round -3.5))",
        failure: Failure::Mismatch,
        reason: "rationals: the literal -7/2 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test -1 (round -0.7))",
        failure: Failure::Mismatch,
        reason: "rationals: the literal -7/10 is exact",
    },
    Skip {
        section: "6.2",
        form: "(test 0.3333333333333333 (rationalize (exact 0.3) 0.1))",
        failure: Failure::Raises("no exact representation"),
        reason: "rationals: (exact .3) of a non-integral flonum",
    },
    Skip {
        section: "6.10",
        form: "(test (quote (connect talk1 disconnect connect talk2 disconnect)) (let ((path (quote ())) (c #f)) (let ((add (lambda (s) (set! path (cons s path))))) (dynamic-wind (lambda () (add (quote connect))) (lambda () (add (call-with-current-continuation (lambda (c0) (set! c c0) (quote talk1))))) (lambda () (add (quote disconnect)))) (if (< (length path) 4) (c (quote talk2)) (reverse path)))))",
        failure: Failure::Raises("inactive continuation"),
        reason: "re-entrant continuations: c is called after its call/cc returned",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1/2\" (/ 1 2))",
        failure: Failure::Mismatch,
        reason: "rationals: the literal 1/2 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#e1/2\" (/ 1 2) \"1/2\")",
        failure: Failure::Mismatch,
        reason: "rationals: the literal #e1/2 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-1/2\" (- (/ 1 2)))",
        failure: Failure::Mismatch,
        reason: "rationals: the literal -1/2 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1+2i\" (make-rectangular 1 2))",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1+2I\" (make-rectangular 1 2) \"1+2i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1-2i\" (make-rectangular 1 -2))",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-1+2i\" (make-rectangular -1 2))",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-1-2i\" (make-rectangular -1 -2))",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"+i\" (make-rectangular 0 1) \"+i\" \"+1i\" \"0+i\" \"0+1i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"0+i\" (make-rectangular 0 1) \"+i\" \"+1i\" \"0+i\" \"0+1i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"0+1i\" (make-rectangular 0 1) \"+i\" \"+1i\" \"0+i\" \"0+1i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-i\" (make-rectangular 0 -1) \"-i\" \"-1i\" \"0-i\" \"0-1i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"0-i\" (make-rectangular 0 -1) \"-i\" \"-1i\" \"0-i\" \"0-1i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"0-1i\" (make-rectangular 0 -1) \"-i\" \"-1i\" \"0-i\" \"0-1i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"+2i\" (make-rectangular 0 2) \"2i\" \"+2i\" \"0+2i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-2i\" (make-rectangular 0 -2) \"-2i\" \"0-2i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1.0+2i\" (make-rectangular 1.0 2) \"1.0+2.0i\" \"1.0+2i\" \"1.+2i\" \"1.+2.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1+2.0i\" (make-rectangular 1 2.0) \"1.0+2.0i\" \"1+2.0i\" \"1.+2.i\" \"1+2.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1e2+1.0i\" (make-rectangular 100.0 1.0) \"100.0+1.0i\" \"100.+1.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1s2+1.0i\" (make-rectangular 100.0 1.0) \"100.0+1.0i\" \"100.+1.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1.0+1e2i\" (make-rectangular 1.0 100.0) \"1.0+100.0i\" \"1.+100.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1.0+1s2i\" (make-rectangular 1.0 100.0) \"1.0+100.0i\" \"1.+100.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1/2+3/4i\" (make-rectangular (/ 1 2) (/ 3 4)))",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"0.5+3/4i\" (make-rectangular 0.5 (/ 3 4)) \"0.5+0.75i\" \".5+.75i\" \"0.5+3/4i\" \".5+3/4i\" \"500.0e-3+750.0e-3i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"+inf.0+inf.0i\" (make-rectangular +inf.0 +inf.0) \"+Inf.0+Inf.0i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-inf.0+inf.0i\" (make-rectangular -inf.0 +inf.0) \"-Inf.0+Inf.0i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"-inf.0-inf.0i\" (make-rectangular -inf.0 -inf.0) \"-Inf.0-Inf.0i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"+inf.0-inf.0i\" (make-rectangular +inf.0 -inf.0) \"+Inf.0-Inf.0i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#x11/2\" (/ 17 2) \"17/2\")",
        failure: Failure::Mismatch,
        reason: "rationals: the literal #x11/2 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#d11/2\" (/ 11 2) \"11/2\")",
        failure: Failure::Mismatch,
        reason: "rationals: the literal #d11/2 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#o11/2\" (/ 9 2) \"9/2\")",
        failure: Failure::Mismatch,
        reason: "rationals: the literal #o11/2 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#b11/10\" (/ 3 2) \"3/2\")",
        failure: Failure::Mismatch,
        reason: "rationals: the literal #b11/10 is exact",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#d1.0+1.0i\" (make-rectangular 1.0 1.0) \"1.0+1.0i\" \"1.+1.i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"#d10+11i\" (make-rectangular 10 11) \"10+11i\")",
        failure: Failure::Raises("invalid number"),
        reason: "complex literals: non-real numbers do not read",
    },
    Skip {
        section: "6.13",
        form: "(test-write-syntax \"|\\\\\\\\123|\" (quote |\\x5c;123|))",
        failure: Failure::Mismatch,
        reason: "symbol text: the report sets no form for a backslash in a written symbol; this crate writes \\x5c;, valid under §2.1 and §7.1.1",
    },
    Skip {
        section: "6.13",
        form: "(test-write-syntax \"|+NaN.0abc|\" (quote +NaN.0abc))",
        failure: Failure::Mismatch,
        reason: "symbol text: +NaN.0abc is a peculiar identifier and is written bare, which reads back as the same symbol",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1s2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1S2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1f2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1F2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1d2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1D2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1l2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-numeric-syntax \"1L2\" 100.0 \"100.0\" \"100.\")",
        failure: Failure::Raises("invalid number"),
        reason: "exponent markers: only e is a marker; s, f, d and l are not required",
    },
    Skip {
        section: "6.13",
        form: "(test-precision \"-1.7976931348623157e+308\" \"-inf.0\")",
        failure: Failure::Mismatch,
        reason: "flonum text layout: the report leaves it open, and this crate writes 1.7976931348623157e308",
    },
    Skip {
        section: "6.13",
        form: "(test-precision \"1.7976931348623157e+308\" \"+inf.0\")",
        failure: Failure::Mismatch,
        reason: "flonum text layout: the report leaves it open, and this crate writes 1.7976931348623157e308",
    },
    Skip {
        section: "128/test.sld > srfi-128: comparators > comparators/min-max",
        form: "(test 5 (comparator-max real-comparator 1 5 3 2 -2))",
        failure: Failure::Raises("unbound variable"),
        reason: "`comparator-max` is not one of SRFI 128's names: the SRFI's text does not define it",
    },
    Skip {
        section: "128/test.sld > srfi-128: comparators > comparators/min-max",
        form: "(test -2 (comparator-min real-comparator 1 5 3 2 -2))",
        failure: Failure::Raises("unbound variable"),
        reason: "`comparator-min` is not one of SRFI 128's names: the SRFI's text does not define it",
    },
    Skip {
        section: "128/test.sld > srfi-128: comparators > comparators/min-max",
        form: "(test 5 (comparator-max-in-list real-comparator (quote (1 5 3 2 -2))))",
        failure: Failure::Raises("unbound variable"),
        reason: "`comparator-max-in-list` is not one of SRFI 128's names: the SRFI's text does not define it",
    },
    Skip {
        section: "128/test.sld > srfi-128: comparators > comparators/min-max",
        form: "(test -2 (comparator-min-in-list real-comparator (quote (1 5 3 2 -2))))",
        failure: Failure::Raises("unbound variable"),
        reason: "`comparator-min-in-list` is not one of SRFI 128's names: the SRFI's text does not define it",
    },
    Skip {
        section: "146/test.sld > Mapping and folding > Comparators",
        form: r#"(define mapping0 (mapping comparator mapping1 "a" mapping2 "b" mapping3 "c" mapping4 "d" mapping5 "e"))"#,
        failure: Failure::Raises("values have no ordering"),
        reason: "the default comparator orders no two mappings, and `mapping-comparator` is not registered with it: the SRFI's HTML strikes out that registration",
    },
    Skip {
        section: "146/test.sld > Mapping and folding > Comparators",
        form: r#"(test "mapping-keyed mapping" (list "a" "a" "c" "d" "e") (list (mapping-ref mapping0 mapping1) (mapping-ref mapping0 mapping2) (mapping-ref mapping0 mapping3) (mapping-ref mapping0 mapping4) (mapping-ref mapping0 mapping5)))"#,
        failure: Failure::Raises("key not in mapping"),
        reason: "its definition of `mapping0` raised, so it reads the empty `mapping0` an earlier group left bound",
    },
    Skip {
        section: "146/test.sld > Mapping and folding > Comparators > Ordering comparators",
        form: r#"(test-assert "<?: case 1" (<? comparator mapping3 mapping4))"#,
        failure: Failure::Raises("values have no ordering"),
        reason: "`comparator` is the default comparator, which orders no two mappings",
    },
    Skip {
        section: "146/test.sld > Mapping and folding > Comparators > Ordering comparators",
        form: r#"(test-assert "<?: case 2" (<? comparator mapping1 mapping4))"#,
        failure: Failure::Raises("values have no ordering"),
        reason: "`comparator` is the default comparator, which orders no two mappings",
    },
    Skip {
        section: "146/test.sld > Mapping and folding > Comparators > Ordering comparators",
        form: r#"(test-assert "<?: case 3" (<? comparator mapping1 mapping5))"#,
        failure: Failure::Raises("values have no ordering"),
        reason: "`comparator` is the default comparator, which orders no two mappings",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > sets/simple",
        form: "(set! nums2 (set-map number-comparator (lambda (x) (* 10 x)) nums))",
        failure: Failure::Raises("not a procedure"),
        reason: "`set-map` takes SRFI 125's order, procedure first: the call is in SRFI 113's order and raises",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > sets/simple",
        form: "(test-assert (set-contains? nums2 30))",
        failure: Failure::Mismatch,
        reason: "the `set-map` before it, in SRFI 113's order, raised, so `nums2` is still the empty set it was copied as",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > sets/simple",
        form: "(test 70 total)",
        failure: Failure::Mismatch,
        reason: "the `set-map` before it, in SRFI 113's order, raised, so `nums2` is still the empty set it was copied as",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > sets/simple",
        form: "(test-assert (set=? nums (set-unfold eqv-comparator (lambda (i) (= i 0)) (lambda (i) (* i 10)) (lambda (i) (- i 1)) 5)))",
        failure: Failure::Raises("not a procedure"),
        reason: "`set-unfold` takes SRFI 125's order, procedure first: the call is in SRFI 113's order and raises",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > sets/ops",
        form: "(test abefgh efgh2)",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test 4 (bag-size (bag-adjoin nums 5)))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test 3 (bag-size nums))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(set! nums2 (bag-map number-comparator (lambda (x) (* 10 x)) nums))",
        failure: Failure::Raises("not a procedure"),
        reason: "`bag-map` takes SRFI 125's order, procedure first: the call is in SRFI 113's order and raises",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test-assert (bag-contains? nums2 30))",
        failure: Failure::Mismatch,
        reason: "the `bag-map` before it, in SRFI 113's order, raised, so `nums2` is still the empty bag it was copied as",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test 90 total)",
        failure: Failure::Mismatch,
        reason: "the `bag-map` before it, in SRFI 113's order, raised, so `nums2` is still the empty bag it was copied as",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test 12 (bag-fold + 3 nums))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test-assert (bag=? nums (bag-unfold eqv-comparator (lambda (i) (= i 0)) (lambda (i) (* i 10)) (lambda (i) (- i 1)) 5)))",
        failure: Failure::Raises("not a procedure"),
        reason: "`bag-unfold` takes SRFI 125's order, procedure first: the call is in SRFI 113's order and raises",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/simple",
        form: "(test 4 (bag-size syms2))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/ops",
        form: "(test abefgh efgh2)",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/ops",
        form: "(test none abcd2)",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/ops",
        form: "(test none abcd3)",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/ops",
        form: "(test abab ab2)",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/ops",
        form: "(test abab ab3)",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/lowlevel",
        form: "(test-assert (bag-any? inexact? nums))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/semantics",
        form: "(test 3 (bag-size mybag))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/semantics",
        form: "(test 5 (bag-size mybag))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/semantics",
        form: "(test 0 (bag-size mybag))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/convert",
        form: "(test-assert (bag-contains? minibag 1))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/sumprod",
        form: "(test 2 (bag-size bag1))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
    Skip {
        section: "113/test.sld > srfi-113: sets > bags/sumprod",
        form: "(test 4 (bag-size bag1))",
        failure: Failure::Mismatch,
        reason: "the test drops the result of a linear update and reads its argument: a linear update here returns its result and leaves the argument as it was",
    },
];
