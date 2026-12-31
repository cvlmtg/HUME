use super::*;

#[test]
fn render_line_lists_prompt_then_each_choice_bracketed() {
    let [bid] = hume_core::fresh_ids();
    let model = ConfirmLayer::for_test(
        "foo.rs has changed on disk.".to_string(),
        ConfirmAction::ReloadBuffer(bid),
    );
    insta::assert_snapshot!(
        model.render_line(80),
        @"foo.rs has changed on disk.  [r]reload  [k]keep"
    );
}

#[test]
fn a_prompt_too_long_for_the_row_loses_its_start_and_keeps_its_choices() {
    let [bid] = hume_core::fresh_ids();
    let model = ConfirmLayer::for_test(
        "a/rather/long/way/down/to/foo.rs has changed on disk.".to_string(),
        ConfirmAction::ReloadBuffer(bid),
    );
    insta::assert_snapshot!(
        model.render_line(48),
        @"…foo.rs has changed on disk.  [r]reload  [k]keep"
    );
}

#[test]
fn a_restore_confirm_targets_only_its_own_buffer() {
    let [own, other] = hume_core::fresh_ids();
    let model = ConfirmLayer::for_test(String::new(), ConfirmAction::RestoreDump(own));

    assert!(model.targets_buffer(own));
    assert!(!model.targets_buffer(other));
}
