// Plugin gutter signs (`set-signs!`/`register-sign-source!`): the
// `update_sign_providers` write side that feeds the pane's `SignColumn` from the
// signs store, plus the sign-source registry (a source's gutter slot is its
// rank in `DecorationStores::sign_sources`, not anything carried on a
// `set-signs!` entry) and the auto-collapsing width. Diagnostic signs
// (`core:lsp`'s own `set-signs!` calls) are an ordinary plugin sign source,
// covered by `tests/unix/lsp_diagnostic_signs.rs`.
//
// Every test here goes through `open_headless(None)` (not `editor_from`'s bare
// `Pane::new`): sign providers are only registered by `build_pane`, same
// reasoning as `lsp_render.rs`.

use super::*;
use crate::editor::settings::{SettingText, SignColumnConfig};

/// Builds an untitled editor containing `"abcdefgh\n"`, arms `arm_body` as a
/// Scheme `"arm"` command, runs it, pins `gutter-signs` if given, and renders
/// one frame: the harness every plugin-sign test below needs, differing
/// only in what `arm_body` does (typically a `register-sign-source!` call
/// per source, then a `set-signs!` per source) and whether the column is
/// pinned. `arm_body` may reference `pane`, the pane the "arm" command was
/// dispatched through.
fn plugin_sign_editor(gutter_signs: Option<&str>, arm_body: &str) -> (Editor, PaneId) {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    type_text(&mut ed, "abcdefgh");
    if let Some(gutter_signs) = gutter_signs {
        let bid = ed.focused_buffer_id();
        ed.state.buffers.get_mut(bid).overrides.gutter_signs =
            Some(SignColumnConfig::parse(gutter_signs).unwrap());
    }
    let source = format!(r#"(define-typed-command! "arm" "" (lambda (pane) {arm_body}))"#);
    run(&mut ed, tmp.path(), &source);
    type_cmd(&mut ed, ":arm");

    let pid = ed.view.focused_pane();
    render(&mut ed);
    (ed, pid)
}

// ── Gutter width ──────────────────────────────────────────────────────────────

#[test]
fn gutter_width_stays_at_default_with_no_signs_under_always_mode() {
    let (ed, pid) = plugin_sign_editor(None, "(+ 1 0)");
    assert_eq!(
        sign_column_width(&ed, pid),
        2,
        "default is `always`: column stays visible even with no signs"
    );
}

#[test]
fn gutter_width_collapses_under_auto_mode_with_no_signs() {
    let (ed, pid) = plugin_sign_editor(Some("auto"), "(+ 1 0)");
    assert_eq!(
        sign_column_width(&ed, pid),
        0,
        "auto mode with no signs: column collapses"
    );
}

#[test]
fn gutter_width_always_2_is_3_cells_wide() {
    let (ed, pid) = plugin_sign_editor(Some("always:2"), "(+ 1 0)");
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "always:2 = 2 sign slots + 1 padding = 3 cells"
    );
}

// ── Sign source registration ────────────────────────────────────────────────

#[test]
fn set_signs_for_an_unregistered_source_errors_naming_the_builtin() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    type_text(&mut ed, "abcdefgh");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "arm" "" (lambda (pane)
             (set-signs! pane "nope" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "sc")))))"#,
    );
    type_cmd(&mut ed, ":arm");

    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("set-signs!") && log.contains("nope"),
        "must name the builtin and the unregistered source: {log:?}"
    );
}

/// A registered source reserves its slot the moment it registers, so the
/// gutter width never moves as that source's (or another registered
/// source's) signs come and go.
#[test]
fn registered_sources_keep_the_gutter_width_stable_as_signs_come_and_go() {
    let (mut ed, pid) = plugin_sign_editor(
        None,
        r#"(register-sign-source! pane "a" 2)
           (register-sign-source! pane "b" 1)
           (set-signs! pane "a" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "sc")))"#,
    );
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "two registered sources: 2 slots + 1 padding, whether or not \"b\" \
         has actually placed a sign yet"
    );

    let tmp = tempfile::tempdir().unwrap();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "arm-b" "" (lambda (pane)
             (set-signs! pane "b" (list (hashmap (make-default-comparator) 'line 0 'text "-" 'scope "sc")))))"#,
    );
    type_cmd(&mut ed, ":arm-b");
    render(&mut ed);
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "\"b\" placing a sign must not change the width; its slot was \
         already reserved by registration"
    );

    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "clear-b" "" (lambda (pane)
             (set-signs! pane "b" '())))"#,
    );
    type_cmd(&mut ed, ":clear-b");
    render(&mut ed);
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "\"b\" clearing its sign must not shrink the width either"
    );
}

#[test]
fn re_registering_a_sign_source_updates_its_priority_and_slot() {
    let (ed, pid) = plugin_sign_editor(
        Some("always:2"),
        r#"(register-sign-source! pane "a" 1)
           (register-sign-source! pane "b" 2)
           (set-signs! pane "a" (list (hashmap (make-default-comparator) 'line 0 'text "A" 'scope "sc")))
           (set-signs! pane "b" (list (hashmap (make-default-comparator) 'line 0 'text "B" 'scope "sc")))
           (register-sign-source! pane "a" 10)"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        &*line_signs[0].text, "A",
        "re-registering \"a\" at priority 10 must move it ahead of \"b\" \
         (slot 0 now), even though \"a\" registered first and \"b\" had the \
         higher priority when it placed its sign"
    );
    assert_eq!(&*line_signs[1].text, "B");
}

// ── Plugin signs ──────────────────────────────────────────────────────────────

#[test]
fn plugin_sign_via_set_signs_appears_in_the_plugin_map() {
    let (ed, pid) = plugin_sign_editor(
        None,
        r#"(register-sign-source! pane "linter" 7)
           (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "warn-scope")))"#,
    );

    let signs = pane_signs(&ed, pid);
    assert_eq!(signs.len(), 1);
    let sign = signs[&hume_rope::line::ContentLine::new(0)]
        .first()
        .expect("one sign on the line");
    assert_eq!(&*sign.text, "!");
    assert_eq!(
        sign.slot, 0,
        "this plugin sign is the buffer's only registered channel: slot 0"
    );
    let warn_scope = scope(&ed, "warn-scope");
    assert_eq!(sign.scope, warn_scope);

    assert_eq!(
        sign_column_width(&ed, pid),
        2,
        "a plugin sign alone must also expand the gutter"
    );
}

/// With no `gutter-signs` override, `always` auto-sizes to however many sign
/// sources are registered: two sources at distinct priorities on the same
/// line both claim their own slot, ordered highest-priority first, without
/// the user having to pin `always:2` for it. A channel's column position is
/// a property of its registration, stable buffer-wide, not a function of
/// what else happens to share the line.
#[test]
fn default_gutter_signs_auto_sizes_to_show_every_channel_present() {
    let (ed, pid) = plugin_sign_editor(
        None,
        r#"(register-sign-source! pane "linter" 3)
           (register-sign-source! pane "vcs" 9)
           (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "a")))
           (set-signs! pane "vcs" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "b")))"#,
    );

    let signs = pane_signs(&ed, pid);
    assert_eq!(signs.len(), 1, "one line, one merged entry across sources");
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        2,
        "two registered sources: both get their own slot, unpinned"
    );
    assert_eq!(&*line_signs[0].text, "+", "priority 9 (vcs): slot 0");
    assert_eq!(&*line_signs[1].text, "!", "priority 3 (linter): slot 1");
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "auto-sized to 2 slots + 1 padding"
    );
}

/// Bare `auto` (no `:N`) auto-sizes to the registered sources exactly like
/// bare `always`. `auto`'s only distinct behavior is collapsing to zero
/// width when the buffer has no signs at all (see
/// `gutter_width_collapses_under_auto_mode_with_no_signs`), which this test
/// doesn't exercise since both channels here have live signs.
#[test]
fn bare_auto_auto_sizes_to_multiple_channels_like_bare_always() {
    let (ed, pid) = plugin_sign_editor(
        Some("auto"),
        r#"(register-sign-source! pane "linter" 3)
           (register-sign-source! pane "vcs" 9)
           (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "a")))
           (set-signs! pane "vcs" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "b")))"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        2,
        "two registered sources: auto grows past its 1-slot floor, same as bare always"
    );
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "auto-sized to 2 slots + 1 padding, same width bare always resolves to"
    );
}

/// Auto-sizing follows the registered-source count, uncapped below
/// `SignColumnConfig::MAX_SLOTS` (127): five registered sources auto-size
/// to five slots.
#[test]
fn auto_size_grows_to_five_registered_sources() {
    let (ed, pid) = plugin_sign_editor(
        None,
        r#"(register-sign-source! pane "a" 5)
           (register-sign-source! pane "b" 4)
           (register-sign-source! pane "c" 3)
           (register-sign-source! pane "d" 2)
           (register-sign-source! pane "e" 1)
           (set-signs! pane "a" (list (hashmap (make-default-comparator) 'line 0 'text "5" 'scope "sc")))
           (set-signs! pane "b" (list (hashmap (make-default-comparator) 'line 0 'text "4" 'scope "sc")))
           (set-signs! pane "c" (list (hashmap (make-default-comparator) 'line 0 'text "3" 'scope "sc")))
           (set-signs! pane "d" (list (hashmap (make-default-comparator) 'line 0 'text "2" 'scope "sc")))
           (set-signs! pane "e" (list (hashmap (make-default-comparator) 'line 0 'text "1" 'scope "sc")))"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        5,
        "five registered sources: all five get their own slot"
    );
    assert_eq!(
        sign_column_width(&ed, pid),
        6,
        "5 slots + 1 padding, unbounded by anything but MAX_SLOTS (127)"
    );
}

/// Pinning `always:1` caps the column at one slot regardless of how many
/// sources are registered: the lower-priority channel is hidden
/// buffer-wide, not just squeezed off this one line.
#[test]
fn pinned_single_slot_keeps_only_the_higher_priority_sign() {
    let (ed, pid) = plugin_sign_editor(
        Some("always:1"),
        r#"(register-sign-source! pane "linter" 3)
           (register-sign-source! pane "vcs" 9)
           (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "a")))
           (set-signs! pane "vcs" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "b")))"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        1,
        "always:1 pins exactly one slot; the other source's slot doesn't fit"
    );
    assert_eq!(
        &*line_signs[0].text, "+",
        "priority 9 (vcs) beats priority 3 (linter) for the one slot"
    );
}

/// A registered source's slot is a property of *registration*, so two
/// sources at the *same* declared priority don't contend for one slot:
/// both register their own distinct slot, ties broken by name (ascending)
/// at registration time.
#[test]
fn equal_priority_sign_sources_get_distinct_slots_ordered_by_name() {
    let (ed, pid) = plugin_sign_editor(
        Some("always:2"),
        r#"(register-sign-source! pane "vcs" 5)
           (register-sign-source! pane "linter" 5)
           (set-signs! pane "vcs" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "b")))
           (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "a")))"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        2,
        "equal priority: both sources still get their own slot"
    );
    assert_eq!(
        &*line_signs[0].text, "!",
        "equal priority ties break by name at registration: \"linter\" \
         (alphabetically first) ranks slot 0, even though \"vcs\" registered first"
    );
    assert_eq!(&*line_signs[1].text, "+");
}

/// With `gutter-signs=always:2` pinned, both distinct-priority sources fit
/// their own slot regardless of how many sources are registered, the same
/// outcome as auto-size here (2 registered sources), but via the pinned
/// path instead of `SignColumnConfig::slots_for`'s source-count fallback.
#[test]
fn wider_gutter_signs_keeps_multiple_signs_per_line() {
    let (ed, pid) = plugin_sign_editor(
        Some("always:2"),
        r#"(register-sign-source! pane "linter" 3)
           (register-sign-source! pane "vcs" 9)
           (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "a")))
           (set-signs! pane "vcs" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "b")))"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        2,
        "gutter-signs=always:2 keeps both signs on the line"
    );
    assert_eq!(&*line_signs[0].text, "+", "priority 9 first");
    assert_eq!(&*line_signs[1].text, "!", "priority 3 second");
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "always:2 = 2 sign slots + 1 padding = 3 cells"
    );
}

/// A source ranked past the resolved slot count is hidden entirely, not
/// miscast into slot 0: the slot index is bounds-checked against the
/// resolved slot count (`slot >= slots`) while it's still a plain `usize`
/// registry rank, strictly before the `as u8` narrowing
/// `update_sign_providers` needs for `Sign::slot`, so a rank that doesn't
/// fit can never silently wrap into a slot that does.
#[test]
fn a_source_ranked_past_the_resolved_slot_count_is_hidden_not_miscast_into_slot_zero() {
    let (ed, pid) = plugin_sign_editor(
        Some("always:2"),
        r#"(register-sign-source! pane "a" 3)
           (register-sign-source! pane "b" 2)
           (register-sign-source! pane "c" 1)
           (set-signs! pane "a" (list (hashmap (make-default-comparator) 'line 0 'text "3" 'scope "sc")))
           (set-signs! pane "b" (list (hashmap (make-default-comparator) 'line 0 'text "2" 'scope "sc")))
           (set-signs! pane "c" (list (hashmap (make-default-comparator) 'line 0 'text "1" 'scope "sc")))"#,
    );

    let signs = pane_signs(&ed, pid);
    let line_signs = &signs[&hume_rope::line::ContentLine::new(0)];
    assert_eq!(
        line_signs.len(),
        2,
        "always:2 pins exactly two slots; the third registered source (rank 2) doesn't fit"
    );
    assert_eq!(&*line_signs[0].text, "3", "rank 0 (highest priority)");
    assert_eq!(&*line_signs[1].text, "2", "rank 1");
    assert!(
        line_signs.iter().all(|s| &*s.text != "1"),
        "\"c\" (rank 2, past the always:2 cutoff) must not appear anywhere, \
         not wrapped into slot 0"
    );
}

// ── Signs outside the view ────────────────────────────────────────────────────

/// 80 numbered lines, the cursor on line 0 and the view on it, with one sign
/// on line 60.
fn sign_below_the_view() -> (Editor, PaneId) {
    let mut ed = open_headless(None);
    type_text(&mut ed, &numbered_lines(80));
    seek_to_line(&mut ed, 0);
    let bid = ed.focused_buffer_id();
    let scope = ed.view.registry.intern("error");
    let decorations = &mut ed.state.config.decorations;
    decorations.register_sign_source("linter".to_owned(), bid, 0);
    decorations.set_signs(
        "linter".to_owned(),
        bid,
        vec![hume_decorations::SignEntry {
            line: hume_rope::line::ContentLine::new(60),
            text: "!".into(),
            scope,
        }],
    );
    let pid = ed.view.focused_pane();
    render(&mut ed);
    (ed, pid)
}

/// The column's width decides where lines wrap, so scrolling must not
/// change it.
#[test]
fn an_auto_sign_column_keeps_its_width_as_the_sign_scrolls_into_view() {
    let (mut ed, pid) = sign_below_the_view();
    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).overrides.gutter_signs =
        Some(SignColumnConfig::parse("auto").unwrap());

    render(&mut ed);
    let above = sign_column_width(&ed, pid);
    seek_to_line(&mut ed, 60);
    render(&mut ed);

    // One slot and its padding cell.
    assert_eq!((above, sign_column_width(&ed, pid)), (2, 2));
}

#[test]
fn the_frame_of_a_jump_draws_the_signs_of_the_lines_it_shows() {
    let (mut ed, pid) = sign_below_the_view();

    seek_to_line(&mut ed, 60);
    render(&mut ed);

    let signs = pane_signs(&ed, pid);
    let line = hume_rope::line::ContentLine::new(60);
    assert_eq!(
        signs
            .get(&line)
            .map(|signs| signs.iter().map(|sign| &*sign.text).collect::<Vec<_>>()),
        Some(vec!["!"])
    );
}

// ── Registration across a text reset ──────────────────────────────────────────

/// Defines `:claim`, which registers the `"linter"` sign source for its
/// buffer once, and `:place`, which sets one sign on line 0 without
/// registering again.
fn define_claim_and_place(ed: &mut Editor, tmp: &std::path::Path, extra: &str) {
    run(
        ed,
        tmp,
        &format!(
            r#"(define-typed-command! "claim" "" (lambda (pane)
                 (register-sign-source! pane "linter" 1)))
               (define-typed-command! "place" "" (lambda (pane)
                 (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "sc")))))
               {extra}"#
        ),
    );
}

/// The sign `:place` set on line 0 shows, and nothing was logged.
fn assert_placed(ed: &mut Editor) {
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.is_empty(),
        "placing a registered source's signs: {log:?}"
    );
    let pid = ed.view.focused_pane();
    render(ed);
    let signs = pane_signs(ed, pid);
    assert_eq!(
        signs[&hume_rope::line::ContentLine::new(0)]
            .iter()
            .map(|sign| &*sign.text)
            .collect::<Vec<_>>(),
        ["!"]
    );
}

#[test]
fn a_sign_source_registered_once_survives_a_reload_that_changes_the_text() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("notes.txt");
    std::fs::write(&file, "one\n").unwrap();
    let mut ed = open_headless(Some(file.clone()));
    define_claim_and_place(&mut ed, tmp.path(), "");
    type_cmd(&mut ed, ":claim");

    std::fs::write(&file, "two\n").unwrap();
    ed.execute_typed("e!", None).unwrap();
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "two\n");

    type_cmd(&mut ed, ":place");
    assert_placed(&mut ed);
}

#[test]
fn a_sign_source_registered_once_survives_a_view_replacing_its_text() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    define_claim_and_place(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "report" "" (lambda (pane text)
             (switch-to-buffer! pane (read-only-buffer! "report" text))))"#,
    );
    type_cmd(&mut ed, ":report first");
    type_cmd(&mut ed, ":claim");
    type_cmd(&mut ed, ":report second");
    assert_eq!(ed.doc().text().to_string(), "second\n");

    type_cmd(&mut ed, ":place");
    assert_placed(&mut ed);
}
