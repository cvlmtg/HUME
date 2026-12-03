use super::finite;
use crate::interpreter::Interpreter;
use crate::testing::eval;

#[test]
fn the_precheck_reads_wide_values_and_stops_at_a_cycle_or_a_large_unfolding() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146) (srfi 146 hash) (srfi 113))
         (define d (make-default-comparator))
         (define v (vector 1 2))
         (define m (mapping d 'a v 'b '(1 2)))
         (vector-set! v 0 m)
         (define wide-hashmap
           (let loop ((i 0) (h (hashmap d)))
             (if (= i 100) h (loop (+ i 1) (hashmap-set h i (list i 'row))))))
         (define circular (list 1 2 3))
         (set-cdr! (cddr circular) circular)
         (define holder (make-vector 100 '(1 2)))
         (vector-set! holder 50 holder)
         (define (doubled x n) (if (= n 0) x (doubled (cons x x) (- n 1))))",
    );
    for (source, proven) in [
        ("(mapping d 'a 1 'b '(2 3))", true),
        ("(hashmap d 'a #(1 2))", true),
        ("(list (set d 1 2 3) (bag d 'x 'x))", true),
        ("(make-vector 100 (list 1 '(2 3)))", true),
        ("wide-hashmap", true),
        ("m", false),
        ("circular", false),
        ("holder", false),
        ("(doubled '() 20)", false),
    ] {
        let value = eval(&mut interpreter, source);
        assert_eq!(finite(interpreter.heap(), value), proven, "{source}");
    }
}
