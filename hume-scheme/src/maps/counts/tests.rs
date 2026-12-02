use super::*;

const STORE_BROUGHT: fn(i64) -> Option<Change> = |count| {
    Some(Change::Store {
        brought: true,
        count,
    })
};
const STORE_HELD: fn(i64) -> Option<Change> = |count| {
    Some(Change::Store {
        brought: false,
        count,
    })
};

#[test]
fn an_adjoin_adds_the_counts_and_keeps_the_element_held() {
    assert_eq!(change(Rule::Adjoin, None, 3), STORE_BROUGHT(3));
    assert_eq!(change(Rule::Adjoin, Some(2), 3), STORE_HELD(5));
    assert_eq!(change(Rule::Adjoin, None, 0), Some(Change::Keep));
    assert_eq!(change(Rule::Adjoin, Some(i64::MAX), 1), None);
}

#[test]
fn a_set_adds_the_counts_and_takes_the_element_brought() {
    assert_eq!(change(Rule::Set, Some(2), 3), STORE_BROUGHT(5));
    assert_eq!(change(Rule::Set, None, 1), STORE_BROUGHT(1));
}

#[test]
fn a_replace_keeps_the_count_and_a_delete_removes_the_entry() {
    assert_eq!(change(Rule::Replace, Some(4), 1), STORE_BROUGHT(4));
    assert_eq!(change(Rule::Replace, None, 1), Some(Change::Keep));
    assert_eq!(change(Rule::Delete, Some(4), 1), Some(Change::Remove));
    assert_eq!(change(Rule::Delete, None, 1), Some(Change::Keep));
}

#[test]
fn a_toggle_stores_the_difference_and_removes_an_equal_count() {
    assert_eq!(change(Rule::Toggle, Some(2), 5), STORE_HELD(3));
    assert_eq!(change(Rule::Toggle, Some(5), 2), STORE_HELD(3));
    assert_eq!(change(Rule::Toggle, Some(2), 2), Some(Change::Remove));
    assert_eq!(change(Rule::Toggle, None, 2), STORE_BROUGHT(2));
}

#[test]
fn a_max_stores_the_larger_count() {
    assert_eq!(change(Rule::Max, Some(2), 5), STORE_HELD(5));
    assert_eq!(change(Rule::Max, Some(5), 2), Some(Change::Keep));
    assert_eq!(change(Rule::Max, None, 2), STORE_BROUGHT(2));
}

#[test]
fn a_raise_and_a_lower_move_the_count_and_stop_at_zero() {
    assert_eq!(change(Rule::Raise, Some(2), 3), STORE_HELD(5));
    assert_eq!(change(Rule::Raise, Some(2), -1), STORE_HELD(1));
    assert_eq!(change(Rule::Raise, Some(2), -2), Some(Change::Remove));
    assert_eq!(change(Rule::Raise, Some(2), -9), Some(Change::Remove));
    assert_eq!(change(Rule::Raise, None, 2), STORE_BROUGHT(2));
    assert_eq!(change(Rule::Raise, None, -2), Some(Change::Keep));
    assert_eq!(change(Rule::Lower, Some(2), 1), STORE_HELD(1));
    assert_eq!(change(Rule::Lower, Some(2), 5), Some(Change::Remove));
    assert_eq!(change(Rule::Lower, Some(2), -3), STORE_HELD(5));
    assert_eq!(change(Rule::Lower, None, 1), Some(Change::Keep));
    assert_eq!(change(Rule::Lower, None, -1), STORE_BROUGHT(1));
    assert_eq!(change(Rule::Lower, Some(1), i64::MIN), None);
    assert_eq!(change(Rule::Raise, Some(i64::MAX), 1), None);
}
