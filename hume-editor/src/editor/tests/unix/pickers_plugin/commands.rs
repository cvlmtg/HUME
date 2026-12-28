//! `core:pickers`' command palette, `H`: the editor commands a key can run,
//! each run on the picker's pane as its key would. Every run is compared
//! with pressing the command's own key.

use std::time::Duration;

use hume_grid::Rect;

use super::super::super::render_snapshot::render_to_styled_string;
use super::*;

/// How long the palette waits after a keystroke before it ranks its rows.
const REQUERY_DELAY: Duration = Duration::from_millis(30);

/// An editor on `input` with `core:pickers` loaded and its clock held, and
/// the directory its runtime lives in.
fn palette_editor(input: &str) -> (Editor, RuntimeDirs, tempfile::TempDir) {
    let guard = RuntimeDirs::new();
    let tmp = tempfile::tempdir().unwrap();
    let ed = setup(&guard, tmp.path(), input, "");
    ed.state.clock.hold();
    (ed, guard, tmp)
}

/// Type `query` into the open palette and wait for its rows.
fn type_query(ed: &mut Editor, query: &str) {
    press(ed, query);
    ed.settle();
    ed.state.clock.advance(REQUERY_DELAY);
    ed.settle();
}

/// Open the palette, type `name`, select the row that runs it and accept it.
fn run_from_palette(ed: &mut Editor, name: &str) {
    press(ed, "H");
    type_query(ed, name);
    let place = matched_names(ed)
        .iter()
        .position(|matched| matched == name)
        .unwrap_or_else(|| panic!("a row runs {name}"));
    for _ in 0..place {
        ed.feed_event(key_down());
    }
    ed.feed_event(key_enter());
    assert!(
        ed.state.input.picker().is_none(),
        "Enter closes the palette"
    );
}

/// The command each matching row runs, in ranked order.
fn matched_names(ed: &Editor) -> Vec<String> {
    let picker = ed.state.input.picker().expect("the palette is open");
    picker
        .window(picker.matched_len())
        .map(|row| row.split(' ').next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn h_opens_the_palette_in_normal_and_in_extend_mode() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "H");
    let picker = ed.state.input.picker().expect("H opens a picker");
    assert_eq!(picker.prompt(), "commands: ");
    ed.feed_event(key_esc());
    assert!(ed.state.input.picker().is_none());

    press(&mut ed, "eH");
    assert!(
        ed.state.input.picker().is_some(),
        "H opens it in Extend mode"
    );
}

#[test]
fn the_palette_is_reachable_with_call() {
    let (mut ed, _guard, tmp) = palette_editor("-[a]>bc\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "test/palette" "" (lambda (pane) (call! "pickers/commands" pane)))"#,
    );
    ed.execute_keymap_command("test/palette", Count::UNTYPED, false);
    ed.settle();
    let picker = ed.state.input.picker().expect("call! opens the palette");
    assert_eq!(picker.prompt(), "commands: ");
}

#[test]
fn a_query_narrows_the_rows_by_name_key_or_doc_word() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "H");
    let total = ed.state.input.picker().unwrap().total_len();

    type_query(&mut ed, "goto-buffer-start");
    assert_eq!(
        matched_names(&ed).first().map(String::as_str),
        Some("goto-buffer-start")
    );
    assert!(ed.state.input.picker().unwrap().total_len() < total);

    ed.feed_event(key_esc());
    press(&mut ed, "H");
    type_query(&mut ed, "pagedown");
    assert!(matched_names(&ed).contains(&"page-down".to_owned()));
    assert!(ed.state.input.picker().unwrap().total_len() < total);

    ed.feed_event(key_esc());
    press(&mut ed, "H");
    type_query(&mut ed, "grapheme");
    let names = matched_names(&ed);
    assert!(names.contains(&"move-left".to_owned()), "{names:?}");
    assert!(
        !names.contains(&"goto-buffer-start".to_owned()),
        "{names:?}"
    );
}

#[test]
fn a_name_typed_in_full_is_the_first_row() {
    for name in ["delete", "undo", "redo", "change", "yank"] {
        let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
        press(&mut ed, "H");
        type_query(&mut ed, name);
        assert_eq!(
            matched_names(&ed).first().map(String::as_str),
            Some(name),
            "typing {name}"
        );
    }
}

#[test]
fn a_name_match_ranks_above_a_key_match_and_a_doc_match() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "H");
    type_query(&mut ed, "undo");
    let names = matched_names(&ed);
    assert_eq!(
        names[..4],
        [
            "undo",
            "undo-selection-change",
            "redo",
            "redo-selection-change"
        ],
        "{names:?}"
    );
}

#[test]
fn every_word_of_a_query_must_match() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "H");
    type_query(&mut ed, "goto line");
    let names = matched_names(&ed);
    assert!(names.contains(&"goto-line-start".to_owned()), "{names:?}");
    assert!(
        !names.contains(&"goto-matching-pair".to_owned()),
        "{names:?}"
    );

    ed.feed_event(key_esc());
    press(&mut ed, "H");
    type_query(&mut ed, "goto xyzzy");
    assert_eq!(matched_names(&ed), Vec::<String>::new());
}

#[test]
fn accepting_find_forward_reads_the_next_key() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bcxd\n");
    run_from_palette(&mut ed, "find-forward");
    press(&mut ed, "x");

    let mut pressed = editor_from("-[a]>bcxd\n");
    pressed.feed_events([key('f'), key('x')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_ne!(state(&ed), "-[a]>bcxd\n");
}

#[test]
fn accepting_search_forward_or_pipe_opens_its_prompt() {
    for name in ["search-forward", "pipe"] {
        let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
        run_from_palette(&mut ed, name);
        assert!(
            ed.state.input.minibuf().is_some(),
            "{name}'s prompt is open"
        );
    }
}

#[test]
fn dot_repeats_a_command_the_palette_ran() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    run_from_palette(&mut ed, "delete");
    press(&mut ed, ".");

    let mut pressed = editor_from("-[a]>bc\n");
    pressed.feed_events([key('d'), key('.')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "-[c]>\n");
}

#[test]
fn a_motion_run_from_extend_mode_extends() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "e");
    run_from_palette(&mut ed, "move-right");

    let mut pressed = editor_from("-[a]>bc\n");
    pressed.feed_events([key('e'), key('l')]);
    assert_eq!(state(&ed), state(&pressed));
    assert_eq!(state(&ed), "-[ab]>c\n");
}

#[test]
fn a_count_typed_before_h_does_not_reach_the_command() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bcdef\n");
    press(&mut ed, "3");
    run_from_palette(&mut ed, "move-right");
    assert_eq!(state(&ed), "a-[b]>cdef\n");
}

#[test]
fn a_register_typed_before_h_does_not_reach_the_command() {
    use hume_ops::register::CLIPBOARD_REGISTER;

    let (mut ed, _guard, _tmp) = palette_editor("-[ab]>c\n");
    press(&mut ed, "\"a");
    run_from_palette(&mut ed, "yank");

    let mut pressed = editor_from("-[ab]>c\n");
    pressed.feed_event(key('y'));
    assert_eq!(reg(&ed, 'a'), Vec::<String>::new());
    assert_eq!(
        reg(&ed, CLIPBOARD_REGISTER),
        reg(&pressed, CLIPBOARD_REGISTER)
    );
    assert_eq!(reg(&ed, CLIPBOARD_REGISTER), ["ab"]);
}

#[test]
fn the_placement_keys_open_no_pane() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    let tabs = ed.state.tabs.len();
    let panes = ed.view.panes.len();
    press(&mut ed, "H");
    press(&mut ed, "delete");
    for placement in ['t', 'v', 's'] {
        ed.feed_event(key_ctrl(placement));
    }
    assert!(ed.state.input.picker().is_some(), "the palette stays open");
    assert_eq!(ed.state.tabs.len(), tabs);
    assert_eq!(ed.view.panes.len(), panes);
    assert_eq!(state(&ed), "-[a]>bc\n");
}

#[test]
fn one_keystroke_renders_at_most_the_visible_rows() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "H");
    render(&mut ed);
    let list_rows = ed
        .state
        .views
        .picker
        .read()
        .as_ref()
        .expect("the palette is showing")
        .list_rows;
    let picker = ed.state.input.picker().unwrap();
    assert!(picker.total_len() > list_rows, "more rows than fit");
    assert_eq!(picker.rendered_count(), list_rows);

    type_query(&mut ed, "m");
    render(&mut ed);
    let rendered = ed.state.input.picker().unwrap().rendered_count();
    assert!(
        (1..=list_rows).contains(&rendered),
        "{rendered} rows rendered for {list_rows} shown"
    );
}

/// The palette filtered to `move-`, rendered `width` cells wide.
fn palette_render(width: u16) -> String {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    ed.view.theme = crate::testing::build_snapshot_theme();
    press(&mut ed, "H");
    type_query(&mut ed, "move-");
    render_to_styled_string(&mut ed, Rect::new(0, 0, width, 16))
}

#[test]
fn snapshot_palette_rows() {
    insta::assert_snapshot!(palette_render(100));
}

#[test]
fn snapshot_palette_rows_with_cut_keys() {
    insta::assert_snapshot!(palette_render(30));
}

#[test]
fn enter_typed_ahead_of_the_rows_runs_the_command_the_query_names() {
    let (mut ed, _guard, _tmp) = palette_editor("-[a]>bc\n");
    press(&mut ed, "d");
    let deleted = state(&ed);
    assert_ne!(deleted, "-[a]>bc\n");

    press(&mut ed, "Hundo");
    ed.feed_event(key_enter());
    ed.settle();

    assert!(
        ed.picker_key_waits(),
        "the rows for `undo` are not ranked yet, so Enter waits"
    );
    assert_eq!(state(&ed), deleted, "no row of the full list ran");

    ed.state.clock.advance(REQUERY_DELAY);
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    assert_eq!(state(&ed), "-[a]>bc\n", "Enter ran undo");
}
