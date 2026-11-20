//! The cases the conformance run does not evaluate, each with its reason.

/// A top-level form of a section file that the run skips.
pub struct Skip {
    /// The section file's number: `"4.1"` for `r7rs/4.1.scm`.
    pub section: &'static str,
    /// The form as `write` prints it, on one line.
    pub form: &'static str,
    pub reason: &'static str,
}

pub const SKIPS: &[Skip] = &[
    Skip {
        section: "4.1",
        form: "(let () (define x 28) (test 28 x))",
        reason: "needs step 5: let",
    },
    Skip {
        section: "4.1",
        form: "(test 7 (+ 3 4))",
        reason: "needs step 6: +",
    },
    Skip {
        section: "4.1",
        form: "(test 12 ((if #f + *) 3 4))",
        reason: "needs step 6: + and *",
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
        form: "(define add4 (let ((x 4)) (lambda (y) (+ x y))))",
        reason: "needs step 5: let",
    },
    Skip {
        section: "4.1",
        form: "(test 10 (add4 6))",
        reason: "needs step 5: add4 is not defined without let",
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
        reason: "needs step 6: >, - and +",
    },
    Skip {
        section: "4.1",
        form: "(let () (define x 2) (test 3 (+ x 1)))",
        reason: "needs step 5: let",
    },
];
