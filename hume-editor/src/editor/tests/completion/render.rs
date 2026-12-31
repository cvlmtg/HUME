//! The menu's geometry (`sync_completion_menu_view`/
//! `sync_command_line_views` through `hume_ui::menu::menu_window` +
//! `resolve_menu`), the documentation box beside it, and the three
//! full-frame snapshots.

use super::*;
use crate::editor::settings::CommandCompletion;
use crate::editor::{commands, cursor};
use hume_engine::pane::WrapMode;
use hume_grid::Rect;

// ── Bounds clamp: the menu fits beside the cursor row, or closes ────────────
//
// `MenuOverlay` paints the rect the write side placed, so the write side
// clamps the box into the pane area, clear of the cursor row, and closes
// the session when neither side of that row has room for the box.

/// Opens a completion session with more items than the menu shows:
/// MAX_MENU_ROWS is 10, so 12 items size the box to 10 rows plus its frame.
fn open_twelve_item_session(ed: &mut Editor) {
    let labels: Vec<String> = (0..12).map(|i| format!("item{i}")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    open_completion_session(ed, &labels);
}

/// The terminal row of the focused pane's cursor in the frame `ctx` holds.
fn cursor_screen_row(ed: &Editor, ctx: &hume_engine::pipeline::RenderContext) -> u16 {
    let pane_rect = ed.screen_layout().focused_rect(ed.view.focused_layout());
    let (_, row) = ctx.cursor_content_pos.expect("the cursor is in view");
    pane_rect.y + row
}

/// A terminal too short for the menu on either side of the cursor: the
/// menu shrinks to the room below the cursor row and leaves it visible.
#[test]
fn completion_menu_shrinks_on_a_short_terminal_and_leaves_the_cursor_row_visible() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    open_twelve_item_session(&mut ed);

    let ctx = frame(&mut ed, 40, 6);

    let cursor_row = cursor_screen_row(&ed, &ctx);
    let view = ed.state.views.completion_menu.read();
    let state = view
        .as_ref()
        .expect("the menu has room below the cursor row");
    assert!(!state.rows.is_empty(), "the menu still shows rows");
    assert!(
        !(state.rect.y..state.rect.bottom()).contains(&cursor_row),
        "menu rows {:?} cover the cursor row {cursor_row}",
        state.rect.y..state.rect.bottom()
    );
}

/// A 6-row terminal leaves 5 pane rows. With the cursor on the middle one,
/// neither side of it has room for a frame around one row, so the session
/// closes as Esc closes it and the cursor row stays uncovered.
#[test]
fn completion_menu_with_no_room_beside_the_cursor_row_closes() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    ed.feed_key(key_enter());
    ed.feed_key(key_enter());
    open_twelve_item_session(&mut ed);
    assert!(ed.state.input.buffer_completion().is_some(), "sanity: open");

    let ctx = frame(&mut ed, 40, 6);

    assert_eq!(cursor_screen_row(&ed, &ctx), 2, "sanity: the middle row");
    assert!(ed.state.input.buffer_completion().is_none());
    assert!(ed.state.views.completion_menu.read().is_none());
}

/// Two rows above the statusline have no room for the `:` line's menu. The
/// session stays open undrawn, so each Tab writes the next candidate into
/// the line, where it can be seen.
#[test]
fn command_line_completion_with_no_room_above_the_statusline_cycles_in_the_line() {
    let mut ed = open_headless(None);
    command_line(&mut ed, "w");
    ed.handle_key(key_tab());
    assert_eq!(minibuf_input(&ed), "write", "sanity: the first candidate");

    frame(&mut ed, 40, 3);

    assert!(ed.state.input.minibuf_completion().is_some());
    assert!(ed.state.views.minibuf_completion.read().is_none());
    ed.handle_key(key_tab());
    assert_eq!(minibuf_input(&ed), "write-all");
}

/// Opens a `'scrollable` popup at the cursor the way a late hover response
/// does: straight through the host, with no key that would close it.
fn land_scrollable_popup(ed: &mut Editor) {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::UiWrites;

    let pane = focused_pane(ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.popup_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        "hi".to_string(),
        hume_scripting::host::PopupKind::Scrollable,
        hume_core::PopupLayout::Cursor,
        None,
    )
    .unwrap();
    assert!(ed.state.input.popup().is_some(), "sanity: the popup landed");
}

/// A popup passes every key but Ctrl-d/u to the `:` prompt under it, so the
/// prompt stays shown.
#[test]
fn a_popup_over_the_command_line_keeps_the_prompt_shown() {
    let mut ed = open_headless(None);
    command_line(&mut ed, "w");

    land_scrollable_popup(&mut ed);

    assert!(ed.state.minibuf().is_some());
}

/// A popup landing over the `:` prompt leaves its completion menu open and
/// drawn.
#[test]
fn a_popup_over_the_command_line_keeps_its_completion_open() {
    let mut ed = open_headless(None);
    ed.state.settings.command_completion = CommandCompletion::FirstCandidate;
    command_line(&mut ed, "w");
    ed.handle_key(key_tab());
    assert!(
        ed.state.input.minibuf_completion().is_some(),
        "sanity: open"
    );

    land_scrollable_popup(&mut ed);
    frame(&mut ed, 80, 24);

    assert!(ed.state.input.minibuf_completion().is_some());
    assert!(ed.state.views.minibuf_completion.read().is_some());
}

/// In the lower of two stacked panes, a menu with no room in its own pane
/// opens over the pane above instead of over the line being typed.
#[test]
fn completion_menu_in_a_short_lower_pane_spills_over_the_pane_above() {
    let mut ed = open_headless(None);
    ed.execute_typed("split", None).unwrap();
    ed.feed_key(key('i'));
    open_twelve_item_session(&mut ed);

    let ctx = frame(&mut ed, 40, 20);

    let screen = ed.screen_layout();
    let pane_rect = screen.focused_rect(ed.view.focused_layout());
    let pane_area = screen.pane_area();
    let cursor_row = cursor_screen_row(&ed, &ctx);
    let view = ed.state.views.completion_menu.read();
    let rect = view.as_ref().expect("the menu is open").rect;
    assert!(
        rect.y < pane_rect.y,
        "menu top {} is below the focused pane's top {}",
        rect.y,
        pane_rect.y
    );
    assert!(rect.y >= pane_area.y && rect.bottom() <= pane_area.bottom());
    assert!(
        !(rect.y..rect.bottom()).contains(&cursor_row),
        "menu rows {:?} cover the cursor row {cursor_row}",
        rect.y..rect.bottom()
    );
}

/// In an unwrapped pane, a token longer than the pane scrolls its own start
/// out of view to the left. The menu anchored there cannot be drawn, so the
/// session closes as Esc closes it.
#[test]
fn completion_menu_whose_anchor_scrolls_out_of_view_closes() {
    let mut ed = open_headless(None);
    pin_no_wrap(&mut ed);
    ed.feed_key(key('i'));
    let token = "x".repeat(50);
    type_chars(&mut ed, &token);
    open_completion_session(&mut ed, &[&format!("{token}yz")]);
    assert!(ed.state.input.buffer_completion().is_some(), "sanity: open");

    frame(&mut ed, 40, 10);

    let pid = ed.view.focused_pane();
    assert!(
        ed.pane_viewport(pid).horizontal_offset().get() > 0,
        "premise: the view scrolled right, past the token's start"
    );
    assert!(ed.state.input.buffer_completion().is_none());
    assert!(ed.state.views.completion_menu.read().is_none());
}

#[test]
fn completion_menu_clamps_to_a_narrow_pane_instead_of_vanishing() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    open_completion_session(
        &mut ed,
        &["a_very_long_candidate_label_that_overflows_the_pane"],
    );

    frame(&mut ed, 20, 8);

    let pane_rect = ed.screen_layout().focused_rect(ed.view.focused_layout());
    let view = ed.state.views.completion_menu.read();
    let state = view
        .as_ref()
        .expect("popup must render clamped, not vanish");
    assert!(state.rect.width <= pane_rect.width);
}

#[test]
fn minibuf_completion_sits_on_the_command_line_over_the_drawer() {
    let mut ed = open_headless(None);
    type_cmd(&mut ed, ":ls");
    ed.feed_key(key(':'));
    ed.feed_key(key('w'));
    ed.feed_key(key_tab());

    frame(&mut ed, 40, 20);

    assert!(ed.state.input.drawer().is_some(), "the drawer stays open");
    let view = ed.state.views.minibuf_completion.read();
    let state = view.as_ref().expect("the `:` menu is open");
    // The command line is the terminal's last row.
    assert_eq!(state.rect.bottom(), 19);
}

// ── Snapshots ─────────────────────────────────────────────────────────────────

/// The Insert-mode menu with `completion-docs` off: two columns (`label`,
/// then `detail` right-aligned), sized to its visible rows.
#[test]
fn menu_appears_with_top_items_after_the_source_answers() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.state.settings.completion_docs = false;
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list (hashmap (make-default-comparator) "label" "foo" "detail" "fn")
                 (hashmap (make-default-comparator) "label" "foobar")
                 (hashmap (make-default-comparator) "label" "food" "detail" "field"))"#,
    );

    frame(&mut ed, 40, 8);
    let snap = render_snapshot::render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 8));
    insta::assert_snapshot!(snap);
}

/// The `:` line's popup renders through the same generic menu path as every
/// other menu-shaped overlay, above the statusline.
#[test]
fn minibuf_completion_popup_renders_above_the_statusline() {
    // `Editor::open`, not `editor_from`: `Editor::for_testing` never goes
    // through `build_pane`, so no overlay providers are registered and the
    // popup would silently not paint.
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();

    // "w" matches exactly three canonical command names: write, write-all,
    // write-quit. An alias matches only whole, so this candidate set is
    // stable against new commands.
    ed.feed_key(key(':'));
    ed.feed_key(key('w'));
    ed.feed_key(key_tab());

    let snap = render_snapshot::render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 10));
    insta::assert_snapshot!(snap);
}

// ── Documentation box ────────────────────────────────────────────────────────

const DOCUMENTED: &str = r#"(list (hashmap (make-default-comparator) "label" "foo" "detail" "fn foo()" "documentation" "Does foo.")
                                (hashmap (make-default-comparator) "label" "foobar" "documentation" "Does foobar."))"#;

fn doc_box(ed: &Editor) -> Option<(Rect, Vec<String>)> {
    let view = ed.state.views.completion_doc.read();
    let state = view.as_ref()?;
    Some((
        state.rect,
        state.rows.lines.texts()[state.rows.visible.clone()].to_vec(),
    ))
}

fn menu_rect(ed: &Editor) -> Rect {
    ed.state
        .views
        .completion_menu
        .read()
        .as_ref()
        .expect("menu showing")
        .rect
}

/// The selected candidate's `detail`, then its documentation, in a box to
/// the right of the menu.
#[test]
fn doc_box_appears_right_of_the_menu_for_the_selected_candidate() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);

    frame(&mut ed, 60, 16);
    let snap = render_snapshot::render_to_styled_string(&mut ed, Rect::new(0, 0, 60, 16));
    insta::assert_snapshot!(snap);
}

#[test]
fn doc_box_follows_the_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);
    frame(&mut ed, 60, 16);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines, ["fn foo()", "", "Does foo."]);

    ed.feed_key(key_tab());
    frame(&mut ed, 60, 16);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines, ["Does foobar."]);
}

/// Going back to a candidate reuses the box built for it, markdown parse
/// included.
#[test]
fn doc_box_content_is_built_once_per_candidate() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);
    frame(&mut ed, 60, 16);
    for _ in 0..3 {
        ed.feed_key(key_tab());
        frame(&mut ed, 60, 16);
    }
    let builds = ed
        .state
        .input
        .find::<crate::editor::input_stack::BufferCompletionLayer>()
        .map(|layer| layer.doc_builds());
    assert_eq!(builds, Some(2));
}

/// The box's content bakes the theme's colors in, so a theme change builds
/// it again. Checked by object identity: every build allocates its own
/// wrapped lines, styled or plain.
#[test]
fn doc_box_content_is_rebuilt_after_a_theme_reload() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.state.dirs = repo_runtime_dirs();
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);
    let doc_lines = |ed: &Editor| {
        ed.state
            .views
            .completion_doc
            .read()
            .as_ref()
            .map(|state| std::sync::Arc::clone(&state.rows.lines))
    };
    frame(&mut ed, 60, 16);
    let first = doc_lines(&ed).expect("doc box showing");

    let fp = FocusedPane::current(&ed.view);
    commands::typed_theme(&mut ed, fp, Some("gruvbox")).expect(":theme gruvbox must succeed");
    frame(&mut ed, 60, 16);
    let second = doc_lines(&ed).expect("doc box still showing");
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
}

#[test]
fn doc_box_flips_left_of_a_menu_near_the_right_edge() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    run(
        &mut ed,
        tmp.path(),
        &completion_source("test", DOCUMENTED, ""),
    );
    ed.feed_key(key('i'));
    type_chars(&mut ed, &format!("{} ", "x".repeat(40)));
    trigger_completion(&mut ed);

    frame(&mut ed, 60, 8);
    let (rect, _) = doc_box(&ed).expect("doc box showing");
    assert_eq!(rect.right(), menu_rect(&ed).x);
    assert_eq!(rect.y, menu_rect(&ed).y);
}

#[test]
fn no_doc_box_without_room_beside_the_menu() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);

    frame(&mut ed, 30, 8);
    assert!(
        ed.state.views.completion_menu.read().is_some(),
        "sanity: menu showing"
    );
    assert_eq!(doc_box(&ed), None);
}

/// With no room for the box, the menu keeps `detail` rather than drop it.
#[test]
fn menu_shows_detail_when_the_doc_box_has_no_room() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);

    frame(&mut ed, 30, 8);
    assert_eq!(doc_box(&ed), None);
    let menu = ed.state.views.completion_menu.read();
    let lines: Vec<_> = menu
        .as_ref()
        .expect("menu showing")
        .rows
        .iter()
        .map(hume_ui::list_row::ListRow::text)
        .collect();
    assert!(
        lines.iter().any(|line| line.contains("fn foo()")),
        "menu lines: {lines:?}"
    );
}

/// With `completion-docs` on, `detail` shows in the box, never in the menu.
#[test]
fn menu_leaves_detail_to_the_doc_box() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);

    frame(&mut ed, 60, 16);
    let menu = ed.state.views.completion_menu.read();
    let lines: Vec<_> = menu
        .as_ref()
        .expect("menu showing")
        .rows
        .iter()
        .map(hume_ui::list_row::ListRow::text)
        .collect();
    assert!(lines.iter().all(|line| !line.contains("fn foo()")));
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines, ["fn foo()", "", "Does foo."]);
}

#[test]
fn doc_box_shows_a_detail_without_documentation() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list (hashmap (make-default-comparator) "label" "foo" "detail" "fn foo()"))"#,
    );

    frame(&mut ed, 60, 8);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines, ["fn foo()"]);
}

#[test]
fn no_doc_box_for_a_candidate_without_detail_or_documentation() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list (hashmap (make-default-comparator) "label" "foo"))"#,
    );

    frame(&mut ed, 60, 8);
    assert!(
        ed.state.views.completion_menu.read().is_some(),
        "sanity: menu showing"
    );
    assert_eq!(doc_box(&ed), None);
}

#[test]
fn no_doc_box_with_completion_docs_off() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.state.settings.completion_docs = false;
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);

    frame(&mut ed, 60, 8);
    assert!(
        ed.state.views.completion_menu.read().is_some(),
        "sanity: menu showing"
    );
    assert_eq!(doc_box(&ed), None);
}

#[test]
fn doc_box_closes_with_the_menu() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);
    frame(&mut ed, 60, 8);
    assert!(doc_box(&ed).is_some(), "sanity: doc box showing");

    ed.feed_key(key_esc());
    frame(&mut ed, 60, 8);
    assert_eq!(doc_box(&ed), None);
}

/// Two candidates, the first with 20 documentation lines: more than the box
/// shows in a 60x30 frame.
fn long_doc_items() -> String {
    format!(
        r#"(list (hashmap (make-default-comparator) "label" "foo" "documentation" "{}") (hashmap (make-default-comparator) "label" "foobar"))"#,
        popup_lines(20)
    )
}

fn doc_box_inner_height(ed: &Editor) -> usize {
    ed.state
        .views
        .completion_doc
        .read()
        .as_ref()
        .expect("doc box showing")
        .inner_height()
}

#[test]
fn ctrl_d_and_ctrl_u_scroll_the_doc_box() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), &long_doc_items());
    frame(&mut ed, 60, 30);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines[0], "line0");
    let inner = doc_box_inner_height(&ed);
    assert!(inner < 20, "sanity: the box cuts the documentation off");
    let before = state(&ed);

    ed.feed_key(key_ctrl('d'));
    frame(&mut ed, 60, 30);
    let (_, lines) = doc_box(&ed).expect("doc box still showing");
    assert_eq!(lines[0], format!("line{}", inner / 2));
    assert_eq!(selected_row(&ed), 0);
    assert_eq!(state(&ed), before);

    ed.feed_key(key_ctrl('u'));
    frame(&mut ed, 60, 30);
    let (_, lines) = doc_box(&ed).expect("doc box still showing");
    assert_eq!(lines[0], "line0");
}

#[test]
fn ctrl_d_stops_the_doc_box_at_its_end() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), &long_doc_items());
    frame(&mut ed, 60, 30);

    for _ in 0..20 {
        ed.feed_key(key_ctrl('d'));
        frame(&mut ed, 60, 30);
    }
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines.last().map(String::as_str), Some("line19"));

    ed.feed_key(key_ctrl('u'));
    frame(&mut ed, 60, 30);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_ne!(lines.last().map(String::as_str), Some("line19"));
}

#[test]
fn doc_box_scroll_resets_when_the_selection_moves() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), &long_doc_items());
    frame(&mut ed, 60, 30);
    ed.feed_key(key_ctrl('d'));
    frame(&mut ed, 60, 30);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_ne!(lines[0], "line0", "sanity: scrolled");

    ed.feed_key(key_tab());
    frame(&mut ed, 60, 30);
    ed.feed_key(key_shift_tab());
    frame(&mut ed, 60, 30);
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines[0], "line0");
}

#[test]
fn ctrl_d_after_tab_before_a_frame_scrolls_the_newly_selected_doc() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    let items = format!(
        r#"(list (hashmap (make-default-comparator) "label" "foo" "documentation" "Does foo.")
                 (hashmap (make-default-comparator) "label" "foobar" "documentation" "{}"))"#,
        popup_lines(20)
    );
    insert_with_source(&mut ed, tmp.path(), &items);
    frame(&mut ed, 60, 30);

    // A macro's replay settles after each key and draws no frame.
    ed.feed_key(key_tab());
    ed.settle();
    ed.feed_key(key_ctrl('d'));

    frame(&mut ed, 60, 30);
    let inner = doc_box_inner_height(&ed);
    assert!(inner < 20, "setup: the box cuts the documentation off");
    let (_, lines) = doc_box(&ed).expect("doc box showing");
    assert_eq!(lines[0], format!("line{}", inner / 2));
}

#[test]
fn ctrl_d_on_a_doc_box_that_fits_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    insert_with_source(&mut ed, tmp.path(), DOCUMENTED);
    frame(&mut ed, 60, 16);
    let before = state(&ed);

    ed.feed_key(key_ctrl('d'));
    frame(&mut ed, 60, 16);
    let (_, lines) = doc_box(&ed).expect("doc box still showing");
    assert_eq!(lines, ["fn foo()", "", "Does foo."]);
    assert_eq!(selected_row(&ed), 0);
    assert_eq!(state(&ed), before);
}

/// The fence around `detail` names the buffer's language, so the markdown
/// grammar highlights it as that language's code.
#[test]
fn doc_box_fences_detail_in_the_buffers_language() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    let rust = ed
        .state
        .config
        .languages
        .register_identity("rust", &["rs"], &[], &[])
        .unwrap();
    run(
        &mut ed,
        tmp.path(),
        &completion_source(
            "test",
            r#"(list (hashmap (make-default-comparator) "label" "foo" "detail" "fn foo()"
                            "documentation" (hashmap (make-default-comparator) "kind" "markdown" "value" "Does foo.")))"#,
            "",
        ),
    );
    let bid = ed.focused_buffer_id();
    ed.set_buffer_language_explicit(
        bid,
        Some(rust),
        hume_core::Behalf::Own(hume_core::ConfigOrigin::User),
    )
    .expect_open();
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);

    frame(&mut ed, 60, 10);
    let view = ed.state.views.completion_doc.read();
    let state = view.as_ref().expect("doc box showing");
    assert_eq!(
        state.rows.lines.texts(),
        ["```rust", "fn foo()", "```", "", "Does foo."]
    );
}

/// Markdown documentation is highlighted, its `detail` fenced above it.
#[test]
fn markdown_documentation_is_highlighted_below_a_fenced_detail() {
    test_fixtures::require_grammars(&["markdown"]);
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    register_markdown(&mut ed);
    insert_with_source(
        &mut ed,
        tmp.path(),
        r##"(list (hashmap (make-default-comparator) "label" "foo" "detail" "fn foo()"
                        "documentation" (hashmap (make-default-comparator) "kind" "markdown" "value" "# Foo")))"##,
    );

    frame(&mut ed, 60, 10);
    let view = ed.state.views.completion_doc.read();
    let state = view.as_ref().expect("doc box showing");
    assert_eq!(
        state.rows.lines.texts(),
        ["```", "fn foo()", "```", "", "# Foo"]
    );
    assert!(
        state.rows.lines.styled().is_some(),
        "markdown content is styled"
    );
}

/// Markdown documentation goes through the markdown text formatter, once per
/// text: going back to a candidate shows the format its text got first.
#[test]
fn markdown_documentation_is_formatted_once_per_text() {
    test_fixtures::require_grammars(&["markdown"]);
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    register_markdown(&mut ed);
    // Each call draws its own count before the text.
    insert_with_source_and(
        &mut ed,
        tmp.path(),
        r##"(list (hashmap (make-default-comparator) "label" "foo" "documentation" (hashmap (make-default-comparator) "kind" "markdown" "value" "*a*"))
                  (hashmap (make-default-comparator) "label" "foobar" "documentation" (hashmap (make-default-comparator) "kind" "markdown" "value" "*b*")))"##,
        r#"(define calls 0)
           (register-text-formatter! "markdown" (lambda (text parsed)
             (set! calls (+ calls 1))
             (hashmap (make-default-comparator) 'conceals (list (hashmap (make-default-comparator) 'start-char 0 'end-char 0 'text (number->string calls))))))"#,
    );
    let mut shown = Vec::new();
    for _ in 0..4 {
        frame(&mut ed, 60, 10);
        shown.push(doc_box(&ed).expect("doc box showing").1);
        ed.feed_key(key_tab());
    }
    assert_eq!(shown, [["1*a*"], ["2*b*"], ["1*a*"], ["2*b*"]]);
    assert_eq!(error_log(&ed), Vec::<String>::new());
}

// ── The anchor reuses the scroll pass's cached cursor cell ──────────────────
//
// `popup_placement` takes a fast path when its anchor is the focused
// cursor: it reuses `ctx.cursor_content_pos` from `scroll_into_view` instead
// of re-walking the display-line list. The test compares the reused cell
// with a full, independent walk in wrap mode, since a wrong cached cell
// misplaces the popup without panicking.

#[test]
fn completion_popup_anchor_matches_an_independent_content_pos_walk_when_wrapped() {
    let mut ed = open_headless(None);
    let pid = ed.view.focused_pane();
    pin_wrap(&mut ed, WrapMode::Soft { width: 6 });

    ed.feed_key(key('i'));
    type_chars(&mut ed, "abcdefghijklmnopqrstuvwxyz0123456789");
    // A non-word char right before triggering: the word token is empty and
    // starts at the cursor, so the anchor and the cursor agree and
    // `popup_placement` takes its fast path. Still many display lines into
    // the wrapped text.
    ed.feed_key(key(';'));
    open_completion_session(&mut ed, &["candidate"]);

    // Ample room on every side: no flip, no clamp, so the popup's (x, y) is
    // exactly (anchor_x, anchor_y + 1).
    frame(&mut ed, 80, 24);

    let (x, y) = {
        let view = ed.state.views.completion_menu.read();
        let state = view.as_ref().expect("popup must be showing");
        (state.rect.x, state.rect.y)
    };

    // Re-derive the cell independently via a fresh `DisplayLineMap`
    // and `cursor::content_pos`, bypassing `ctx.cursor_content_pos`.
    let anchor = ed
        .state
        .input
        .buffer_completion()
        .unwrap()
        .menu_anchor(ed.doc().text())
        .unwrap();
    let pane_rect = ed.screen_layout().focused_rect(ed.view.focused_layout());
    let size = ed.pane_size(pid);
    let gutter_w = ed
        .state
        .pane_geometry(&ed.view, pid, size, ed.state.gutter_inputs(&ed.view, pid))
        .gutter_width;
    let Editor { state, view, .. } = &mut ed;
    let crate::editor::settle::SettledView {
        mut dlm,
        viewport: vp,
        rows,
        ..
    } = crate::editor::settle::settled_pane_rows(state, view, pid, size);
    let rows = rows.expect("the pane has rows");
    let (content_x, row) = cursor::content_pos(&rows, vp, &mut dlm, anchor).expect("visible");
    let expected_x = content_x + gutter_w + pane_rect.x;
    let expected_y = row + pane_rect.y + 1;

    assert_eq!((x, y), (expected_x, expected_y));
}
