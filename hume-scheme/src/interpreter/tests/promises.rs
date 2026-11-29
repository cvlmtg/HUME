use super::*;
use crate::heap::{Heap, Variable};
use crate::testing::assert_raises;

/// The streams of R7RS §4.2.5 and its reentrant count example.
const STREAMS: &str = r#"
    (define integers
      (letrec ((next (lambda (n) (delay (cons n (next (+ n 1)))))))
        (next 0)))
    (define head (lambda (stream) (car (force stream))))
    (define tail (lambda (stream) (cdr (force stream))))
    (define (stream-filter p? s)
      (delay-force
       (if (null? (force s))
           (delay '())
           (let ((h (car (force s)))
                 (t (cdr (force s))))
             (if (p? h)
                 (delay (cons h (stream-filter p? t)))
                 (stream-filter p? t))))))"#;

/// A promise that leads to a chain of `delay-force` promises of any length.
const CHAIN: &str = "(define (loop n) \
    (delay-force (if (= n 0) (delay 'done) (loop (- n 1)))))";

#[test]
fn promises_follow_section_4_2_5() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, STREAMS);
    assert_values(
        &mut interpreter,
        &[
            ("(force (delay (+ 1 2)))", "3"),
            (
                "(let ((p (delay (+ 1 2)))) (list (force p) (force p)))",
                "(3 3)",
            ),
            ("(head (tail (tail integers)))", "2"),
            ("(head (tail (tail (stream-filter odd? integers))))", "5"),
            (
                "(let () \
                   (define x 5) \
                   (define count 0) \
                   (define p (delay (begin (set! count (+ count 1)) \
                                           (if (> count x) count (force p))))) \
                   (list (force p) (begin (set! x 10) (force p))))",
                "(6 6)",
            ),
            ("(promise? (delay (+ 2 2)))", "#t"),
            ("(promise? (make-promise (+ 2 2)))", "#t"),
            ("(let ((x (delay (+ 2 2)))) (force x) (promise? x))", "#t"),
            (
                "(let ((x (make-promise (+ 2 2)))) (force x) (promise? x))",
                "#t",
            ),
            ("(force (make-promise (+ 2 2)))", "4"),
            ("(force (make-promise (make-promise (+ 2 2))))", "4"),
            ("(force 5)", "5"),
            ("(let ((p (delay 1))) (eq? p (make-promise p)))", "#t"),
            ("(promise? 1)", "#f"),
            ("(procedure? (delay 1))", "#f"),
            ("(procedure? (delay-force (delay 1)))", "#f"),
        ],
    );
}

#[test]
fn a_delayed_expression_runs_once() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            (
                "(let* ((count 0) (p (delay (begin (set! count (+ count 1)) count)))) \
                   (force p) (force p) (force p) count)",
                "1",
            ),
            (
                "(let* ((count 0) \
                       (inner (delay (begin (set! count (+ count 1)) count))) \
                       (outer (delay-force inner))) \
                   (list (force outer) (force inner) count))",
                "(1 1 1)",
            ),
        ],
    );
}

/// The force of a `delay-force` promise chains its thunk's promise even
/// when a force of the same promise inside the thunk changed the promise
/// and was cut short, as R7RS §7.3's `force` does.
#[test]
fn a_force_settles_by_the_thunk_it_called() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[(
            "(define count 0) \
             (define r (delay 5)) \
             (define q (delay (raise 'boom))) \
             (define p \
               (delay-force \
                 (begin (set! count (+ count 1)) \
                        (if (= count 1) \
                            (begin (guard (e (#t #f)) (force p)) r) \
                            q)))) \
             (list (force p) (force q) (force r))",
            "(5 5 5)",
        )],
    );
}

#[test]
fn force_rejects_what_it_cannot_force() {
    let mut interpreter = Interpreter::new();
    assert_raises(
        &mut interpreter,
        "(force (delay-force 1))",
        "not a promise",
        &["1"],
    );
    assert_values(&mut interpreter, &[("(force (delay 1))", "1")]);
}

/// The most frames active at once, and the most bytes a collection kept,
/// while a fresh interpreter forces a chain of `links` promises, with the
/// collections that ran.
fn chain_peaks(links: usize) -> (usize, usize, usize) {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, CHAIN);
    let value = eval(&mut interpreter, &format!("(force (loop {links}))"));
    assert_eq!(written(&interpreter, value), "done");
    (
        interpreter.vm.stats.frame_peak,
        interpreter.heap.stats.kept_peak,
        interpreter.heap.stats.collections,
    )
}

#[test]
fn a_delay_force_chain_runs_in_constant_space() {
    let (short_frames, ..) = chain_peaks(10);
    let (frames, kept, collections) = chain_peaks(100_000);
    let (long_frames, long_kept, long_collections) = chain_peaks(1_000_000);
    assert_eq!(frames, short_frames);
    assert_eq!(long_frames, short_frames);
    assert!(collections > 0 && long_collections > collections);
    let link = Heap::PROMISE_BYTES + Heap::CLOSURE_BYTES + mem::size_of::<Variable>();
    assert!(
        long_kept.abs_diff(kept) < 64 * link,
        "kept {kept} and {long_kept} bytes, a link is {link}"
    );
}

#[test]
fn promises_survive_collection() {
    let mut interpreter = filling_interpreter();
    eval(
        &mut interpreter,
        "(define p (delay (begin (fill) (list 1 2)))) \
         (define q (make-promise (list 3))) \
         (define r (delay (list 4)))",
    );
    let collections = interpreter.heap.stats.collections;
    assert_values(
        &mut interpreter,
        &[
            (
                "(list (force p) (begin (fill) (force q)) (force p))",
                "((1 2) (3) (1 2))",
            ),
            ("(begin (fill) (force r))", "(4)"),
            ("(begin (fill) (force r))", "(4)"),
        ],
    );
    assert!(interpreter.heap.stats.collections > collections + 3);
}
