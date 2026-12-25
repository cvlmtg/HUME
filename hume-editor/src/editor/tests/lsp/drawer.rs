// Bottom drawer: (drawer-show-list!
// (map (lambda (row) (cons row row)) items) on-select) / (drawer-close!), the Ctrl-d/Ctrl-u single-step input
// handling in `drawer_input`, and the engine chrome band (see `hume-engine`'s
// `pane_area_*` tests for the partition math itself).

use hume_grid::Rect;
use std::path::Path;

use super::*;
use hume_engine::pipeline::RenderContext;
use hume_ui::list_row::ListRow;

/// Each row's text, `None` for a row not rendered yet.
/// Each row's text as the drawer lists it, `None` for a row not rendered.
fn row_texts(rows: &crate::editor::input_stack::DrawerRows) -> Vec<Option<&str>> {
    rows.listed()
        .into_iter()
        .map(|row| row.map(ListRow::text))
        .collect()
}

fn arm_three_items(ed: &mut Editor, tmp: &Path) {
    run(
        ed,
        tmp,
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "one.rs:1" "two.rs:2" "three.rs:3"))
               (lambda (row tok) (log! 'info (text-of row))))))"#,
    );
    type_cmd(ed, ":go");
}

// ── drawer-show-list! / drawer-close! ─────────────────────────────────────────

/// Enter hands `on-select` the selected row's payload, as a picker does.
#[test]
fn enter_passes_the_selected_rows_payload() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (list (cons "one" 'first) (cons "two" 'second))
               (lambda (row tok) (log! 'info (symbol->string row))))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.feed_key(key_ctrl('d'));
    ed.feed_key(key_enter());
    ed.settle();

    assert_eq!(ed.state.status_msg.text(), Some("second"));
}

/// A row is a `(display . payload)` pair; a bare string raises.
#[test]
fn a_bare_string_row_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (list "one") (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(ed.state.input.drawer().is_none());
    assert!(
        error_log(&ed)
            .iter()
            .any(|e| e.contains("(display . payload)")),
        "got: {:?}",
        error_log(&ed)
    );
}

#[test]
fn drawer_show_list_populates_model_and_view() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    assert!(ed.state.input.drawer().is_some());
    assert_eq!(drawer_rows(&ed), vec!["one.rs:1", "two.rs:2", "three.rs:3"]);
    render(&mut ed);
    assert_eq!(
        ed.state.views.drawer.read().as_ref().unwrap().selected_row,
        Some(0)
    );
}

fn open_with_selected(ed: &mut Editor, tmp: &Path, rows: usize, selected: usize) {
    run(
        ed,
        tmp,
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (drawer-show-list! pane (map (lambda (row) (cons row row)) (map text-of (iota {rows})))
                   (lambda (row tok) (if #f #f)) #:selected {selected})))"#
        ),
    );
    type_cmd(ed, ":go");
}

/// The text of each row the drawer view paints, `None` for a row not
/// rendered yet.
fn view_texts(ed: &Editor) -> Vec<Option<String>> {
    let guard = ed.state.views.drawer.read();
    guard
        .as_ref()
        .expect("drawer must be showing")
        .rows
        .iter()
        .map(|row| row.as_ref().map(|row| row.text().to_owned()))
        .collect()
}

#[test]
fn the_drawer_view_holds_only_its_visible_window() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    open_with_selected(&mut ed, tmp.path(), 30, 0);
    frame(&mut ed, 40, 12);
    let visible = hume_ui::drawer::band_visible_rows(30, 12);
    assert!(visible < 30, "setup: the band cannot show every row");
    let window = |from: usize| -> Vec<Option<String>> {
        (from..from + visible)
            .map(|i| Some(i.to_string()))
            .collect()
    };
    assert_eq!(view_texts(&ed), window(0));

    for _ in 0..30 {
        ed.feed_key(key_ctrl('d'));
        frame(&mut ed, 40, 12);
    }
    let scroll = ed.state.input.drawer().expect("the drawer is open").scroll;
    assert!(scroll > 0, "setup: Ctrl-d scrolled the drawer");
    assert_eq!(view_texts(&ed), window(scroll));

    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "refresh" "" (lambda (pane)
             (drawer-show-list! pane (list (cons "replaced" 0)) (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":refresh");
    frame(&mut ed, 40, 12);
    assert_eq!(view_texts(&ed), vec![Some("replaced".to_owned())]);
}

#[test]
fn drawer_show_list_opens_on_the_selected_row() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    open_with_selected(&mut ed, tmp.path(), 3, 2);
    render(&mut ed);

    assert_eq!(
        ed.state.views.drawer.read().as_ref().unwrap().selected_row,
        Some(2)
    );
}

#[test]
fn drawer_show_list_clamps_selected_past_the_end() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    open_with_selected(&mut ed, tmp.path(), 3, 9);
    render(&mut ed);

    assert_eq!(
        ed.state.views.drawer.read().as_ref().unwrap().selected_row,
        Some(2)
    );
}

#[test]
fn drawer_scrolls_a_far_selected_row_into_view() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    ed.resize_terminal(40, 12);
    open_with_selected(&mut ed, tmp.path(), 30, 29);
    let height = ed.view.terminal_area().height;

    ed.state.clamp_drawer_scroll_to_terminal(height);

    let visible = hume_ui::drawer::band_visible_rows(30, height);
    assert!(visible < 30, "setup: the band cannot show every row");
    assert_eq!(ed.state.input.drawer().unwrap().scroll, 30 - visible);
}

/// A drawer opening while a `Scrollable` popup is up must retire the popup
/// first: `DrawerLayer::setup` runs `InputStack::clear_popups` before
/// landing, keeping `PopupLayer`'s "never buried" invariant true. A
/// `Drawer` is non-modal, so nothing else in `drawer-show-list!`'s own gate
/// (`is_settled_for`) would otherwise stop it landing directly above the
/// popup.
///
/// Calls `EditorHostImpl::drawer_show_list` directly rather than typing a
/// `:` command to trigger it. Entering Command mode for the keystroke
/// itself would clear the popup via `push_mode_layer`'s own unconditional
/// clear, before `drawer-show-list!` ever ran, masking exactly the
/// behavior this test exists to pin.
#[test]
fn drawer_show_list_over_a_live_popup_clears_it() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::{PopupKind, UiWrites};

    let mut ed = editor_from("-[x]>abcdefgh\n");
    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.popup_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        "hi".to_string(),
        PopupKind::Scrollable,
        hume_core::PopupLayout::Cursor,
        None,
    )
    .expect("popup-show! must succeed");
    assert!(ed.state.input.popup().is_some(), "sanity: popup open");

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.drawer_show_list(
        hume_scripting::host::FocusedHandle::for_test(pane),
        drawer_items(&["one"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
        0,
        hume_core::TruncateEnd::Tail,
    )
    .expect("drawer-show-list! must succeed");

    assert!(ed.state.input.drawer().is_some(), "the drawer opened");
    assert!(
        ed.state.input.popup().is_none(),
        "the popup must be cleared, not buried, when the drawer lands above it"
    );
}

/// Same async-staleness rule as `drawer_show_list_from_insert_…` below,
/// triggered the other way: the mode layer is still `Base`, but a picker
/// landed on top of it while the references response was in flight.
/// `drawer-show-list!` must not bury a picker under a drawer it never asked
/// for. It drops silently, same as the mode-changed case.
#[test]
fn drawer_show_list_drops_silently_when_a_picker_is_open() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_core::Severity;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    open_test_picker(&mut ed, &[]);

    let traces_before = ed
        .state
        .message_log
        .entries()
        .filter(|e| e.severity == Severity::Trace)
        .count();

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let result = host.drawer_show_list(
        hume_scripting::host::FocusedHandle::for_test(pane),
        drawer_items(&["a"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
        0,
        hume_core::TruncateEnd::Tail,
    );
    assert!(
        result.is_ok(),
        "a stale async response must never error: it would abort the whole call batch"
    );
    assert!(
        ed.state.input.drawer().is_none(),
        "must not have opened above the picker"
    );
    assert_eq!(
        ed.state
            .message_log
            .entries()
            .filter(|e| e.severity == Severity::Trace)
            .count(),
        traces_before + 1,
        "must log a Trace entry noting the drop"
    );
    assert!(ed.state.input.picker().is_some(), "the picker stays open");
}

/// `push_mode_layer` pushes a new mode layer *above* whatever overlay
/// already sits on `Base`, so `i` while a drawer is open lands `Insert`
/// on top of it (dispatch reaches `Insert`, not the drawer, for every key
/// typed), and `Esc` ending Insert truncates only its own layer, leaving
/// the drawer exactly where it was: still open, still driving Ctrl-d/
/// Ctrl-u and the rest of its own keys.
#[test]
fn insert_above_an_open_drawer_then_esc_leaves_the_drawer_fully_functional() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());
    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");

    ed.feed_key(key('i'));
    assert_eq!(
        ed.state.mode(),
        Mode::Insert,
        "i must enter Insert above the drawer"
    );
    ed.feed_key(key('X'));
    assert_eq!(ed.doc().text().to_string(), "Xxabcdefgh\n");

    ed.feed_key(key_esc());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert!(
        ed.state.input.drawer().is_some(),
        "the drawer must have survived the Insert round trip untouched"
    );

    // The drawer must still be driving its own keys, not just present.
    ed.feed_key(key_ctrl('d'));
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        1,
        "Ctrl-d must still move the drawer's selection"
    );
}

/// `drawer-show-list!` from Insert never errors (it would abort the whole
/// `run_call_batch` a real async callback is batched into) but is not a
/// silent no-op either: same as the menu's own rule, checked the other
/// way: the mode layer itself has moved, rather than the stack above it.
/// Logs a `Warning` naming the mode that refused it, whether it's a benign
/// timing issue (a references response landing after the user left
/// Normal) or a plugin calling it from a mode that was never going to
/// accept it.
#[test]
fn drawer_show_list_from_insert_warns_instead_of_opening() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_core::Severity;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    ed.feed_key(key('i')); // enter Insert mode
    assert_eq!(ed.state.mode(), hume_engine::types::EditorMode::Insert);

    let warnings_before = ed
        .state
        .message_log
        .entries()
        .filter(|e| e.severity == Severity::Warning)
        .count();

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let result = host.drawer_show_list(
        hume_scripting::host::FocusedHandle::for_test(pane),
        drawer_items(&["a"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
        0,
        hume_core::TruncateEnd::Tail,
    );
    assert!(
        result.is_ok(),
        "a mode-layer race must never error: it would abort the whole call batch"
    );
    assert!(
        ed.state.input.drawer().is_none(),
        "must not have opened while the mode layer isn't Base"
    );
    let warnings: Vec<_> = ed
        .state
        .message_log
        .entries()
        .filter(|e| e.severity == Severity::Warning)
        .collect();
    assert_eq!(
        warnings.len(),
        warnings_before + 1,
        "must log a Warning entry naming the drop"
    );
    assert!(
        warnings.last().unwrap().text.contains("insert"),
        "the warning must name the mode that refused it, got: {:?}",
        warnings.last().unwrap().text
    );
}

// ── clamp_drawer_scroll_to_terminal ───────────────────────────────────────

/// A list that shrinks while `scroll` is still positioned deep into a
/// longer one it no longer matches must not leave `scroll` past the point
/// where a full window of content remains. Otherwise `DrawerWidget::render`'s
/// `.skip(scroll).take(visible)` paints mostly blank rows below a handful of
/// real ones. Pokes a stale `scroll` directly rather than shrinking a real
/// list first: the clamp only reads the drawer's *current* `items.len()` and
/// the terminal geometry, so a synthetic stale value exercises the same
/// path as an actual refresh would (`unix/lsp_diagnostics_nav.rs`'s
/// `drawer_scroll_is_reclamped_when_the_severity_floor_shrinks_the_list` is
/// this same clamp's end-to-end version, through a real diagnostics
/// refresh).
#[test]
fn clamp_drawer_scroll_to_terminal_caps_scroll_when_the_list_shrinks() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());
    ed.resize_terminal(40, 12);

    {
        let drawer = ed
            .state
            .input
            .find_mut::<crate::editor::input_stack::DrawerLayer>()
            .expect("sanity: drawer open");
        drawer.selected = 2;
        drawer.scroll = 12;
    }

    ed.state
        .clamp_drawer_scroll_to_terminal(ed.view.terminal_area().height);

    assert_eq!(
        ed.state.input.drawer().unwrap().scroll,
        0,
        "all 3 items fit inside a 40x12 terminal's band, so scroll must be \
         pulled back to 0, not left pointing past the list"
    );
}

#[test]
fn drawer_close_calls_the_callback_once_with_false_and_the_drawers_token() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(&mut ed, tmp.path(), super::menu::OWN_TOKEN_PROBE);
    run(
        &mut ed,
        tmp.path(),
        r##"(define-typed-command! "open-and-close" "" (lambda (pane)
             (set! *tok* (drawer-show-list! pane (list (cons "a" "a") (cons "b" "b")) probe))
             (drawer-close! *tok*)))"##,
    );
    type_cmd(&mut ed, ":open-and-close");
    ed.settle();

    assert!(ed.state.input.drawer().is_none());
    assert!(ed.state.views.drawer.read().is_none());
    assert_eq!(warning_log(&ed), ["#f:own"]);
}

/// A token that doesn't name the open drawer must leave it completely
/// untouched. That is the mechanism that stops a diagnostics refresh from reaching
/// a references drawer that has since replaced it (or vice versa): each
/// plugin only ever calls with the token *its own* `drawer-show-list!`
/// returned, and Rust checks it before acting.
#[test]
fn drawer_close_with_a_mismatched_token_leaves_it_open() {
    use crate::editor::host_impl::EditorHostImpl;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    open_drawer_via_host(&mut ed, &["a"]);

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.drawer_close(hume_core::HostToken::mint()).unwrap();

    assert!(
        ed.state.input.drawer().is_some(),
        "a foreign token must not close someone else's drawer"
    );
    assert!(
        ed.state.config.pending_work.is_empty(),
        "a no-op close must not queue anything either"
    );
}

/// Same mismatch guard for `drawer-update-list!`: must report `#f` and
/// leave the open drawer's rows/callback/selection untouched.
#[test]
fn drawer_update_list_with_a_mismatched_token_is_a_noop_false() {
    use crate::editor::host_impl::EditorHostImpl;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    open_drawer_via_host(&mut ed, &["a", "b"]);

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let applied = host
        .drawer_update_list(
            hume_core::HostToken::mint(),
            drawer_items(&["x"]),
            hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
            Some(0),
        )
        .expect("plain rows name no scope");

    assert!(!applied, "a foreign token must not apply");
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(
        row_texts(&drawer.rows),
        vec![Some("a"), Some("b")],
        "rows must be untouched by a mismatched-token update"
    );
}

/// Same mismatch guard for `drawer-selection`: must report `#f` even
/// though a drawer is open, since it isn't the caller's own.
#[test]
fn drawer_selection_with_a_mismatched_token_reports_none() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::UiReads;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    let token = open_drawer_via_host(&mut ed, &["a"]);

    let _pane = focused_pane(&ed);
    let host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    assert_eq!(
        host.drawer_selection(hume_core::HostToken::mint()),
        None,
        "a foreign token must read as no selection, even though a drawer is open"
    );
    assert_eq!(
        host.drawer_selection(token),
        Some((hume_scripting::Rooted::for_test(marker("a")), 0)),
        "sanity: the real token still reads the real selection"
    );
}

/// `drawer-close!` while the drawer is buried under `Insert` (browsing while
/// editing, `insert_above_an_open_drawer_…` above) is the drawer's *normal*
/// state, not a "wrong widget is active" mistake. It must close the
/// drawer wherever it sits on the stack, same as every Rust-internal
/// retirement (`buffer::disk`/`buffer::lifecycle`'s confirm-on-close checks,
/// `lsp_stop_one`'s own doc) already does, rather than erroring because it
/// isn't `top()`. `truncate` is the only removal op, so this takes `Insert`
/// with it too (same "closing a buried widget takes everything above it"
/// contract `lsp_stop_one` already accepts for a `Completion` a picker has
/// landed on), but unlike that case, an `Insert` session above a drawer is
/// browsing it by coincidence, not depending on it, so `drawer-close!` must
/// excise the drawer and leave the session running rather than take it down
/// as collateral.
///
/// Truncating at the drawer's own ref would sweep the `Insert` layer, and the
/// second keystroke would be lost.
#[test]
fn drawer_close_closes_a_drawer_buried_under_insert_leaving_insert_intact() {
    use crate::editor::host_impl::EditorHostImpl;

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    assert_eq!(ed.state.mode(), Mode::Insert, "sanity: Insert above drawer");
    let token = ed
        .state
        .input
        .drawer()
        .expect("sanity: drawer buried")
        .token();

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.drawer_close(token).unwrap();

    assert!(ed.state.input.drawer().is_none(), "the drawer must be gone");
    assert_eq!(
        ed.state.mode(),
        Mode::Insert,
        "excise leaves the Insert session running: it never asked to depend on the drawer"
    );

    // The session must still be live, not merely un-truncated: typing and
    // leaving Insert normally should commit both characters.
    ed.feed_key(key('Y'));
    ed.feed_key(key_esc());
    assert_eq!(ed.state.mode(), Mode::Normal);
    assert_eq!(
        ed.doc().text().to_string(),
        "XYxabcdefgh\n",
        "both keystrokes typed before and after drawer-close! must have committed"
    );
}

/// A code-action menu opened above an open references drawer (explicitly
/// supported: `DrawerLayer::is_modal` returning `false` is exactly what
/// lets a menu open while the user browses one) is unrelated to, not
/// dependent on, the drawer beneath it, so `drawer-close!` must excise the
/// drawer and leave the menu open and unfired.
#[test]
fn drawer_close_leaves_a_menu_open_when_one_sits_above_it() {
    use crate::editor::host_impl::EditorHostImpl;

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go-drawer" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "one.rs:1")) (lambda (row tok) (if #f #f)))))
           (define-typed-command! "go-menu" "" (lambda (pane)
             (menu-show! pane (list (cons "Extract function" 'extract)) (lambda (choice token) (log! 'info (text-of choice))))))"#,
    );
    type_cmd(&mut ed, ":go-drawer");
    let token = ed
        .state
        .input
        .drawer()
        .expect("sanity: drawer open")
        .token();
    type_cmd(&mut ed, ":go-menu");
    assert!(
        ed.state.input.menu().is_some(),
        "sanity: menu open above the drawer"
    );

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.drawer_close(token).unwrap();
    ed.settle();

    assert!(ed.state.input.drawer().is_none(), "the drawer must be gone");
    assert!(
        ed.state.input.menu().is_some(),
        "the menu must stay open: it is unrelated to the drawer beneath it, not collateral"
    );
    assert_eq!(
        ed.state.status_msg.text(),
        None,
        "the menu's callback must not fire: it has not been answered"
    );
}

// ── Self-replace fires #f to the outgoing callback ───────────────────────────

/// A second `drawer-show-list!` while one is open replaces it, and the
/// outgoing drawer owner must learn its drawer is gone via `#f` (the same
/// shape as `menu-show!`'s own self-replace). The `:diagnostics` drawer
/// refresh relies on this to drop its open-tracking instead of refreshing a
/// dead drawer over someone else's list.
#[test]
fn replace_fires_false_to_the_outgoing_callback() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "a" "b")) (lambda (row tok) (log! 'info (text-of row))))))
           (define-typed-command! "other" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "c")) (lambda (row tok) (log! 'info "second")))))"#,
    );
    // No settle between the two opens: back-to-back shows are the normal
    // self-replace path (see the `Arc` test above). (The second command is
    // named `other`, not `go2`: a trailing digit on a typed command is
    // parsed as a count, which would just re-run `go`.)
    type_cmd(&mut ed, ":go");
    assert!(
        ed.state.status_msg.text().is_none(),
        "opening must not fire the callback"
    );

    type_cmd(&mut ed, ":other");
    ed.settle();

    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "#f",
        "the outgoing drawer's callback must fire with #f on replace"
    );
    assert_eq!(drawer_rows(&ed), vec!["c"]);
}

/// Every drawer callback call carries the token of the drawer that fired,
/// so an owner can tell its own drawer's close from a replaced one's.
const TOKEN_PROBE: &str = r#"(define *tok* #f)
(define *other* #f)
(define (probe row token)
  (log! 'info (string-append (text-of row) ":" (text-of (equal? token *tok*))
                             ":" (text-of (equal? token *other*)))))
(define-typed-command! "go" "" (lambda (pane)
  (set! *tok* (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "a" "b")) probe))))
(define-typed-command! "other" "" (lambda (pane)
  (set! *other* (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "c")) probe))))"#;

#[test]
fn enter_passes_the_drawers_token() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(&mut ed, tmp.path(), TOKEN_PROBE);
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_enter());
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "a:#t:#f");
}

#[test]
fn esc_passes_the_drawers_token() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(&mut ed, tmp.path(), TOKEN_PROBE);
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_esc());
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f:#t:#f");
}

#[test]
fn replace_passes_the_outgoing_drawers_token() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(&mut ed, tmp.path(), TOKEN_PROBE);
    type_cmd(&mut ed, ":go");
    type_cmd(&mut ed, ":other");
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f:#t:#f");
}

// ── drawer-update-list! / drawer-selection ───────────────────────────────────

/// The row an update leaves selected in a drawer opened on row 2 of three:
/// `update` is the Scheme call's arguments after the token.
fn selected_after_update(update: &str) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define (rows . names) (map (lambda (name) (cons name name)) names))
               (define (ignore row tok) (if #f #f))
               (define-typed-command! "go" "" (lambda (pane)
                 (let ((tok (drawer-show-list! pane (rows "a" "b" "c") ignore #:selected 2)))
                   (drawer-update-list! tok {update})
                   (log! 'info (number->string (cdr (drawer-selection tok)))))))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    ed.settle();
    ed.state.status_msg.text().unwrap().to_owned()
}

#[test]
fn drawer_update_list_keeps_the_selected_row_unless_told_one() {
    assert_eq!(
        selected_after_update(r#"(rows "w" "x" "y" "z") ignore"#),
        "2"
    );
    assert_eq!(selected_after_update(r#"(rows "w" "x") ignore"#), "1");
    assert_eq!(
        selected_after_update(r#"(rows "w" "x" "y" "z") ignore #:selected 3"#),
        "3"
    );
    assert_eq!(
        selected_after_update(r#"(rows "w" "x") ignore #:selected 0"#),
        "0"
    );
}

/// `drawer-update-list!` replaces rows + callback in place (no reset to row
/// 0, no `#f` to the outgoing callback: it is a refresh, not a replace),
/// clamps an out-of-range selection, and reports whether it applied.
#[test]
fn update_replaces_rows_callback_and_selection_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define *tok* #f)
           (define-typed-command! "go" "" (lambda (pane)
             (set! *tok* (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "a" "b" "c")) (lambda (row tok) (log! 'info "old"))))))
           (define-typed-command! "sel" "" (lambda ()
             (let ([selection (drawer-selection *tok*)])
               (log! 'info (string-append (car selection) " " (text-of (cdr selection)))))))
           (define-typed-command! "upd" "" (lambda ()
             (log! 'info (text-of (drawer-update-list! *tok* (map (lambda (row) (cons row row)) (list "x" "y"))
               (lambda (row tok) (log! 'info (text-of row))) #:selected 1)))))
           (define-typed-command! "upd-big" "" (lambda ()
             (log! 'info (text-of (drawer-update-list! *tok* (map (lambda (row) (cons row row)) (list "x" "y"))
               (lambda (row tok) (log! 'info (text-of row))) #:selected 99)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();
    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op

    ed.feed_key(key_ctrl('d'));
    type_cmd(&mut ed, ":sel");
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "b 1");
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        1,
        "typing a command must not disturb the drawer selection"
    );

    type_cmd(&mut ed, ":upd");
    ed.settle();
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "#t",
        "update must report it applied"
    );
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(row_texts(&drawer.rows), vec![Some("x"), Some("y")]);
    assert_eq!(
        drawer.selected, 1,
        "caller's selection must be kept, not reset"
    );
    assert_eq!(drawer_rows(&ed), vec!["x", "y"]);
    render(&mut ed);
    assert_eq!(
        ed.state.views.drawer.read().as_ref().unwrap().selected_row,
        Some(1)
    );

    // The new callback is live: Enter fires it with the kept selection's
    // payload, and the drawer stays open.
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "y");
    assert!(ed.state.input.drawer().is_some());

    // Out-of-range selection clamps to the last row, same as the Ctrl-d keys.
    type_cmd(&mut ed, ":upd-big");
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#t");
    assert_eq!(ed.state.input.drawer().unwrap().selected, 1);
}

/// With no drawer open both new builtins degrade to `#f`: the update applies
/// nothing (and opens nothing), the getter reports no selection. Never an
/// error: a closed-or-replaced drawer is an expected-normal race.
#[test]
fn update_and_selection_with_none_open_report_false() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "upd" "" (lambda ()
             (log! 'info (text-of (drawer-update-list! 0 (map (lambda (row) (cons row row)) (list "x"))
               (lambda (row tok) (if #f #f)) #:selected 0)))))
           (define-typed-command! "sel" "" (lambda ()
             (log! 'info (text-of (drawer-selection 0)))))"#,
    );
    type_cmd(&mut ed, ":upd");
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert!(
        ed.state.input.drawer().is_none(),
        "an update must never open a drawer"
    );

    type_cmd(&mut ed, ":sel");
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
}

#[test]
fn show_with_empty_items_raises_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list)) (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(
        has_error(&ed, "items: must not be empty"),
        "errors: {:?}",
        error_log(&ed)
    );
    assert!(ed.state.input.drawer().is_none());
    assert!(ed.state.views.drawer.read().is_none());
}

#[test]
fn show_with_an_unknown_truncate_end_raises_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (list (cons "a" 'a)) (lambda (row tok) (if #f #f))
                                #:truncate 'middle)))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(has_error(&ed, "#:truncate"), "errors: {:?}", error_log(&ed));
    assert!(ed.state.input.drawer().is_none());
}

#[test]
fn update_with_empty_items_raises_and_keeps_the_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define *tok* #f)
           (define-typed-command! "go" "" (lambda (pane)
             (set! *tok* (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "a" "b")) (lambda (row tok) (if #f #f))))))
           (define-typed-command! "upd" "" (lambda ()
             (drawer-update-list! *tok* (map (lambda (row) (cons row row)) (list)) (lambda (row tok) (if #f #f)) #:selected 0)))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");

    type_cmd(&mut ed, ":upd");
    ed.settle();
    assert!(
        has_error(&ed, "items: must not be empty"),
        "errors: {:?}",
        error_log(&ed)
    );
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(
        row_texts(&drawer.rows),
        vec![Some("a"), Some("b")],
        "the rows must survive a rejected update"
    );
    assert_eq!(drawer.selected, 0);
}

// ── Styled rows ──────────────────────────────────────────────────────────────

#[test]
fn invalid_spans_on_eager_rows_raise_and_open_nothing() {
    let cases = [
        (
            r#"(list (hashmap (make-default-comparator) 'start-char 2 'end-char 1 'scope "keyword"))"#,
            "start < end",
        ),
        (
            r#"(list (hashmap (make-default-comparator) 'start-char 0 'end-char 9 'scope "keyword"))"#,
            "char length 3",
        ),
        (
            r#"(list (hashmap (make-default-comparator) 'start-char 0 'end-char 2 'scope "keyword")
                     (hashmap (make-default-comparator) 'start-char 1 'end-char 3 'scope "string"))"#,
            "overlaps",
        ),
        (
            r#"(list (hashmap (make-default-comparator) 'start-char 0 'end-char 1 'scope "keyword" 'bogus 1))"#,
            "unknown key 'bogus",
        ),
        (
            r#"(list (hashmap (make-default-comparator) 'start-char 0 'end-char 1 'scope 5))"#,
            "expected a string",
        ),
    ];
    for (spans, needle) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let mut ed = editor_from("-[x]>abcdefgh\n");
        run(
            &mut ed,
            tmp.path(),
            &format!(
                r#"(define-typed-command! "go" "" (lambda (pane)
                     (drawer-show-list! pane (list (cons (hashmap (make-default-comparator) 'text "abc" 'spans {spans}) 'a))
                       (lambda (row tok) (if #f #f)))))"#
            ),
        );
        type_cmd(&mut ed, ":go");
        ed.settle();

        assert!(ed.state.input.drawer().is_none(), "{needle}: opened");
        assert!(
            error_log(&ed)
                .iter()
                .any(|e| e.contains("(drawer-show-list! ") && e.contains(needle)),
            "{needle}: errors: {:?}",
            error_log(&ed)
        );
    }
}

/// The error names the row whose spans don't fit, and a rejected row's
/// scope names never reach the scope registry.
#[test]
fn an_invalid_span_error_names_its_row_and_interns_none_of_its_scopes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane
               (list (cons "fine" 'a)
                     (cons (hashmap (make-default-comparator) 'text "abc"
                                 'spans (list (hashmap (make-default-comparator) 'start-char 0 'end-char 9 'scope "zz.rejected")))
                           'b))
               (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(ed.state.input.drawer().is_none(), "opened");
    assert!(
        error_log(&ed)
            .iter()
            .any(|e| e.contains("items 1 'spans 0: end 9 is past the text's char length 3")),
        "errors: {:?}",
        error_log(&ed)
    );
    assert_eq!(ed.view.registry.get("zz.rejected"), None);
}

#[test]
fn invalid_spans_on_update_raise_and_keep_the_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define *tok* #f)
           (define-typed-command! "go" "" (lambda (pane)
             (set! *tok* (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "a" "b")) (lambda (row tok) (if #f #f))))))
           (define-typed-command! "upd" "" (lambda ()
             (drawer-update-list! *tok*
               (list (cons (hashmap (make-default-comparator) 'text "x" 'spans (list (hashmap (make-default-comparator) 'start-char 0 'end-char 9 'scope "keyword"))) 'x))
               (lambda (row tok) (if #f #f)) #:selected 0)))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");

    type_cmd(&mut ed, ":upd");
    ed.settle();
    assert!(
        error_log(&ed)
            .iter()
            .any(|e| e.contains("(drawer-update-list! ") && e.contains("char length 1")),
        "errors: {:?}",
        error_log(&ed)
    );
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(
        row_texts(&drawer.rows),
        vec![Some("a"), Some("b")],
        "the rows must survive a rejected update"
    );
}

/// A styled row's span takes its scope's style from the theme installed
/// when the frame is drawn.
#[test]
fn a_span_takes_the_new_themes_style_after_a_theme_change() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abc\n");
    ed.state.dirs = repo_runtime_dirs();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane
               (list (cons "first" 'a)
                     (cons (hashmap (make-default-comparator) 'text "a§b" 'spans (list (hashmap (make-default-comparator) 'start-char 1 'end-char 2 'scope "string"))) 'b))
               (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    let rect = Rect::new(0, 0, 40, 12);

    let span_fg = |ed: &mut Editor| {
        frame(ed, rect.width, rect.height);
        let buf = ed.render_to_buf(rect);
        let cells: Vec<_> = (rect.top()..rect.bottom())
            .flat_map(|y| (rect.left()..rect.right()).map(move |x| (x, y)))
            .filter(|&(x, y)| cell(&buf, x, y) == "§")
            .collect();
        assert_eq!(cells.len(), 1, "the span char is drawn once");
        let (x, y) = cells[0];
        buf.cell(x, y).unwrap().style().fg
    };
    let before = span_fg(&mut ed);
    assert_eq!(
        before,
        ed.view
            .theme
            .resolve_by_name(hume_engine::types::Scope("string"))
            .fg,
        "sanity: the span takes the first theme's string style"
    );

    let fp = FocusedPane::current(&ed.view);
    crate::editor::commands::typed_theme(&mut ed, fp, Some("gruvbox"))
        .expect(":theme gruvbox must succeed");
    let after = span_fg(&mut ed);

    assert_eq!(
        after,
        ed.view
            .theme
            .resolve_by_name(hume_engine::types::Scope("string"))
            .fg
    );
    assert_ne!(
        after, before,
        "precondition: the two themes' string fg differ"
    );
}

// ── Esc: closes + calls back with #f ─────────────────────────────────────────

#[test]
fn esc_calls_back_with_false_and_closes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    ed.feed_key(key_esc());
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert!(ed.state.input.drawer().is_none());
    assert!(ed.state.views.drawer.read().is_none());
}

// ── Enter: fires the callback and stays open, repeatedly ─────────────────────

#[test]
fn enter_calls_back_and_the_drawer_stays_open() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());
    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op

    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "one.rs:1");
    assert!(
        ed.state.input.drawer().is_some(),
        "must stay open after Enter"
    );

    // Move selection and fire again: the callback must still be usable
    // (cloned, not consumed by the first Enter).
    ed.feed_key(key_ctrl('d'));
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "two.rs:2");
    assert!(ed.state.input.drawer().is_some());
}

// ── Selection clamps at both ends ─────────────────────────────────────────────

#[test]
fn selection_clamps_at_the_top() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    ed.feed_key(key_ctrl('u'));
    ed.feed_key(key_ctrl('u'));
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "one.rs:1");
}

#[test]
fn selection_clamps_at_the_bottom() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());
    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op

    for _ in 0..5 {
        ed.feed_key(key_ctrl('d'));
    }
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "three.rs:3",
        "clamped, not wrapped"
    );
}

// ── Stray key: neither closes nor invokes, but still executes ────────────────

#[test]
fn stray_key_leaves_the_drawer_open_and_uninvoked_but_still_executes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    let head_before = ed.current_view().primary().head().offset();
    ed.feed_key(key('l')); // move-right, not one of the drawer's keys
    ed.settle();

    assert!(
        ed.state.input.drawer().is_some(),
        "stray key must not close the drawer"
    );
    assert!(
        ed.state.status_msg.text().is_none(),
        "stray key must not invoke the callback"
    );
    assert_ne!(
        ed.current_view().primary().head().offset(),
        head_before,
        "stray key must still execute its normal effect"
    );
}

/// `j`/`k` are not drawer keys. They fall through to the source buffer (so
/// vertical motion keeps working while browsing), leaving the drawer open
/// with its selection untouched.
#[test]
fn j_and_k_fall_through_leaving_the_drawer_selection_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\ndef\nghi\n");
    arm_three_items(&mut ed, tmp.path());

    let cursor_line = |ed: &Editor| {
        let head = ed.current_view().primary().head().offset();
        let bid = ed.focused_buffer_id();
        ed.state.buffers.get(bid).text().char_to_line(head)
    };

    ed.feed_key(key('j'));
    ed.settle();
    assert_eq!(
        cursor_line(&ed),
        hume_rope::line::ContentLine::new(1),
        "j must move the source cursor down"
    );

    ed.feed_key(key('k'));
    ed.settle();
    assert_eq!(
        cursor_line(&ed),
        hume_rope::line::ContentLine::new(0),
        "k must move the source cursor back up"
    );

    assert!(
        ed.state.input.drawer().is_some(),
        "vertical motion must not close the drawer"
    );
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        0,
        "vertical motion must not move the drawer's selection"
    );
    assert!(
        ed.state.status_msg.text().is_none(),
        "vertical motion must not invoke the callback"
    );
}

/// Down/Up move the drawer's selection, not the source cursor.
#[test]
fn arrow_keys_move_the_drawer_selection_not_the_source_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\ndef\nghi\n");
    arm_three_items(&mut ed, tmp.path());
    let head_before = ed.current_view().primary().head().offset();

    ed.feed_key(key_down());
    ed.settle();
    assert_eq!(ed.state.input.drawer().unwrap().selected, 1);

    ed.feed_key(key_up());
    ed.settle();
    assert_eq!(ed.state.input.drawer().unwrap().selected, 0);

    assert_eq!(
        ed.current_view().primary().head().offset(),
        head_before,
        "Down/Up must not reach the source buffer"
    );
}

#[test]
fn long_list_auto_scrolls_to_keep_selection_visible() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    let items_scm: String = (0..20)
        .map(|i| format!("\"item {i}\""))
        .collect::<Vec<_>>()
        .join(" ");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (drawer-show-list! pane (map (lambda (row) (cons row row)) (list {items_scm}))
                   (lambda (row tok) (log! 'info (text-of row))))))"#
        ),
    );

    // Record the terminal area before any key handling needs it: the
    // scroll clamp reads it to agree with what the engine will next paint.
    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 15);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    type_cmd(&mut ed, ":go");

    // capacity = min(20 items + 1, 15 rows * 0.35 = 5) = 5; visible_rows = 4.
    // Down, not Ctrl-d, so each press moves one row. This
    // test is about the scroll-follows-selection mechanism, not paging.
    for _ in 0..6 {
        ed.feed_key(key_down());
    }

    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(drawer.selected, 6);
    assert!(
        drawer.scroll > 0,
        "scroll must advance: only 4 rows are visible but selection moved to row 6"
    );
    assert!(
        drawer.selected + 1 - drawer.scroll <= 4,
        "selected row must stay inside the visible window: selected={} scroll={}",
        drawer.selected,
        drawer.scroll
    );
}

// ── Ctrl-d/Ctrl-u: half-page step; Down/Up: single-row step ─────────────────

/// Arms the same 20-item / 40×15 fixture as
/// `long_list_auto_scrolls_to_keep_selection_visible`: capacity =
/// min(20+1, 15*0.35=5) = 5, so `visible_rows` = 4, each Ctrl-d/Ctrl-u moves
/// by half that (`(4 / 2).max(1)` = 2 rows), and each Down/Up moves by 1.
fn arm_twenty_items_in_a_short_terminal(ed: &mut Editor, tmp: &Path) {
    let items_scm: String = (0..20)
        .map(|i| format!("\"item {i}\""))
        .collect::<Vec<_>>()
        .join(" ");
    run(
        ed,
        tmp,
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (drawer-show-list! pane (map (lambda (row) (cons row row)) (list {items_scm}))
                   (lambda (row tok) (log! 'info (text-of row))))))"#
        ),
    );
    // Record the terminal area before any key handling needs it: the
    // scroll clamp reads it to agree with what the engine will next paint.
    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 15);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    type_cmd(ed, ":go");
}

#[test]
fn ctrl_d_steps_down_half_a_page() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    ed.feed_key(key_ctrl('d'));
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(
        drawer.selected, 2,
        "half of the 4 visible rows, not a single row"
    );
    assert_eq!(drawer.scroll, 0, "still inside the first window");

    // The next half-page step (selected = 4) leaves the first window
    // (0..4), so scroll must advance to keep it in view.
    ed.feed_key(key_ctrl('d'));
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(drawer.selected, 4);
    assert!(
        drawer.scroll > 0,
        "scroll must advance once selection leaves the first window"
    );
}

#[test]
fn ctrl_d_clamps_at_the_last_item() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    for _ in 0..15 {
        ed.feed_key(key_ctrl('d'));
    }
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        19,
        "clamped to the last of 20 items, not wrapped or overshot"
    );
}

#[test]
fn ctrl_u_steps_up_half_a_page() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    ed.feed_key(key_ctrl('d'));
    ed.feed_key(key_ctrl('d')); // selected = 4
    ed.feed_key(key_ctrl('u'));
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        2,
        "half a page back up from 4"
    );
}

#[test]
fn ctrl_u_clamps_at_the_first_item() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    ed.feed_key(key_ctrl('u'));
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(drawer.selected, 0, "clamped, never underflows");
    assert_eq!(drawer.scroll, 0);
}

#[test]
fn down_steps_down_one_row() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    ed.feed_key(key_down());
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        1,
        "exactly one row, not a half-page"
    );

    // Two rows still stay inside the first visible window (0..4).
    ed.feed_key(key_down());
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(drawer.selected, 2);
    assert_eq!(drawer.scroll, 0, "still inside the first window");
}

#[test]
fn down_clamps_at_the_last_item() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    for _ in 0..25 {
        ed.feed_key(key_down());
    }
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        19,
        "clamped to the last of 20 items, not wrapped or overshot"
    );
}

#[test]
fn up_steps_up_one_row() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    ed.feed_key(key_down());
    ed.feed_key(key_down()); // selected = 2
    ed.feed_key(key_up());
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        1,
        "one row back up from 2"
    );
}

#[test]
fn up_clamps_at_the_first_item() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_twenty_items_in_a_short_terminal(&mut ed, tmp.path());

    ed.feed_key(key_up());
    let drawer = ed.state.input.drawer().unwrap();
    assert_eq!(drawer.selected, 0, "clamped, never underflows");
    assert_eq!(drawer.scroll, 0);
}

// ── End-to-end: Enter jumps via goto-location!, drawer stays open ────────────

#[test]
fn enter_jump_lands_via_goto_location_and_drawer_stays_open() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\ndef\nghi\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "line 3"))
               (lambda (row tok) (goto-location! pane (hashmap (make-default-comparator) 'target pane 'char-offset 9))))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_enter());
    ed.settle();

    let head = ed.current_view().primary().head().offset();
    let bid = ed.focused_buffer_id();
    let text = ed.state.buffers.get(bid).text();
    let line = text.char_to_line(head);
    let col = head.chars_since(text.line_to_char(line.into()));
    assert_eq!(
        (line, col),
        (hume_rope::line::ContentLine::new(2), 1),
        "cursor landed at the jump target"
    );
    assert!(
        ed.state.input.drawer().is_some(),
        "drawer stays open after the jump"
    );
}

// ── Render snapshot: drawer band under the shrunk pane grid ──────────────────

/// Renders a two-row drawer, its first row selected, under a one-line buffer
/// on a 40x10 terminal.
fn render_two_row_drawer(popup_border: bool) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.state.settings.popup_border = popup_border;
    ed.feed_key(key('i'));
    for ch in "hello".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "src/a.rs:1: unused import" "src/b.rs:9: TODO"))
               (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 10);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    render_snapshot::render_to_styled_string(&mut ed, Rect::new(0, 0, 40, 10))
}

#[test]
fn drawer_renders_under_the_pane_with_selected_row_highlighted() {
    insta::assert_snapshot!(render_two_row_drawer(true));
}

#[test]
fn drawer_without_popup_border_keeps_a_blank_frame() {
    insta::assert_snapshot!(render_two_row_drawer(false));
}

/// Row 0 is selected, so its span, which names no `'selected-scope`, takes
/// the row's style. Row 1 scopes its column `keyword`, and row 2 is cut at the
/// inner right edge: its span stops at the cut and the `…` takes the row's own
/// style.
#[test]
fn styled_rows_render_their_spans_over_the_row_style() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    run(
        &mut ed,
        tmp.path(),
        r#"(define long (string-append "0123456789" "0123456789" "0123456789"
                                       "0123456789" "0123456789" "0123456789"))
           (define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane
               (list (cons (hashmap (make-default-comparator) 'text "src/a.rs:1:5"
                                 'spans (list (hashmap (make-default-comparator) 'start-char 11 'end-char 12 'scope "markup.italic")))
                           'a)
                     (cons (hashmap (make-default-comparator) 'text "src/b.rs:9:12"
                                 'spans (list (hashmap (make-default-comparator) 'start-char 11 'end-char 13 'scope "keyword")))
                           'b)
                     (cons (hashmap (make-default-comparator) 'text long
                                 'spans (list (hashmap (make-default-comparator) 'start-char 30 'end-char 45 'scope "keyword")))
                           'c))
               (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 12);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    insta::assert_snapshot!(render_snapshot::render_to_styled_string(
        &mut ed,
        Rect::new(0, 0, 40, 12)
    ));
}
