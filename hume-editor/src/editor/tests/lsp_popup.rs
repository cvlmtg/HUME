// Cursor-anchored popup widget: `show-popup!` /
// `close-popup!`, and the `sync_popup_view` write side that resolves
// geometry (wrap + flip/clamp) fresh every frame from the focused pane's
// current rect.

use hume_grid::Rect;
use std::sync::Arc;

use super::*;
use hume_engine::pipeline::RenderContext;

/// Width measured independently of the code under test. See `clippy.toml`'s
/// `disallowed-methods` entry.
#[allow(clippy::disallowed_methods)]
fn oracle_width(s: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(s)
}

fn popup_view(ed: &Editor) -> Option<(Vec<String>, u16, u16)> {
    ed.state
        .views
        .popup
        .read()
        .as_ref()
        .map(|s| (s.rows.lines.texts(), s.rect.x, s.rect.y))
}

/// The `Arc` handle itself, not a deref-cloned copy, for `Arc::ptr_eq`
/// identity checks that pin `PopupLayer::content`'s per-`max_width` cache.
fn popup_view_lines_arc(ed: &Editor) -> Option<Arc<hume_ui::popup::WrappedLines>> {
    ed.state
        .views
        .popup
        .read()
        .as_ref()
        .map(|s| Arc::clone(&s.rows.lines))
}

// ── show-popup! / close-popup! ────────────────────────────────────────────────

#[test]
fn show_popup_populates_the_view_after_a_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello")))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let (lines, _, _) = popup_view(&ed).expect("popup must be showing after a frame");
    assert_eq!(lines, vec!["hello"]);
}

#[test]
fn close_popup_clears_the_view() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define tok #f)
           (define-typed-command! "go" "" (lambda (pane) (set! tok (show-popup! pane "hello"))))
           (define-command! "gone" "" (lambda () (close-popup! tok)))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(popup_view(&ed).is_some(), "sanity: showing");

    ed.execute_keymap_command("gone", Count::UNTYPED, false);
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(
        popup_view(&ed).is_none(),
        "must be cleared after close-popup!"
    );
}

#[test]
fn close_popup_with_a_replaced_popups_token_leaves_the_newer_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define tok #f)
           (define-typed-command! "first" "" (lambda (pane) (set! tok (show-popup! pane "first"))))
           (define-typed-command! "second" "" (lambda (pane) (show-popup! pane "second")))
           (define-command! "gone" "" (lambda () (close-popup! tok)))"#,
    );
    type_cmd(&mut ed, ":first");
    type_cmd(&mut ed, ":second");
    ed.execute_keymap_command("gone", Count::UNTYPED, false);
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let (lines, _, _) = popup_view(&ed).expect("the second popup must still be showing");
    assert_eq!(lines, vec!["second"]);
}

#[test]
fn show_popup_replaces_not_stacks() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "arm-first" "" (lambda (pane) (show-popup! pane "first")))
           (define-typed-command! "arm-second" "" (lambda (pane) (show-popup! pane "second")))"#,
    );
    type_cmd(&mut ed, ":arm-first");
    type_cmd(&mut ed, ":arm-second");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let (lines, _, _) = popup_view(&ed).unwrap();
    assert_eq!(lines, vec!["second"]);
}

#[test]
fn show_popup_rejects_an_unknown_anchor() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hi" #:anchor 'top)))"#,
    );
    type_cmd(&mut ed, ":go");
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.to_lowercase().contains("anchor") || msg.to_lowercase().contains("error"),
        "expected an error about the unsupported anchor, got {msg:?}"
    );
}

/// `show-popup! #:kind 'scrollable` must not land above a full-modal picker:
/// it would own the next Ctrl-u/Ctrl-d without ever being visible
/// (`OverlayViews::overlays`' fixed z-order paints the picker on top).
#[test]
fn show_popup_scrollable_does_not_land_above_an_open_picker() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::UiWrites;

    let mut ed = editor_from("-[x]>abcdefgh\n");

    open_test_picker(&mut ed, &[]);

    // Direct host call, not a real `:` keystroke: the picker is
    // full-modal and would swallow it before it ever reached Command mode.
    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.show_popup(
        hume_scripting::host::FocusedHandle::for_test(pane),
        "hi".to_string(),
        hume_scripting::host::PopupKind::Scrollable,
        hume_core::PopupLayout::Cursor,
        None,
    )
    .unwrap();

    assert!(
        ed.state.input.popup().is_none(),
        "the popup must not land above the picker"
    );
    assert!(
        ed.state.input.picker().is_some(),
        "the picker must survive untouched"
    );
}

// ── Docked layout (`#:anchor 'bottom`) ──────────────────────────────────────

fn popup_band_lines(ed: &Editor) -> Option<Vec<String>> {
    ed.state
        .views
        .popup_band
        .read()
        .as_ref()
        .map(|s| s.lines.texts())
}

#[test]
fn docked_popup_resolves_into_the_band_view_not_the_cursor_overlay() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello" #:anchor 'bottom)))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    assert_eq!(popup_band_lines(&ed), Some(vec!["hello".to_string()]));
    assert!(
        popup_view(&ed).is_none(),
        "a docked popup must not populate the cursor-anchored overlay view"
    );
}

#[test]
fn close_popup_clears_the_band_view_too() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define tok #f)
           (define-typed-command! "go" "" (lambda (pane) (set! tok (show-popup! pane "hello" #:anchor 'bottom))))
           (define-command! "gone" "" (lambda () (close-popup! tok)))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(popup_band_lines(&ed).is_some(), "sanity: showing");

    ed.execute_keymap_command("gone", Count::UNTYPED, false);
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(
        popup_band_lines(&ed).is_none(),
        "must be cleared after close-popup!"
    );
}

#[test]
fn ctrl_d_and_ctrl_u_scroll_a_docked_popup_without_touching_the_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    let tall = popup_lines(30);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable #:anchor 'bottom)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    // A 10-row terminal caps the band at height/2 = 5 rows (3 content rows
    // after the 2-cell frame), well under the 30 lines, so scrolling has
    // somewhere to go.
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 10);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let before = state(&ed);
    assert_eq!(ed.state.input.popup().expect("shown").scroll, 0);

    ed.feed_key(key_ctrl('d'));
    ed.resize_terminal(80, 10);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let scroll_after_down = ed
        .state
        .input
        .popup()
        .expect("Ctrl-d must not close it")
        .scroll;
    assert!(
        scroll_after_down > 0,
        "Ctrl-d must scroll a docked popup's content forward"
    );
    assert_eq!(
        state(&ed),
        before,
        "Ctrl-d must scroll the popup, not the buffer"
    );

    ed.feed_key(key_ctrl('u'));
    ed.resize_terminal(80, 10);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let scroll_after_up = ed
        .state
        .input
        .popup()
        .expect("Ctrl-u must not close it")
        .scroll;
    assert!(
        scroll_after_up < scroll_after_down,
        "Ctrl-u must scroll a docked popup's content back"
    );
}

#[test]
fn any_other_key_closes_a_docked_popup_and_still_dispatches() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello" #:kind 'scrollable #:anchor 'bottom)))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(popup_band_lines(&ed).is_some(), "sanity: showing");
    let head_before = ed.current_view().primary().head().offset();

    ed.feed_key(key('l'));
    assert!(
        ed.state.input.popup().is_none(),
        "any non-scroll key must close a docked popup"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        head_before.shift(1),
        "the closing key ('l') must still execute its normal motion"
    );
}

#[test]
fn dismiss_key_repaints_the_rows_a_docked_popup_vacated_on_the_very_next_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    let tall = popup_lines(30);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable #:anchor 'bottom)))"#
        ),
    );
    type_cmd(&mut ed, ":go");

    let rect = Rect::new(0, 0, 80, 25);
    let _ = ed.render_to_buf(rect); // frame 1: band visible
    assert!(popup_band_lines(&ed).is_some(), "sanity: band showing");
    let band_top = ed.screen_layout().pane_area().height;
    assert!(
        band_top < rect.height - 1,
        "sanity: band must shrink the pane"
    );

    ed.feed_key(key('l')); // any non-scroll key dismisses a docked popup
    assert!(
        ed.state.input.popup().is_none(),
        "sanity: model closed by the dismiss key"
    );

    let pid = ed.view.focused_pane();
    let buf = ed.render_to_buf(rect); // frame 2: the close frame
    assert_eq!(
        ed.pane_size(pid).height(),
        ed.screen_layout().pane_area().height,
        "viewport height must match the pane rect this frame's render painted into"
    );
    for y in band_top..rect.height - 1 {
        // rect.height - 1 excludes the statusline row.
        assert!(
            (0..rect.width).any(|x| buf[(x, y)].text() != " "),
            "row {y} (vacated by the closed band) must be repainted this frame, not left blank"
        );
    }
}

#[test]
fn popup_closed_out_of_band_repaints_the_rows_a_docked_popup_vacated_on_the_very_next_frame() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    let tall = popup_lines(30);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable #:anchor 'bottom)))"#
        ),
    );
    type_cmd(&mut ed, ":go");

    let rect = Rect::new(0, 0, 80, 25);
    let _ = ed.render_to_buf(rect); // frame 1: band visible
    assert!(popup_band_lines(&ed).is_some(), "sanity: band showing");
    let band_top = ed.screen_layout().pane_area().height;
    assert!(
        band_top < rect.height - 1,
        "sanity: band must shrink the pane"
    );

    // Close it a way that isn't a key, paste, or mouse event reaching the
    // `Popup` layer's own dispatch policy (any of those would fall under
    // the sibling `dismiss_key_repaints…` test's coverage instead, and
    // `push_mode_layer`'s own `clear_popups()` call closes one just as
    // synchronously). `close-popup!`'s Rust body
    // (`InputStack::clear_popups`) is what a script callback drained at
    // `settle()` (an LSP response, a fired timer) ultimately reaches
    // regardless of what queued it, so calling it directly here reproduces
    // the same "popup vanished with no frame in between to notice" case one
    // of those would, without needing to reproduce the whole queuing
    // apparatus.
    ed.state.input.clear_popups();

    let pid = ed.view.focused_pane();
    let buf = ed.render_to_buf(rect); // frame 2: must notice the popup is gone and repaint its rows
    assert_eq!(
        ed.pane_size(pid).height(),
        ed.screen_layout().pane_area().height,
        "viewport height must match the pane rect this frame's render painted into"
    );
    for y in band_top..rect.height - 1 {
        assert!(
            (0..rect.width).any(|x| buf[(x, y)].text() != " "),
            "row {y} (vacated by the closed band) must be repainted this frame, not left blank"
        );
    }
}

#[test]
fn docked_popup_renders_as_a_band_above_the_statusline_and_shrinks_the_pane() {
    // Appearance + layout lock: the docked popup must actually reserve
    // chrome space (pane shrinks), not float over content like the cursor
    // layout.
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "docked hover text" #:anchor 'bottom)))"#,
    );
    type_cmd(&mut ed, ":go");
    let rect = Rect::new(0, 0, 40, 10);
    let snap = render_snapshot::render_to_styled_string(&mut ed, rect);
    insta::assert_snapshot!(snap);
}

// ── Geometry: wrap width / flip / clamp against a real pane ─────────────────

#[test]
fn popup_wraps_to_the_pane_width_and_anchors_below_the_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    // Cursor at column 0, row 0: plenty of room below in a 25-row terminal.
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (show-popup! pane "one two three four five six seven eight nine ten")))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(20, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let (lines, x, y) = popup_view(&ed).unwrap();
    assert!(
        lines.len() > 1,
        "text wider than the pane must wrap to multiple lines"
    );
    assert!(
        lines.iter().all(|l| oracle_width(l.as_str()) <= 16),
        "no line may exceed min(120, pane_width - 4): {lines:?}"
    );
    assert!(
        y >= 1,
        "popup must anchor below the cursor row (row 0), not above it"
    );
    assert_eq!(x, 0, "anchor column matches the cursor's column");
}

#[test]
fn wrap_is_cached_per_width_and_invalidated_only_when_width_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (show-popup! pane "one two three four five six seven eight nine ten")))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(20, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let first = popup_view_lines_arc(&ed).expect("popup must be showing after a frame");

    ed.resize_terminal(20, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let second = popup_view_lines_arc(&ed).expect("popup must still be showing");
    assert!(
        Arc::ptr_eq(&first, &second),
        "wrap must not be recomputed across frames at an unchanged max_width"
    );

    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let third = popup_view_lines_arc(&ed).expect("popup must still be showing");
    assert!(
        !Arc::ptr_eq(&second, &third),
        "wrap must be recomputed once max_width actually changes"
    );
}

/// A theme reload rebuilds `PopupLayer::content`, whose styles are baked
/// from the theme, not just the per-width wrap cache inside it, so a
/// `#:lang` popup paints the new theme's colors at an unchanged width.
/// Checked via the wrapped lines' object identity (a rebuilt content wraps
/// into a fresh `Arc`, styled or plain alike), not by comparing colors, so
/// it doesn't need a `#:lang` grammar fixture.
#[test]
fn popup_content_is_rebuilt_after_a_theme_reload() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    ed.state.dirs = repo_runtime_dirs();
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello")))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let first = popup_view_lines_arc(&ed).expect("popup must be showing after a frame");

    let fp = FocusedPane::current(&ed.view);
    crate::editor::commands::typed_theme(&mut ed, fp, Some("gruvbox"))
        .expect(":theme gruvbox must succeed");

    ed.settle();
    ed.prepare_frame(&mut ctx);
    let second = popup_view_lines_arc(&ed).expect("popup must still be showing after the reload");
    assert!(
        !Arc::ptr_eq(&first, &second),
        "a theme reload must rebuild the popup's baked content, not reuse the pre-reload cache"
    );
}

// ── Scrollable popup (`#:kind 'scrollable`) dismissal + Ctrl-u/Ctrl-d ───────

#[test]
fn ctrl_d_and_ctrl_u_scroll_a_scrollable_popup_without_touching_the_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    let tall = popup_lines(30);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let before = state(&ed);
    assert_eq!(
        ed.state.input.popup().expect("shown").scroll,
        0,
        "sanity: starts unscrolled"
    );

    ed.feed_key(key_ctrl('d'));
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let scroll_after_down = ed
        .state
        .input
        .popup()
        .expect("Ctrl-d must not close a scrollable popup")
        .scroll;
    assert!(
        scroll_after_down > 0,
        "Ctrl-d must scroll a scrollable popup's content forward"
    );
    assert_eq!(
        state(&ed),
        before,
        "Ctrl-d must scroll the popup, not the buffer, while a scrollable popup is open"
    );

    ed.feed_key(key_ctrl('u'));
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let scroll_after_up = ed
        .state
        .input
        .popup()
        .expect("Ctrl-u must not close a scrollable popup")
        .scroll;
    assert!(
        scroll_after_up < scroll_after_down,
        "Ctrl-u must scroll a scrollable popup's content back"
    );
}

/// `PopupRows::lines` is always the full wrap, `Arc`-shared with
/// `PopupContent`'s own cache regardless of scroll position, with a
/// `visible` range carrying the window into it: a scrolled popup (unlike
/// `wrap_is_cached_per_width_and_invalidated_only_when_width_changes`'s own
/// fixture, which fits in one screen and never scrolls) still costs only a
/// refcount bump per frame, not a deep clone of its visible rows.
#[test]
fn wrap_cache_stays_shared_across_frames_even_once_the_popup_scrolls() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    let tall = popup_lines(30);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let before_scroll = popup_view_lines_arc(&ed).expect("popup must be showing");

    ed.feed_key(key_ctrl('d'));
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(
        ed.state.input.popup().expect("still shown").scroll > 0,
        "sanity: Ctrl-d actually scrolled"
    );
    let after_scroll = popup_view_lines_arc(&ed).expect("popup must still be showing");
    assert!(
        Arc::ptr_eq(&before_scroll, &after_scroll),
        "the wrap cache must stay Arc-shared across a scroll, not be deep-cloned"
    );

    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let same_frame_again = popup_view_lines_arc(&ed).expect("popup must still be showing");
    assert!(
        Arc::ptr_eq(&after_scroll, &same_frame_again),
        "and stay shared across an unrelated re-render once scrolled"
    );
}

#[test]
fn ctrl_u_clamps_a_stale_scroll_after_the_window_grows_between_frames() {
    // Regression: `PopupLayer::scroll` is clamped for *rendering* every
    // frame, but that clamp writes only into the view copy, never back into
    // the model. If the popup's visible window grows without a scroll key
    // touching the model (e.g. the terminal resizes taller), the model can
    // hold a scroll value now far beyond the shrunk `max_scroll`. Ctrl-u must
    // clamp that stale value to the current `max_scroll` before subtracting,
    // or the first press could still land above it and look like a no-op.
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    let tall = popup_lines(40);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    // Force a stale scroll far beyond what a much taller frame's window
    // will allow, standing in for a scroll set before the terminal grew.
    ed.state.input.popup_mut().expect("shown").scroll = 30;

    // Grow the frame: more visible rows, so `max_scroll` shrinks well below
    // the stale value set above.
    ed.resize_terminal(80, 80);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let max_scroll_before_key = {
        let guard = ed.state.views.popup.read();
        let view = guard.as_ref().expect("popup still open");
        view.rows.total_rows.saturating_sub(view.inner_height())
    };
    assert!(
        max_scroll_before_key < 30,
        "sanity: the taller frame must shrink max_scroll below the stale value"
    );

    ed.feed_key(key_ctrl('u'));
    ed.resize_terminal(80, 80);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let scroll_after_up = ed
        .state
        .input
        .popup()
        .expect("Ctrl-u must not close a scrollable popup")
        .scroll;
    assert!(
        scroll_after_up <= max_scroll_before_key,
        "Ctrl-u must clamp a stale model scroll to the current window before \
         subtracting, not just after; got {scroll_after_up}, current max was \
         {max_scroll_before_key}"
    );
}

#[test]
fn any_other_key_closes_a_scrollable_popup_and_still_dispatches() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello" #:kind 'scrollable)))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(popup_view(&ed).is_some(), "sanity: showing");
    let head_before = ed.current_view().primary().head().offset();

    // 'l' both closes the popup and still moves the cursor right: a stray
    // key on a scrollable popup is dismiss-and-fall-through, not
    // dismiss-and-swallow.
    ed.feed_key(key('l'));
    assert!(
        ed.state.input.popup().is_none(),
        "any non-scroll key must close a scrollable popup"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        head_before.shift(1),
        "the closing key ('l') must still execute its normal motion"
    );
}

#[test]
fn ctrl_d_on_a_non_scroll_popup_still_scrolls_the_buffer() {
    // Regression guard: a plain popup (`#:kind` omitted or `'sticky`:
    // hover/sighelp today, or the diagnostic overlay before its own
    // `'transient` clear) must leave Ctrl-d/Ctrl-u to their ordinary
    // half-page-scroll binding.
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello")))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    let before = state(&ed);
    ed.feed_key(key_ctrl('d'));

    assert!(
        ed.state.input.popup().is_some()
            && ed
                .state
                .input
                .ref_of::<crate::editor::input_stack::PopupLayer>()
                .is_none(),
        "a plain (sticky-slot) popup must be untouched by Ctrl-d"
    );
    assert_ne!(
        state(&ed),
        before,
        "Ctrl-d must still run half-page-down on the buffer when the open popup isn't scrollable"
    );
}

/// A popup opened right after a jump, with no frame between, pages from
/// where the jump landed, as it does with a frame between.
#[test]
fn ctrl_d_pages_a_popup_opened_after_an_unrendered_jump() {
    let tmp = tempfile::tempdir().unwrap();
    let tall = popup_lines(30);
    let after_jump_and_page = |render_after_jump: bool| {
        let mut ed = unwrapped_editor(&numbered_lines(100), 0);
        run(
            &mut ed,
            tmp.path(),
            &format!(
                r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable)))"#
            ),
        );
        let rect = Rect::new(0, 0, 80, 25);
        ed.render_to_buf(rect);
        ed.feed_key(key('g'));
        ed.feed_key(key('e'));
        if render_after_jump {
            ed.render_to_buf(rect);
        }
        type_cmd(&mut ed, ":go");
        ed.feed_key(key_ctrl('d'));
        (
            ed.state.input.popup().map(|p| p.scroll),
            ed.current_view().primary().head(),
        )
    };

    let unrendered = after_jump_and_page(false);
    assert!(unrendered.0.is_some_and(|scroll| scroll > 0));
    assert_eq!(unrendered, after_jump_and_page(true));
}

// ── Mouse dismissal ──────────────────────────────────────────────────────

#[test]
fn a_mouse_wheel_closes_a_scrollable_popup_and_still_scrolls() {
    // Buffer taller than the viewport, so the wheel tick has
    // somewhere to scroll, which distinguishes "dismissed" from "dismissed and
    // the event's own effect was swallowed along with it".
    let tmp = tempfile::tempdir().unwrap();
    let mut lines = String::from("-[x]>line0\n");
    for i in 1..40 {
        lines.push_str(&format!("line{i}\n"));
    }
    let mut ed = editor_from(&lines);
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello" #:kind 'scrollable)))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(popup_view(&ed).is_some(), "sanity: showing");
    let top_before = ed.viewport().top().line;

    ed.handle_input(mouse_wheel(true));

    assert!(
        ed.state.input.popup().is_none(),
        "a mouse wheel tick must close a scrollable popup"
    );
    assert_eq!(
        ed.viewport().top().line,
        top_before.advance(ed.state.settings.mouse_scroll_lines),
        "the wheel tick must still scroll the buffer in the same event"
    );
}

#[test]
fn a_mouse_click_closes_a_scrollable_popup() {
    // Normal-mode click: no mode change happens, so this can't pass via the
    // `on-mode-change` hook masking the missing mouse-side dismissal.
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello" #:kind 'scrollable)))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    assert!(popup_view(&ed).is_some(), "sanity: showing");

    draw(&mut ed);
    ed.handle_input(mouse_left_down(3, 0));

    assert!(
        ed.state.input.popup().is_none(),
        "a mouse click must close a scrollable popup"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(3),
        "the click must still move the cursor to the clicked char"
    );
}

#[test]
fn a_sticky_popup_survives_mouse_input() {
    // Signature help's default `'sticky` popup must stay untouched by mouse
    // input, same as by keys.
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hello")))"#,
    );
    type_cmd(&mut ed, ":go");
    let mut ctx = RenderContext::new();
    ed.resize_terminal(80, 25);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    let in_sticky_slot = |ed: &Editor| {
        ed.state.input.popup().is_some()
            && ed
                .state
                .input
                .ref_of::<crate::editor::input_stack::PopupLayer>()
                .is_none()
    };
    assert!(in_sticky_slot(&ed), "sanity: sticky by default");

    ed.handle_input(mouse_wheel(true));

    assert!(
        in_sticky_slot(&ed),
        "a sticky popup must be untouched by mouse input"
    );
}

#[test]
fn scrollable_popup_paints_its_scrolled_window() {
    // Appearance lock: the painted rows actually shift after Ctrl-d, not
    // just the underlying `scroll` field (a regression in `draw_menu_box`'s
    // windowing wouldn't be caught by the data-only assertions above).
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    let tall = popup_lines(20);
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{tall}" #:kind 'scrollable)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    let rect = Rect::new(0, 0, 30, 15);
    // Render once before scrolling, as interactive use paints before every
    // keystroke, so Ctrl-d pages against this terminal's geometry.
    let _ = render_snapshot::render_to_styled_string(&mut ed, rect);
    ed.feed_key(key_ctrl('d'));
    let snap = render_snapshot::render_to_styled_string(&mut ed, rect);
    insta::assert_snapshot!(snap);
}

#[test]
fn popup_never_paints_outside_the_pane_rect() {
    // A snapshot-level end-to-end check: render into a small terminal and
    // confirm every non-space cell the popup could have touched stays
    // within the pane rows (no bleed into the statusline row).
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = open_headless(None);
    ed.view.theme = crate::testing::build_snapshot_theme();
    ed.feed_key(key('i'));
    for ch in "hello".chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_esc());
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "hover text")))"#,
    );
    type_cmd(&mut ed, ":go");
    let rect = Rect::new(0, 0, 30, 8);
    let snap = render_snapshot::render_to_styled_string(&mut ed, rect);
    insta::assert_snapshot!(snap);
}

// ── #:anchor 'fit ─────────────────────────────────────────────────────────────

/// The open band's wrapped lines, `Arc` and all, for identity checks.
fn popup_band_lines_arc(ed: &Editor) -> Option<Arc<hume_ui::popup::WrappedLines>> {
    ed.state
        .views
        .popup_band
        .read()
        .as_ref()
        .map(|s| Arc::clone(&s.lines))
}

/// An editor with a `:go` command opening `text` (a Scheme string literal's
/// body) as a scrollable `'fit` popup.
fn fit_popup_editor(tmp: &std::path::Path, text: &str) -> Editor {
    let mut ed = editor_from("-[x]>abcdefgh\n");
    run(
        &mut ed,
        tmp,
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane) (show-popup! pane "{text}" #:kind 'scrollable #:anchor 'fit)))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    ed
}

// An 80x24 terminal leaves the pane 23 rows: the cursor box is a third of
// that, 7 rows, 5 of them inside its frame.

#[test]
fn fit_popup_that_fits_the_cursor_box_floats_at_the_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = fit_popup_editor(tmp.path(), &popup_lines(5));

    frame(&mut ed, 80, 24);

    let (lines, _, _) = popup_view(&ed).expect("a popup that fits floats at the cursor");
    assert_eq!(lines.len(), 5);
    assert!(popup_band_lines(&ed).is_none());
}

#[test]
fn fit_popup_docks_once_its_rows_exceed_the_cursor_box() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = fit_popup_editor(tmp.path(), &popup_lines(6));

    frame(&mut ed, 80, 24);

    assert!(popup_view(&ed).is_none());
    let band = popup_band_lines(&ed).expect("a popup taller than the cursor box docks");
    assert_eq!(band.len(), 6);
}

#[test]
fn fit_popup_counts_the_rows_a_long_line_wraps_to() {
    let tmp = tempfile::tempdir().unwrap();
    let long_line = "word ".repeat(200);
    let mut ed = fit_popup_editor(tmp.path(), long_line.trim_end());

    frame(&mut ed, 80, 24);

    assert!(popup_view(&ed).is_none());
    assert!(
        popup_band_lines(&ed).is_some(),
        "one line wrapping past the cursor box docks"
    );
}

#[test]
fn fit_popup_decides_again_when_the_terminal_resizes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = fit_popup_editor(tmp.path(), &popup_lines(6));

    frame(&mut ed, 80, 24);
    assert!(popup_band_lines(&ed).is_some(), "docked on a 23-row pane");

    frame(&mut ed, 80, 40);
    assert!(popup_view(&ed).is_some(), "floats on a 39-row pane");
    assert!(popup_band_lines(&ed).is_none());

    frame(&mut ed, 80, 24);
    assert!(popup_band_lines(&ed).is_some(), "docked again");
    assert!(popup_view(&ed).is_none());
}

#[test]
fn docked_fit_popup_is_not_rewrapped_across_frames() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = fit_popup_editor(tmp.path(), &popup_lines(6));

    frame(&mut ed, 80, 24);
    let first = popup_band_lines_arc(&ed).expect("docked");
    frame(&mut ed, 80, 24);
    let second = popup_band_lines_arc(&ed).expect("still docked");

    assert!(Arc::ptr_eq(&first, &second));
}
