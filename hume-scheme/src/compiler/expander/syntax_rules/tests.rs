use super::*;
use crate::testing::MILLION;

/// A pattern variable under as many ellipses as the macro's pattern nests
/// is bound to a tree that deep.
#[test]
fn a_million_deep_match_drops() {
    let mut binding = Match::One(Stx::of(Value::EmptyList));
    for _ in 0..MILLION {
        binding = Match::Many(vec![binding]);
    }
    drop(binding);
}
