use super::finite;
use crate::interpreter::Interpreter;
use crate::testing::eval;

#[test]
fn the_precheck_reads_small_collections_and_stops_at_a_cycle_through_one() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (srfi 128) (srfi 146) (srfi 146 hash) (srfi 113))
         (define d (make-default-comparator))
         (define v (vector 1 2))
         (define m (mapping d 'a v 'b '(1 2)))
         (vector-set! v 0 m)",
    );
    for (source, proven) in [
        ("(mapping d 'a 1 'b '(2 3))", true),
        ("(hashmap d 'a #(1 2))", true),
        ("(list (set d 1 2 3) (bag d 'x 'x))", true),
        ("m", false),
    ] {
        let value = eval(&mut interpreter, source);
        assert_eq!(finite(interpreter.heap(), value), proven, "{source}");
    }
}
