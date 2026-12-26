use super::*;
use crate::editor::minibuf::history::HistoryKind;
use pretty_assertions::assert_eq;

// ── Search ────────────────────────────────────────────────────────────────────

/// `/` opens Search mode; typing a pattern triggers live search; `Enter` confirms
/// the match and writes the pattern to the `'s'` register.
#[test]
fn search_forward_enter_confirms() {
    let mut ed = editor_from("-[h]>ello world\n");

    ed.handle_key(key('/'));
    assert_eq!(ed.state.mode(), Mode::Search);

    for ch in "world".chars() {
        ed.handle_key(key(ch));
    }
    // Live search has already moved the selection to "world".
    assert_eq!(state(&ed), "hello -[world]>\n");

    ed.handle_key(key_enter());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(state(&ed), "hello -[world]>\n");
    // Pattern written to the 's' register for n/N repeat.
    assert_eq!(reg(&ed, 's'), vec!["world"]);
}

/// `Esc` during search restores the selection to its pre-search state.
#[test]
fn search_esc_restores_position() {
    let mut ed = editor_from("-[h]>ello world\n");

    ed.handle_key(key('/'));
    for ch in "world".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(state(&ed), "hello -[world]>\n");

    ed.handle_key(key_esc());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(state(&ed), "-[h]>ello world\n");
}

/// Re-entering search (`search-backward` dispatched while a `/` session is
/// still open; no key reaches this, since `?` typed into an open `/` prompt
/// is a literal character, and a script's `call!` needs a pattern so opens
/// no prompt) must replace the session rather than no-op, and must
/// stash the *true* pre-search state, not the mid-`/`-session preview
/// selection: `push_mode_layer`'s truncate runs the outgoing `Search`
/// layer's own `tear_down` first, restoring `pre_sels` to what it held
/// before the first session, and only then does the new stash read
/// `current_selections`.
///
/// `push_mode_layer` only no-ops on same-kind re-entry for `Insert`. If
/// `Search` did the same, the `/` prompt and its stash would stay as they
/// were and `?` would not take over. Stashing *before* the push instead of in
/// `SearchLayer::setup` would capture the mid-`/`-search preview selection
/// instead, and cancelling would land on `"world"`, not the original
/// pre-search position.
#[test]
fn search_backward_reentry_while_forward_search_open_replaces_and_restashes() {
    let mut ed = editor_from("-[h]>ello world\n");
    ed.handle_key(key('/'));
    for ch in "world".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(
        state(&ed),
        "hello -[world]>\n",
        "sanity: live `/` search moved the selection"
    );

    ed.execute_keymap_command("search-backward", Count::typed(1), false);
    assert_eq!(
        ed.state.minibuf().unwrap().prompt,
        "?",
        "must replace the `/` session with a fresh `?` one, not no-op"
    );

    ed.handle_key(key_esc());
    assert_eq!(
        state(&ed),
        "-[h]>ello world\n",
        "cancel must restore the true pre-`/`-search position, not the mid-`/`-search preview"
    );
}

/// `n` repeats the last confirmed forward search, advancing through matches in
/// document order.
#[test]
fn search_n_repeats_forward() {
    // "ab ab ab\n": three "ab" matches at (0,1), (3,4), (6,7).
    let mut ed = editor_from("-[a]>b ab ab\n");

    ed.handle_key(key('/'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-[ab]> ab ab\n");

    ed.handle_key(key('n'));
    assert_eq!(state(&ed), "ab -[ab]> ab\n");

    ed.handle_key(key('n'));
    assert_eq!(state(&ed), "ab ab -[ab]>\n");
}

/// `n` always goes forward and `N` always goes backward regardless of how the search was initiated.
#[test]
fn search_n_repeats_backward() {
    let mut ed = editor_from("-[a]>b ab ab\n");

    ed.handle_key(key('/'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());
    // Advance to the second match.
    ed.handle_key(key('n'));
    assert_eq!(state(&ed), "ab -[ab]> ab\n");

    // N goes back.
    ed.handle_key(key('N'));
    assert_eq!(state(&ed), "-[ab]> ab ab\n");
}

/// After a `?` backward search, `n` still goes forward (absolute direction model).
///
/// Vim would go backward here; HUME uses absolute direction (same choice as Kakoune/Helix).
#[test]
fn search_backward_n_goes_forward() {
    // Three matches; cursor at the third. `?` lands on the second.
    let mut ed = editor_from("ab ab -[a]>b\n");

    ed.handle_key(key('?'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "ab -[ab]> ab\n");

    // n must go forward (to the third match), not backward (to the first).
    ed.handle_key(key('n'));
    assert_eq!(state(&ed), "ab ab -[ab]>\n");
}

/// `?` searches backward: the confirmed match is the last occurrence before
/// the pre-search cursor position.
#[test]
fn search_backward_confirms() {
    // Cursor at the third "ab"; backward search should land on the second.
    let mut ed = editor_from("ab ab -[a]>b\n");

    ed.handle_key(key('?'));
    assert_eq!(ed.state.mode(), Mode::Search);

    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());

    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(state(&ed), "ab -[ab]> ab\n");
}

/// When no match exists, `n` sets the "no match" status message.
/// Confirming a search with no match returns to the pre-search position.
#[test]
fn search_no_match_behaviour() {
    let mut ed = editor_from("-[h]>ello\n");

    // Confirm a pattern that matches nothing.
    ed.handle_key(key('/'));
    ed.handle_key(key('x'));
    ed.handle_key(key('y'));
    ed.handle_key(key('z'));
    ed.handle_key(key_enter());

    assert_eq!(ed.state.mode(), Mode::Normal);
    // Position restored to pre-search (live search restores on each no-match keystroke).
    assert_eq!(state(&ed), "-[h]>ello\n");

    // n: "no match" status message.
    ed.handle_key(key('n'));
    assert_eq!(ed.state.status_msg.text(), Some("no match"));
    // "no match" is a boundary condition, not a failure. It must not reach
    // `:messages` or raise the unread-message statusline nudge.
    assert_eq!(ed.state.message_log.totals(), (0, 0));
    assert!(!ed.state.message_log.has_unseen());
}

/// Extend-search-next keeps the original anchor and moves the head to the match.
#[test]
fn extend_search_next_extends_selection() {
    // Cursor on 'h'; search forward for "world" with extend active.
    let mut ed = editor_from("-[h]>ello world\n");
    ed.state.input.set_extend(true);

    ed.handle_key(key('/'));
    for ch in "world".chars() {
        ed.handle_key(key(ch));
    }
    // Live search in extend mode: anchor stays at 0 ('h'), head moves to 10 ('d').
    assert_eq!(state(&ed), "-[hello world]>\n");

    ed.handle_key(key_enter());

    // n in extend mode: anchor stays at 0, head jumps to next match.
    // Only one "world": wraps back to the same match.
    ed.handle_key(key('n'));
    // Selection should still cover from anchor=0 to the match end.
    assert_eq!(state(&ed), "-[hello world]>\n");
}

/// A search confirmed from Extend mode goes back to Extend mode, so `n`
/// keeps extending from the anchor.
#[test]
fn a_search_confirmed_from_extend_mode_keeps_extending_with_n() {
    let mut ed = editor_from("-[a]> foo b foo c foo d\n");
    keys(&mut ed, "e/foo");
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-[a foo]> b foo c foo d\n");
    assert_eq!(
        ed.state.input.mode(),
        hume_engine::types::EditorMode::Extend
    );

    ed.handle_key(key('n'));
    assert_eq!(state(&ed), "-[a foo b foo]> c foo d\n");
}

/// A search cancelled from Extend mode ends in Normal mode, on the
/// selections it started from.
#[test]
fn a_search_cancelled_from_extend_mode_ends_in_normal_mode() {
    let mut ed = editor_from("-[a]> foo b foo c foo d\n");
    keys(&mut ed, "e/foo");
    ed.handle_key(key_esc());
    assert_eq!(state(&ed), "-[a]> foo b foo c foo d\n");
    assert_eq!(
        ed.state.input.mode(),
        hume_engine::types::EditorMode::Normal
    );
}

/// `Esc` in Normal mode clears the active search regex and its cached state.
#[test]
fn esc_in_normal_clears_search() {
    let mut ed = editor_from("-[h]>ello hello\n").with_search_regex("hello");

    assert!(
        ed.search_pattern().is_some(),
        "pre-condition: search pattern is set"
    );
    assert!(
        ed.current_search_cursor().match_count.is_some(),
        "pre-condition: cache is populated"
    );

    ed.handle_key(KeyEvent::new(KeyCode::Escape, Modifiers::NONE).into());
    ed.sync_search_cache();

    assert!(
        ed.search_pattern().is_none(),
        "search pattern should be cleared by Esc"
    );
    assert!(
        ed.current_search_cursor().match_count.is_none(),
        "match_count should be cleared by Esc"
    );
    assert!(
        ed.search_matches().matches(ed.doc().text()).is_empty(),
        "matches should be cleared by Esc"
    );
}

/// `clear-search`, dispatched as a key command (it's not typed; `Esc` is
/// its usual trigger), clears the active search regex and its cached state.
#[test]
fn clear_search_command_clears_search() {
    let mut ed = editor_from("-[h]>ello hello\n").with_search_regex("hello");

    assert!(
        ed.search_pattern().is_some(),
        "pre-condition: search pattern is set"
    );

    ed.execute_keymap_command("clear-search", Count::typed(1), false);
    ed.sync_search_cache();

    assert_eq!(ed.state.mode(), Mode::Normal);
    assert!(
        ed.search_pattern().is_none(),
        "search pattern should be cleared by clear-search"
    );
    assert!(
        ed.current_search_cursor().match_count.is_none(),
        "match_count should be cleared by clear-search"
    );
    assert!(
        ed.search_matches().matches(ed.doc().text()).is_empty(),
        "matches should be cleared by clear-search"
    );
}

/// A paste changes the text while its edit group is still open, so no undo
/// revision is recorded yet. The match list must still be recomputed for the
/// pasted text.
#[test]
fn search_matches_follow_a_paste_whose_group_is_still_open() {
    let mut ed = editor_from("-[f]>oo\n").with_search_regex("f");
    assert_eq!(
        ed.search_matches().matches(ed.doc().text()).len(),
        1,
        "pre-condition"
    );

    ed.handle_key(key('y'));
    ed.handle_key(key('p'));
    ed.sync_search_cache();

    assert_eq!(ed.doc().text().to_string(), "ffoo\n");
    assert_eq!(ed.search_matches().matches(ed.doc().text()).len(), 2);
}

/// Typing in Insert mode doesn't re-run the search over the buffer, and the
/// match count for the old text is not shown. Leaving Insert re-runs it once.
#[test]
fn typing_in_insert_defers_the_search_scan_until_insert_ends() {
    let mut ed = editor_from("-[h]>ello hello\n").with_search_regex("hello");
    let bid = ed.focused_buffer_id();
    let scans = ed.state.buffers.get(bid).search_scans;

    ed.handle_key(key('i'));
    for ch in "hello ".chars() {
        ed.handle_key(key(ch));
        ed.sync_search_cache();
    }

    assert_eq!(ed.state.buffers.get(bid).search_scans, scans);
    assert_eq!(ed.current_search_cursor().match_count, None);

    ed.handle_key(KeyEvent::new(KeyCode::Escape, Modifiers::NONE).into());
    ed.sync_search_cache();

    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(ed.state.buffers.get(bid).search_scans, scans + 1);
    assert_eq!(
        ed.current_search_cursor()
            .match_count
            .map(|(_, total)| total),
        Some(3)
    );
}

// ── Sift within (s) ────────────────────────────────────────────────────────

/// `s` opens over bare cursors, since `k` tests them, but a pattern that
/// narrows or splits them previews nothing and is refused on Enter.
#[test]
fn sift_within_opens_over_bare_cursors_and_refuses_to_narrow_them() {
    for input in ["a", "!/a"] {
        let mut ed = editor_from("-[a]>-[b]>-{a}>\n");
        ed.handle_key(key('s'));
        assert_eq!(ed.state.mode(), Mode::Sift, "{input}");
        keys(&mut ed, input);
        assert_eq!(state(&ed), "-[a]>-[b]>-{a}>\n", "{input}");
        ed.handle_key(key_enter());
        assert_eq!(ed.state.mode(), Mode::Normal, "{input}");
        assert_eq!(
            ed.state.status_msg.text(),
            Some("sift-within needs a selection wider than one character"),
            "{input}"
        );
        assert_eq!(state(&ed), "-[a]>-[b]>-{a}>\n", "{input}");
    }
}

/// `k/` keeps the selections holding a match, bare cursors included.
#[test]
fn sift_within_keep_flag_keeps_cursors_holding_a_match() {
    let mut ed = editor_from("-[a]>-[b]>-{a}>\n");
    ed.handle_key(key('s'));
    keys(&mut ed, "k/a");
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-[a]>b-{a}>\n");
}

/// `k!/` keeps the selections holding no match, dropping the others.
#[test]
fn sift_within_keep_invert_flags_drop_matching_selections() {
    let mut ed = editor_from("-[foo]> -{bar}> -[baz]>\n");
    ed.handle_key(key('s'));
    keys(&mut ed, "k!/a");
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-[foo]> bar baz\n");
}

/// `!/` splits each selection at its matches, previewing the pieces as the
/// pattern is typed; Esc brings the selection back whole.
#[test]
fn sift_within_invert_flag_splits_at_matches_with_a_preview() {
    let mut ed = editor_from("-[let foo = bar;]>\n");
    ed.handle_key(key('s'));
    keys(&mut ed, "!/foo");
    assert_eq!(state(&ed), "-{let }>foo-[ = bar;]>\n");
    ed.handle_key(key_esc());
    assert_eq!(state(&ed), "-[let foo = bar;]>\n");

    ed.handle_key(key('s'));
    keys(&mut ed, "!/foo");
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-{let }>foo-[ = bar;]>\n");
}

/// Each flag that would leave no selection reports why and keeps the
/// selections as they were.
#[test]
fn sift_within_flags_that_leave_nothing_report_it() {
    for (initial, input, message) in [
        ("-[foo]> -{bar}>\n", "k/z", "no match"),
        ("-[foo]> -{bar}>\n", "k!/o|a", "every selection matches"),
        ("-[ab]> -{cd}>\n", "!/.+", "every selection matches"),
    ] {
        let mut ed = editor_from(initial);
        ed.handle_key(key('s'));
        keys(&mut ed, input);
        ed.handle_key(key_enter());
        assert_eq!(ed.state.status_msg.text(), Some(message), "{input}");
        assert_eq!(state(&ed), initial, "{input}");
    }
}

/// The search prompt reads the sift flags and ignores them, so a pattern
/// built for either prompt searches the same at `/`.
#[test]
fn search_ignores_the_sift_flags() {
    let mut ed = editor_from("-[a]> foo\n");
    ed.handle_key(key('/'));
    keys(&mut ed, "k!/foo");
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "a -[foo]>\n");
}

/// `s` enters Sift mode, sets up minibuffer, and snapshots selections.
#[test]
fn sift_within_enters_sift_mode() {
    let mut ed = editor_from("-[hello world]>\n");
    ed.handle_key(key('s'));
    assert_eq!(ed.state.mode(), Mode::Sift);
    assert!(
        ed.state
            .input
            .find::<crate::editor::input_stack::SiftLayer>()
            .unwrap()
            .snap
            .selections()
            .is_some()
    );
    assert!(ed.state.minibuf().is_some());
    assert_eq!(ed.state.minibuf().unwrap().prompt, "⫽");
}

/// `s` + pattern + Enter confirms: selections become matches, mode returns to Normal.
#[test]
fn sift_within_confirm_replaces_selections() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());

    assert_eq!(ed.state.mode(), Mode::Normal);
    assert!(
        ed.state
            .input
            .find::<crate::editor::input_stack::SiftLayer>()
            .is_none(),
        "the Sift layer itself is gone once Normal mode takes over"
    );
    // Two "ab" matches within the original selection.
    assert_eq!(ed.current_view().len(), 2);
    assert_eq!(ed.current_view().primary().anchor().offset(), co(0));
    assert_eq!(ed.current_view().primary().head().offset(), co(1));
}

/// `s` + Esc restores original selections.
#[test]
fn sift_within_esc_restores() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    let original = state(&ed);
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    // Live preview should have changed selections.
    assert_ne!(state(&ed), original);
    ed.handle_key(key_esc());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(state(&ed), original);
}

/// `Ctrl-w` that deletes the whole pattern restores the original
/// selections, as Backspace does.
#[test]
fn sift_within_ctrl_w_emptying_the_pattern_restores() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    let original = state(&ed);
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    assert_ne!(state(&ed), original);
    ed.handle_key(key_ctrl('w'));
    assert_eq!(ed.state.mode(), Mode::Sift);
    assert_eq!(state(&ed), original);
}

/// `s` + Enter with empty pattern cancels (same as Esc).
#[test]
fn sift_within_empty_confirm_cancels() {
    let mut ed = editor_from("-[hello]>\n");
    let original = state(&ed);
    ed.handle_key(key('s'));
    ed.handle_key(key_enter());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(state(&ed), original);
}

/// `s` does not overwrite the search register: it is a selection op, not a search.
/// A prior search pattern must survive a sift-within so that n/N still works.
#[test]
fn sift_within_does_not_overwrite_search_register() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    // Simulate a prior search by writing directly to the search register (as
    // search confirm does).
    ed.state.registers.set_search_register("cd".to_string());
    // Sift within using a different pattern.
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());
    // The search register must still hold "cd", not "ab".
    assert_eq!(ed.state.registers.search_register(), Some("cd"));
}

/// `s` does not set the search regex: highlights would be misleading
/// because they appear outside the selection scope.
#[test]
fn sift_within_does_not_set_search_regex() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    assert!(ed.search_pattern().is_none());
}

/// `s` with no matches restores original selections on each keystroke.
#[test]
fn sift_within_no_matches_keeps_originals() {
    let mut ed = editor_from("-[hello]>\n");
    let original = state(&ed);
    ed.handle_key(key('s'));
    ed.handle_key(key('z'));
    // No match for "z" in "hello": should still show original selections.
    assert_eq!(state(&ed), original);
}

/// While the pattern does not parse, as with a trailing `\`, the preview
/// keeps what the last pattern selected, and Enter on the completed pattern
/// keeps it too.
#[test]
fn sift_within_invalid_pattern_keeps_the_last_preview() {
    let mut ed = editor_from("-[foo bar]>\n");
    ed.handle_key(key('s'));
    keys(&mut ed, "foo");
    assert_eq!(state(&ed), "-[foo]> bar\n");
    keys(&mut ed, "\\");
    assert_eq!(state(&ed), "-[foo]> bar\n");
    keys(&mut ed, "b");
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-[foo]> bar\n");
}

// ── sift-within with multiple cursors ───────────────────────────────────────

/// Two pre-existing selections each containing matches: `s` produces one
/// result selection per match, across all original selections.
///
/// "aa bb aa\n" with two selections: [aa ] and [aa] at start/end.
/// Splitting on "aa" yields two "aa" selections, one from each original.
#[test]
fn sift_within_multiple_selections_finds_matches_in_each() {
    // "aa bb aa\n"
    //  0123456789
    let mut ed = editor_from("-[aa bb aa]>\n");
    // Replace with two selections: "aa " (0..2) and "aa" (6..7).
    let two_sels = sels_at(ed.doc().text(), &[(0, 2), (6, 7)], 0);
    ed.set_current_selections(two_sels);

    ed.handle_key(key('s'));
    for ch in "aa".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    // One "aa" from each original selection → 2 selections total.
    assert_eq!(ed.current_view().len(), 2);
    // First match: chars 0..1 ("aa" in first selection).
    let sels: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(sels[0].start().offset(), co(0));
    assert_eq!(sels[0].last().offset(), co(1));
    // Second match: chars 6..7 ("aa" in second selection).
    assert_eq!(sels[1].start().offset(), co(6));
    assert_eq!(sels[1].last().offset(), co(7));
}

/// When one selection has matches and another does not, only the matching
/// selection produces results. The non-matching one is dropped.
#[test]
fn sift_within_drops_selections_with_no_match() {
    // "aa bb cc\n"
    //  01234567
    let mut ed = editor_from("-[aa bb cc]>\n");
    let two_sels = sels_at(ed.doc().text(), &[(0, 1), (6, 7)], 0);
    ed.set_current_selections(two_sels);

    ed.handle_key(key('s'));
    for ch in "aa".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    // Only one match (from the first selection).
    assert_eq!(ed.current_view().len(), 1);
    assert_eq!(ed.current_view().primary().start().offset(), co(0));
    assert_eq!(ed.current_view().primary().last().offset(), co(1));
}

/// When NO selection contains a match, the original selections are restored.
#[test]
fn sift_within_multiple_selections_no_match_restores_all() {
    let mut ed = editor_from("-[aa bb cc]>\n");
    let two_sels = sels_at(ed.doc().text(), &[(0, 1), (3, 4)], 0);
    ed.set_current_selections(two_sels.clone());

    let original = state(&ed);
    ed.handle_key(key('s'));
    ed.handle_key(key('z')); // no "z" in either selection
    // Live preview found no matches → originals already restored.
    assert_eq!(state(&ed), original);
    // Confirm with a non-empty pattern that has no matches. Live preview already
    // restored the originals, so confirm keeps them in place.
    ed.handle_key(key_enter());
    assert_eq!(
        ed.current_view().len(),
        2,
        "original two selections should be restored"
    );
}

/// Primary index after sift-within tracks to the first match within the
/// original primary selection, even when that selection is not first in order.
#[test]
fn sift_within_primary_tracks_original_primary() {
    // "aa bb aa\n": two selections, primary is the SECOND one (6..7).
    let mut ed = editor_from("-[aa bb aa]>\n");
    let two_sels = sels_at(ed.doc().text(), &[(0, 1), (6, 7)], 1);
    ed.set_current_selections(two_sels);

    ed.handle_key(key('s'));
    for ch in "aa".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert_eq!(ed.current_view().len(), 2);
    // Primary must be the match from the original primary selection (6..7).
    let primary = ed.current_view().primary();
    assert_eq!(
        primary.start().offset(),
        co(6),
        "primary should come from the original primary selection"
    );
}

/// Esc after live-preview with multiple selections restores all originals.
#[test]
fn sift_within_esc_restores_multiple_selections() {
    // Use wider original selections ("aa bb" and "aa") so the live-preview
    // of "aa" visibly shrinks them, confirming the snapshot is correct.
    // "aa bb aa\n"
    //  012345678
    let mut ed = editor_from("-[aa bb aa]>\n");
    let two_sels = sels_at(ed.doc().text(), &[(0, 4), (6, 7)], 0);
    ed.set_current_selections(two_sels);
    let original = state(&ed);

    ed.handle_key(key('s'));
    for ch in "aa".chars() {
        ed.handle_key(key(ch));
    }
    // Live preview shrinks "aa bb" → "aa", so state differs.
    assert_ne!(state(&ed), original);

    ed.handle_key(key_esc());
    assert_eq!(
        ed.current_view().len(),
        2,
        "both original selections restored"
    );
    assert_eq!(state(&ed), original);
}

// ── Search / sift-within independence ──────────────────────────────────────

/// After `/foo` + confirm, `s` + `bar` + confirm, pressing `n` must jump to the
/// next "foo", not "bar". This is the critical end-to-end independence test.
#[test]
fn search_n_after_sift_within_uses_original_search() {
    // "xx ab cd ab cd\n": cursor starts before all matches.
    let mut ed = editor_from("-[x]>x ab cd ab cd\n");

    // Search for "ab", confirm → lands on first "ab".
    ed.handle_key(key('/'));
    for ch in "ab".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "xx -[ab]> cd ab cd\n");

    // Select the whole line and split on "cd".
    ed.handle_key(key('%'));
    ed.handle_key(key('s'));
    for ch in "cd".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    // `n` must jump to an "ab", not a "cd".
    ed.handle_key(key('n'));
    let st = state(&ed);
    assert!(
        st.contains("-{ab}>") || st.contains("<{ab}-"),
        "expected primary on 'ab', got: {st}"
    );
}

/// After `/foo` + confirm, `s` + `bar` + Esc (cancel), pressing `n` must still
/// jump to the next "foo".
#[test]
fn search_n_after_cancelled_sift_within_uses_original_search() {
    let mut ed = editor_from("-[x]>x ab cd ab cd\n");

    // Search for "ab", confirm.
    ed.handle_key(key('/'));
    for ch in "ab".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "xx -[ab]> cd ab cd\n");

    // Select all, start sift-within with "cd", then cancel.
    ed.handle_key(key('%'));
    ed.handle_key(key('s'));
    for ch in "cd".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_esc());

    // `n` must still find "ab".
    ed.handle_key(key('n'));
    let st = state(&ed);
    assert!(
        st.contains("-[ab]>") || st.contains("<[ab]-"),
        "expected primary on 'ab', got: {st}"
    );
}

/// A prior search pattern must survive a sift-within confirm.
#[test]
fn search_regex_survives_sift_within_confirm() {
    let mut ed = editor_from("-[ab cd ab]>\n").with_search_regex("cd");
    assert!(ed.search_pattern().is_some());

    ed.handle_key(key('s'));
    for ch in "ab".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert!(
        ed.search_pattern().is_some(),
        "search pattern should survive sift-within confirm"
    );
}

/// A prior search pattern must survive a sift-within cancel.
#[test]
fn search_regex_survives_sift_within_cancel() {
    let mut ed = editor_from("-[ab cd ab]>\n").with_search_regex("cd");
    assert!(ed.search_pattern().is_some());

    ed.handle_key(key('s'));
    for ch in "ab".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_esc());

    assert!(
        ed.search_pattern().is_some(),
        "search pattern should survive sift-within cancel"
    );
}

/// `s` + confirm with no prior search: pressing `n` afterward should be a
/// no-op (no crash, no match, selection unchanged).
#[test]
fn search_n_after_sift_within_with_no_prior_search() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    assert!(ed.search_pattern().is_none());
    assert!(reg(&ed, 's').is_empty());

    ed.handle_key(key('s'));
    for ch in "ab".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    let before = state(&ed);
    ed.handle_key(key('n'));
    // With no search pattern, `n` is a no-op: selection unchanged.
    assert_eq!(state(&ed), before);
}

/// Sift shares the search prompt's flag grammar: `v` (verbatim) literalizes
/// the pattern, so `.` matches only a literal dot within the selection.
#[test]
fn sift_within_verbatim_flag_matches_literal_dot() {
    // "a.b axb\n" selected whole: non-verbatim "." would additionally match
    // the "x" in "axb".
    let mut ed = editor_from("-[a.b axb]>\n");
    ed.handle_key(key('s'));
    for ch in "v/a.b".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    assert_eq!(ed.current_view().len(), 1);
    let primary = ed.current_view().primary();
    assert_eq!(
        (primary.start().offset(), primary.last().offset()),
        (co(0), co(2))
    );
}

/// `m` (multi) parses at the sift prompt but is inert: sift already
/// operates on every selection, so it changes nothing.
#[test]
fn sift_within_multi_flag_is_inert() {
    // "aa bb aa\n": same setup as
    // `sift_within_multiple_selections_finds_matches_in_each`, but with the
    // (meaningless here) `m` flag prefixed onto the pattern.
    let mut ed = editor_from("-[aa bb aa]>\n");
    let two_sels = sels_at(ed.doc().text(), &[(0, 2), (6, 7)], 0);
    ed.set_current_selections(two_sels);

    ed.handle_key(key('s'));
    for ch in "m/aa".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());

    assert_eq!(ed.current_view().len(), 2);
    let sels: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(
        (sels[0].start().offset(), sels[0].last().offset()),
        (co(0), co(1))
    );
    assert_eq!(
        (sels[1].start().offset(), sels[1].last().offset()),
        (co(6), co(7))
    );
}

// ── n merges overlapping selections ──────────────────────────────────────────

/// When `n` moves the primary to a position already covered by a secondary
/// selection, the two must merge: no duplicate/overlapping selections.
#[test]
fn search_n_merges_with_overlapping_secondary() {
    // "ab cd ab\n": set up two selections already on the "ab" matches,
    // then confirm a search for "ab" and press `n` so the primary lands
    // on the second "ab", which is also the secondary.
    let mut ed = editor_from("-[ab cd ab]>\n");

    // Search for "ab", confirm → primary lands on first "ab".
    ed.handle_key(key('/'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());
    assert_eq!(state(&ed), "-[ab]> cd ab\n");

    // Add a secondary selection manually on the second "ab" (chars 6..7).
    let sels = sels_at(ed.doc().text(), &[(0, 1), (6, 7)], 0);
    ed.set_current_selections(sels);
    assert_eq!(ed.current_view().len(), 2);

    // `n` moves primary from first "ab" to second "ab", which already has a
    // secondary selection there → they must merge.
    ed.handle_key(key('n'));

    // After merge: one selection covering the second "ab".
    assert_eq!(
        ed.current_view().len(),
        1,
        "overlapping selections must merge"
    );
    assert_eq!(ed.current_view().primary().start().offset(), co(6));
    assert_eq!(ed.current_view().primary().last().offset(), co(7));
}

// ── Multi-selection (`m`) and verbatim (`v`) flags ─────────────────────────────

/// `/m/bar`: every selection independently moves to its own next "bar",
/// not just the primary.
///
/// "aaa bar bbb bar ccc bar\n" with collapsed selections on the first char of
/// each "aaa"/"bbb"/"ccc" run. Each has exactly one "bar" ahead of it before
/// the next run's cursor, so the three results are distinguishable.
#[test]
fn multi_flag_moves_every_selection_to_its_own_next_match() {
    let mut ed = editor_from("-[a]>aa bar bbb bar ccc bar\n");
    let sels = sels_at(ed.doc().text(), &[(0, 0), (8, 8), (16, 16)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "m/bar");

    assert_eq!(reg(&ed, 's'), vec!["m/bar"]);
    assert_eq!(ed.current_view().len(), 3);
    let sels: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(
        (sels[0].start().offset(), sels[0].last().offset()),
        (co(4), co(6))
    );
    assert_eq!(
        (sels[1].start().offset(), sels[1].last().offset()),
        (co(12), co(14))
    );
    assert_eq!(
        (sels[2].start().offset(), sels[2].last().offset()),
        (co(20), co(22))
    );
}

/// Without `m`, a search (and a follow-up `n`) moves only the primary
/// selection. Secondaries keep their exact prior anchor and head.
#[test]
fn no_flags_search_and_n_move_only_primary() {
    let mut ed = editor_from("-[a]>aa bar bbb bar ccc bar\n");
    let sels = sels_at(ed.doc().text(), &[(0, 0), (8, 8), (16, 16)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "bar");

    assert_eq!(ed.current_view().len(), 3);
    let sorted: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(
        (sorted[0].start().offset(), sorted[0].last().offset()),
        (co(4), co(6)),
        "primary moved to first \"bar\""
    );
    assert_eq!(sorted[1].start().offset(), co(8), "secondary untouched");
    assert_eq!(sorted[2].start().offset(), co(16), "secondary untouched");

    // A follow-up `n` (no `m` flag stored) still moves only the primary;
    // read it back via `.primary()`, since moving past a secondary's
    // position changes document-order (`iter`) placement.
    ed.handle_key(key('n'));
    assert_eq!(ed.current_view().len(), 3);
    let primary = ed.current_view().primary();
    assert_eq!(
        (primary.start().offset(), primary.last().offset()),
        (co(12), co(14)),
        "n moved primary to second \"bar\""
    );
    let starts: Vec<_> = ed
        .current_view()
        .iter()
        .map(|s| s.start().offset())
        .collect();
    assert_eq!(
        starts,
        vec![co(8), co(12), co(16)],
        "the two untouched secondaries (8, 16) are unchanged; only the primary moved"
    );
}

/// `n` after a multi search keeps moving every selection: the `m` flag is
/// stored with the pattern and inherited by repeat, not a one-shot effect.
#[test]
fn multi_flag_persists_across_n() {
    let mut ed = editor_from("-[a]>aa bar bbb bar ccc bar\n");
    let sels = sels_at(ed.doc().text(), &[(0, 0), (8, 8), (16, 16)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "m/bar");
    // All three now sit on the three "bar" occurrences.
    assert_eq!(ed.current_view().len(), 3);

    ed.handle_key(key('n'));
    // Each selection independently steps to the buffer's next "bar",
    // wrapping where needed: the cyclic permutation of the same three
    // matches, still three distinct selections.
    assert_eq!(ed.current_view().len(), 3);
    let sorted: Vec<_> = ed.current_view().iter().collect();
    let ranges: Vec<_> = sorted
        .iter()
        .map(|s| (s.start().offset(), s.last().offset()))
        .collect();
    assert_eq!(
        ranges,
        vec![(co(4), co(6)), (co(12), co(14)), (co(20), co(22))]
    );
}

/// `N` after a multi search moves every selection backward independently;
/// direction is not a one-shot property of the confirm keystroke either.
#[test]
fn multi_flag_backward_capital_n() {
    // "bar aaa bar bbb bar\n": three "bar" matches at (0,2), (8,10), (16,18).
    let mut ed = editor_from("-[b]>ar aaa bar bbb bar\n");
    let sels = sels_at(ed.doc().text(), &[(6, 6), (14, 14)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "m/bar");
    // Forward multi search: co(6) -> (8,10), co(14) -> (16,18).
    let sorted: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(
        (sorted[0].start().offset(), sorted[0].last().offset()),
        (co(8), co(10))
    );
    assert_eq!(
        (sorted[1].start().offset(), sorted[1].last().offset()),
        (co(16), co(18))
    );

    ed.handle_key(key('N'));
    // Each selection independently steps backward to the previous "bar":
    // (8,10) -> (0,2), (16,18) -> (8,10).
    let sorted: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(sorted.len(), 2);
    assert_eq!(
        (sorted[0].start().offset(), sorted[0].last().offset()),
        (co(0), co(2))
    );
    assert_eq!(
        (sorted[1].start().offset(), sorted[1].last().offset()),
        (co(8), co(10))
    );
}

/// A count prefix on `n` (e.g. `2n`) chains that many hops per selection
/// under the multi flag too, not just for the primary.
#[test]
fn multi_flag_count_prefix_on_n() {
    // "x bar y bar z bar w bar\n": four "bar" matches: (2,4),(8,10),(14,16),(20,22).
    let mut ed = editor_from("-[x]> bar y bar z bar w bar\n");
    let sels = sels_at(ed.doc().text(), &[(0, 0), (6, 6)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "m/bar");
    // Confirm (count 1): co(0) -> (2,4), co(6) -> (8,10).
    let sorted: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(
        (sorted[0].start().offset(), sorted[0].last().offset()),
        (co(2), co(4))
    );
    assert_eq!(
        (sorted[1].start().offset(), sorted[1].last().offset()),
        (co(8), co(10))
    );

    ed.handle_key(key('2'));
    ed.handle_key(key('n'));
    // Each selection independently hops two matches forward:
    // (2,4) -> (8,10) -> (14,16); (8,10) -> (14,16) -> (20,22).
    let sorted: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(sorted.len(), 2);
    assert_eq!(
        (sorted[0].start().offset(), sorted[0].last().offset()),
        (co(14), co(16))
    );
    assert_eq!(
        (sorted[1].start().offset(), sorted[1].last().offset()),
        (co(20), co(22))
    );
}

/// When no selection has a match anywhere in the buffer under a multi
/// search, `n` reports the same "no match" transient the single-selection
/// path does, and leaves every selection untouched.
#[test]
fn multi_flag_no_selection_matches_reports_transient() {
    let mut ed = editor_from("-[a]>aa bbb\n");
    let sels = sels_at(ed.doc().text(), &[(0, 0), (4, 4)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "m/zzz");
    let before = state(&ed);

    ed.handle_key(key('n'));
    assert_eq!(ed.state.status_msg.text(), Some("no match"));
    assert_eq!(state(&ed), before, "selections must be left untouched");
}

/// A pattern typed with a leading `/` (e.g. a path) is not read as an empty
/// flag run: the flag run must be non-empty, so `/usr` is the literal
/// pattern "/usr", not flags "" + pattern "usr".
#[test]
fn leading_slash_is_part_of_the_pattern() {
    let mut ed = editor_from("-[x]> /usr y\n");
    ed.handle_key(key('/'));
    for ch in "/usr".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(state(&ed), "x -[/usr]> y\n");
    ed.handle_key(key_enter());
    assert_eq!(reg(&ed, 's'), vec!["/usr"]);
}

/// A pattern that reads as flags (a flag letter run followed by `/`) has no
/// literal spelling of its own. `v/` reaches it instead: `v/m/s` matches
/// the literal text "m/s", the same text a bare `m/s` would instead read as
/// the multi flag plus pattern "s".
#[test]
fn verbatim_flag_reaches_a_pattern_that_looks_like_flags() {
    let mut ed = editor_from("-[x]> m/s y\n");
    ed.handle_key(key('/'));
    for ch in "v/m/s".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(state(&ed), "x -[m/s]> y\n");
    ed.handle_key(key_enter());
    assert_eq!(reg(&ed, 's'), vec!["v/m/s"]);
}

/// `mv` combines multi and verbatim: `.` must match only a literal dot (not
/// any character), and every selection moves independently. Selections that
/// converge on the same literal match merge into one.
///
/// "axrs a.rs\n": without `verbatim`, the pattern `.rs` would match "xrs" as
/// a wildcard-`.` hit at (1,3); `verbatim` forces both selections past it to
/// the literal ".rs" at (6,8), where they converge.
#[test]
fn multi_verbatim_flags_combine_and_converging_selections_merge() {
    let mut ed = editor_from("-[a]>xrs a.rs\n");
    let sels = sels_at(ed.doc().text(), &[(0, 0), (5, 5)], 0);
    ed.set_current_selections(sels);

    search_forward(&mut ed, "mv/.rs");

    assert_eq!(
        ed.current_view().len(),
        1,
        "both selections converge on the one literal \".rs\" match"
    );
    let primary = ed.current_view().primary();
    assert_eq!(
        (primary.start().offset(), primary.last().offset()),
        (co(6), co(8))
    );
}

/// Multi + Extend: each selection extends from its own anchor, not a shared one.
#[test]
fn multi_extend_extends_each_selection_from_its_own_anchor() {
    // "aa foo bb foo\n"
    let mut ed = editor_from("-[a]>a foo bb foo\n");
    let sels = sels_at(ed.doc().text(), &[(0, 1), (7, 8)], 0);
    ed.set_current_selections(sels);
    ed.state.input.set_extend(true);

    search_forward(&mut ed, "m/foo");

    assert_eq!(ed.current_view().len(), 2);
    let sorted: Vec<_> = ed.current_view().iter().collect();
    assert_eq!(
        sorted[0].anchor().offset(),
        co(0),
        "first selection keeps its own anchor"
    );
    assert_eq!(sorted[0].head().offset(), co(5));
    assert_eq!(
        sorted[1].anchor().offset(),
        co(7),
        "second selection keeps its own, different anchor"
    );
    assert_eq!(sorted[1].head().offset(), co(12));
}

// ── Search history ────────────────────────────────────────────────────────────

/// Helper: submit a forward search through the minibuffer.
fn search_forward(ed: &mut Editor, pattern: &str) {
    ed.handle_key(key('/'));
    for ch in pattern.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
}

/// Helper: submit a backward search.
fn search_backward(ed: &mut Editor, pattern: &str) {
    ed.handle_key(key('?'));
    for ch in pattern.chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
}

#[test]
fn search_up_recalls_previous_forward_pattern() {
    let mut ed = editor_from("-[h]>ello world\n");
    search_forward(&mut ed, "foo");
    // Open forward search and press Up.
    ed.handle_key(key('/'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "foo");
    ed.handle_key(key_esc());
}

#[test]
fn search_history_is_separate_from_command_history() {
    // Submit a command, then open search. Command history must not bleed in.
    let mut ed = editor_from("-[h]>ello world\n");
    ed.handle_key(key(':'));
    for ch in "messages".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
    // Open forward search and press Up: history should be empty.
    ed.handle_key(key('/'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "");
    ed.handle_key(key_esc());
}

#[test]
fn forward_and_backward_search_histories_are_separate() {
    let mut ed = editor_from("-[h]>ello world\n");
    search_forward(&mut ed, "alpha");
    search_backward(&mut ed, "beta");
    // Forward ring only has "alpha".
    ed.handle_key(key('/'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "alpha");
    ed.handle_key(key_esc());
    // Backward ring only has "beta".
    ed.handle_key(key('?'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "beta");
    ed.handle_key(key_esc());
}

#[test]
fn search_recall_updates_live_preview() {
    // Buffer has two words; submit a search for the first, then recall it.
    let mut ed = editor_from("-[h]>ello world\n");
    search_forward(&mut ed, "hello");
    // Cursor should now be on "hello". Move to start so we can observe the jump.
    assert_eq!(state(&ed), "-[hello]> world\n");
    // Open search, type a one-char prefix of the stored pattern. Live search
    // matches on the partial pattern, then Up recalls the full stored entry
    // (it starts with "h") and re-runs the live preview off the recall.
    ed.handle_key(key('/'));
    ed.handle_key(key('h'));
    // Live search: partial match highlights just "h".
    assert_eq!(state(&ed), "-[h]>ello world\n");
    // Up recalls "hello" and updates live search to the full match.
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "hello");
    assert_eq!(state(&ed), "-[hello]> world\n");
    ed.handle_key(key_esc());
}

#[test]
fn search_down_walks_forward_and_restores_scratch() {
    let mut ed = editor_from("-[h]>ello world\n");
    // Both entries share the "al" prefix the user types below.
    search_forward(&mut ed, "alphabet");
    search_forward(&mut ed, "alpine");

    ed.handle_key(key('/'));
    // Type a prefix matching both entries as scratch before navigating.
    for ch in "al".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "al");

    // Up walks back: "alpine", then "alphabet".
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "alpine");
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "alphabet");

    // Down walks forward: "alpine".
    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "alpine");

    // Down past newest restores original scratch text.
    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "al");

    // Another Down when not navigating is a no-op.
    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "al");

    ed.handle_key(key_esc());
}

#[test]
fn search_edit_after_recall_demotes_to_scratch() {
    let mut ed = editor_from("-[h]>ello world\n");
    // Oldest first: only "helloxyz" prefix-matches the "hellox" text the
    // user will type onto the recalled "hello" below.
    search_forward(&mut ed, "helloxyz");
    search_forward(&mut ed, "hellfire");
    search_forward(&mut ed, "hello");

    // Open search, recall "hello" via Up (empty prefix matches newest).
    ed.handle_key(key('/'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "hello");

    // Edit the recalled entry: demotes nav state so the next Up re-stashes
    // the current (now-edited) text as fresh scratch.
    ed.handle_key(key('x')); // input is now "hellox"
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "hellox");

    // Up: stashes "hellox" as scratch, recalls the only match: "helloxyz".
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "helloxyz");

    // Down past newest match: restores "hellox" (the edited scratch).
    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "hellox");

    ed.handle_key(key_esc());
}

#[test]
fn sift_confirm_records_the_pattern_in_its_own_ring() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    ed.handle_key(key_enter());
    assert_eq!(history(&ed, HistoryKind::Sift), vec!["ab"]);
    assert!(history(&ed, HistoryKind::SearchForward).is_empty());
    assert!(history(&ed, HistoryKind::SearchBackward).is_empty());
}

/// Up previews the recalled pattern; Down back to an empty line restores the
/// selections the prompt opened over.
#[test]
fn sift_up_recalls_the_previous_pattern_and_previews_it() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    let original = state(&ed);
    ed.state
        .history
        .get_mut(HistoryKind::Sift)
        .push("ab".to_owned());

    ed.handle_key(key('s'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "ab");
    assert_eq!(state(&ed), "-{ab}> cd -[ab]>\n");

    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "");
    assert_eq!(state(&ed), original);
}

/// Up with nothing to recall leaves the pattern as typed, so the preview is
/// not recomputed.
#[test]
fn sift_up_with_nothing_to_recall_keeps_the_preview() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    ed.handle_key(key('s'));
    ed.handle_key(key('a'));
    ed.handle_key(key('b'));
    let scans = ed.state.sift_scans;
    ed.handle_key(key_up());
    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "ab");
    assert_eq!(ed.state.sift_scans, scans);
    ed.handle_key(key_esc());
}

#[test]
fn sift_edit_after_recall_demotes_to_scratch() {
    let mut ed = editor_from("-[ab cd ab]>\n");
    for pattern in ["abc", "ax", "a"] {
        ed.state
            .history
            .get_mut(HistoryKind::Sift)
            .push(pattern.to_owned());
    }

    ed.handle_key(key('s'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "a");

    // "ab" becomes the prefix of a fresh walk, which only "abc" matches.
    ed.handle_key(key('b'));
    ed.handle_key(key_up());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "abc");

    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "ab");
    ed.handle_key(key_esc());
}

/// Backspace on an empty search input (second Backspace in the sequence
/// `/f` → Backspace → Backspace) must dismiss and return to Normal.
///
/// Mirrors command mode: a Backspace that empties the line stays open; one
/// on an empty line cancels.
#[test]
fn search_backspace_on_empty_dismisses() {
    let mut ed = editor_from("-[h]>ello world\n");

    // /f → Backspace: the input is empty, but Search stays open.
    ed.handle_key(key('/'));
    ed.handle_key(key('f'));
    ed.handle_key(key_backspace());
    assert_eq!(
        ed.state.mode(),
        Mode::Search,
        "first Backspace must keep Search open"
    );
    assert!(ed.state.minibuf().is_some());
    assert_eq!(state(&ed), "-[h]>ello world\n"); // snapshot restored

    // Second Backspace: BackspaceOnEmpty, dismiss.
    ed.handle_key(key_backspace());
    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "second Backspace must dismiss"
    );
    assert!(ed.state.minibuf().is_none());
    assert_eq!(state(&ed), "-[h]>ello world\n");
}

/// Backspace when the search input was empty from the start must dismiss
/// immediately.
#[test]
fn search_backspace_on_empty_from_start_dismisses() {
    let mut ed = editor_from("-[h]>ello world\n");

    ed.handle_key(key('/'));
    ed.handle_key(key_backspace()); // BackspaceOnEmpty right away
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert!(ed.state.minibuf().is_none());
    assert_eq!(state(&ed), "-[h]>ello world\n");
}

/// `Ctrl-w` that deletes the whole pattern restores the selection and
/// clears the search, as Backspace does, and keeps Search open.
#[test]
fn search_ctrl_w_emptying_the_pattern_restores_and_clears() {
    let mut ed = editor_from("-[h]>ello world\n");
    ed.handle_key(key('/'));
    for ch in "world".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(state(&ed), "hello -[world]>\n");

    ed.handle_key(key_ctrl('w'));
    assert_eq!(ed.state.mode(), Mode::Search);
    assert_eq!(state(&ed), "-[h]>ello world\n");
    assert!(ed.search_pattern().is_none());
}

/// Deleting a flagged pattern down to its flags (`m/`) restores the
/// selection and clears the search, as deleting an unflagged one does.
#[test]
fn search_deleting_the_pattern_after_a_flag_restores_and_clears() {
    let mut ed = editor_from("-[h]>ello world\n");
    ed.handle_key(key('/'));
    for ch in "m/world".chars() {
        ed.handle_key(key(ch));
    }
    assert_eq!(state(&ed), "hello -[world]>\n");

    ed.handle_key(key_ctrl('w'));
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "m/");
    assert_eq!(ed.state.mode(), Mode::Search);
    assert_eq!(state(&ed), "-[h]>ello world\n");
    assert!(ed.search_pattern().is_none());
}

/// Down past the newest history match back to an empty line restores the
/// selection and clears the search the recalled pattern previewed.
#[test]
fn search_history_down_to_an_empty_line_restores_and_clears() {
    let mut ed = editor_from("-[h]>ello world\n");
    ed.state
        .history
        .get_mut(HistoryKind::SearchForward)
        .push("world".to_owned());

    ed.handle_key(key('/'));
    ed.handle_key(key_up());
    assert_eq!(state(&ed), "hello -[world]>\n");

    ed.handle_key(key_down());
    assert_eq!(ed.state.minibuf().unwrap().line().text(), "");
    assert_eq!(state(&ed), "-[h]>ello world\n");
    assert!(ed.search_pattern().is_none());
}
