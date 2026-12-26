use super::*;
use pretty_assertions::assert_eq;

// ── Keyboard macros ───────────────────────────────────────────────────────────

/// `QQ` starts recording into register `q`, second `Q` stops.
/// Keys typed during recording are stored as their key-stream text.
#[test]
fn macro_qq_records_into_register_q() {
    let mut ed = editor_from("-[a]>bcd\n");
    // First `Q` sets the pending state; recording hasn't started yet.
    ed.handle_key(key('Q'));
    assert!(
        ed.state.macros.recording_register().is_none(),
        "recording not started until register name given"
    );
    assert!(reading_char(&ed), "pending should be set after Q");

    // Second `Q` is consumed as the register name; recording starts now.
    ed.handle_key(key('Q'));
    assert!(
        ed.state.macros.recording_register().is_some(),
        "recording should start after Q<reg>"
    );
    assert_eq!(ed.state.macros.recording_register().unwrap(), 'q');

    // Record a motion: j (move down)
    ed.handle_key(key('j'));

    // Stop recording: Q
    ed.handle_key(key('Q'));
    assert!(
        ed.state.macros.recording_register().is_none(),
        "recording should stop after stop-Q"
    );

    // Not the register-name Q or the stop Q.
    assert_eq!(reg(&ed, 'q'), ["j"]);
}

/// A recording is one inline piece of key-stream text, named keys in
/// brackets.
#[test]
fn a_recording_is_one_piece_of_key_text() {
    let mut ed = editor_from("-[a]>bcd\n");
    for k in [
        key('Q'),
        key('Q'),
        key('i'),
        key('a'),
        key('b'),
        key_esc(),
        key('Q'),
    ] {
        ed.handle_key(k);
    }
    assert_eq!(reg(&ed, 'q'), ["iab<esc>"]);
}

/// `Q0` records into register `0`.
#[test]
fn macro_q_digit_records_into_named_register() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.handle_key(key('Q'));
    ed.handle_key(key('0'));
    assert!(ed.state.macros.recording_register().is_some());
    assert_eq!(ed.state.macros.recording_register().unwrap(), '0');
    ed.handle_key(key('j'));
    ed.handle_key(key('Q'));
    assert!(ed.state.macros.recording_register().is_none());
    assert_eq!(reg(&ed, '0'), ["j"]);
}

/// `Q Esc` cancels: no recording starts.
#[test]
fn macro_q_esc_cancels() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.handle_key(key('Q'));
    assert!(reading_char(&ed), "pending should be set after Q");
    ed.handle_key(key_esc());
    assert!(!reading_char(&ed), "pending should be cleared after Esc");
    assert!(
        ed.state.macros.recording_register().is_none(),
        "no recording should have started"
    );
}

/// `q Esc` cancels: no replay is queued.
#[test]
fn macro_big_q_esc_cancels() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.handle_key(key('q'));
    assert!(reading_char(&ed));
    ed.handle_key(key_esc());
    assert!(!reading_char(&ed));
    assert!(!ed.state.macros.has_queued_keys());
}

/// `qq` replays from the default register `q`. The cursor should move down one line.
#[test]
fn macro_big_q_replays_from_register() {
    // 3 lines: cursor starts on first line
    let mut ed = editor_from("-[a]>\nb\nc\n");

    // Record `j` into register `q`
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('j'));
    ed.handle_key(key('Q'));

    let before = ed.current_view().primary().head().offset();

    // `qq` replays from the default register, no extra key needed.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));

    ed.drain_replay_queue();

    let after = ed.current_view().primary().head().offset();
    assert!(after > before, "cursor should have moved down after replay");
}

/// `q` followed by a non-register key cancels replay; key is swallowed.
#[test]
fn macro_big_q_non_register_key_cancels() {
    let mut ed = editor_from("-[a]>\nb\nc\n");

    // Record `j` into register `q` so there's something to (not) replay.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('j'));
    ed.handle_key(key('Q'));

    let before = ed.current_view().primary().head().offset();

    // `q` then `Q` (uppercase, not a valid register): cancelled, cursor stays put.
    ed.handle_key(key('q'));
    ed.handle_key(key('Q'));

    ed.drain_replay_queue();

    let after = ed.current_view().primary().head().offset();
    assert_eq!(before, after, "cancelled replay should not move cursor");
}

/// Replay of an empty/nonexistent register is a no-op.
#[test]
fn macro_replay_empty_register_is_noop() {
    let mut ed = editor_from("-[a]>bcd\n");
    let before = state(&ed);

    // `q` must start the register-name read, proving the dispatch path ran.
    ed.handle_key(key('q'));
    assert!(reading_char(&ed), "q should start the register-name read");

    // Register 'z' has never been written: the read ends but
    // no keys are queued and state is unchanged.
    ed.handle_key(key('z'));
    assert!(!reading_char(&ed), "the register key should end the read");
    assert!(
        !ed.state.macros.has_queued_keys(),
        "no keys queued for unset register"
    );
    assert_eq!(state(&ed), before, "state unchanged");
}

/// `Q` during replay does not start recording (nested recording suppressed).
#[test]
fn macro_no_nested_recording_during_replay() {
    // Record a macro that would press `Q Q` (try to start recording).
    // During replay, the `Q` intercept should be suppressed.
    let mut ed = editor_from("-[a]>bcd\n");

    // Recording can't make `Q Q j` (Q would stop recording), so the
    // register is written directly.
    ed.state.registers.write_text('q', ps(&["QQj"]));

    // Trigger replay: qq
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));

    ed.drain_replay_queue();

    // Recording should NOT have started: the Q intercept is suppressed during replay
    assert!(
        ed.state.macros.recording_register().is_none(),
        "nested recording must be suppressed"
    );
    assert!(
        !reading_char(&ed),
        "no register-name read may be left after replay"
    );
}

/// A macro whose last key is `Q` must not start a register-name read after replay.
///
/// The suppression must key off the replay mark, not an empty queue:
/// the queue is empty at the exact moment the last key is processed, which would
/// let a trailing `Q` slip through and start a register-name read.
#[test]
fn macro_trailing_q_does_not_arm_pending() {
    let mut ed = editor_from("-[a]>\nb\nc\n");

    // Seed a macro ending with Q (can't be recorded normally).
    ed.state.registers.write_text('q', ps(&["jQ"]));

    // Replay: qq
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));

    ed.drain_replay_queue();

    assert!(
        ed.state.macros.recording_register().is_none(),
        "recording must not have started"
    );
    assert!(
        !reading_char(&ed),
        "a trailing Q must not start a register-name read"
    );
}

/// Status bar shows `[recording @q]` during recording and nothing when idle.
///
/// Tests that `StatusElement::MacroRecording` is in the default config and that
/// the actual `render_element` path (in `statusline.rs`) produces the right text.
/// This test lives here for access to `editor_from`; the rendering assertion
/// is in `statusline.rs::tests::macro_recording_element_renders`.
#[test]
fn macro_status_indicator() {
    use crate::statusline::StatusElement;

    let ed = editor_from("-[a]>bcd\n");
    let config = ed.state.settings.statusline();
    assert!(
        config.right.contains(&StatusElement::MacroRecording),
        "MacroRecording should be in the default right section"
    );
}

/// Recording works across mode transitions: insert-mode keys are captured.
#[test]
fn macro_records_insert_mode_keys() {
    let mut ed = editor_from("-[a]>bcd\n");

    // Start recording
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));

    // Enter insert mode, type 'x', exit
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    // Stop recording
    ed.handle_key(key('Q'));

    assert_eq!(reg(&ed, 'q'), ["ix<esc>"]);
}

// ── New edge-case tests ───────────────────────────────────────────────────────

/// `3qq` replays the macro 3 times. With a `j` macro and enough lines, the
/// cursor should end up exactly 3 lines below its position at replay start.
#[test]
fn macro_replay_with_count() {
    // 5 lines so we can move down 3 from line 0 without hitting the buffer end.
    let mut ed = editor_from("-[a]>\nb\nc\nd\ne\n");

    // Record `j` into register 'q'. The cursor moves to line 1 during recording.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('j'));
    ed.handle_key(key('Q'));

    // Go back to line 0 (gg = goto-first-line) so replay has room to move 3 lines.
    ed.handle_key(key('g'));
    ed.handle_key(key('g'));

    let start = ed.current_view().primary().head().offset();
    let start_line = ed.doc().text().char_to_line(start);
    assert_eq!(
        start_line,
        hume_rope::line::ContentLine::new(0),
        "cursor should be on line 0 before replay"
    );

    // `3qq`: count 3, replay from register 'q'.
    ed.handle_key(key('3'));
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    let end_line = ed
        .doc()
        .text()
        .char_to_line(ed.current_view().primary().head().offset());
    assert_eq!(
        end_line,
        hume_rope::line::ContentLine::new(3),
        "expected cursor on line 3, got line {}",
        end_line.index()
    );
}

/// Text a script writes replays as the keys it spells, `count` times over.
#[test]
fn a_register_a_script_wrote_replays_as_keys() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcd\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(write-register! "q" (list "ix<esc>"))"#,
    );

    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(ed.doc().text().to_string(), "xabcd\n");

    ed.feed_key(key('3'));
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(ed.doc().text().to_string(), "xxxxabcd\n");
}

/// Text that does not parse as keys is reported, naming the register, and
/// nothing of it runs.
#[test]
fn a_register_whose_text_does_not_parse_replays_nothing() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.state.registers.write_text('3', ps(&["i<bogus>"]));
    let before = state(&ed);

    ed.handle_key(key('q'));
    ed.handle_key(key('3'));

    assert!(!ed.state.macros.has_queued_keys());
    assert_eq!(state(&ed), before);
    let reported = "cannot replay register '3': unrecognised key name 'bogus'";
    assert!(has_error(&ed, reported), "{:?}", error_log(&ed));
    assert_eq!(status(&ed), reported);
}

/// A register of several pieces replays them joined, as a paste into one
/// cursor joins them.
#[test]
fn a_register_of_several_pieces_replays_them_joined() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.state.registers.write_text('3', ps(&["ia", "b<esc>"]));
    ed.feed_key(key('q'));
    ed.feed_key(key('3'));
    assert_eq!(ed.doc().text().to_string(), "ababcd\n");
}

/// A whole line's line break replays as Enter.
#[test]
fn a_whole_line_replays_its_line_break_as_enter() {
    let mut recorded = editor_from("-[a]>bc\n");
    recorded.state.registers.write_text('3', ps(&["ifoo\n"]));
    recorded.feed_key(key('q'));
    recorded.feed_key(key('3'));

    let mut direct = editor_from("-[a]>bc\n");
    for k in [key('i'), key('f'), key('o'), key('o'), key_enter()] {
        direct.feed_key(k);
    }

    assert_eq!(state(&recorded), state(&direct));
    assert_eq!(recorded.doc().text().to_string(), "foo\nabc\n");
}

/// Record `f` + `x` (find-char). Both keys must be captured in the macro.
/// Replay must move the cursor to the next `x` on the line.
#[test]
fn macro_with_find_char() {
    // Two `x` chars so we can move from the first to the second.
    let mut ed = editor_from("-[a]>bxcxd\n");

    // Record `f` then `x` into register 'q'.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('f'));
    ed.handle_key(key('x'));
    ed.handle_key(key('Q'));

    assert_eq!(reg(&ed, 'q'), ["fx"]);

    // After recording, cursor is on first 'x'. Move to 'c' so replay can find next 'x'.
    ed.handle_key(key('l')); // step right to 'c'

    let before_pos = ed.current_view().primary().head().offset();
    let before_char = ed.doc().text().char_at(before_pos);

    // Replay: `f x` from 'c' should land on the second 'x'.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    let after_pos = ed.current_view().primary().head().offset();
    assert!(after_pos > before_pos, "cursor should have moved right");
    assert_eq!(
        ed.doc().text().char_at(after_pos),
        Some('x'),
        "cursor should be on 'x' after replay"
    );
    let _ = before_char;
}

/// Record `i x Esc` (insert 'x' then exit insert mode) into a register.
/// Replay on a different cursor position should insert 'x' there.
#[test]
fn macro_insert_mode_round_trip() {
    let mut ed = editor_from("ab-[c]>d\n");

    // Record: insert 'x' before the current cursor, then Esc.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    ed.handle_key(key('Q'));

    // Move to 'd' (one position right) so replay applies at a different spot.
    ed.handle_key(key('l'));
    let before = state(&ed);

    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    let after = state(&ed);
    assert_ne!(after, before, "replay should have modified the buffer");
    assert!(
        ed.doc().text().to_string().matches('x').count() == 2,
        "there should be two 'x' chars: one from recording, one from replay"
    );
}

/// A macro that makes no change leaves the change `.` repeats as it was.
#[test]
fn macro_replay_preserves_dot_repeat() {
    let mut ed = editor_from("-[a]>bc\nxyz\n");

    // Perform a `d` (delete) to establish the recorded change "delete".
    ed.handle_key(key('d'));
    let action_after_delete = ed.state.last_action().map(|a| a.command.as_ref());
    assert_eq!(
        action_after_delete,
        Some("delete"),
        "the recorded change should be 'delete'"
    );

    // Record a `j` motion macro (not repeatable, should not overwrite the recorded change).
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('j'));
    ed.handle_key(key('Q'));

    // Replay the macro.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    // The macro only moved, so the recorded change is still "delete".
    let action_after_replay = ed.state.last_action().map(|a| a.command.as_ref());
    assert_eq!(
        action_after_replay,
        Some("delete"),
        "dot-repeat must survive macro replay; got {:?}",
        action_after_replay
    );
}

/// `.` inside a macro repeats the change made before the macro ran.
#[test]
fn dot_inside_a_macro_repeats_the_change_made_before_it() {
    let mut ed = editor_from("-[a]>b\ncd\n");
    ed.feed_key(key('d'));
    assert_eq!(ed.doc().text().to_string(), "b\ncd\n");

    ed.state.registers.write_text('q', ps(&["j."]));
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(ed.doc().text().to_string(), "b\nd\n");
}

/// `.` after a macro repeats the last change the macro made.
#[test]
fn dot_after_a_macro_repeats_the_macros_last_change() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.state.registers.write_text('q', ps(&["d"]));
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));
    assert_eq!(ed.doc().text().to_string(), "bcd\n");

    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "cd\n");
}

/// Pressing `q` while recording should be silently captured as a recorded key.
/// It must not start a register-name read or trigger replay.
#[test]
fn macro_q_during_recording_is_captured() {
    let mut ed = editor_from("-[a]>bcd\n");

    // Start recording into 'q'.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));

    // Press `q` (replay trigger) while recording.
    ed.handle_key(key('q'));

    // Must not have changed pending or replay state.
    assert!(
        !reading_char(&ed),
        "q during recording must not start a register-name read"
    );
    assert!(
        !ed.state.macros.has_queued_keys(),
        "q during recording must not enqueue replay"
    );

    // Stop recording.
    ed.handle_key(key('Q'));

    // The `q` must have been captured as a recorded key.
    assert_eq!(reg(&ed, 'q'), ["q"]);
}

/// A macro containing `qq` (self-replay) must not actually replay during replay:
/// the replay guard must suppress the nested `q` intercept.
#[test]
fn macro_recursive_replay_suppressed() {
    let mut ed = editor_from("-[a]>\nb\nc\n");

    // Seed a macro `qq` (self-replay) into 'q' manually.
    ed.state.registers.write_text('q', ps(&["qq"]));

    // Replay: qq. The macro contains `qq` which should be suppressed.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    // Neither recording nor pending should be armed.
    assert!(
        ed.state.macros.recording_register().is_none(),
        "nested recording must not start"
    );
    assert!(
        !reading_char(&ed),
        "no register-name read may be left after replay"
    );
    assert!(
        !ed.state.macros.has_queued_keys(),
        "replay queue must be empty after drain"
    );
}

/// `QQ Q`: a recording of no keys empties the register, and replaying it
/// does nothing.
#[test]
fn macro_empty_recording() {
    let mut ed = editor_from("-[a]>bcd\n");
    ed.state.registers.write_text('q', ps(&["x"]));
    let before = state(&ed);

    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    assert!(ed.state.registers.read('q').is_none());

    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();
    assert_eq!(
        state(&ed),
        before,
        "replay of empty macro must not change state"
    );

    let tmp = tempfile::tempdir().unwrap();
    let empty = run_probe(
        &mut ed,
        bare_host(&hume_platform::dirs::Dirs::none()),
        tmp.path(),
        r#"(eq? (read-register "q") #f)"#,
    );
    assert!(empty, "a recording of no keys reads as #f");
}

/// `Esc` while recording should be captured as a key (stopping insert/extend),
/// not stop the recording session itself. Recording continues after Esc.
#[test]
fn macro_esc_during_recording_is_captured() {
    let mut ed = editor_from("-[a]>bcd\n");

    // Start recording.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    assert!(ed.state.macros.recording_register().is_some());

    // Press Esc: this should be recorded, not stop the session.
    ed.handle_key(key_esc());
    assert!(
        ed.state.macros.recording_register().is_some(),
        "Esc must not stop recording"
    );

    // Record a motion to confirm the session is still open.
    ed.handle_key(key('j'));

    // Stop recording.
    ed.handle_key(key('Q'));
    assert!(ed.state.macros.recording_register().is_none());

    assert_eq!(reg(&ed, 'q'), ["<esc>j"]);
}

/// A count prefix before `Q` (e.g. `3Qq`) must not leak into the recording
/// session: the count is consumed by the `Q` intercept and not stored.
#[test]
fn macro_count_prefix_before_record_does_not_leak() {
    let mut ed = editor_from("-[a]>bcd\n");

    // `3` then `Q` then `q`: count prefix before start-record sequence.
    ed.handle_key(key('3'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('q')); // register name

    // Recording should have started cleanly.
    assert!(
        ed.state.macros.recording_register().is_some(),
        "recording should start after Q<reg>"
    );
    // Count must be consumed/cleared.
    assert!(
        !ed.state.pending.count().is_typed(),
        "count must be cleared after Q<reg> sequence"
    );

    ed.handle_key(key('Q')); // stop
    assert!(ed.state.macros.recording_register().is_none());
}

/// After replaying a macro, `u` should undo the edits made by the macro.
#[test]
fn macro_replay_undo() {
    let mut ed = editor_from("-[f]>oo\nbar\n");

    // Record `d` (delete selection) into 'q'.
    ed.handle_key(key('Q'));
    ed.handle_key(key('Q'));
    ed.handle_key(key('d'));
    ed.handle_key(key('Q'));

    let before_replay = state(&ed);

    // Replay: cursor deletes its selection.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    let after_replay = state(&ed);
    assert_ne!(
        after_replay, before_replay,
        "replay should have changed state"
    );

    // Undo should restore to the pre-replay state.
    ed.handle_key(key('u'));
    assert_eq!(
        state(&ed),
        before_replay,
        "undo after replay should restore pre-replay state"
    );
}

/// Record into register 1, undo, then replay; the edit should be reapplied.
#[test]
fn macro_q1_replay_after_undo() {
    let mut ed = editor_from("-[h]>ello world\nhello world\n");

    // Q 1: start recording into register '1'
    ed.handle_key(key('Q'));
    ed.handle_key(key('1'));
    assert!(
        ed.state.macros.recording_register().is_some(),
        "recording into register 1"
    );

    // Record: w (select word) → c (change) → x (insert 'x') → Esc
    ed.handle_key(key('w'));
    ed.handle_key(key('c'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());

    // Q: stop recording
    ed.handle_key(key('Q'));
    assert!(ed.state.macros.recording_register().is_none());
    assert_eq!(reg(&ed, '1'), ["wcx<esc>"]);

    // Undo the edit
    ed.handle_key(key('u'));
    let before = state(&ed);

    // q 1: replay from register '1'
    ed.handle_key(key('q'));
    ed.handle_key(key('1'));
    assert!(ed.state.macros.has_queued_keys(), "replay queue populated");

    ed.drain_replay_queue();

    assert_ne!(state(&ed), before, "replay should have changed the state");
}

/// Regression: a macro containing two consecutive `p` commands must not panic
/// or corrupt undo. `commit_paste_session` runs during replay too, closing the
/// first `p`'s paste session before the second `p` opens its own.
#[test]
fn macro_with_two_pastes_does_not_panic() {
    let mut ed = editor_from("-[AB]>CD\n");
    // Push "AB" onto the ring by deleting it.
    ed.handle_key(key('d')); // kill "AB"; ring head = "AB"; buffer = "-[C]>D\n"

    // Seed a macro of two consecutive pastes into register 'q'.
    ed.state.registers.write_text('q', ps(&["pp"]));

    // Replay: qq + drain. Must not panic.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    // Both pastes must have fired: "AB" appears exactly twice.
    let buf = ed.doc().text().to_string();
    assert_eq!(
        buf.matches("AB").count(),
        2,
        "both pastes in the macro must fire; got: {buf:?}"
    );
}

/// `.` inside a macro replay fires `replay_dot` within the replay loop.
///
/// Macro `['d', '.']`: the inner `d` records the change inside the loop, then
/// `.` reads it and fires `replay_dot` at the tail of the inner `handle_key`
/// call, within `drain_replay_queue`'s loop, not after.
#[test]
fn dot_inside_macro_replay_fires_drain() {
    // Four chars so deletes leave visible residue.
    let mut ed = editor_from("-[a]>bcde\n");

    // Record a macro `d.`: d deletes, then . repeats the delete.
    // Seed directly to avoid mutating the buffer during the recording phase.
    ed.state.registers.write_text('q', ps(&["d."]));

    // Replay: qq + drain. The doc comment above explains what each replayed
    // key does inside `drain_replay_queue`'s loop.
    ed.handle_key(key('q'));
    ed.handle_key(key('q'));
    ed.drain_replay_queue();

    // Both deletes must have fired ('a' by d, 'b' by the in-loop drain of '.').
    let buf = ed.doc().text().to_string();
    assert_eq!(
        buf, "cde\n",
        "dot inside macro replay must fire drain within loop; got: {buf:?}"
    );

    // The macro's own change stays recorded for a `.` after it.
    assert_eq!(
        ed.state.last_action().map(|a| a.command.as_ref()),
        Some("delete")
    );
}

/// A key delivered as its uppercase codepoint with SHIFT still set
/// records as the letter, and replays as a clean press of it resolves.
#[test]
fn macro_replay_resolves_non_conformant_shift_delivery_like_clean_press() {
    let non_conformant_i: CanonicalKey = KeyEvent::new(KeyCode::Char('I'), Modifiers::SHIFT).into();

    let mut recorded = editor_from("ab-[c]>d\n");
    for k in [
        key('Q'),
        key('Q'),
        non_conformant_i,
        key('x'),
        key_esc(),
        key('Q'),
    ] {
        recorded.handle_key(k);
    }
    assert_eq!(reg(&recorded, 'q'), ["Ix<esc>"]);
    recorded.handle_key(key('u'));
    assert_eq!(recorded.doc().text().to_string(), "abcd\n");
    recorded.handle_key(key('q'));
    recorded.handle_key(key('q'));
    recorded.drain_replay_queue();

    let mut direct = editor_from("ab-[c]>d\n");
    for k in [key('I'), key('x'), key_esc()] {
        direct.handle_key(k);
    }

    assert_eq!(recorded.doc().text().to_string(), "xabcd\n");
    assert_eq!(
        recorded.doc().text().to_string(),
        direct.doc().text().to_string()
    );
    assert_eq!(recorded.state.mode(), direct.state.mode());
}

/// A hook a macro's own early key queues must run before the macro's later
/// keys dispatch: `drain_replay_queue` settles after every replayed key,
/// not once after the whole queue, so a replayed `@q` matches typing the
/// same keys by hand.
///
/// `i` queues `OnModeChanged` (deferred: fired by the next `settle()`, not
/// synchronously); the hook it drives writes a buffer-scoped `indent-style`
/// override that the very next key, `<tab>`, reads. `recorded` replays the
/// macro in one shot; `direct` uses `feed_event` to mirror `Editor::run`'s
/// loop (dispatch, then settle, per key), as the reference for what "typed
/// by hand" produces. The compiled-in `indent-style` is `Hard`, so a `<tab>`
/// that runs before the hook inserts a literal `\t`.
#[test]
fn macro_replay_runs_a_replayed_keys_own_hook_before_the_next_replayed_key() {
    use crate::editor::tests::language::attach_host;

    const HOOK: &str = r#"(register-hook! 'on-mode-changed (lambda (from to)
        (when (eq? to 'insert)
          (set-buffer-option! (focused-pane) "indent-style" "soft"))))"#;

    let mut recorded = editor_from("-[a]>b\n");
    attach_host(&mut recorded, HOOK);
    recorded
        .state
        .registers
        .write_text('q', ps(&["i<tab><esc>"]));
    recorded.handle_key(key('q'));
    recorded.handle_key(key('q'));
    recorded.drain_replay_queue();

    let mut direct = editor_from("-[a]>b\n");
    attach_host(&mut direct, HOOK);
    direct.feed_event(key('i'));
    direct.feed_event(key_tab());
    direct.feed_event(key_esc());

    assert_eq!(
        state(&recorded),
        state(&direct),
        "replaying a macro must match typing the same keys by hand"
    );
    assert!(
        !recorded.doc().text().to_string().contains('\t'),
        "the on-mode-changed hook must have applied soft indent-style before \
         <tab> dispatched during replay, got: {:?}",
        recorded.doc().text().to_string()
    );
}

/// A mouse click ends the wait for `q`'s or `"`'s register name, so the
/// next key runs its own binding instead of being read as one.
#[test]
fn mouse_click_cancels_a_register_name_read() {
    for prefix in ['q', '"'] {
        let mut ed = editor_from("-[h]>ello\n");
        ed.handle_key(key(prefix));
        ed.handle_input(mouse_left_down(0, 0));
        ed.handle_key(key('l'));
        assert_eq!(state(&ed), "h-[e]>llo\n", "after {prefix:?}");
    }
}

/// A macro that ends with its command's read still pending keeps that
/// command's change: the read's answer and the callback's edits belong to
/// it, so `.` repeats the whole command.
#[test]
fn macro_ending_mid_read_keeps_its_change() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\nworld\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "rd" ""
             (lambda (pane)
               (on-next-char!
                 (lambda (c)
                   (when c (call! "replace" pane c) (call! "surround-add" pane #\()))))
             #:repeatable #t)
           (bind-key! 'normal "ctrl-x" "rd")"#,
    );
    ed.state.macros.enqueue(&[key_ctrl('x')], Count::typed(1));
    ed.drain_replay_queue();
    assert!(reading_char(&ed));
    ed.feed_key(key('z'));
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "(z)ello\nworld\n");
    ed.feed_key(key('j'));
    ed.feed_key(key('g'));
    ed.feed_key(key('h'));
    ed.feed_key(key('.'));
    assert_eq!(ed.doc().text().to_string(), "(z)ello\n(z)orld\n");
}

/// A recorded macro holding a `"`-prefixed paste and a `.` replays as
/// typing its keys again does.
#[test]
fn a_recorded_paste_and_dot_replay_as_typed() {
    const START: &str = "-[a]>bc\nxyz\nuvw\nrst\n";
    let keys = ['d', '"', '3', 'P', 'j', '.'];

    let mut recorded = editor_from(START);
    recorded.state.registers.write_text('3', ps(&["Q"]));
    recorded.feed_key(key('Q'));
    recorded.feed_key(key('Q'));
    for k in keys {
        recorded.feed_key(key(k));
    }
    recorded.feed_key(key('Q'));
    assert_eq!(reg(&recorded, 'q'), ["d\"3Pj."]);
    recorded.feed_key(key('j'));
    recorded.feed_key(key('q'));
    recorded.feed_key(key('q'));

    let mut direct = editor_from(START);
    direct.state.registers.write_text('3', ps(&["Q"]));
    for k in keys.into_iter().chain(['j']).chain(keys) {
        direct.feed_key(key(k));
    }

    assert_eq!(state(&recorded), state(&direct));
}

/// A whole line yanked with `x"3y` replays its line break as Enter.
#[test]
fn a_yanked_line_replays_as_its_keys_and_enter() {
    let mut recorded = editor_from("-[i]>foo\nabc\n");
    for k in ['x', '"', '3', 'y', 'j'] {
        recorded.feed_key(key(k));
    }
    assert_eq!(reg(&recorded, '3'), ["ifoo\n"]);
    let before = state(&recorded);
    recorded.feed_key(key('q'));
    recorded.feed_key(key('3'));

    let mut direct = editor_from(&before);
    for k in [key('i'), key('f'), key('o'), key('o'), key_enter()] {
        direct.feed_key(k);
    }
    assert_eq!(state(&recorded), state(&direct));
}

/// A yank of two selections replays its pieces joined.
#[test]
fn a_two_selection_yank_replays_its_pieces_joined() {
    let mut recorded = editor_from("-{ia}>\n-[bc]>\n");
    for k in ['"', '3', 'y'] {
        recorded.feed_key(key(k));
    }
    assert_eq!(reg(&recorded, '3'), ["ia", "bc"]);
    let before = state(&recorded);
    recorded.feed_key(key('q'));
    recorded.feed_key(key('3'));

    let mut direct = editor_from(&before);
    for k in "iabc".chars() {
        direct.feed_key(key(k));
    }
    assert_eq!(state(&recorded), state(&direct));
}

/// A recorded macro pasted with `"qp`, edited, and yanked back with `"qy`
/// replays the edited keys.
#[test]
fn a_macro_pasted_edited_and_yanked_back_replays_the_edit() {
    let mut ed = editor_from("-[a]>bc\n");
    for k in [key('Q'), key('Q'), key('i'), key('x'), key_esc(), key('Q')] {
        ed.feed_key(k);
    }
    assert_eq!(reg(&ed, 'q'), ["ix<esc>"]);

    for k in [key('o'), key_esc(), key('"'), key('q'), key('p')] {
        ed.feed_key(k);
    }
    for k in [key('s'), key('x'), key_enter(), key('r'), key('y')] {
        ed.feed_key(k);
    }
    for k in ['x', '"', 'q', 'y', 'x', 'd'] {
        ed.feed_key(key(k));
    }
    assert_eq!(reg(&ed, 'q'), ["iy<esc>\n"]);

    let before = state(&ed);
    ed.feed_key(key('q'));
    ed.feed_key(key('q'));

    let mut direct = editor_from(&before);
    for k in [key('i'), key('y'), key_esc(), key_enter()] {
        direct.feed_key(k);
    }
    assert_eq!(state(&ed), state(&direct));
    assert!(ed.doc().text().to_string().contains('y'));
}
