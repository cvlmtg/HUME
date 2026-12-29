//! `goto-word` (`g w`) and `add-selection-at-word` (`g W`): jumping to a
//! word of the view by the two letters drawn over it, or, with
//! `word-jump-labels=first-letter`, by its first character, drawn over it,
//! and then a one-character label while several words are left.

use super::*;
use crate::editor::settings::{WordJumpLabels, WordSelectsWhitespace};
use hume_engine::providers::CellLabel;
use pretty_assertions::assert_eq;

/// The labels the last frame synced onto pane `pid`, each with its line, in
/// text order.
fn pane_labels(ed: &Editor, pid: PaneId) -> Vec<(usize, CellLabel)> {
    let mut labels: Vec<(usize, CellLabel)> = ed.state.panes.entries[pid]
        .render
        .labels()
        .into_iter()
        .flat_map(|(line, labels)| labels.into_iter().map(move |label| (line.index(), label)))
        .collect();
    labels.sort_unstable_by_key(|&(_, label)| label.at);
    labels
}

/// The labels a frame syncs onto the focused pane, as `(line, byte,
/// character)` in line then byte order.
fn drawn_labels(ed: &mut Editor) -> Vec<(usize, usize, char)> {
    render(ed);
    let columns = ed.doc().text().columns();
    pane_labels(ed, ed.view.focused_pane())
        .into_iter()
        .map(|(line, CellLabel { at, glyph, .. })| {
            (line, columns.cluster_byte_position(at).1.index(), glyph)
        })
        .collect()
}

/// [`sized_editor`] with `word-jump-labels` set to `labels`.
fn editor_labelling(labels: WordJumpLabels, text: &str) -> Editor {
    let mut ed = sized_editor(text);
    ed.state.settings.word_jump_labels = labels;
    ed
}

/// [`sized_editor`] with `word-jump-labels` set to `two-letter`.
fn two_letter_editor(text: &str) -> Editor {
    editor_labelling(WordJumpLabels::TwoLetter, text)
}

/// Each value of `word-jump-labels` with the keys that pick `two` from a
/// cursor on `one`, in a line that starts `one two three`.
const PICKS_OF_TWO: [(WordJumpLabels, &str); 2] = [
    (WordJumpLabels::TwoLetter, "ab"),
    (WordJumpLabels::FirstLetter, "ta"),
];

// ── Picking a word ───────────────────────────────────────────────────────────

#[test]
fn goto_word_selects_the_word_its_label_names() {
    let mut ed = two_letter_editor("-[o]>ne two three four\n");
    keys(&mut ed, "gwac");
    assert_eq!(state(&ed), "one two-[ three]> four\n");
    assert!(!reading_key(&ed));
}

#[test]
fn labels_alternate_after_and_before_the_cursor() {
    let mut ed = two_letter_editor("one two -[t]>hree four\n");
    keys(&mut ed, "gwab");
    assert_eq!(state(&ed), "one-[ two]> three four\n");
}

#[test]
fn goto_word_moves_the_primary_and_keeps_the_other_selections() {
    let mut ed = two_letter_editor("-[one]> -{two}> three four\n");
    // From the head on `two`'s last letter: `three` is `aa`, `two` `ab`,
    // `four` `ac`, `one` `ad`.
    keys(&mut ed, "gwac");
    assert_eq!(state(&ed), "-[one]> two three-{ four}>\n");
}

#[test]
fn goto_word_extends_in_extend_mode_and_stays_in_it() {
    let mut ed = two_letter_editor("-[o]>ne two three\n");
    keys(&mut ed, "egwac");
    assert_eq!(state(&ed), "-[one two three]>\n");
    assert_eq!(ed.state.mode(), Mode::Extend);
}

#[test]
fn add_selection_at_word_adds_the_word_as_the_primary() {
    let mut ed = two_letter_editor("-[one]> two three\n");
    // From the head on `one`'s last letter: `two` is `aa`, `one` `ab`,
    // `three` `ac`.
    keys(&mut ed, "gWac");
    assert_eq!(state(&ed), "-[one]> two-{ three}>\n");
}

#[test]
fn a_word_on_another_line_is_reached() {
    let mut ed = two_letter_editor("-[o]>ne two\nthree four\n");
    keys(&mut ed, "gwad");
    assert_eq!(state(&ed), "one two\nthree-[ four]>\n");
}

#[test]
fn a_picked_word_takes_the_whitespace_the_option_names() {
    use WordSelectsWhitespace::{After, Before, Off};
    // From the cursor on `one`: `one` is `aa`, `two` `ab`, `three` `ac`.
    let cases = [
        (Off, "gwac", "one two -[three]> four\n"),
        (Before, "gwac", "one two-[ three]> four\n"),
        (After, "gwac", "one two -[three ]>four\n"),
        (Off, "gWac", "-[o]>ne two -{three}> four\n"),
        (Before, "gWac", "-[o]>ne two-{ three}> four\n"),
        (After, "gWac", "-[o]>ne two -{three }>four\n"),
        (Off, "egwac", "-[one two three]> four\n"),
        (Before, "egwac", "-[one two three]> four\n"),
        (After, "egwac", "-[one two three ]>four\n"),
    ];
    for (whitespace, typed, expected) in cases {
        let mut ed = two_letter_editor("-[o]>ne two three four\n");
        ed.state.settings.word_selects_whitespace = whitespace;
        keys(&mut ed, typed);
        assert_eq!(state(&ed), expected, "{whitespace:?} {typed}");
    }
}

#[test]
fn a_picked_word_follows_the_buffer_s_own_value_of_the_option() {
    let mut ed = two_letter_editor("-[o]>ne two three four\n");
    type_cmd(&mut ed, ":set buffer word-selects-whitespace=after");
    keys(&mut ed, "gwac");
    assert_eq!(state(&ed), "one two -[three ]>four\n");
}

// ── Bookkeeping ──────────────────────────────────────────────────────────────

#[test]
fn goto_word_records_a_jump_the_jump_list_returns_from() {
    let cases = [
        (WordJumpLabels::TwoLetter, "ad", "one two\nthree-[ four]>\n"),
        (
            WordJumpLabels::FirstLetter,
            "tb",
            "one two\n-[three ]>four\n",
        ),
    ];
    for (labels, pick, picked) in cases {
        let mut ed = editor_labelling(labels, "-[o]>ne two\nthree four\n");
        let before = snapshot_bookkeeping(&ed);
        keys(&mut ed, "gw");
        keys(&mut ed, pick);
        assert_eq!(state(&ed), picked, "{pick}");
        let after = snapshot_bookkeeping(&ed);
        assert_eq!(
            after,
            BookkeepingSnapshot {
                jump_len: before.jump_len + 1,
                ..before
            },
            "{pick}"
        );

        ed.handle_key(key_ctrl('o'));
        assert_eq!(state(&ed), "-[o]>ne two\nthree four\n", "{pick}");
    }
}

#[test]
fn add_selection_at_word_records_a_jump() {
    let mut ed = two_letter_editor("-[o]>ne two\nthree four\n");
    let before = snapshot_bookkeeping(&ed).jump_len;
    keys(&mut ed, "gWad");
    assert_eq!(snapshot_bookkeeping(&ed).jump_len, before + 1);
}

#[test]
fn a_jump_in_extend_mode_is_a_step_of_the_selection_history() {
    let mut ed = two_letter_editor("-[o]>ne two three\nfour\n");
    press(&mut ed, "x");
    let line = state(&ed);
    assert_eq!(
        line, "-[one two three\n]>four\n",
        "setup: the line is selected"
    );
    // From the cursor on the line break, `four` is the nearest word after.
    press(&mut ed, ";egwaa");
    assert_eq!(state(&ed), "one two three-[\nfour]>\n");
    press(&mut ed, "mu");
    assert_eq!(state(&ed), line);
}

#[test]
fn an_added_selection_is_a_step_of_the_selection_history() {
    let mut ed = two_letter_editor("-[o]>ne two three\nfour\n");
    press(&mut ed, "x");
    let line = state(&ed);
    assert_eq!(
        line, "-[one two three\n]>four\n",
        "setup: the line is selected"
    );
    // From the head on the line break, `four` is the nearest word after.
    press(&mut ed, "gWaa");
    assert_eq!(state(&ed), "-[one two three\n]>-{four}>\n");
    press(&mut ed, "mu");
    assert_eq!(state(&ed), line);
}

#[test]
fn dot_repeat_does_not_jump_again() {
    let mut ed = two_letter_editor("-[o]>ne two three\n");
    keys(&mut ed, "gwab");
    assert_eq!(state(&ed), "one-[ two]> three\n");
    keys(&mut ed, "d");
    assert_eq!(state(&ed), "one-[ ]>three\n");
    keys(&mut ed, ".");
    assert_eq!(state(&ed), "one-[t]>hree\n");
}

#[test]
fn a_macro_replays_the_keys_of_a_pick() {
    for (labels, pick) in PICKS_OF_TWO {
        let mut ed = editor_labelling(labels, "-[o]>ne two three four\n");
        keys(&mut ed, &format!("QQgw{pick}Q"));
        assert_eq!(state(&ed), "one-[ two]> three four\n", "{pick}");
        set_cursor(&mut ed, 0);
        keys(&mut ed, "qq");
        ed.drain_replay_queue();
        assert_eq!(state(&ed), "one-[ two]> three four\n", "{pick}");
    }
}

// ── Ending the read ──────────────────────────────────────────────────────────

/// The selections and the jump list after `input` ends the label read `open`
/// leaves pending under `labels`, and whether the key after it reaches
/// Normal mode.
fn ends_the_read(labels: WordJumpLabels, open: &str, input: impl FnOnce(&mut Editor)) {
    let mut ed = editor_labelling(labels, "-[o]>ne two three\n");
    let jumps = snapshot_bookkeeping(&ed).jump_len;
    keys(&mut ed, open);
    assert!(reading_key(&ed), "setup: {open} leaves the read pending");

    input(&mut ed);

    assert!(!reading_key(&ed), "after {open}");
    assert_eq!(state(&ed), "-[o]>ne two three\n", "after {open}");
    assert_eq!(snapshot_bookkeeping(&ed).jump_len, jumps, "after {open}");
    assert_eq!(drawn_labels(&mut ed), [], "after {open}");
    keys(&mut ed, "l");
    assert_eq!(state(&ed), "o-[n]>e two three\n", "after {open}");
}

/// Each value of `word-jump-labels` with the keys that leave a read pending
/// over `one two three`: before its first key, and before its second.
const PENDING_READS: [(WordJumpLabels, &str); 4] = [
    (WordJumpLabels::TwoLetter, "gw"),
    (WordJumpLabels::TwoLetter, "gwa"),
    (WordJumpLabels::FirstLetter, "gw"),
    (WordJumpLabels::FirstLetter, "gwt"),
];

#[test]
fn a_key_that_fits_no_step_ends_the_read() {
    // A `2` that reached Normal mode would be a count for the `l` after it.
    let unfit = [
        // No label starts with `z`, and none is written in capitals.
        [key_esc(), key('2'), key('z'), key('A'), key_ctrl('a')],
        // No label is `az`.
        [key_esc(), key('2'), key('z'), key('B'), key_ctrl('b')],
        // No word starts with `z`, with a capital or with a space.
        [key_esc(), key('z'), key('O'), key(' '), key_ctrl('t')],
        // The labels of the two words `t` leaves are `a` and `b`.
        [key_esc(), key('c'), key('A'), key('0'), key_ctrl('a')],
    ];
    for ((labels, open), unfit) in PENDING_READS.into_iter().zip(unfit) {
        for typed in unfit {
            ends_the_read(labels, open, |ed| ed.handle_key(typed));
        }
    }
}

#[test]
fn a_click_a_paste_and_the_wheel_end_the_read() {
    let inputs: [fn(&mut Editor); 3] = [
        |ed| {
            draw(ed);
            ed.handle_input(mouse_left_down(12, 0));
        },
        |ed| ed.feed_paste("two"),
        |ed| {
            draw(ed);
            ed.handle_input(mouse_wheel(true));
        },
    ];
    for (labels, open) in PENDING_READS {
        for input in inputs {
            ends_the_read(labels, open, input);
        }
    }
}

/// A release is the tail of a click made before the read.
#[test]
fn a_button_release_keeps_the_read() {
    let mut ed = two_letter_editor("-[o]>ne two three\n");
    keys(&mut ed, "gw");
    draw(&mut ed);

    ed.handle_input(mouse_left_up(12, 0));

    assert!(reading_key(&ed));
    keys(&mut ed, "ab");
    assert_eq!(state(&ed), "one-[ two]> three\n");
}

/// A notch over the other pane scrolls that pane, not the one the labels
/// are in.
#[test]
fn the_scroll_wheel_over_another_pane_keeps_the_read() {
    let mut ed = two_letter_editor(&format!("-[o]>ne two\n{}", "line\n".repeat(60)));
    let left = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    assert_ne!(
        ed.view.focused_pane(),
        left,
        "setup: the new pane has focus"
    );
    keys(&mut ed, "gw");
    let labels = drawn_labels(&mut ed);
    assert!(!labels.is_empty(), "setup: the labels are up");
    let top = ed.pane_viewport(left).top();
    draw(&mut ed);

    ed.handle_input(mouse_wheel_at(5, 5, true));

    assert_ne!(ed.pane_viewport(left).top(), top, "the other pane scrolled");
    assert!(reading_key(&ed));
    assert_eq!(drawn_labels(&mut ed), labels);
    keys(&mut ed, "ab");
    assert!(
        state(&ed).starts_with("one-[ two]>\n"),
        "state: {:?}",
        state(&ed)
    );
}

/// A sideways notch scrolls no pane.
#[test]
fn a_sideways_wheel_notch_keeps_the_read() {
    let mut ed = two_letter_editor("-[o]>ne two three\n");
    keys(&mut ed, "gw");
    draw(&mut ed);

    ed.handle_input(TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollLeft,
        column: 0,
        row: 0,
        modifiers: Modifiers::NONE,
    }));

    assert!(reading_key(&ed));
    assert_eq!(
        drawn_labels(&mut ed),
        [
            (0, 0, 'a'),
            (0, 1, 'a'),
            (0, 4, 'a'),
            (0, 5, 'b'),
            (0, 8, 'a'),
            (0, 9, 'c'),
        ]
    );
    keys(&mut ed, "ab");
    assert_eq!(state(&ed), "one-[ two]> three\n");
}

/// The notch reaches the pane under the read it ends: the view moves, and
/// the labels made for the view it left are gone.
#[test]
fn the_scroll_wheel_scrolls_the_pane_whose_read_it_ends() {
    let mut ed = sized_editor(&format!("-[o]>ne two\n{}", "line\n".repeat(60)));
    let pid = ed.view.focused_pane();
    keys(&mut ed, "gw");
    draw(&mut ed);
    let top = ed.pane_viewport(pid).top();

    ed.handle_input(mouse_wheel(true));

    assert!(!reading_key(&ed));
    assert_ne!(ed.pane_viewport(pid).top(), top);
    assert_eq!(drawn_labels(&mut ed), []);
}

/// One terminal row is the statusline's, so the pane has no row to draw a
/// word on.
#[test]
fn a_pane_with_no_row_has_no_word_in_view() {
    let mut ed = sized_editor("-[o]>ne two three\n");
    ed.resize_terminal(80, 1);
    keys(&mut ed, "gw");
    assert!(!reading_key(&ed));
    assert!(
        status(&ed).contains("no word in view"),
        "status: {:?}",
        status(&ed)
    );
}

#[test]
fn a_view_with_no_word_refuses_and_reads_nothing() {
    // (option, text, selections once `l` is typed after the refusal): a
    // one-cluster word gets no two-letter label.
    let cases = [
        (WordJumpLabels::TwoLetter, "-[.]> a !\n", ".-[ ]>a !\n"),
        (WordJumpLabels::FirstLetter, "-[.]> !\n", ".-[ ]>!\n"),
    ];
    for (labels, text, moved) in cases {
        let mut ed = editor_labelling(labels, text);
        keys(&mut ed, "gw");
        assert!(!reading_key(&ed), "{text:?}");
        assert!(
            status(&ed).contains("no word in view"),
            "status: {:?}",
            status(&ed)
        );
        assert_eq!(error_log(&ed), Vec::<String>::new(), "{text:?}");
        keys(&mut ed, "l");
        assert_eq!(state(&ed), moved);
    }
}

/// The words belong to the text they were found in, so the labels go and a
/// key that fitted before the change ends the read.
#[test]
fn a_text_change_drops_the_labels() {
    for ((labels, open), typed) in PENDING_READS.into_iter().zip(["a", "b", "t", "a"]) {
        let mut ed = editor_labelling(labels, "-[o]>ne two three\n");
        keys(&mut ed, open);
        assert!(reading_key(&ed), "setup: {open} leaves the read pending");
        assert_ne!(drawn_labels(&mut ed), [], "setup: {open} draws labels");

        reload_from_dump(&mut ed, "ten two three\n");

        let reloaded = state(&ed);
        assert_eq!(drawn_labels(&mut ed), [], "{open}");
        keys(&mut ed, typed);
        assert_eq!(state(&ed), reloaded, "{open}");
        assert!(!reading_key(&ed), "{open}");
        assert_eq!(ed.state.mode(), Mode::Normal, "{open}");
    }
}

#[test]
fn a_script_cannot_run_the_commands() {
    for name in ["goto-word", "add-selection-at-word"] {
        let mut ed = sized_editor("-[o]>ne two three\n");
        attach_script(
            &mut ed,
            &format!(r#"(define-command! "f2-body" "" (lambda (pane) (call! "{name}" pane)))"#),
        );
        let f2 = key_f2();
        bind_global(&mut ed, hume_core::BindMode::Normal, &[f2], "f2-body");
        ed.feed_key(f2);
        assert!(
            has_error(&ed, &format!("'{name}': runs only from a key")),
            "{name}: {:?}",
            error_log(&ed)
        );
        assert!(!reading_key(&ed));
    }
}

// ── Beside a character read ──────────────────────────────────────────────────

/// Reads take the keys in the order they were made: a label read made while
/// a character read is pending shows its labels once that read has its
/// character.
#[test]
fn a_label_read_waits_for_the_character_read_made_before_it() {
    let mut ed = two_letter_editor("-[o]>ne two three four\n");
    keys(&mut ed, "f");
    ed.execute_keymap_command("goto-word", Count::typed(1), false);
    assert_eq!(drawn_labels(&mut ed), [], "the next key is the find's");

    keys(&mut ed, "t");
    assert!(ed.state.last_find.is_some(), "the key reached the find");
    assert_eq!(drawn_labels(&mut ed).len(), 8, "four words");

    keys(&mut ed, "ac");
    assert_eq!(state(&ed), "one two-[ three]> four\n");
}

/// A character read made while a label read is pending takes the key after
/// the last one of the pick.
#[test]
fn a_character_read_waits_for_the_label_read_made_before_it() {
    for (labels, pick) in PICKS_OF_TWO {
        let mut ed = editor_labelling(labels, "-[o]>ne two three four\n");
        keys(&mut ed, "gw");
        ed.execute_keymap_command("find-forward", Count::typed(1), false);

        keys(&mut ed, pick);
        assert_eq!(state(&ed), "one-[ two]> three four\n", "{pick}");
        assert!(ed.state.last_find.is_none(), "no key has reached the find");
        assert!(reading_key(&ed), "the find waits for its character");

        keys(&mut ed, "r");
        assert!(ed.state.last_find.is_some(), "the key reached the find");
        assert!(!reading_key(&ed), "{pick}");
    }
}

/// The pane closes between the command and the pick: the label read is
/// made behind a character read whose callback closes it.
#[test]
fn a_word_picked_for_a_closed_pane_runs_nothing_and_says_why() {
    let mut ed = two_letter_editor("-[o]>ne two three\n");
    ed.execute_typed("vsplit", None).unwrap();
    attach_script(
        &mut ed,
        r#"(define-command! "test/close-then-jump" "" (lambda (pane)
             (on-next-char! (lambda (ch) (call! "pane-close" pane)))
             (run-command-as-key! pane "goto-word")))"#,
    );
    ed.execute_keymap_command("test/close-then-jump", Count::UNTYPED, false);
    ed.settle();
    ed.feed_event(key('x'));
    assert_eq!(
        ed.view.panes.len(),
        1,
        "setup: the callback closed the pane"
    );

    ed.feed_events([key('a'), key('a')]);

    assert!(
        has_error(&ed, "goto-word: pane has been closed"),
        "{:?}",
        error_log(&ed)
    );
    assert!(!reading_key(&ed));
    assert_eq!(state(&ed), "-[o]>ne two three\n");
}

#[test]
fn a_key_no_read_takes_ends_a_character_read_and_a_label_read_together() {
    let mut ed = sized_editor("-[o]>ne two three\n");
    keys(&mut ed, "f");
    ed.execute_keymap_command("goto-word", Count::typed(1), false);

    ed.handle_key(key_esc());

    keys(&mut ed, "l");
    assert_eq!(state(&ed), "o-[n]>e two three\n");
}

/// The wheel moves the view the labels were made for, so it ends a label
/// read and leaves a character read waiting.
#[test]
fn the_scroll_wheel_ends_a_label_read_and_keeps_a_character_read() {
    let mut ed = sized_editor("-[o]>ne two three\n");
    keys(&mut ed, "f");
    ed.execute_keymap_command("goto-word", Count::typed(1), false);
    draw(&mut ed);

    ed.handle_input(mouse_wheel(true));

    keys(&mut ed, "t");
    assert!(ed.state.last_find.is_some(), "the key reached the find");
    assert!(!reading_key(&ed), "no label read is left");
}

// ── What gets a label ────────────────────────────────────────────────────────

#[test]
fn each_word_draws_its_two_letters_over_its_first_two_clusters() {
    let mut ed = two_letter_editor("-[o]>ne two\nthree\n");
    keys(&mut ed, "gw");
    assert_eq!(
        drawn_labels(&mut ed),
        [
            (0, 0, 'a'),
            (0, 1, 'a'),
            (0, 4, 'a'),
            (0, 5, 'b'),
            (1, 0, 'a'),
            (1, 1, 'c'),
        ]
    );
    let jump_label = scope(&ed, "ui.virtual.jump-label");
    assert!(
        pane_labels(&ed, ed.view.focused_pane())
            .iter()
            .all(|(_, label)| label.scope == jump_label)
    );
}

#[test]
fn the_labels_go_once_a_word_is_picked() {
    let mut ed = two_letter_editor("-[o]>ne two\n");
    keys(&mut ed, "gw");
    assert_eq!(drawn_labels(&mut ed).len(), 4, "setup: two words");
    keys(&mut ed, "ab");
    assert_eq!(drawn_labels(&mut ed), []);
}

#[test]
fn only_the_focused_pane_draws_labels() {
    // (option, keys of the read, cells its labels draw over)
    let cases = [
        (WordJumpLabels::TwoLetter, "gw", 6),
        (WordJumpLabels::FirstLetter, "gw", 3),
        (WordJumpLabels::FirstLetter, "gwt", 2),
    ];
    for (labels, open, drawn) in cases {
        let mut ed = editor_labelling(labels, "-[o]>ne two three\n");
        let first = ed.view.focused_pane();
        ed.execute_typed("vsplit", None).unwrap();
        keys(&mut ed, open);
        assert_eq!(drawn_labels(&mut ed).len(), drawn, "{open}");
        assert_eq!(pane_labels(&ed, first), [], "{open}");
    }
}

#[test]
fn a_word_scrolled_out_of_view_gets_no_label() {
    let content: String = (0..60).map(|i| format!("w{i}x\n")).collect();
    let mut ed = sized_editor(&format!("-[{}]>{}", &content[..1], &content[1..]));
    keys(&mut ed, "gw");
    let lines: Vec<usize> = drawn_labels(&mut ed)
        .into_iter()
        .map(|(line, ..)| line)
        .collect();
    let rows = usize::from(ed.pane_size(ed.view.focused_pane()).height());
    assert_eq!(lines.first(), Some(&0));
    assert_eq!(lines.last(), Some(&(rows - 1)));
}

#[test]
fn a_word_a_closed_fold_hides_gets_no_label() {
    use super::folds::{close, fold};

    let mut ed = sized_editor("-[f]>n ff() {\n    abc\n    de\n}\nzz\n");
    // The function's fold hides lines 1 and 2 and shows its closing brace.
    close(&mut ed, &[fold(0, 3, true)]);

    keys(&mut ed, "gw");

    let mut lines: Vec<usize> = drawn_labels(&mut ed)
        .into_iter()
        .map(|(line, ..)| line)
        .collect();
    lines.dedup();
    assert_eq!(lines, [0, 4]);
}

/// `three ` is hidden on a line the cursor is not on, so the labels pass
/// over it: `four` is the third word, not the fourth, and `t` leaves `two`
/// alone.
#[test]
fn a_word_a_conceal_hides_gets_no_label() {
    use super::conceal_bridge::{decorated_editor, hiding, set};

    // (option, labels drawn, keys of a pick, selections after it)
    let cases = [
        (
            WordJumpLabels::TwoLetter,
            vec![
                (0, 0, 'a'),
                (0, 1, 'a'),
                (1, 0, 'a'),
                (1, 1, 'b'),
                (1, 10, 'a'),
                (1, 11, 'c'),
            ],
            "ac",
            "one\ntwo three-[ four]>\n",
        ),
        (
            WordJumpLabels::FirstLetter,
            vec![(0, 0, 'o'), (1, 0, 't'), (1, 10, 'f')],
            "t",
            "one\n-[two ]>three four\n",
        ),
    ];
    for (labels, drawn, pick, picked) in cases {
        let (mut ed, _file) = decorated_editor("-[o]>ne\ntwo three four\n");
        ed.state.settings.word_jump_labels = labels;
        ed.resize_terminal(80, 25);
        set(&mut ed, "test", vec![hiding(8, 14)]);
        draw(&mut ed);

        keys(&mut ed, "gw");

        assert_eq!(drawn_labels(&mut ed), drawn, "{pick}");
        keys(&mut ed, pick);
        assert_eq!(state(&ed), picked, "{pick}");
    }
}

#[test]
fn a_word_scrolled_out_sideways_gets_no_label() {
    // Forty `ab` words at chars 0, 3, ... 117, then `tail` at 120.
    let line = format!("{}tail\n", "ab ".repeat(40));
    let mut ed = unwrapped_editor(&line, 0);
    ed.resize_terminal(40, 10);
    // The cursor on `tail` scrolls the line's start out of view.
    set_cursor(&mut ed, 120);
    frame(&mut ed, 40, 10);
    let left = ed.viewport().horizontal_offset().get() as usize;
    assert!(left > 0, "setup: the view is scrolled right");
    keys(&mut ed, "gw");
    frame(&mut ed, 40, 10);
    let firsts: Vec<usize> = pane_labels(&ed, ed.view.focused_pane())
        .into_iter()
        .map(|(_, label)| label.at.offset().index())
        .filter(|at| at % 3 == 0)
        .collect();
    // The line is the text's first and ASCII, so a char is a column: the
    // labelled words are those from the first one that starts in view to
    // `tail`.
    let in_view: Vec<usize> = (0..=120).step_by(3).filter(|&at| at >= left).collect();
    assert_eq!(firsts, in_view);
}

// ── Appearance ───────────────────────────────────────────────────────────────

/// The pane rows of a frame drawn once `typed` has gone to an editor on
/// `text` whose `word-jump-labels` is `labels`.
fn label_frame(labels: WordJumpLabels, text: &str, typed: &str) -> String {
    use super::conceal_bridge::decorated_editor;
    use super::render_snapshot::render_to_styled_string;

    let (mut ed, _file) = decorated_editor(text);
    ed.state.settings.word_jump_labels = labels;
    ed.view.theme = crate::testing::build_snapshot_theme();
    let rect = hume_grid::Rect::new(0, 0, 30, 4);
    ed.resize_terminal(rect.width, rect.height);
    keys(&mut ed, typed);
    let full = render_to_styled_string(&mut ed, rect);
    // The statusline row names the temporary file.
    full.lines().take(3).collect::<Vec<_>>().join("\n")
}

/// [`label_frame`] of a `first-letter` read.
fn first_letter_frame(typed: &str) -> String {
    let text = "-[t]>ree two\n  t 漢字 three\n";
    label_frame(WordJumpLabels::FirstLetter, text, typed)
}

#[test]
fn labels_render_over_the_words_they_name() {
    let text = "-[o]>ne two\n  漢字 three\n";
    insta::assert_snapshot!(label_frame(WordJumpLabels::TwoLetter, text, "gw"));
}

#[test]
fn first_characters_render_over_the_words_as_a_first_letter_read_opens() {
    insta::assert_snapshot!(first_letter_frame("gw"));
}

#[test]
fn one_character_labels_render_over_the_words_a_first_letter_leaves() {
    insta::assert_snapshot!(first_letter_frame("gwt"));
}

// ── By first letter ──────────────────────────────────────────────────────────

/// [`sized_editor`] with `word-jump-labels` set to `first-letter`.
fn first_letter_editor(text: &str) -> Editor {
    editor_labelling(WordJumpLabels::FirstLetter, text)
}

/// `count` words `ab`, ten to a line. The one at `selected`, which does not
/// start a line, is selected with the space before it, or with `None` the
/// cursor is on the first letter of the first.
fn ab_words(count: usize, selected: Option<usize>) -> String {
    (0..count)
        .map(|n| {
            let word = match selected {
                None if n == 0 => "-[a]>b",
                Some(at) if at == n => "ab]>",
                _ => "ab",
            };
            let end = if n % 10 == 9 || n == count - 1 {
                "\n"
            } else if selected == Some(n + 1) {
                "-[ "
            } else {
                " "
            };
            format!("{word}{end}")
        })
        .collect()
}

#[test]
fn a_first_letter_one_word_starts_with_picks_it_at_once() {
    // (keys, selections after them)
    let cases = [
        ("gwf", "one two three-[ four]> 5x P\n"),
        ("gw5", "one two three four-[ 5x]> P\n"),
        ("gwP", "one two three four 5x-[ P]>\n"),
        ("gWf", "-[o]>ne two three-{ four}> 5x P\n"),
        ("egwf", "-[one two three four]> 5x P\n"),
    ];
    for (typed, expected) in cases {
        let mut ed = first_letter_editor("-[o]>ne two three four 5x P\n");
        keys(&mut ed, typed);
        assert_eq!(state(&ed), expected, "{typed}");
        assert!(!reading_key(&ed), "{typed}");
        assert_eq!(drawn_labels(&mut ed), [], "{typed}");
    }
}

#[test]
fn a_label_picks_one_of_the_words_a_first_letter_leaves() {
    // (keys, selections after them)
    let cases = [
        ("gwtb", "one two-[ three]> four\n"),
        ("gWtb", "-[o]>ne two-{ three}> four\n"),
        ("egwtb", "-[one two three]> four\n"),
    ];
    for (typed, expected) in cases {
        let mut ed = first_letter_editor("-[o]>ne two three four\n");
        keys(&mut ed, typed);
        assert_eq!(state(&ed), expected, "{typed}");
        assert!(!reading_key(&ed), "{typed}");
    }
}

/// Every word draws the character it starts with until one is typed. Then
/// the words that character leaves draw one label each over their first
/// cluster, and nothing is drawn after the pick.
#[test]
fn a_first_letter_read_draws_first_characters_then_labels() {
    let mut ed = first_letter_editor("one two -[t]>hree\nt Four\n");
    let pid = ed.view.focused_pane();
    keys(&mut ed, "gw");
    assert_eq!(
        drawn_labels(&mut ed),
        [
            (0, 0, 'o'),
            (0, 4, 't'),
            (0, 8, 't'),
            (1, 0, 't'),
            (1, 2, 'F')
        ]
    );
    let jump_label = scope(&ed, "ui.virtual.jump-label");
    assert!(
        pane_labels(&ed, pid)
            .iter()
            .all(|(_, label)| label.scope == jump_label)
    );
    assert!(reading_key(&ed), "the read waits for a first character");

    keys(&mut ed, "t");
    assert_eq!(
        drawn_labels(&mut ed),
        [(0, 4, 'b'), (0, 8, 'a'), (1, 0, 'c')]
    );
    assert!(
        pane_labels(&ed, pid)
            .iter()
            .all(|(_, label)| label.scope == jump_label)
    );

    keys(&mut ed, "c");
    assert_eq!(state(&ed), "one two three\n-[t ]>Four\n");
    assert_eq!(drawn_labels(&mut ed), []);
}

#[test]
fn a_digit_label_picks_the_word_after_the_letters() {
    let mut ed = first_letter_editor(&ab_words(30, None));
    keys(&mut ed, "gwa1");
    assert_eq!(state(&ed), ab_words(30, Some(27)));
}

/// Words 0 and 36 are both `a`: the label keeps the two and labels them
/// again.
#[test]
fn a_label_several_words_carry_takes_a_second_label() {
    let mut ed = first_letter_editor(&ab_words(40, None));
    keys(&mut ed, "gwa");
    let labels: String = drawn_labels(&mut ed)
        .into_iter()
        .map(|(_, _, label)| label)
        .collect();
    assert_eq!(labels, "abcdefghijklmnopqrstuvwxyz0123456789abcd");

    keys(&mut ed, "a");
    assert_eq!(drawn_labels(&mut ed), [(0, 0, 'a'), (3, 18, 'b')]);
    assert!(reading_key(&ed), "the read waits for a second label");

    keys(&mut ed, "b");
    assert_eq!(state(&ed), ab_words(40, Some(36)));
    assert!(!reading_key(&ed));
}

/// The option is read as the read opens: a pending one goes on as it
/// started, and the next follows the new value.
#[test]
fn an_open_read_keeps_the_labels_it_started_with() {
    let text = "-[o]>ne two three\n";
    let picked = "one-[ two]> three\n";
    for (from, to, first, second) in [
        ("two-letter", "first-letter", "ab", "ta"),
        ("first-letter", "two-letter", "ta", "ab"),
    ] {
        let mut ed = sized_editor(text);
        run_set(&mut ed, &format!("global word-jump-labels={from}")).unwrap();
        keys(&mut ed, "gw");
        run_set(&mut ed, &format!("global word-jump-labels={to}")).unwrap();
        keys(&mut ed, first);
        assert_eq!(state(&ed), picked, "opened under {from}");

        set_cursor(&mut ed, 0);
        assert_eq!(state(&ed), text, "setup: the cursor is back");
        keys(&mut ed, "gw");
        keys(&mut ed, second);
        assert_eq!(state(&ed), picked, "opened under {to}");
    }
}
