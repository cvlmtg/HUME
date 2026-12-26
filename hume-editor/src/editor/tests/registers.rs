use super::*;
use pretty_assertions::assert_eq;

// ── Register prefix `"<reg>` ────────────────────────────────────────────────

/// After `"5y`, the prefix is consumed. The next bare `y` writes to clipboard
/// and the kill ring (not to register '5').
#[test]
fn register_prefix_clears_after_one_operation() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('"'));
    ed.handle_key(key('5'));
    ed.handle_key(key('y'));

    // Now the prefix is cleared. Move right to get a different selection,
    // then yank again without a prefix.
    ed.handle_key(key('l')); // move right
    ed.handle_key(key('y')); // bare yank: writes clipboard + kill ring

    // The second yank updated the clipboard, not register '5'.
    assert!(
        !reg(&ed, CLIPBOARD_REGISTER).is_empty(),
        "clipboard written by bare y"
    );
    // Kill ring head holds the latest bare yank.
    assert!(
        ed.state.kill_ring.head().is_some(),
        "kill ring head set by bare y"
    );
    // '5' is unchanged from the first yank.
    assert_eq!(reg(&ed, '5'), &["hell"], "register '5' unchanged");
}

/// `i` (and `a`/`o`) write no register, so they clear a pending `"<reg>`
/// prefix: an operator after Insert exits must not write into a register
/// armed before the insert.
#[test]
fn insert_session_clears_register_prefix_on_a_writable_buffer() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('"'));
    ed.handle_key(key('3'));
    ed.handle_key(key('i'));
    ed.handle_key(key_esc());
    ed.handle_key(key('d'));

    assert!(
        reg(&ed, '3').is_empty(),
        "\"3i<Esc>d must not route the delete into register '3'"
    );
    assert!(
        ed.state.kill_ring.head().is_some(),
        "the delete must fall back to the kill ring"
    );
}

/// `Esc` after `"` cancels the prefix; the next `y` writes to clipboard + ring.
#[test]
fn esc_cancels_register_prefix() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('"'));
    ed.handle_key(key_esc()); // cancel
    ed.handle_key(key('y'));

    assert_eq!(
        reg(&ed, CLIPBOARD_REGISTER),
        &["hell"],
        "clipboard populated"
    );
    assert_eq!(
        ed.state.kill_ring.head(),
        Some(&ps(&["hell"])),
        "kill ring head populated"
    );
    assert!(reg(&ed, '5').is_empty(), "register '5' untouched");
}

/// `"by` discards the yank: `'"'` must remain empty.
#[test]
fn black_hole_register_via_prefix() {
    use hume_ops::register::BLACK_HOLE_REGISTER;

    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('"'));
    ed.handle_key(key('b'));
    ed.handle_key(key('y'));

    assert_eq!(state(&ed), "-[hell]>o\n", "buffer unchanged");
    assert!(reg(&ed, '"').is_empty(), "'\"' register untouched");
    assert!(
        ed.state.registers.read(BLACK_HOLE_REGISTER).is_none(),
        "black hole register returns None"
    );
}

// ── Clipboard register fallback (in-memory mirror) ─────────────────────────

/// When the system clipboard is unavailable, `"cy` falls back to the in-memory
/// mirror and logs a Warning. The mirror is then used by `"cp`.
#[test]
fn clipboard_register_falls_back_to_memory_when_unavailable() {
    use hume_core::Severity;
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[hello]>\n");
    // Simulate a headless environment with no clipboard server.
    ed.state.clipboard.force_unavailable();

    ed.handle_key(key('"'));
    ed.handle_key(key('c'));
    ed.handle_key(key('y'));

    // A Warning must have been logged.
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Warning),
        "expected a Warning for clipboard unavailable"
    );

    // In-memory mirror must hold the yanked text.
    assert_eq!(
        reg(&ed, CLIPBOARD_REGISTER),
        &["hello"],
        "in-memory mirror populated"
    );

    // Move right so cursor is now on 'o', giving a distinct selection.
    ed.handle_key(key('l'));

    // `"cp` should read from the in-memory mirror and paste "hello".
    ed.handle_key(key('"'));
    ed.handle_key(key('c'));
    ed.handle_key(key('p'));

    assert!(
        ed.doc().text().to_string().contains("hello"),
        "pasted from in-memory mirror"
    );
}

/// A headless run (`--keys`) has no OS clipboard: the `c` register is the
/// only clipboard it reads or writes.
#[test]
fn headless_start_keeps_the_clipboard_in_memory() {
    use crate::editor::clipboard::ClipboardRead;

    let tmp = tempfile::tempdir().unwrap();
    let cwd = AbsolutePath::canonicalize(tmp.path()).unwrap();
    let mut ed = start_headless(
        &["a.txt"],
        &cwd,
        Dirs::none(),
        crate::cli::ConfigSource::Skip,
    );

    assert!(matches!(ed.state.clipboard.read(), ClipboardRead::Mirror));
}

/// A `"cp` that cannot read the clipboard names the in-memory copy only when
/// it pasted that copy.
#[test]
fn unreadable_clipboard_paste_warns_of_the_copy_only_when_it_used_it() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[x]>\n");
    ed.state.clipboard.force_unavailable();
    ed.feed_keys([key('"'), key(CLIPBOARD_REGISTER), key('p')]);
    assert_eq!(state(&ed), "-[x]>\n");
    assert!(
        status(&ed).starts_with("system clipboard unavailable")
            && !status(&ed).contains("in-memory"),
        "status: {}",
        status(&ed)
    );

    ed.state
        .registers
        .write_text(CLIPBOARD_REGISTER, ps(&["MIRROR"]));
    ed.feed_keys([key('"'), key(CLIPBOARD_REGISTER), key('p')]);
    assert_eq!(state(&ed), "x-[MIRROR]>\n");
    assert!(
        status(&ed).ends_with("using in-memory 'c'"),
        "status: {}",
        status(&ed)
    );
}

// ── Kill-ring register (`"k`) ─────────────────────────────────────────────────

/// `"ky` pushes the yank onto the kill ring and does NOT touch the clipboard.
#[test]
fn kill_ring_register_yank_pushes_ring_only() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[hello]>world\n");
    // Ensure clipboard starts empty.
    assert!(
        reg(&ed, CLIPBOARD_REGISTER).is_empty(),
        "clipboard starts empty"
    );

    ed.handle_key(key('"'));
    ed.handle_key(key('k'));
    ed.feed_key(key('y')); // "ky → ring push, no clipboard

    assert_eq!(
        ed.state.kill_ring.head(),
        Some(&ps(&["hello"])),
        "ring head set by \"ky"
    );
    assert!(
        reg(&ed, CLIPBOARD_REGISTER).is_empty(),
        "\"ky must not write the clipboard"
    );
}

/// A bare `y` whose clipboard write fails keeps its text in the in-memory
/// `c` register, above the other application's text on the kill ring.
#[test]
fn a_bare_yank_keeps_its_text_in_memory_when_the_clipboard_write_fails() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[hell]>o\n");
    ed.state.clipboard.set_read_only_content("X");

    ed.feed_key(key('y'));

    assert_eq!(reg(&ed, CLIPBOARD_REGISTER), ["hell"]);
    assert_eq!(ed.state.kill_ring.head(), Some(&ps(&["hell"])));
    assert_eq!(ed.state.kill_ring.len(), 2);
}

/// After a bare `y` whose clipboard write failed, the text the clipboard
/// still holds is not new: `p` pastes the yank.
#[test]
fn p_after_a_yank_whose_clipboard_write_failed_pastes_the_yank() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.state.clipboard.set_read_only_content("X");

    ed.feed_keys([key('y'), key('p')]);

    assert_eq!(state(&ed), "hell-[hell]>o\n");
}

/// Once the clipboard reads as the yank, the terminal has set it, and the
/// text the failed write left is new when it is copied again: `p` pastes it
/// over the yank the first `p` left selected.
#[test]
fn text_a_failed_clipboard_write_left_is_new_once_the_yank_is_read_back() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.state.clipboard.set_read_only_content("X");
    ed.feed_key(key('y'));

    ed.state.clipboard.set_read_only_content("hell");
    ed.feed_key(key('p'));
    assert_eq!(state(&ed), "hell-[hell]>o\n");

    ed.state.clipboard.set_read_only_content("X");
    ed.feed_key(key('p'));
    assert_eq!(state(&ed), "hell-[X]>o\n");
}

/// A kill after such a yank leaves the yank in the in-memory `c` register.
#[test]
fn a_kill_after_a_yank_whose_clipboard_write_failed_keeps_the_yank_in_memory() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[ab]>cd\n");
    ed.state.clipboard.set_read_only_content("X");

    ed.feed_keys([key('y'), key('d')]);

    assert_eq!(reg(&ed, CLIPBOARD_REGISTER), ["ab"]);
}

/// `"cp` after such a yank gives each cursor its own piece from memory.
#[test]
fn a_clipboard_register_paste_after_a_failed_write_reads_the_yank_from_memory() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-{a}>b-[c]>d\n");
    ed.state.clipboard.set_read_only_content("X");

    ed.feed_keys([key('y'), key('"'), key(CLIPBOARD_REGISTER), key('p')]);

    assert_eq!(state(&ed), "a-{a}>bc-[c]>d\n");
}

/// `"kd` deletes and pushes to the ring, identical to bare `d`.
#[test]
fn kill_ring_register_delete_pushes_ring() {
    let mut ed = editor_from("-[hello]>world\n");

    ed.handle_key(key('"'));
    ed.handle_key(key('k'));
    ed.feed_key(key('d')); // "kd → delete + push ring

    assert_eq!(
        ed.doc().text().to_string(),
        "world\n",
        "buffer after delete"
    );
    assert_eq!(
        ed.state.kill_ring.head(),
        Some(&ps(&["hello"])),
        "ring head set by \"kd"
    );
}

// ── Explicit register capture routing ───────────────────────────────────────

/// Kill ring depth: after >10 pushes (via `d`), `len() == 10` and the oldest entry
/// is evicted.  The 11th push displaces the 1st.
#[test]
fn kill_ring_depth_capped_at_ten() {
    // 11 one-char lines: A through K.
    let mut ed = editor_from("-[A]>\nB\nC\nD\nE\nF\nG\nH\nI\nJ\nK\n");
    // Delete each line by repeatedly pressing x then d.
    for _ in 0..11 {
        ed.feed_key(key('x')); // select-line
        ed.feed_key(key('d')); // delete line → push ring
        // After delete, cursor lands on next line automatically.
    }
    assert_eq!(ed.state.kill_ring.len(), 10, "kill ring capped at depth 10");
}

/// Deleting the same word twice moves the existing ring entry to the head
/// instead of taking a second slot.
#[test]
fn repeated_kill_of_same_word_takes_one_ring_slot() {
    let mut ed = editor_from("-[foo]> bar foo baz\n");
    ed.feed_key(key('d')); // delete "foo" on line 1
    ed.feed_key(key('w')); // land on "bar"
    ed.feed_key(key('w')); // land on the second "foo"
    ed.feed_keys([key('m'), key('i'), key('w')]); // narrow to the bare word (whitespace-setting-proof)
    ed.feed_key(key('d')); // delete it: same text, already in the ring
    assert_eq!(
        ed.state.kill_ring.len(),
        1,
        "re-killing identical text must not grow the ring"
    );
}

/// `"cy` writes clipboard only, no kill-ring push.
#[test]
fn explicit_cy_writes_clipboard_only() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let mut ed = editor_from("-[hello]>\n");
    // Kill the ring beforehand so we can detect any erroneous push.
    ed.feed_key(key('"'));
    ed.feed_key(key('c'));
    ed.feed_key(key('y')); // "cy → clipboard only

    assert_eq!(
        reg(&ed, CLIPBOARD_REGISTER),
        &["hello"],
        "clipboard written"
    );
    assert!(
        ed.state.kill_ring.head().is_none(),
        "kill ring NOT pushed by explicit \"cy"
    );
}

/// `"5y` writes the in-memory named register '5'; kill ring is not touched.
///
/// Digit-register writes route through `write_register` → `registers.write_text`,
/// not through `kill_ring.push`. The in-memory and ring storage are orthogonal.
#[test]
fn explicit_digit_y_writes_in_memory_only() {
    let mut ed = editor_from("-[hello]>\n");
    ed.feed_key(key('"'));
    ed.feed_key(key('5'));
    ed.feed_key(key('y')); // "5y → in-memory register '5' (not kill ring push)

    assert_eq!(reg(&ed, '5'), &["hello"], "register '5' written");
    assert!(
        ed.state.kill_ring.head().is_none(),
        "kill ring head untouched by explicit \"5y"
    );
}

/// `"5y` then `"5p` round-trips via in-memory storage, regardless of kill-ring contents.
#[test]
fn digit_register_roundtrip_inmemory() {
    let mut ed = editor_from("-[INMEM]>\n");
    ed.feed_key(key('"'));
    ed.feed_key(key('5'));
    ed.feed_key(key('y'));
    // Ring: empty (no d/c). In-memory register '5' = "INMEM".
    // "5p must paste from in-memory, not clipboard or ring.
    ed.feed_key(key(';')); // collapse selection
    ed.feed_key(key('"'));
    ed.feed_key(key('5'));
    ed.feed_key(key('p'));

    assert!(
        ed.doc().text().to_string().contains("INMEM"),
        "\"5p must paste what \"5y wrote (in-memory round-trip)"
    );
}

// ── A register applies to the next command only ─────────────────────────────

/// `"5` names the register of the command right after it: `l"5y` writes
/// the yank into register '5', leaving `'"'` empty.
#[test]
fn a_register_reaches_the_command_right_after_it() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('l'));
    ed.handle_key(key('"'));
    ed.handle_key(key('5'));
    ed.handle_key(key('y'));

    assert_eq!(state(&ed), "hell-[o]>\n", "buffer unchanged");
    assert_eq!(reg(&ed, '5'), &["o"], "register '5' populated");
    assert!(reg(&ed, '"').is_empty(), "'\"' register untouched");
}

/// A command that writes no register still takes the one typed before it:
/// `"5ly` yanks where a bare `y` does.
#[test]
fn a_register_is_spent_by_the_command_right_after_it() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('"'));
    ed.handle_key(key('5'));
    ed.handle_key(key('l'));
    ed.handle_key(key('y'));

    assert!(reg(&ed, '5').is_empty(), "register '5' untouched");
    assert_eq!(
        ed.state.kill_ring.head(),
        Some(&ps(&["o"])),
        "the yank goes where a bare y goes"
    );
}

/// A `d` that removes nothing still consumes the `"<reg>` prefix.
#[test]
fn register_prefix_is_consumed_by_a_delete_that_removes_nothing() {
    let mut ed = editor_from("hello-[\n]>");
    ed.handle_key(key('"'));
    ed.handle_key(key('5'));
    ed.handle_key(key('d'));

    assert!(reg(&ed, '5').is_empty(), "register '5' untouched");
    ed.handle_key(key('y'));
    assert!(reg(&ed, '5').is_empty(), "prefix consumed by d");
}

/// A `c` that removes nothing leaves the kill ring as it was.
#[test]
fn change_that_removes_nothing_leaves_the_kill_ring_alone() {
    let mut ed = editor_from("-[hell]>o\n\n");
    ed.handle_key(key('y'));
    ed.handle_key(key('j'));
    ed.handle_key(key('c'));

    assert_eq!(
        ed.state.kill_ring.head(),
        Some(&ps(&["hell"])),
        "kill ring head still the earlier yank"
    );
}

/// A picker that opens without a key takes a `"<reg>` typed just before it
/// with it, so the next yank goes where a bare yank goes.
#[test]
fn a_layer_opened_without_a_key_drops_the_named_register() {
    let mut ed = editor_from("-[hell]>o\n");
    ed.handle_key(key('"'));
    ed.handle_key(key('5'));
    open_test_picker(&mut ed, &["x"]);
    crate::editor::input_stack::picker::close_picker(&mut ed.state, &ed.view);
    ed.handle_key(key('y'));
    assert!(reg(&ed, '5').is_empty(), "register '5' untouched");
}

/// A `"` that ends without a register name drops what was typed before it,
/// as Normal mode drops its input on a key it has no binding for: a count
/// does not reach the next motion, nor an earlier register the next yank.
#[test]
fn a_register_read_ending_without_a_name_drops_the_typed_prefix() {
    let enders = [
        (
            "`!`, not a register name",
            TerminalEvent::Key(key('!').key()),
        ),
        ("Ctrl-a", TerminalEvent::Key(key_ctrl('a').key())),
        (
            "F1",
            TerminalEvent::Key(KeyEvent::new(KeyCode::Function(1), Modifiers::NONE)),
        ),
        ("a click", mouse_left_down(0, 0)),
        ("a paste", TerminalEvent::Paste("x".to_string())),
        ("Esc", TerminalEvent::Key(key_esc().key())),
    ];
    for (ender, event) in enders {
        let mut ed = editor_from("-[a]>bcd\n");
        ed.feed_events([key('3'), key('"')]);
        ed.handle_input(event.clone());
        ed.feed_event(key('l'));
        assert_eq!(state(&ed), "a-[b]>cd\n", "the count after {ender}");

        let mut ed = editor_from("-[a]>bcd\n");
        ed.feed_events([key('"'), key('3'), key('"')]);
        ed.handle_input(event);
        ed.feed_event(key('y'));
        assert_eq!(
            ed.state.kill_ring.head(),
            Some(&ps(&["a"])),
            "the register after {ender}"
        );
    }
}
