// Selection menu widget: (menu-show! items
// on-select) / (menu-close! token), and the Normal/Extend-only input handling in
// `Editor::menu_input`.

use hume_grid::Rect;
use std::path::Path;

use super::*;
use hume_engine::pipeline::RenderContext;

fn arm_three_items(ed: &mut Editor, tmp: &Path) {
    run(
        ed,
        tmp,
        r#"(define-typed-command! "go" "" (lambda (pane)
             (menu-show! pane (list (cons "Extract function" 'extract)
                                    (cons "Inline variable" 'inline)
                                    (cons "Rename" 'rename))
               (lambda (choice token) (log! 'info (text-of choice))))))"#,
    );
    type_cmd(ed, ":go");
}

#[test]
fn menu_show_refuses_a_false_payload_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (menu-show! pane (list (cons "No payload" #f)) (lambda (choice token) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(
        has_error(&ed, "item payload must not be #f"),
        "errors: {:?}",
        error_log(&ed)
    );
    assert!(ed.state.input.menu().is_none());
}

#[test]
fn menu_show_rows_take_spans_and_scopes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (menu-show! pane
               (list (cons (hashmap (make-default-comparator) 'text "Rename" 'scope "comment" 'selected-scope "type"
                                 'spans (list (hashmap (make-default-comparator) 'start-char 0 'end-char 1 'scope "keyword"
                                                    'selected-scope "string")))
                           'rename)
                     (cons "Inline" 'inline))
               (lambda (choice token) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(error_log(&ed).is_empty(), "errors: {:?}", error_log(&ed));
    assert_menu_styles(
        &mut ed,
        &[
            (
                (Some("comment"), Some("type")),
                &[(0, 1, "keyword", Some("string"))][..],
            ),
            (NO_ROW_SCOPES, &[]),
        ],
    );
}

#[test]
fn menu_show_raises_on_a_span_past_its_text_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (menu-show! pane
               (list (cons (hashmap (make-default-comparator) 'text "ab" 'spans (list (hashmap (make-default-comparator) 'start-char 0 'end-char 5 'scope "keyword")))
                           'a))
               (lambda (choice token) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(
        has_error(
            &ed,
            "items 0 'spans 0: end 5 is past the text's char length 2"
        ),
        "errors: {:?}",
        error_log(&ed)
    );
    assert!(ed.state.input.menu().is_none());
}

#[test]
fn menu_show_with_empty_items_raises_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (menu-show! pane (list) (lambda (choice token) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(
        has_error(&ed, "items: must not be empty"),
        "errors: {:?}",
        error_log(&ed)
    );
    assert!(ed.state.input.menu().is_none());
}

/// A menu opens only over the focused pane: `menu-show!` on another pane
/// showing the same buffer raises and opens nothing.
#[test]
fn menu_show_on_an_unfocused_pane_raises_and_opens_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    vsplit_focused(&mut ed);
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (let ((other (cadr (buffer-panes pane))))
               (menu-show! other (list (cons "Rename" 'rename)) (lambda (choice token) (if #f #f))))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.settle();

    assert!(
        has_error(&ed, "acts on the focused pane, which this pane isn't"),
        "errors: {:?}",
        error_log(&ed)
    );
    assert!(ed.state.input.menu().is_none());
}

// ── Selection + confirm/cancel ────────────────────────────────────────────────

#[test]
fn select_second_item_calls_back_with_its_payload() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());
    assert!(ed.state.input.menu().is_some(), "sanity: menu open");

    ed.feed_key(key('j'));
    ed.feed_key(key_enter());
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "inline");
    assert!(
        ed.state.input.menu().is_none(),
        "menu must close after Enter"
    );
}

#[test]
fn esc_calls_back_with_false() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    ed.feed_key(key('j'));
    ed.feed_key(key_esc());
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert!(ed.state.input.menu().is_none());
}

/// A 6-row terminal leaves 5 pane rows. With the cursor on the middle one,
/// neither side of it has room for a frame around one row, so the menu
/// closes as Esc closes it and calls back with `#f`.
#[test]
fn menu_with_no_room_beside_the_cursor_row_calls_back_with_false() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("a\nb\n-[c]>\nd\ne\n");
    arm_three_items(&mut ed, tmp.path());
    ed.settle();
    assert!(ed.state.input.menu().is_some(), "sanity: open");

    frame(&mut ed, 40, 6);
    ed.settle();

    assert!(ed.state.input.menu().is_none());
    assert!(ed.state.views.menu.read().is_none());
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
}

/// A view parked away from the cursor leaves the menu's anchor off screen:
/// the menu closes as Esc closes it and calls back with `#f`.
#[test]
fn menu_with_the_cursor_off_screen_calls_back_with_false() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = unwrapped_editor(&numbered_lines(60), 0);
    seek_to_line(&mut ed, 40);
    arm_three_items(&mut ed, tmp.path());
    ed.settle();
    frame(&mut ed, 80, 20);
    assert!(ed.state.views.menu.read().is_some(), "sanity: drawn");

    park_view_at_top(&mut ed);
    let ctx = frame(&mut ed, 80, 20);
    ed.settle();

    assert!(
        ctx.cursor_content_pos.is_none(),
        "premise: the cursor is off screen"
    );
    assert!(ed.state.input.menu().is_none());
    assert!(ed.state.views.menu.read().is_none());
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
}

#[test]
fn selection_clamps_at_the_top() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    // At index 0, 'k' must not go negative.
    ed.feed_key(key('k'));
    ed.feed_key(key('k'));
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "extract",
        "clamped at the top"
    );
}

#[test]
fn selection_clamps_at_the_bottom() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    // 3 items (indices 0..=2): 5 'j' presses must clamp at 2, not wrap.
    for _ in 0..5 {
        ed.feed_key(key('j'));
    }
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "rename",
        "clamped at the bottom, not wrapped"
    );
}

#[test]
fn arrow_keys_also_move_the_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    ed.feed_key(key_down());
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "inline");
}

// ── Stray key dismisses and still executes ───────────────────────────────────

#[test]
fn stray_key_dismisses_the_menu_and_still_executes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    arm_three_items(&mut ed, tmp.path());

    // 'l' (move-right) is not one of the keys `menu_input` handles.
    let head_before = ed.current_view().primary().head().offset();
    ed.feed_key(key('l'));
    ed.settle();

    assert!(
        ed.state.input.menu().is_none(),
        "the stray key must dismiss the menu"
    );
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert_ne!(
        ed.current_view().primary().head().offset(),
        head_before,
        "the stray key must still execute its normal effect"
    );
}

// ── menu-close! ────────────────────────────────────────────────────────────────

/// A widget callback, `probe`, that logs a warning per call: the payload it
/// got, and whether the token it got is the one its opener stored in
/// `*tok*`. A test reads its calls back with `warning_log`.
pub(super) const OWN_TOKEN_PROBE: &str = r##"(define *tok* #f)
(define (probe choice token)
  (log! 'warning (string-append (or choice "#f") ":" (if (equal? token *tok*) "own" "other"))))"##;

/// Commands that open a menu whose callback is [`OWN_TOKEN_PROBE`]'s `probe`.
const MENU_TOKEN_COMMANDS: &str = r##"(define (open! pane) (set! *tok* (menu-show! pane (list (cons "Rename" "rename")) probe)))
(define-typed-command! "go" "" open!)
(define-typed-command! "open-and-close" "" (lambda (pane) (open! pane) (menu-close! *tok*)))"##;

/// An editor over one line with [`OWN_TOKEN_PROBE`] and
/// [`MENU_TOKEN_COMMANDS`] defined.
fn menu_token_editor(tmp: &Path) -> Editor {
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(&mut ed, tmp, OWN_TOKEN_PROBE);
    run(&mut ed, tmp, MENU_TOKEN_COMMANDS);
    ed
}

#[test]
fn a_choice_passes_the_menus_token() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = menu_token_editor(tmp.path());
    type_cmd(&mut ed, ":go");
    ed.settle();

    ed.feed_key(key_enter());
    ed.settle();

    assert_eq!(warning_log(&ed), ["rename:own"]);
}

#[test]
fn menu_close_calls_the_callback_once_with_false_and_the_menus_token() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = menu_token_editor(tmp.path());
    type_cmd(&mut ed, ":open-and-close");
    ed.settle();

    assert!(ed.state.input.menu().is_none());
    assert_eq!(warning_log(&ed), ["#f:own"]);
}

#[test]
fn menu_close_with_a_token_the_open_menu_does_not_carry_leaves_it_open() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::UiWrites;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.menu_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        script_rows(&["a", "b"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
    )
    .unwrap()
    .expect("a menu opened from Normal is not dropped");

    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.menu_close(hume_core::HostToken::mint()).unwrap();

    assert!(ed.state.input.menu().is_some());
    assert!(ed.state.config.pending_work.is_empty());
}

/// `menu-show!` from Insert never errors (it would abort the whole
/// `run_call_batch` a real async callback is batched into) but is not a
/// silent no-op either: reaching this from the wrong mode is something
/// worth the user's attention, whether it's a genuine timing issue (a
/// `codeAction` response landing after the user left Normal) or a plugin
/// calling it from a mode that was never going to accept it, so it logs a
/// `Warning`, naming the mode that refused it.
#[test]
fn menu_show_from_insert_warns_instead_of_opening() {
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
    let result = host.menu_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        script_rows(&["a"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
    );
    assert!(
        result.is_ok(),
        "a mode-layer race must never error: it would abort the whole call batch"
    );
    assert!(
        ed.state.input.menu().is_none(),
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

#[test]
fn menu_show_accepted_in_normal_mode() {
    use crate::editor::host_impl::EditorHostImpl;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let result = host.menu_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        script_rows(&["a"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
    );
    assert!(result.is_ok());
    assert!(ed.state.input.menu().is_some());
}

/// Same async-staleness rule as `menu_show_from_insert_…` above, triggered
/// the other way: the mode layer is still `Base`, but a picker landed on
/// top of it while the `codeAction` response was in flight. `menu-show!`
/// must not bury a picker under a menu it never asked for. It drops
/// silently, same as the mode-changed case.
#[test]
fn menu_show_drops_silently_when_a_picker_is_open() {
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
    let result = host.menu_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        script_rows(&["a"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
    );
    assert!(
        result.is_ok(),
        "a stale async response must never error: it would abort the whole call batch"
    );
    assert!(
        ed.state.input.menu().is_none(),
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

/// A drawer is non-modal (`DrawerLayer::is_modal() == false`): it's built to
/// be worked over (a stray key falls through and it stays open), so an open
/// drawer must not read as "the stack moved" the way a picker does
/// above: a code-action menu must still open while the user is browsing
/// diagnostics in the drawer.
///
/// `InputStack::is_settled_for` counts only a *modal* overlay as the stack
/// moving, so the drawer leaves the menu free to open.
#[test]
fn menu_show_opens_over_an_open_drawer() {
    use crate::editor::host_impl::EditorHostImpl;

    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "one.rs:1")) (lambda (row tok) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let result = host.menu_show(
        hume_scripting::host::FocusedHandle::for_test(pane),
        script_rows(&["a"]),
        hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
    );

    assert!(result.is_ok());
    assert!(
        ed.state.input.menu().is_some(),
        "the menu must open over the non-modal drawer"
    );
    assert!(
        ed.state.input.drawer().is_some(),
        "the drawer must survive underneath it"
    );
}

/// A second `menu-show!` response while the first menu is still open (two
/// `lsp-code-action` responses racing) replaces it: `open_menu` reads a
/// `Menu` already open as a refresh, not staleness, and the outgoing menu's
/// callback hears `#f` with that menu's own token, as a replaced drawer's
/// does.
#[test]
fn menu_show_replaces_a_menu_already_open_and_fires_its_callback() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::ScriptValue;

    let mut ed = editor_from("-[x]>abcdefgh\n");
    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let old = host
        .menu_show(
            hume_scripting::host::FocusedHandle::for_test(pane),
            script_rows(&["old"]),
            hume_scripting::Callback::for_test(ScriptValue::Bool(false)),
        )
        .unwrap()
        .expect("a menu opened from Normal is not dropped");
    assert!(ed.state.input.menu().is_some(), "sanity: first menu open");

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let new = host
        .menu_show(
            hume_scripting::host::FocusedHandle::for_test(pane),
            script_rows(&["new-a", "new-b"]),
            hume_scripting::Callback::for_test(ScriptValue::Bool(false)),
        )
        .unwrap()
        .expect("a menu replacing an open one is not dropped");

    let open = ed.state.input.menu().unwrap();
    assert_eq!(
        open.rows().len(),
        2,
        "the fresh item list must have replaced the old one"
    );
    assert_eq!(open.token(), new);
    assert_eq!(
        pending_calls(&ed),
        [(
            ScriptValue::Bool(false),
            vec![ScriptValue::Bool(false), ScriptValue::Token(old)]
        )],
        "the outgoing menu's callback must fire once, with #f and its own token"
    );
}

// ── Render snapshot: highlighted row ──────────────────────────────────────────

#[test]
fn selected_row_renders_with_the_menu_selected_scope() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.feed_key(key('i'));
    for ch in "abcdefgh".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (menu-show! pane (list (cons "Extract function" 'extract)
                                    (cons "Inline variable" 'inline))
               (lambda (choice token) (if #f #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 10);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let rect = Rect::new(0, 0, 40, 10);
    let snap = render_snapshot::render_to_styled_string(&mut ed, rect);
    insta::assert_snapshot!(snap);
}
