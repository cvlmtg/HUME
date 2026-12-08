//! Unix-only tests, gated once at the `mod unix;` declaration in the parent.

use super::*;

/// No Windows file name holds a `"`.
#[test]
fn a_file_whose_name_holds_a_quote_loads() {
    assert_eq!(load_with_include("a \"quoted\" file.scm"), [1, 2]);
}
