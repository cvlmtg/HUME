use crate::interpreter::Interpreter;
use crate::testing::{MILLION, as_fixnum, eval};

/// A pattern variable under a million ellipses is bound to the forms of a
/// use nested as deep, and a template under as many splices them.
#[test]
fn a_variable_under_a_million_ellipses_matches_and_transcribes() {
    let pattern = "(".repeat(MILLION) + "x" + &" ...)".repeat(MILLION);
    let operand = "(".repeat(MILLION) + "1 2" + &")".repeat(MILLION);
    let source = format!(
        "(define-syntax m (syntax-rules () ((_ {pattern}) (+ x{}))))\n(m {operand})",
        " ...".repeat(MILLION)
    );
    assert_eq!(as_fixnum(eval(&mut Interpreter::new(), &source)), 3);
}
