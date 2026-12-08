//! Windows-only tests, gated once at the `mod windows;` declaration in the
//! parent.

use super::*;

/// The process block stores the search path as `Path`.
#[test]
fn a_variable_is_found_whatever_the_case_of_its_name() {
    let (mut host, _) = host();
    let path = std::env::var("pAtH").expect("the test process has a search path");
    assert_eq!(
        string_or_false(&mut host, "(get-environment-variable \"pAtH\")"),
        Some(path)
    );
}
