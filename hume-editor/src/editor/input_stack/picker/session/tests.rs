//! [`PickerSession`](super::PickerSession) tests, matching the convention
//! every other large module in `editor/` follows for its own `mod tests`.

use super::*;
use crate::editor::tests::{key, key_backspace, key_ctrl, key_left, marker, payload_str};

fn items(displays: &[&str]) -> Vec<PickerItem> {
    displays
        .iter()
        .map(|d| PickerItem::line((*d).to_owned()))
        .collect()
}

fn dummy_on_select() -> ScriptValue {
    ScriptValue::Bool(false)
}

fn open_with(opts: PickerOpts, items: Vec<PickerItem>) -> PickerSession {
    PickerSession::new(Vec::new(), opts, items).expect("an empty keymap binds no key twice")
}

fn open() -> PickerSession {
    open_with(PickerOpts::default(), Vec::new())
}

fn open_pending() -> PickerSession {
    open_pending_with(Vec::new())
}

fn open_pending_with(items: Vec<PickerItem>) -> PickerSession {
    open_with(
        PickerOpts {
            pending: true,
            ..Default::default()
        },
        items,
    )
}

fn open_live() -> PickerSession {
    PickerSession::new_live(
        Vec::new(),
        LivePickerOpts {
            common: PickerCommonOpts {
                truncate: TruncateEnd::Head,
                ..Default::default()
            },
            on_query_change: hume_scripting::Callback::for_test(dummy_on_select()),
        },
    )
    .expect("an empty keymap binds no key twice")
}

fn selected_payload(s: &PickerSession) -> Option<ScriptValue> {
    s.selected_index().map(|i| s.payload(i))
}

fn window_vec(s: &PickerSession, rows: usize) -> Vec<&str> {
    s.window(rows).collect()
}

#[test]
fn new_session_is_empty() {
    let s = open();
    assert_eq!(s.total_len(), 0);
    assert_eq!(s.matched_len(), 0);
    assert_eq!(s.selected(), 0);
    assert!(window_vec(&s, 10).is_empty());
}

#[test]
fn prompt_is_stored_verbatim() {
    let s = open_with(
        PickerOpts {
            common: PickerCommonOpts {
                prompt: "files: ".to_string(),
                ..Default::default()
            },
            ..Default::default()
        },
        Vec::new(),
    );
    assert_eq!(s.prompt(), "files: ");
}

#[test]
fn not_pending_by_default() {
    assert!(!open().is_pending());
}

#[test]
fn pending_flag_set_on_open_and_cleared_by_a_replace() {
    let mut s = open_pending();
    assert!(s.is_pending());
    s.replace(items(&["a"]));
    assert!(!s.is_pending(), "a replace must clear pending");
}

#[test]
fn replace_clears_pending_even_with_an_empty_batch() {
    // A clean `git status` still means the job finished, so pending must
    // not stay stuck just because there was nothing to add.
    let mut s = open_pending();
    s.replace(items(&[]));
    assert!(!s.is_pending());
}

#[test]
fn opening_with_items_clears_pending() {
    let s = open_pending_with(items(&["a"]));
    assert!(
        !s.is_pending(),
        "opening with real items means the list is already populated, no \"still arriving\" marker needed"
    );
    assert_eq!(window_vec(&s, 10), vec!["a"]);
}

#[test]
fn opening_empty_leaves_pending_intact() {
    let s = open_pending_with(items(&[]));
    assert!(
        s.is_pending(),
        "an empty opening list is not a batch arrival: `#:pending`'s caller intent must survive it"
    );
}

#[test]
fn take_source_on_a_sourceless_pending_session_preserves_awaiting() {
    // `picker-source-stop!` racing a session that never had a source
    // attached (only `#:pending`) must not fabricate a "done" transition:
    // `take_source` restores `Awaiting` rather than leaving `Complete`
    // behind from its own `mem::replace`.
    let mut s = open_pending();
    assert!(s.take_source().is_none());
    assert!(
        s.is_pending(),
        "a stop racing a never-attached source must not clear pending"
    );
}

#[test]
fn two_sessions_get_distinct_tokens() {
    let s1 = open();
    let s2 = open();
    assert_ne!(s1.token(), s2.token());
}

#[test]
fn an_empty_query_keeps_insertion_order() {
    let mut s = open();
    s.replace(items(&["b", "a", "c"]));
    assert_eq!(window_vec(&s, 10), vec!["b", "a", "c"]);
}

#[test]
fn a_second_batch_appends_after_the_first() {
    let mut s = open();
    s.replace(items(&["a", "b"]));
    s.append(items(&["c", "d"]));
    assert_eq!(window_vec(&s, 10), vec!["a", "b", "c", "d"]);
}

#[test]
fn set_query_filters_non_matches() {
    let mut s = open();
    s.replace(items(&["foo", "bar"]));
    s.set_query("f".to_string());
    assert_eq!(window_vec(&s, 10), vec!["foo"]);
}

#[test]
fn query_prefill_is_visible_and_applied_at_construction() {
    let mut s = open_with(
        PickerOpts {
            common: PickerCommonOpts {
                query: "f".to_string(),
                ..Default::default()
            },
            ..Default::default()
        },
        Vec::new(),
    );
    assert_eq!(s.query(), "f");
    // Applied through the same `rerank` a later feed would use: a
    // batch arriving after open is filtered by the prefilled query
    // immediately, not just once a keystroke re-triggers ranking.
    s.replace(items(&["foo", "bar"]));
    assert_eq!(window_vec(&s, 10), vec!["foo"]);
}

#[test]
fn replace_swaps_the_item_list_instead_of_appending() {
    let mut s = open();
    s.replace(items(&["a", "b"]));
    s.replace(items(&["c"]));
    assert_eq!(window_vec(&s, 10), vec!["c"]);
    assert_eq!(s.total_len(), 1);
}

#[test]
fn live_session_keeps_insertion_order_regardless_of_query() {
    // See `rebuild_filtered`'s doc for why a live session must skip
    // scoring entirely, the same branch an empty query already takes.
    let mut s = open_live();
    s.set_query("zzz-does-not-fuzzy-match-anything".to_string());
    s.replace(items(&["b", "a", "c"]));
    assert_eq!(window_vec(&s, 10), vec!["b", "a", "c"]);
}

#[test]
fn live_session_query_edit_keeps_insertion_order_and_still_resets_the_cursor() {
    // A live session's `rebuild_filtered` always recomputes the same
    // identity permutation over `items` (see its doc). This proves the
    // recompute is invisible: the ranked order survives untouched, and
    // the cursor reset rides along exactly as it would for a real
    // rebuild.
    let mut s = open_live();
    s.replace(items(&["b", "a", "c"]));
    s.move_selection(2, 3);
    assert_eq!(s.selected(), 2);
    let before: Vec<String> = window_vec(&s, 10).into_iter().map(str::to_string).collect();
    let _ = s.edit_query(key('z'));
    assert_eq!(window_vec(&s, 10), before);
    assert_eq!(s.selected(), 0);
    assert_eq!(s.scroll(), 0);
}

#[test]
fn live_session_query_change_is_pending_until_the_next_batch() {
    // A live requery's stop/debounce/respawn gap has no attached source
    // for most of its span (`picker-source-stop!` takes it immediately),
    // so `is_pending` can't ride `population` alone here the way it does
    // for a streaming/#:pending session: it must stay true from the
    // query edit itself through to the requery's own swap.
    let mut s = open_live();
    assert!(!s.is_pending());
    assert!(
        s.edit_query(key('a')).is_some(),
        "a live session's query change must still fire its callback"
    );
    assert!(
        s.is_pending(),
        "a live query change must mark the session pending even with no source attached"
    );
    s.replace(items(&["x"]));
    assert!(
        !s.is_pending(),
        "the requery's own swap is what ends a live requery's pending window"
    );
}

#[test]
fn non_live_session_query_change_never_sets_pending() {
    let mut s = open();
    assert!(
        s.edit_query(key('a')).is_none(),
        "a non-live session's query change has no callback to fire"
    );
    assert!(
        !s.is_pending(),
        "a non-live session's local filter never marks the session pending"
    );
}

#[test]
fn non_live_session_with_the_same_query_still_filters() {
    // Same query as above, on a non-live session. This confirms the
    // insertion-order result above comes from live mode, not from the
    // query happening to fail to fuzzy-match anyway.
    let mut s = open();
    s.set_query("zzz-does-not-fuzzy-match-anything".to_string());
    s.replace(items(&["b", "a", "c"]));
    assert!(window_vec(&s, 10).is_empty());
}

#[test]
fn backspace_on_an_empty_query_is_a_no_op_even_for_a_live_session() {
    // `edit_query` returns `Option<Callback>`: a query-content check
    // alone can't tell "returned `None`" apart from "returned the
    // callback", so this pins the return value directly on the one
    // session shape (`PickerMode::Live`) where mistaking those two
    // would matter.
    let mut s = open_live();
    assert!(s.edit_query(key_backspace()).is_none());
}

#[test]
fn ctrl_w_on_an_empty_query_is_a_no_op_even_for_a_live_session() {
    let mut s = open_live();
    assert!(s.edit_query(key_ctrl('w')).is_none());
}

#[test]
fn ctrl_w_on_a_live_session_returns_its_query_change_callback() {
    let mut s = open_live();
    let _ = s.insert_str("src/edit");
    assert!(s.edit_query(key_ctrl('w')).is_some());
    assert_eq!(s.query(), "src/");
}

#[test]
fn typing_after_left_inserts_before_the_last_character() {
    let mut s = open();
    let _ = s.insert_str("abc");
    let _ = s.edit_query(key_left());
    let _ = s.edit_query(key('x'));
    assert_eq!((s.query(), s.query_cursor()), ("abxc", 3));
}

#[test]
fn a_cursor_move_on_a_live_session_fires_no_query_change() {
    let mut s = open_live();
    let _ = s.insert_str("ab");
    assert!(s.edit_query(key_left()).is_none());
    assert_eq!(s.query(), "ab");
}

#[test]
fn ctrl_w_widens_a_filter_sessions_matches() {
    let mut s = open();
    s.replace(items(&["foo", "bar"]));
    s.set_query("foo zz".to_string());
    assert_eq!(s.matched_len(), 0);
    let _ = s.edit_query(key_ctrl('w'));
    assert_eq!(s.query(), "foo ");
    assert_eq!(s.matched_len(), 1);
}

#[test]
fn better_match_ranks_first_regardless_of_insertion() {
    let mut s = open();
    // Scattered subsequence fed before the boundary match.
    s.replace(items(&["fxxbxx", "foo/bar"]));
    s.set_query("fb".to_string());
    assert_eq!(window_vec(&s, 10), vec!["foo/bar", "fxxbxx"]);
}

#[test]
fn equal_scores_tie_break_by_insertion_order() {
    let mut s = open();
    // Two score tiers (lower-scoring "fxxbxx" scattered matches, then
    // higher-scoring "foo/bar" boundary matches), fed low-score tier
    // first, so the pre-sort array is not already in the target
    // (descending-score) order and the sort must do genuine rearranging
    // work, not just detect an already-sorted/already-reversed run and
    // leave it untouched. Within each equal-score tier, payload order
    // must still match insertion order.
    const TIER: u32 = 32;
    let mut tagged = Vec::new();
    for i in 0..TIER {
        tagged.push((
            "fxxbxx".to_string(),
            Rooted::for_test(marker(&format!("low{i}"))),
        ));
    }
    for i in 0..TIER {
        tagged.push((
            "foo/bar".to_string(),
            Rooted::for_test(marker(&format!("high{i}"))),
        ));
    }
    s.replace(picker_items(tagged));
    s.set_query("fb".to_string());
    assert_eq!(s.matched_len(), (2 * TIER) as usize);
    for i in 0..TIER {
        assert_eq!(
            selected_payload(&s),
            Some(ScriptValue::Held(Rooted::for_test(marker(&format!(
                "high{i}"
            )))))
        );
        s.move_selection(1, (2 * TIER) as usize);
    }
    for i in 0..TIER {
        assert_eq!(
            selected_payload(&s),
            Some(ScriptValue::Held(Rooted::for_test(marker(&format!(
                "low{i}"
            )))))
        );
        s.move_selection(1, (2 * TIER) as usize);
    }
}

#[test]
fn append_keeps_the_selection_on_the_same_item() {
    // A streaming source appends once per frame. Snapping the selection
    // back to row 0 on every batch would make an actively-scrolled
    // picker unnavigable, so a plain append must keep pointing at the
    // same item instead of resetting.
    let mut s = open();
    s.replace(items(&["a", "b", "c", "d", "e"]));
    s.move_selection(3, 2);
    assert_eq!(
        payload_str(&selected_payload(&s).expect("has a match")),
        "d"
    );
    s.append(items(&["f"]));
    assert_eq!(
        payload_str(&selected_payload(&s).expect("has a match")),
        "d",
        "an append must not move the selection off the item the user had selected"
    );
}

#[test]
fn replace_keeps_the_selection_on_the_same_item() {
    // A feed that gathers results in batches gives the whole list again each
    // time, with the new rows anywhere in it.
    let mut s = open();
    s.replace(items(&["b", "d"]));
    s.move_selection(1, 10);
    s.replace(items(&["a", "b", "c", "d", "e"]));
    assert_eq!(
        payload_str(&selected_payload(&s).expect("has a match")),
        "d"
    );
    assert_eq!(s.selected(), 3);
}

#[test]
fn replace_keeps_the_selection_on_the_same_one_of_equal_rows() {
    let mut s = open();
    s.replace(items(&["same", "x", "same"]));
    s.move_selection(2, 10);
    s.replace(items(&["same", "x", "y", "same", "same"]));
    assert_eq!(s.selected(), 3);
}

#[test]
fn replace_without_the_selected_item_selects_the_first_row() {
    let mut s = open();
    s.replace(items(&["a", "b", "c", "d", "e"]));
    s.move_selection(3, 2);
    assert_ne!(s.selected(), 0);
    s.replace(items(&["x", "y", "z", "a", "b"]));
    assert_eq!(s.selected(), 0);
    assert_eq!(s.scroll(), 0);
}

#[test]
fn replace_for_a_new_live_query_selects_the_first_row() {
    let mut s = open_live();
    s.replace(items(&["a", "b", "c"]));
    let _ = s.edit_query(key('z'));
    s.move_selection(2, 10);
    s.replace(items(&["a", "b", "c"]));
    assert_eq!(s.selected(), 0);

    s.move_selection(2, 10);
    s.replace(items(&["a", "b", "b2", "c"]));
    assert_eq!(s.selected(), 3, "a second answer to the same query");
}

#[test]
fn a_shorter_list_leaves_no_blank_rows_in_the_window() {
    let mut s = open();
    s.replace(items(&["a", "b", "c", "d", "e", "f"]));
    s.move_selection(5, 3);
    s.move_selection(-2, 3);
    assert_eq!((s.selected(), s.scroll()), (3, 3));
    s.replace(items(&["a", "b", "c", "d"]));
    s.move_selection(0, 3);
    assert_eq!(window_vec(&s, 3), vec!["b", "c", "d"]);
    assert_eq!(s.selected(), 3);
}

#[test]
fn set_query_resets_selection_and_scroll() {
    let mut s = open();
    s.replace(items(&["apple", "banana", "cherry", "date"]));
    s.move_selection(2, 2);
    assert_ne!(s.selected(), 0);
    s.set_query("a".to_string());
    assert_eq!(s.selected(), 0);
    assert_eq!(s.scroll(), 0);
}

#[test]
fn widening_query_restores_matches() {
    let mut s = open();
    s.replace(items(&["foo", "bar"]));
    let _ = s.edit_query(key('z'));
    assert_eq!(s.matched_len(), 0);
    let _ = s.edit_query(key_backspace());
    assert_eq!(s.query(), "", "Backspace must have removed the 'z'");
    assert_eq!(s.matched_len(), 2);
    let _ = s.edit_query(key_backspace()); // query now empty; a further Backspace is a no-op
    assert_eq!(s.query(), "");
}

#[test]
fn backspace_removes_full_cluster() {
    let mut s = open();
    // "e" + combining acute accent (U+0301) forms one grapheme cluster.
    let _ = s.edit_query(key('e'));
    let _ = s.edit_query(key('\u{0301}'));
    assert_eq!(s.query(), "e\u{0301}");
    let _ = s.edit_query(key_backspace());
    assert_eq!(s.query(), "");
    assert!(s.query().is_char_boundary(0));

    // ZWJ emoji sequence: family emoji built from 4 code points joined
    // by ZWJ: one Backspace must remove the whole cluster.
    for ch in "👨‍👩‍👧‍👦".chars() {
        let _ = s.edit_query(key(ch));
    }
    let _ = s.edit_query(key_backspace());
    assert_eq!(s.query(), "");
}

#[test]
fn move_selection_is_bounded_no_wrap() {
    let mut s = open();
    s.replace(items(&["a", "b", "c"]));
    s.move_selection(-5, 10);
    assert_eq!(s.selected(), 0);
    s.move_selection(10, 10);
    assert_eq!(s.selected(), 2);
    // Page move past the end stays clamped.
    s.move_selection(3, 10);
    assert_eq!(s.selected(), 2);
}

#[test]
fn move_selection_scrolls_to_keep_selected_visible() {
    let mut s = open();
    s.replace(items(&["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]));
    s.move_selection(5, 3);
    assert_eq!(s.selected(), 5);
    assert_eq!(s.scroll(), 3); // 5 + 1 - 3
    s.move_selection(-4, 3);
    assert_eq!(s.selected(), 1);
    assert_eq!(s.scroll(), 1);
    // visible_rows == 0 is a documented no-op on the scroll clamp.
    let scroll_before = s.scroll();
    s.move_selection(1, 0);
    assert_eq!(s.scroll(), scroll_before);
}

#[test]
fn empty_filter_result_is_safe() {
    let mut s = open();
    s.replace(items(&["foo", "bar"]));
    s.set_query("zzz".to_string());
    assert_eq!(s.selected(), 0);
    s.move_selection(5, 3); // must not panic
    assert_eq!(s.selected(), 0);
    assert!(window_vec(&s, 10).is_empty());
    assert!(selected_payload(&s).is_none());
}

#[test]
fn window_respects_scroll_and_rows() {
    let mut s = open();
    s.replace(items(&["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]));
    s.move_selection(6, 3); // scroll becomes 4
    assert_eq!(s.scroll(), 4);
    assert_eq!(window_vec(&s, 3), vec!["4", "5", "6"]);
}

#[test]
fn selection_starts_on_the_top_ranked_item() {
    let mut s = open();
    s.replace(items(&["fxxbxx", "foo/bar"]));
    s.set_query("fb".to_string());
    assert_eq!(
        payload_str(&selected_payload(&s).expect("has a match")),
        "foo/bar"
    );
    s.move_selection(1, 10);
    assert_eq!(
        payload_str(&selected_payload(&s).expect("has a match")),
        "fxxbxx"
    );
}

/// A live session after one query edit, its requery not yet delivered.
fn open_live_requerying() -> PickerSession {
    let mut s = open_live();
    let _ = s.edit_query(key('a'));
    s
}

#[test]
fn rows_are_due_while_a_requery_is_out_or_nothing_matches_what_still_arrives() {
    let delivered = |batch: &[&str]| {
        let mut s = open_live_requerying();
        s.replace(items(batch));
        s
    };
    let pending_fed = |query: &str, batch: &[&str]| {
        let mut s = open_pending();
        s.set_query(query.to_owned());
        s.replace(items(batch));
        s
    };
    for (case, session, due) in [
        ("a live picker nobody typed in", open_live(), false),
        ("a live requery not delivered", open_live_requerying(), true),
        ("a live requery that delivered", delivered(&["a"]), false),
        ("a live requery that found nothing", delivered(&[]), false),
        (
            "a complete list",
            open_with(PickerOpts::default(), items(&["a"])),
            false,
        ),
        ("a complete list nothing matches", open(), false),
        ("a pending list with no rows yet", open_pending(), true),
        (
            "a pending list whose batch matched",
            pending_fed("a", &["a"]),
            false,
        ),
        (
            "a pending list whose only batch missed",
            pending_fed("z", &["a"]),
            false,
        ),
    ] {
        assert_eq!(session.rows_due(), due, "{case}");
    }
}

/// A key and an item binding for it to wait with.
fn waiting_enter() -> (CanonicalKey, Callback) {
    (
        CanonicalKey::from(termina::event::KeyCode::Enter),
        Callback::for_test(dummy_on_select()),
    )
}

#[test]
fn a_waiting_key_is_ready_once_its_rows_are_in() {
    let (enter, binding) = waiting_enter();
    let mut s = open_live_requerying();
    s.wait(enter, binding);
    assert!(s.key_waits());
    assert!(s.take_ready_key().is_none(), "the requery is still out");
    assert!(s.key_waits(), "a key not ready keeps waiting");

    s.replace(items(&["a"]));

    assert!(s.take_ready_key().is_some_and(|(key, _)| key == enter));
    assert!(!s.key_waits(), "a taken key has left the session");
}

#[test]
fn a_cancelled_wait_leaves_no_key_to_release() {
    let (enter, binding) = waiting_enter();
    let mut s = open_live_requerying();
    s.wait(enter, binding);
    s.cancel_wait();
    s.replace(items(&["a"]));
    assert!(!s.key_waits());
    assert!(s.take_ready_key().is_none());
}
