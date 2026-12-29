//! The keys listed after a key that starts a sequence: which keys can follow
//! and what each does.

use super::*;
use crate::editor::key_hints::HintTarget;
use hume_core::{BindMode, ConfigOrigin};
use hume_grid::Rect;
use pretty_assertions::assert_eq;

/// The listed keys of the pending sequence as `(key, command)`, `"+"` for a
/// key that opens a further group.
fn listed(ed: &Editor) -> Vec<(String, String)> {
    ed.key_hints()
        .expect("a sequence is pending")
        .into_iter()
        .map(|hint| {
            let target = match hint.target {
                HintTarget::Command(name) => name.to_string(),
                HintTarget::Group => "+".to_owned(),
            };
            (hint.name, target)
        })
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(key, target)| ((*key).to_owned(), (*target).to_owned()))
        .collect()
}

#[test]
fn a_prefix_lists_its_commands_and_groups_sorted() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.feed_key(key('m'));
    assert_eq!(
        listed(&ed),
        pairs(&[
            ("/", "select-all-matches"),
            ("a", "+"),
            ("i", "+"),
            ("m", "select-word"),
            ("s", "surround-select"),
            ("u", "undo-selection-change"),
            ("U", "redo-selection-change"),
            ("w", "surround-add"),
        ])
    );
}

#[test]
fn a_ctrl_prefix_lists_its_keys() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.feed_key(key_ctrl('p'));
    let listed = listed(&ed);
    assert!(listed.contains(&("s".to_owned(), "pane-split".to_owned())));
    assert!(listed.contains(&("P".to_owned(), "pane-focus-prev".to_owned())));
}

#[test]
fn a_local_keymap_adds_to_a_global_prefix() {
    let mut ed = editor_from("-[a]>bc\n");
    let bid = ed.focused_buffer_id();
    let local = &mut ed.state.config.local_keymaps;
    local.bind(
        "test".into(),
        BindMode::Normal,
        &[key('M'), key('x')],
        "move-left".into(),
        ConfigOrigin::User,
    );
    local.attach(bid, "test").expect("bound above");
    ed.feed_key(key('M'));
    assert_eq!(
        listed(&ed),
        pairs(&[("M", "select-uppercase-word"), ("x", "move-left")])
    );
}

#[test]
fn an_unbound_key_is_not_listed() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.state
        .config
        .keymap
        .unbind(BindMode::Normal, &[key('m'), key('u')], ConfigOrigin::User);
    ed.feed_key(key('m'));
    let listed = listed(&ed);
    assert!(!listed.iter().any(|(key, _)| key == "u"), "{listed:?}");
    assert!(listed.iter().any(|(key, _)| key == "U"), "{listed:?}");
}

#[test]
fn a_locally_unbound_key_is_not_listed() {
    let mut ed = editor_from("-[a]>bc\n");
    let bid = ed.focused_buffer_id();
    let local = &mut ed.state.config.local_keymaps;
    local.unbind(
        "test".into(),
        BindMode::Normal,
        &[key('m'), key('u')],
        ConfigOrigin::User,
    );
    local.attach(bid, "test").expect("unbound into above");
    ed.feed_key(key('m'));
    let listed = listed(&ed);
    assert!(!listed.iter().any(|(key, _)| key == "u"), "{listed:?}");
    assert!(listed.iter().any(|(key, _)| key == "U"), "{listed:?}");
}

/// `Ctrl-M` opens the `M` group as a one-shot extend.
#[test]
fn a_key_bound_to_an_unknown_name_is_listed_by_that_name() {
    for first in [key('M'), key_ctrl('M')] {
        let mut ed = editor_from_kitty("-[a]>bc\n");
        bind_global(
            &mut ed,
            BindMode::Normal,
            &[key('M'), key('q')],
            "no-such-command",
        );
        ed.feed_key(first);
        assert_eq!(
            listed(&ed),
            pairs(&[("M", "select-uppercase-word"), ("q", "no-such-command")]),
            "{first:?}"
        );
    }
}

#[test]
fn extend_mode_lists_an_override_in_place_of_the_normal_command() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key('M'), key('M')],
        "move-left",
    );
    ed.feed_key(key('e'));
    ed.feed_key(key('M'));
    assert_eq!(listed(&ed), pairs(&[("M", "move-left")]));
}

#[test]
fn extend_mode_lists_a_ctrl_key_bound_there() {
    let mut ed = editor_from("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Extend,
        &[key('M'), key_ctrl('f')],
        "move-left",
    );
    ed.feed_key(key('e'));
    ed.feed_key(key('M'));
    assert_eq!(
        listed(&ed),
        pairs(&[("ctrl-f", "move-left"), ("M", "select-uppercase-word")])
    );
}

#[test]
fn nothing_is_listed_without_a_pending_prefix() {
    let mut ed = editor_from("-[a]>bc\n");
    assert!(ed.key_hints().is_none());
    ed.feed_key(key('M'));
    ed.feed_key(key('M'));
    assert!(ed.key_hints().is_none());
}

#[test]
fn nothing_is_listed_with_key_hints_off() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.state.settings.key_hints = false;
    ed.feed_key(key('m'));
    assert!(ed.key_hints().is_none());
}

#[test]
fn nothing_is_listed_once_another_buffer_has_focus() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.feed_key(key('m'));
    open_other_buffer(&mut ed, "xyz\n");
    assert!(
        !ed.state.pending.keys().is_empty(),
        "the sequence is still pending"
    );
    assert!(ed.key_hints().is_none());
}

#[test]
fn the_box_shows_while_a_prefix_is_pending() {
    let mut ed = open_headless(None);
    ed.feed_key(key('m'));
    frame(&mut ed, 80, 24);
    assert!(ed.state.views.key_hints.read().is_some());

    ed.feed_key(key_esc());
    frame(&mut ed, 80, 24);
    assert!(ed.state.views.key_hints.read().is_none());
}

#[test]
fn the_box_renders_in_the_bottom_right_corner() {
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.feed_key(key('m'));
    let snap = render_snapshot::render_to_styled_string(&mut ed, Rect::new(0, 0, 80, 24));
    insta::assert_snapshot!(snap);
}

#[test]
fn the_box_renders_without_a_border() {
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.state.settings.popup_border = false;
    ed.feed_key(key('M'));
    let snap = render_snapshot::render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 10));
    insta::assert_snapshot!(snap);
}

#[test]
fn a_picker_opened_over_a_prefix_ends_it() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.feed_key(key('m'));
    open_test_picker(&mut ed, &["x"]);
    assert!(ed.key_hints().is_none());
    assert!(ed.state.pending.keys().is_empty());
}

#[test]
fn a_drawer_opened_over_a_prefix_keeps_it() {
    let mut ed = editor_from("-[a]>bc\n");
    ed.feed_key(key('m'));
    open_drawer_via_host(&mut ed, &["x"]);
    let listed = listed(&ed);
    assert!(listed.contains(&("m".to_owned(), "select-word".to_owned())));
}

#[test]
fn a_one_shot_ctrl_prefix_is_titled_as_pressed() {
    let mut ed = open_headless(None);
    ed.state.kitty_enabled = true;
    ed.feed_key(key_ctrl('g'));
    frame(&mut ed, 80, 24);
    let view = ed.state.views.key_hints.read();
    let title = &view.as_ref().expect("g is a prefix").title;
    insta::assert_snapshot!(title, @" ctrl-g ");
}

#[test]
fn a_one_shot_ctrl_prefix_keeps_its_other_modifiers_in_the_title() {
    let alt_m = CanonicalKey::new(KeyCode::Char('M'), Modifiers::ALT);
    let mut ed = open_headless(None);
    ed.state.kitty_enabled = true;
    bind_global(&mut ed, BindMode::Normal, &[alt_m, key('l')], "move-right");
    ed.feed_key(alt_m.with(Modifiers::CONTROL));
    frame(&mut ed, 80, 24);
    let view = ed.state.views.key_hints.read();
    let title = &view.as_ref().expect("alt-M is a prefix").title;
    insta::assert_snapshot!(title, @" ctrl-alt-M ");
}

/// `Ctrl-z` opens the `z` group as a one-shot extend, and no command in it
/// can extend.
#[test]
fn a_group_with_nothing_to_run_shows_its_title_over_a_message() {
    let mut ed = open_headless(None);
    ed.state.kitty_enabled = true;
    ed.feed_key(key_ctrl('z'));
    assert_eq!(listed(&ed), []);
    frame(&mut ed, 80, 24);
    let view = ed.state.views.key_hints.read();
    let view = view.as_ref().expect("the z group is pending");
    insta::assert_snapshot!(view.title, @" ctrl-z ");
    insta::assert_snapshot!(view.rows.join("\n"), @"no commands available");
}

/// `M q` cannot extend and `M ctrl-f` takes a Ctrl the sequence ignores.
#[test]
fn a_one_shot_ctrl_prefix_lists_only_the_keys_that_run() {
    let mut ed = editor_from_kitty("-[a]>bc\n");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('M'), key('l')],
        "move-right",
    );
    bind_global(&mut ed, BindMode::Normal, &[key('M'), key('q')], "delete");
    bind_global(
        &mut ed,
        BindMode::Normal,
        &[key('M'), key_ctrl('f')],
        "move-left",
    );
    ed.feed_key(key_ctrl('M'));
    assert_eq!(
        listed(&ed),
        pairs(&[("l", "move-right"), ("M", "select-uppercase-word")])
    );
}

#[test]
fn the_box_shows_the_first_line_of_a_commands_doc() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "test/doc" "Do foo.\nMore about foo." (lambda (pane) #t))
           (bind-key! 'normal "M q" "test/doc")"#,
    );
    ed.feed_key(key('M'));
    frame(&mut ed, 80, 24);
    let guard = ed.state.views.key_hints.read();
    let rows = &guard.as_ref().expect("the box shows").rows;
    let row = rows.iter().find(|row| row.starts_with('q')).unwrap();
    insta::assert_snapshot!(row, @"q  Do foo.");
}

/// A key bound to a typed command's name or alias says how to run it.
#[test]
fn the_box_explains_a_key_bound_to_a_typed_command() {
    let mut ed = open_headless(None);
    bind_global(&mut ed, BindMode::Normal, &[key('M'), key('q')], "w");
    ed.feed_key(key('M'));
    frame(&mut ed, 80, 24);
    let guard = ed.state.views.key_hints.read();
    let rows = &guard.as_ref().expect("the box shows").rows;
    let row = rows.iter().find(|row| row.starts_with('q')).unwrap();
    insta::assert_snapshot!(row, @"q  'write' is a typed command: run it as `:write`; k…");
}
