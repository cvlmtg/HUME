use super::*;
use crate::editor::tests::co;
use hume_editing::changeset::ChangeSetBuilder;
use hume_editing::edit::TextChange;
use hume_editing::selection::EditView;
use hume_editing::text::BufferText;
use test_fixtures::testing::{cursor, single};

/// One text shared by every entry whose text no test builds: long enough for
/// the largest `char_pos` a test names, and one lineage so any entry built on
/// it reads back against it.
fn filler() -> &'static BufferText {
    static FILLER: std::sync::LazyLock<BufferText> =
        std::sync::LazyLock::new(|| BufferText::from(format!("{}\n", "x".repeat(10_000)).as_str()));
    &FILLER
}

/// Helper: build a JumpEntry with a cursor at `char_pos` on `line`.
/// Bypasses `JumpEntry::new` so a test can name `line` apart from the text.
fn entry(char_pos: usize, line: usize) -> JumpEntry {
    let text = filler();
    JumpEntry {
        buffer_id: hume_core::BufferId::default(),
        selections: single(text, cursor(text, char_pos)),
        primary_line: hume_rope::line::ContentLine::new(line),
    }
}

/// The primary head of `entry`, read against `text`, the text its
/// selections belong to.
fn head(text: &BufferText, entry: &JumpEntry) -> hume_rope::offset::CharOffset {
    EditView::bind(text, &entry.selections)
        .primary()
        .head()
        .offset()
}

#[test]
fn push_and_backward() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry(0, 0));
    jl.push(entry(10, 5));
    jl.push(entry(20, 10));

    let current = entry(30, 15);
    let e = jl.backward(current).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(10));

    let e = jl.backward(entry(0, 0)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(5));

    let e = jl.backward(entry(0, 0)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(0));

    assert!(jl.backward(entry(0, 0)).is_none());
}

#[test]
fn forward_after_backward() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry(0, 0));
    jl.push(entry(10, 5));
    jl.push(entry(20, 10));

    let current = entry(30, 15);
    jl.backward(current).unwrap();
    jl.backward(entry(0, 0)).unwrap();

    let e = jl.forward().unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(10));

    let e = jl.forward().unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(15));

    assert!(jl.forward().is_none());
}

#[test]
fn truncation_on_new_push() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry(0, 0));
    jl.push(entry(10, 5));
    jl.push(entry(20, 10));

    jl.backward(entry(30, 15)).unwrap();
    jl.backward(entry(0, 0)).unwrap();

    // New jump from here: forward history (lines 10, 15) is discarded.
    jl.push(entry(50, 25));

    assert!(jl.forward().is_none());

    let e = jl.backward(entry(60, 30)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(25));

    let e = jl.backward(entry(0, 0)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(0));

    assert!(jl.backward(entry(0, 0)).is_none());
}

#[test]
fn capacity_cap() {
    const CAP: usize = DEFAULT_JUMP_LIST_CAPACITY;
    let mut jl = JumpList::new(CAP);
    for i in 0..=CAP {
        jl.push(entry(i * 10, i));
    }
    assert_eq!(jl.len(), CAP);

    let e = jl.backward(entry(9999, 9999)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(CAP));

    let mut oldest = e.primary_line;
    while let Some(e) = jl.backward(entry(0, 0)) {
        oldest = e.primary_line;
    }
    // `backward`'s own "save current position" append enforces the same cap
    // as `push`: it evicts one more entry (line 1) to make room for the
    // saved position, so the true oldest survivor is line 2, not line 1.
    assert_eq!(oldest, hume_rope::line::ContentLine::new(2));
}

#[test]
fn set_capacity_defers_trim_to_next_push() {
    // Lowering the cap takes effect on the next push. An immediate trim
    // would drop jl.len() to 2 right after the call.
    let mut jl = JumpList::new(10);
    for i in 0..5 {
        jl.push(entry(i * 10, i));
    }
    assert_eq!(jl.len(), 5);

    jl.set_capacity(2);
    assert_eq!(
        jl.len(),
        5,
        "lowering the cap must not retroactively string-trim-both"
    );

    // The overshoot (5 -> new cap 2) is more than one entry. A single push
    // must still converge to the cap in this one call, proving push's trim
    // loop is a `while`, not an `if`.
    jl.push(entry(50, 5));
    assert_eq!(jl.len(), 2);

    // `backward`'s own "save current position" append enforces the same cap
    // as `push`: with capacity 2 already full (line 4, line 5), saving the
    // current position evicts line 4 to make room, so only one step back is
    // reachable. Without that trim the list would briefly hold 3 entries
    // and line 4 would still be reachable as a second step.
    let e = jl.backward(entry(9999, 9999)).unwrap();
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(5),
        "the surviving pushed entry is the newest push"
    );
    assert!(
        jl.backward(entry(0, 0)).is_none(),
        "capacity 2 holds only the newest push and the saved current position \
         (line 4 must have been evicted to make room, not line 5)"
    );
}

#[test]
fn set_capacity_shrink_converges_on_a_deduplicated_push() {
    // The dedup branch must still reach the trim loop. Otherwise a shrink
    // would only converge on a push that appended a new entry, and
    // never on one that overwrote the last entry in place.
    let mut jl = JumpList::new(10);
    for i in 0..5 {
        jl.push(entry(i * 10, i));
    }
    assert_eq!(jl.len(), 5);

    jl.set_capacity(2);

    // Same line AND buffer as the last push (line 4): hits the dedup
    // branch, not the plain append.
    jl.push(entry(50, 4));
    assert_eq!(
        jl.len(),
        2,
        "a deduplicated push must still converge to the shrunk cap"
    );
}

#[test]
fn set_capacity_raising_it_does_not_drop_entries() {
    let mut jl = JumpList::new(2);
    jl.push(entry(0, 0));
    jl.push(entry(10, 1));
    assert_eq!(jl.len(), 2);

    jl.set_capacity(10);
    assert_eq!(
        jl.len(),
        2,
        "raising the cap must not string-trim-both existing entries"
    );

    jl.push(entry(20, 2));
    assert_eq!(
        jl.len(),
        3,
        "new capacity must take effect on the next push"
    );
}

/// A shrink immediately followed by a raise, with no push in between, must
/// not lose entries in the transient window: `:reload-config` resets
/// `jump-list-capacity` to its compiled-in default before `init.scm`
/// re-raises it, and an eager trim would have discarded everything past the
/// default before the raise had a chance to take effect. Drives the shrink
/// and the raise directly against `JumpList` (no `Editor`/`:reload-config`
/// involved) to isolate that exact sequence.
#[test]
fn shrink_then_raise_with_no_push_between_resurrects_every_entry() {
    const OVER_DEFAULT: usize = DEFAULT_JUMP_LIST_CAPACITY + 200;
    let mut jl = JumpList::new(OVER_DEFAULT);
    for i in 0..OVER_DEFAULT {
        jl.push(entry(i * 10, i));
    }
    assert_eq!(jl.len(), OVER_DEFAULT);

    // The reset: shrink to the compiled-in default. Deferred, no trim yet.
    jl.set_capacity(DEFAULT_JUMP_LIST_CAPACITY);
    assert_eq!(
        jl.len(),
        OVER_DEFAULT,
        "shrinking must not eagerly trim: nothing has pushed since"
    );

    // init.scm re-raising the setting. Still no push, nothing to converge.
    // An eager trim in the first `set_capacity` call above would already
    // have dropped every entry past 100, and raising the cap here could not
    // bring them back. `len()` would then stay at 100.
    jl.set_capacity(OVER_DEFAULT);
    assert_eq!(
        jl.len(),
        OVER_DEFAULT,
        "raising the cap back up before any push must resurrect every entry, \
         not just whatever survived a (nonexistent) eager string-trim-both"
    );
}

#[test]
fn deduplication() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry(0, 5));
    jl.push(entry(3, 5)); // same line, replaces
    assert_eq!(jl.len(), 1);

    jl.push(entry(20, 10));
    let e = jl.backward(entry(99, 99)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(10));
    let e = jl.backward(entry(0, 0)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(5));
    assert_eq!(head(filler(), e), co(3));
}

#[test]
fn empty_list() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    assert!(jl.backward(entry(0, 0)).is_none());
    assert!(jl.forward().is_none());
}

#[test]
fn backward_after_returning_to_present() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry(0, 0));

    // Go backward, then forward back to the saved "present" entry.
    jl.backward(entry(50, 10)).unwrap();
    jl.forward().unwrap();

    // Now backward again. Since cursor is at the last entry (the saved
    // "present"), not past it, the new current position is NOT saved,
    // matching Vim/Helix: the present is only captured when first entering
    // the jump list from a fresh editing state.
    let e = jl.backward(entry(80, 20)).unwrap();
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(0),
        "traverses existing history without saving new position"
    );

    // Forward returns to the previously saved "present" (line 10).
    let e = jl.forward().unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(10));
    assert!(jl.forward().is_none());
}

#[test]
fn backward_saves_current_position() {
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry(0, 0));

    let e = jl.backward(entry(50, 10)).unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(0));

    let e = jl.forward().unwrap();
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(10));
}

// ── prune_buffer cursor-adjustment arithmetic ─────────────────────────────

/// Helper to create a JumpEntry for a specific BufferId (for prune tests).
fn entry_for(char_pos: usize, line: usize, bid: BufferId) -> JumpEntry {
    let text = filler();
    JumpEntry {
        buffer_id: bid,
        selections: single(text, cursor(text, char_pos)),
        primary_line: hume_rope::line::ContentLine::new(line),
    }
}

/// An entry for a cursor at `char_pos` of `text`, bound to it so a change
/// from `text` can carry it.
fn entry_in(text: &BufferText, char_pos: usize, bid: BufferId) -> JumpEntry {
    JumpEntry::new(single(text, cursor(text, char_pos)), text, bid)
}

/// Cursor decrements by the number of pruned entries that were before it.
#[test]
fn prune_buffer_decrements_cursor_by_removed_before_count() {
    let [bid_a, bid_b] = hume_core::fresh_ids();
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    // [A:0, B:1, A:2, B:3]  cursor=4 (at present)
    jl.push(entry_for(0, 0, bid_a));
    jl.push(entry_for(1, 1, bid_b));
    jl.push(entry_for(2, 2, bid_a));
    jl.push(entry_for(3, 3, bid_b));

    // Prune A: removes indices 0 and 2 (both before cursor=4).
    // remaining = [B:1, B:3], cursor = 4 − 2 = 2 (at present of 2-entry list).
    jl.prune_buffer(bid_a);

    assert_eq!(jl.len(), 2);
    assert_eq!(
        jl.cursor, 2,
        "cursor clamped to end after removing 2 entries before it"
    );
    assert!(!jl.entries_for_buffer(bid_a));
}

/// When the cursor points mid-list and only entries AFTER it are pruned,
/// the cursor position is unchanged.
#[test]
fn prune_buffer_leaves_cursor_unchanged_when_removed_entries_are_after() {
    let [bid_a, bid_b] = hume_core::fresh_ids();
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    // [B:0, B:1, A:2, A:3]  cursor=2 (mid-list, pointing at A:2)
    jl.push(entry_for(0, 0, bid_b));
    jl.push(entry_for(1, 1, bid_b));
    jl.push(entry_for(2, 2, bid_a));
    jl.push(entry_for(3, 3, bid_a));
    jl.cursor = 2; // position mid-list manually

    // Prune A: removes indices 2 and 3 (both at/after cursor=2, so 0 are before).
    // remaining = [B:0, B:1], cursor = 2 − 0 = 2, then clamped to min(2, 2) = 2.
    jl.prune_buffer(bid_a);

    assert_eq!(jl.len(), 2);
    assert_eq!(jl.cursor, 2, "cursor clamped to list len (= at present)");
}

/// `saturating_sub` prevents underflow: removing all entries before cursor=0 is a no-op.
#[test]
fn prune_buffer_saturating_sub_at_zero_cursor() {
    let [bid_a, bid_b] = hume_core::fresh_ids();
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_for(0, 0, bid_b));
    jl.push(entry_for(1, 1, bid_a));
    jl.cursor = 0; // at oldest entry

    // Prune A: only the entry at index 1 is removed; 0 were before cursor=0.
    jl.prune_buffer(bid_a);

    assert_eq!(jl.len(), 1);
    assert_eq!(
        jl.cursor, 0,
        "cursor stays at 0: saturating_sub prevents underflow"
    );
}

/// When all entries belong to the pruned buffer, list and cursor both become 0.
#[test]
fn prune_buffer_all_entries_removed_resets_cursor() {
    let [bid_a] = hume_core::fresh_ids();
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_for(0, 0, bid_a));
    jl.push(entry_for(1, 1, bid_a));
    jl.push(entry_for(2, 2, bid_a));
    // cursor = 3 (at present)

    jl.prune_buffer(bid_a);

    assert_eq!(jl.len(), 0);
    assert_eq!(jl.cursor, 0, "cursor = 0 when all entries removed");
}

// ── translate_in_place ────────────────────────────────────────────────────

/// Count newlines before `pos` in `text`, independent of `BufferText`'s own
/// `char_to_line`, which is what `translate_in_place` uses internally to
/// recompute `primary_line`.
fn line_of(text: &str, pos: usize) -> usize {
    text.chars().take(pos).filter(|&c| c == '\n').count()
}

/// Inserting text before an entry shifts both its stored offset and its
/// cached `primary_line`.
#[test]
fn translate_in_place_shifts_offset_and_primary_line() {
    let [bid] = hume_core::fresh_ids();
    let text_pre = BufferText::from("aaaa\nbbbb\ncccc");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_in(&text_pre, 7, bid)); // head=7 sits inside "bbbb" on line 1

    // Insert "XX" at position 0: shifts everything after it by 2.
    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.insert("XX");
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");

    jl.translate_in_place(bid, &TextChange::new(&text_pre, &text_post, &cs));

    let e = jl.backward(entry_in(&text_pre, 0, bid)).unwrap();
    assert_eq!(head(&text_post, e), co(9));
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(line_of("XXaaaa\nbbbb\ncccc", 9))
    );
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(1),
        "insert landed entirely before line 1"
    );
}

/// A pending entry is carried through an edit made while it is held, and
/// comes back naming the text it was captured from.
#[test]
fn a_pending_entry_is_carried_through_an_edit() {
    let [bid] = hume_core::fresh_ids();
    let text_pre = BufferText::from("aaaa\nbbbb\ncccc");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    let pending = jl.begin_pending(entry_in(&text_pre, 7, bid));

    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.insert("XX");
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");
    jl.translate_in_place(bid, &TextChange::new(&text_pre, &text_post, &cs));

    let e = jl.end_pending(pending).expect("entry survives the edit");
    assert_eq!(head(&text_post, &e), co(9));
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(1));
    assert_eq!(jl.len(), 0, "a pending entry is not history");
}

/// Ending an outer pending entry drops inner ones begun after it, and ending
/// an inner one leaves the outer one held.
#[test]
fn pending_entries_nest() {
    let [bid] = hume_core::fresh_ids();
    let text = BufferText::from("aaaa\nbbbb");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    let outer = jl.begin_pending(entry_in(&text, 1, bid));
    let inner = jl.begin_pending(entry_in(&text, 6, bid));

    assert_eq!(head(&text, &jl.end_pending(inner).unwrap()), co(6));
    assert_eq!(head(&text, &jl.end_pending(outer).unwrap()), co(1));
}

/// A clone copies the history, not the captures of navigations running
/// against the original.
#[test]
fn a_clone_holds_no_pending_entries() {
    let [bid] = hume_core::fresh_ids();
    let text = BufferText::from("aaaa\nbbbb");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_in(&text, 6, bid));
    let pending = jl.begin_pending(entry_in(&text, 1, bid));

    let mut copy = jl.clone();

    assert_eq!(copy.len(), 1);
    assert!(copy.end_pending(pending).is_none());
}

/// A pending entry for a buffer whose text was replaced reads as absent.
#[test]
fn a_pending_entry_is_dropped_when_its_buffer_is_pruned() {
    let [bid, other] = hume_core::fresh_ids();
    let text = BufferText::from("aaaa\nbbbb");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    let kept = jl.begin_pending(entry_in(&text, 1, other));
    let pruned = jl.begin_pending(entry_in(&text, 2, bid));

    jl.prune_buffer(bid);

    assert!(jl.end_pending(pruned).is_none());
    assert!(jl.end_pending(kept).is_some());
}

/// An entry tagged with a different buffer is untouched by a remap targeting
/// another buffer. The jump list is cross-buffer, so a call must only ever
/// touch entries for the buffer that was actually edited.
#[test]
fn translate_in_place_skips_entries_for_other_buffers() {
    let [edited_bid, other_bid] = hume_core::fresh_ids();
    let text_pre = BufferText::from("aaaa\nbbbb");
    let other_text = BufferText::from("aaaa\nbbbb");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_in(&other_text, 2, other_bid));

    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.insert("XX");
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");

    jl.translate_in_place(edited_bid, &TextChange::new(&text_pre, &text_post, &cs));

    let e = jl.backward(entry_in(&other_text, 0, other_bid)).unwrap();
    assert_eq!(head(&other_text, e), co(2), "untouched: different buffer");
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(0),
        "untouched: different buffer"
    );
}

/// A deletion that fully covers an entry's position collapses it to the
/// deletion point rather than dropping it: same semantics `SelectionSet`
/// already gives sibling panes' cursors.
#[test]
fn translate_in_place_collapses_entry_inside_a_full_deletion() {
    let [bid] = hume_core::fresh_ids();
    let text_pre = BufferText::from("abcdef");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_in(&text_pre, 1, bid));

    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.delete_to(co(6)); // remove "abcdef" entirely
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");

    jl.translate_in_place(bid, &TextChange::new(&text_pre, &text_post, &cs));

    let e = jl.backward(entry_in(&text_pre, 0, bid)).unwrap();
    assert_eq!(head(&text_post, e), co(0));
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(0));
}

/// A deletion that merges two entries' positions onto the same post-edit line
/// collapses them into one, keeping the newer entry, and remaps `cursor` (at
/// the present) to the new length.
#[test]
fn translate_in_place_collapses_entries_that_land_on_the_same_line() {
    let [bid] = hume_core::fresh_ids();
    // line0 = "aaaa\n" [0,5), line1 = "bbbb\n" [5,10), line2 = "cccc" [10,14)
    let text_pre = BufferText::from("aaaa\nbbbb\ncccc");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_in(&text_pre, 1, bid)); // older: inside line0
    jl.push(entry_in(&text_pre, 7, bid)); // newer: inside line1
    assert_eq!(jl.len(), 2);
    assert_eq!(jl.cursor, 2, "at the present before the remap");

    // Delete "aaaa\nbbbb\n" (positions 0..10): both entries fall inside it
    // and collapse onto the same post-edit point.
    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.delete_to(co(10));
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");

    jl.translate_in_place(bid, &TextChange::new(&text_pre, &text_post, &cs));

    assert_eq!(jl.len(), 1, "both entries collapsed into one");
    assert_eq!(jl.cursor, 1, "present remapped to the new length");

    let e = jl.backward(entry_in(&text_pre, 0, bid)).unwrap();
    assert_eq!(head(&text_post, e), co(0));
    assert_eq!(e.primary_line, hume_rope::line::ContentLine::new(0));
    assert!(
        jl.backward(entry_in(&text_pre, 0, bid)).is_none(),
        "only one entry survives the collapse"
    );
}

/// `backward()` appends the save-current entry without dedup:
/// two Ctrl-o stops that legitimately share a line (e.g. two search matches
/// on one line) must both survive a later edit that merely shifts lines
/// uniformly. The merge pass must tell that pre-existing pair apart from one
/// an edit just created (the case the previous test covers).
#[test]
fn translate_in_place_preserves_a_backward_created_duplicate_pair() {
    let [bid] = hume_core::fresh_ids();
    let text_pre = BufferText::from("aaaa\nbbbb\ncccc");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);

    jl.push(entry_in(&text_pre, 1, bid)); // one entry on line 0
    // At the present: `backward` saves `current` without dedup, even though
    // it lands on the same line as the last recorded jump.
    jl.backward(entry_in(&text_pre, 3, bid));
    assert_eq!(
        jl.len(),
        2,
        "backward saved a same-line duplicate, undeduped"
    );

    // Insert a line above both. A uniform shift, not a collision: both
    // entries move from line 0 to line 1 together.
    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.insert("XXXX\n");
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");

    jl.translate_in_place(bid, &TextChange::new(&text_pre, &text_post, &cs));

    assert_eq!(
        jl.len(),
        2,
        "a uniform shift must not merge a pre-existing same-line pair"
    );
}

/// The `removed_before_cursor` cursor adjustment fires when a merge happens
/// mid-navigation (cursor not at the present) and the merged pair's kept
/// entry sits at an original index the cursor has already passed: the case
/// none of the tests above exercise, since they all remap from "at the
/// present" (`cursor == entries.len()`).
#[test]
fn translate_in_place_adjusts_cursor_for_a_merge_before_it_mid_navigation() {
    let [bid] = hume_core::fresh_ids();
    // line0="aaaa\n"[0,5) line1="bbbb\n"[5,10) line2="cccc\n"[10,15) line3="dddd"[15,19)
    let text_pre = BufferText::from("aaaa\nbbbb\ncccc\ndddd");
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_in(&text_pre, 1, bid)); // A: inside line0, original index 0
    jl.push(entry_in(&text_pre, 7, bid)); // B: inside line1, original index 1
    jl.push(entry_in(&text_pre, 17, bid)); // C: inside line3, original index 2
    assert_eq!(jl.len(), 3);

    // Simulate mid-navigation: the user is currently viewing C (original
    // index 2), with A and B both behind it. Set directly rather than
    // through `backward()`, whose "save current" branch would add an
    // unrelated fourth entry to this scenario.
    jl.cursor = 2;

    // Delete "aaaa\nbbbb\n" (0..10): A and B both fall inside it and
    // collapse onto the same post-edit point; C, past the deletion, merely
    // shifts and lands on a different line.
    let mut b = ChangeSetBuilder::new(text_pre.end());
    b.delete_to(co(10));
    let cs = b.finish();
    let text_post = cs.apply(&text_pre).expect("built for text_pre");

    jl.translate_in_place(bid, &TextChange::new(&text_pre, &text_post, &cs));

    assert_eq!(
        jl.len(),
        2,
        "A and B collapsed into one entry, C survives separately"
    );
    assert_eq!(
        jl.cursor, 1,
        "cursor shifts down by one merged-away entry that sat before it; A/B's \
         kept entry (original index 1) was behind the cursor's original index 2"
    );

    // Oldest-to-newest: the merged A/B entry, then C. `backward` then
    // `forward` walks both without disturbing which one the cursor lands on.
    let kept_ab = jl.backward(entry_in(&text_pre, 0, bid)).unwrap();
    assert_eq!(head(&text_post, kept_ab), co(0));
    assert_eq!(
        kept_ab.primary_line,
        hume_rope::line::ContentLine::new(0),
        "A and B both collapsed onto line 0 of the post-edit text"
    );
    let survivor_c = jl.forward().unwrap();
    assert_eq!(
        head(&text_post, survivor_c),
        co(7),
        "C merely shifts by the 10-char deletion, unaffected by the A/B merge"
    );
    assert_eq!(
        survivor_c.primary_line,
        hume_rope::line::ContentLine::new(1)
    );
}

/// After pruning, backward/forward still work correctly on the remaining entries.
#[test]
fn prune_buffer_remaining_entries_navigable() {
    let [bid_a, bid_b] = hume_core::fresh_ids();
    let mut jl = JumpList::new(DEFAULT_JUMP_LIST_CAPACITY);
    jl.push(entry_for(0, 0, bid_b));
    jl.push(entry_for(1, 1, bid_a));
    jl.push(entry_for(2, 2, bid_b));
    // cursor = 3

    jl.prune_buffer(bid_a);
    // remaining = [B:0, B:2], cursor = 2 (3 − 1 removed before = 2, clamped to min(2,2))

    let e = jl.backward(entry_for(99, 99, bid_b)).unwrap();
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(2),
        "backward from present lands on last remaining entry"
    );
    let e = jl.backward(entry_for(0, 0, bid_b)).unwrap();
    assert_eq!(
        e.primary_line,
        hume_rope::line::ContentLine::new(0),
        "backward again reaches the oldest entry"
    );
}

#[test]
fn a_resumed_list_walks_from_where_it_stood() {
    let line = |e: Option<&JumpEntry>| e.map(|e| e.primary_line.index());
    let mut jl = JumpList::resumed(10, vec![entry(0, 0), entry(10, 5), entry(20, 10)], 1);
    assert_eq!(line(jl.forward()), Some(10));
    assert_eq!(line(jl.forward()), None);

    let mut jl = JumpList::resumed(10, vec![entry(0, 0), entry(10, 5), entry(20, 10)], 1);
    assert_eq!(line(jl.backward(entry(30, 15))), Some(0));
}

#[test]
fn a_resumed_list_at_the_present_saves_the_current_position_on_backward() {
    let mut jl = JumpList::resumed(10, vec![entry(0, 0), entry(10, 5)], 2);
    assert_eq!(
        jl.backward(entry(30, 15)).map(|e| e.primary_line.index()),
        Some(5)
    );
    assert_eq!(jl.len(), 3);
}

#[test]
fn a_resumed_list_keeps_its_newest_entries_within_capacity() {
    let jl = JumpList::resumed(2, vec![entry(0, 0), entry(10, 5), entry(20, 10)], 3);
    let (entries, cursor) = jl.history();
    let lines: Vec<_> = entries.iter().map(|e| e.primary_line.index()).collect();
    assert_eq!(lines, [5, 10]);
    assert_eq!(cursor, 2);

    let jl = JumpList::resumed(2, vec![entry(0, 0), entry(10, 5), entry(20, 10)], 0);
    assert_eq!(jl.history().1, 0);
}
