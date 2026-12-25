// Diagnostics navigation: `lsp/goto-next-diagnostic`,
// `lsp/goto-prev-diagnostic`, `:diagnostics` drawer. No LSP request: reads the
// diagnostics store via `buffer-diagnostics`. Depends on `core:stdlib`
// (`stdlib/cursor-char-offset`), loaded alongside `core:lsp` via
// `RealRuntimeDirs` (both resolve from the real on-disk runtime/ dir).
//
// Not on Windows: Scheme require strings embed OS paths; backslashes are not
// escaped in Scheme string literals (same constraint as tests/plugins.rs).

use std::path::Path;

use super::*;

/// Builds the `publishDiagnostics` notification for `file`, as `republish`
/// dispatches it.
fn publish_msg(file: &Path, diags: &[DiagFixture]) -> hume_lsp::codec::Message {
    publish_diagnostics_notification(&file_uri(file), diags)
}

/// Fixture buffer: "aa\nbb\ncc\ndd\n". Char offsets: line0 'aa' = 0..2,
/// line1 'bb' = 3..5, line2 'cc' = 6..8, line3 'dd' = 9..11. Diagnostic A
/// covers 'bb' (char start 3); diagnostic B covers 'dd' (char start 9) —
/// leaves line0 "before A" and line2 "between A and B".
fn setup(diags: &[DiagFixture]) -> DiagSetup {
    setup_diagnostics("aa\nbb\ncc\ndd\n", diags)
}

/// Republishes diagnostics for `file` through the production path
/// (`dispatch_lsp_action` queues the publish, `ingest_published` ingests it
/// and queues `on-diagnostics-changed`) and settles, so the queued
/// `on-diagnostics-changed` hook (including the drawer's own refresh)
/// has run by the time this returns.
fn republish(
    ed: &mut Editor,
    sid: hume_lsp::backend::ServerId,
    file: &Path,
    diags: &[DiagFixture],
) {
    let params = params_of(publish_msg(file, diags));
    ed.dispatch_lsp_action(
        sid,
        hume_lsp::client::ClientAction::Diagnostics(
            crate::editor::lsp::diagnostics::published_for_test(params),
        ),
    );
    ed.ingest_published();
    ed.settle();
}

/// Dispatches `lsp/goto-next-diagnostic`/`lsp/goto-prev-diagnostic` (key-bindable,
/// not typed) through the keymap pipeline, the way their bound keys
/// (`g n`/`g p`) would.
fn call_and_settle(ed: &mut Editor, cmd: &str) {
    call_counted(ed, cmd, Count::typed(1));
    ed.settle();
}

const DIAG_A: DiagFixture = ((1, 0), (1, 2), 1, "problem A");
const DIAG_B: DiagFixture = ((3, 0), (3, 2), 2, "problem B");

#[test]
fn next_from_before_a_jumps_to_a() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);
    set_cursor(&mut ed, 0);

    call_and_settle(&mut ed, "lsp/goto-next-diagnostic");

    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(3),
        "must land on diagnostic A's start"
    );
}

#[test]
fn next_from_as_start_of_a_jumps_to_b_not_a() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);
    set_cursor(&mut ed, 3); // sitting exactly on A's start

    call_and_settle(&mut ed, "lsp/goto-next-diagnostic");

    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(9),
        "sitting on A must advance to B, not stay on A (next = strictly-after start)"
    );
}

#[test]
fn next_from_after_b_wraps_to_a() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);
    set_cursor(&mut ed, 11); // past both diagnostics

    call_and_settle(&mut ed, "lsp/goto-next-diagnostic");

    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(3),
        "must wrap around to A"
    );
}

#[test]
fn prev_from_after_b_jumps_to_b() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);
    set_cursor(&mut ed, 11);

    call_and_settle(&mut ed, "lsp/goto-prev-diagnostic");

    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(9),
        "must land on diagnostic B's start"
    );
}

#[test]
fn prev_from_before_a_wraps_to_b() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);
    set_cursor(&mut ed, 0);

    call_and_settle(&mut ed, "lsp/goto-prev-diagnostic");

    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(9),
        "must wrap around to B (the last entry)"
    );
}

#[test]
fn empty_buffer_reports_no_diagnostics() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[]);
    let before = state(&ed);

    call_and_settle(&mut ed, "lsp/goto-next-diagnostic");

    assert_eq!(state(&ed), before, "no diagnostics means no movement");
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.to_lowercase().contains("no diagnostics"),
        "expected a no-diagnostics message, got {msg:?}"
    );
}

#[test]
fn drawer_lists_severity_glyph_and_message_and_enter_jumps() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();

    let rows = drawer_rows(&ed);
    assert_eq!(rows.len(), 2);
    assert!(
        rows[0].contains("problem A"),
        "row must include the diagnostic's message: {rows:?}"
    );
    assert!(
        rows[0].contains('✘'),
        "severity 1 (Error) must render as the error glyph: {rows:?}"
    );
    assert!(rows[1].contains("problem B"));
    assert!(
        rows[1].contains('⚠'),
        "severity 2 (Warning) must render as the warning glyph: {rows:?}"
    );

    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op
    ed.handle_key(key_ctrl('d'));
    ed.handle_key(key_enter());
    ed.settle();
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(9),
        "selecting row 2 (B) in the drawer must jump to B's start"
    );
}

/// The drawer stays open across a buffer switch (browse-while-editing), so
/// selecting a row must jump into the buffer the drawer was opened for, not
/// whatever buffer happens to be focused when Enter is pressed.
#[test]
fn enter_jumps_into_the_drawer_s_buffer_even_after_switching_away() {
    let DiagSetup {
        mut ed,
        file,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);
    let main_bid = ed.focused_buffer_id();

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    assert_eq!(drawer_rows(&ed).len(), 2, "sanity: both rows listed");

    let other_file = file.with_file_name("other.rs");
    std::fs::write(&other_file, "xx\nyy\n").unwrap();
    ed.execute_typed("e", Some(other_file.to_str().unwrap()))
        .unwrap();
    ed.settle();
    assert_ne!(
        ed.focused_buffer_id(),
        main_bid,
        "sanity: focus actually moved to the other buffer"
    );
    assert!(
        ed.state.input.drawer().is_some(),
        "sanity: the drawer survives the buffer switch by design"
    );

    ed.handle_key(key_enter());
    ed.settle();

    assert_eq!(
        ed.focused_buffer_id(),
        main_bid,
        "Enter must jump back into the drawer's own buffer"
    );
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(3),
        "selecting row 1 (A, still selected) must jump to A's start inside main.rs"
    );
}

// ── Live refresh: the drawer follows corrected publishes ────────────────────
// The drawer freezes its rows at open time; the plugin rebuilds them on
// every `on-diagnostics-changed` for its buffer (see
// `runtime/plugins/core/lsp/lib/diagnostics.scm`). These tests drive the whole
// path: scripted publish → store → hook → `drawer-update-list!`.

const DIAG_C: DiagFixture = ((2, 0), (2, 2), 1, "problem C");

/// Fixing an error updates the open drawer's list, not only the statusline
/// count.
#[test]
fn drawer_refreshes_rows_when_a_diagnostic_is_fixed() {
    let DiagSetup {
        mut ed,
        file,
        sid,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    assert_eq!(drawer_rows(&ed).len(), 2, "sanity: both rows listed");

    republish(&mut ed, sid, &file, &[DIAG_B]);

    let rows = drawer_rows(&ed);
    assert_eq!(rows.len(), 1, "the fixed diagnostic must disappear");
    assert!(
        rows[0].contains("problem B"),
        "the surviving diagnostic must remain: {rows:?}"
    );
}

/// Three rows, middle one selected, first one fixed: the selection must
/// follow the surviving diagnostic by identity (message + severity), not by
/// index. A plain index clamp would land on B here instead of C.
#[test]
fn drawer_keeps_selection_on_the_surviving_diagnostic() {
    let DiagSetup {
        mut ed,
        file,
        sid,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_C, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op
    ed.handle_key(key_ctrl('d')); // select C (row 1 of [A, C, B])

    republish(&mut ed, sid, &file, &[DIAG_C, DIAG_B]);

    let rows = drawer_rows(&ed);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].contains("problem C"), "C must still lead: {rows:?}");
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        0,
        "selection must follow C to its new index, not stay at 1 (B)"
    );
}

/// The selected diagnostic itself fixed: the selection moves to the item now
/// at that position (the next one) rather than tracking a stale index.
#[test]
fn drawer_moves_selection_to_next_when_the_selected_diagnostic_is_fixed() {
    let DiagSetup {
        mut ed,
        file,
        sid,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_C, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    render(&mut ed); // establishes real geometry so Ctrl-d below isn't a pre-frame no-op
    ed.handle_key(key_ctrl('d')); // select C (row 1 of [A, C, B])

    republish(&mut ed, sid, &file, &[DIAG_A, DIAG_B]);

    let rows = drawer_rows(&ed);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        ed.state.input.drawer().unwrap().selected,
        1,
        "C is gone: selection must sit on B, the next item: {rows:?}"
    );
    assert!(rows[1].contains("problem B"), "row 1 must be B: {rows:?}");
}

/// Fixing the last error auto-closes the drawer instead of leaving an empty
/// (or stale) list behind.
#[test]
fn drawer_closes_when_all_diagnostics_are_fixed() {
    let DiagSetup {
        mut ed,
        file,
        sid,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");

    republish(&mut ed, sid, &file, &[]);

    assert!(
        ed.state.input.drawer().is_none(),
        "an empty publish must close the drawer"
    );
    assert!(
        ed.state.views.drawer.read().is_none(),
        "the view must follow the closed model"
    );
}

/// Raising `lsp-diagnostics-min-severity` must refresh the open drawer,
/// not just future opens and the decorations: the drawer snapshots
/// `buffer-diagnostics` (which defaults to the floor) at open time.
#[test]
fn drawer_refreshes_rows_when_the_severity_floor_changes() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    assert_eq!(drawer_rows(&ed).len(), 2, "sanity: both rows listed");

    type_cmd(&mut ed, ":set global lsp-diagnostics-min-severity=error");
    ed.settle();

    let rows = drawer_rows(&ed);
    assert_eq!(rows.len(), 1, "the below-floor warning must disappear");
    assert!(
        rows[0].contains("problem A"),
        "the surviving error must remain: {rows:?}"
    );
}

/// A refresh that shrinks the row list must also pull a stale, deep `scroll`
/// back into range. `lsp/refresh-diagnostics-drawer!` goes through
/// `drawer-update-list!` -> `EditorState::set_drawer_items`, which clamps
/// `selected` but leaves `scroll` alone; `EditorState::
/// clamp_drawer_scroll_to_terminal`, run every frame from `prepare_frame`,
/// is what pulls it back into range, so this drives one frame after the
/// refresh before reading `scroll` back. Shrinks 3 diagnostics down to 2,
/// rather than 2 down to 1, so the surviving selection lands at a *nonzero*
/// new index; a selection of `0` would already zero the scroll through the
/// ordinary "selected < scroll" arm regardless of the `len` cap this test
/// targets.
#[test]
fn drawer_scroll_is_reclamped_when_the_severity_floor_shrinks_the_list() {
    use crate::editor::input_stack::DrawerLayer;
    use hume_engine::pipeline::RenderContext;

    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[DIAG_A, DIAG_C, DIAG_B]);

    // Record the terminal area before opening the drawer: the scroll
    // clamp reads it to agree with what the engine will next paint (same
    // setup `lsp_drawer.rs`'s own scroll tests use). 40x10 gives a 5-row
    // band, so both survivors (2 rows) fit inside `visible_rows` once B (the
    // one below-floor diagnostic) is filtered out, the shape that requires
    // the `len` cap rather than the ordinary in-window formula.
    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 10);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    assert_eq!(
        drawer_rows(&ed).len(),
        3,
        "sanity: all three rows listed, ascending by line (A, C, B)"
    );

    // Select the last row (B, the only warning, dropped by the floor
    // change below) and set a scroll deep enough that, once B is gone,
    // "the item at B's old position" (`lsp/diag-refresh-index`'s no-survivor
    // fallback) lands on row 1 (C) rather than row 0.
    {
        let drawer = ed
            .state
            .input
            .find_mut::<DrawerLayer>()
            .expect("sanity: drawer open");
        drawer.selected = 2;
        drawer.scroll = 12;
    }

    type_cmd(&mut ed, ":set global lsp-diagnostics-min-severity=error");
    ed.settle();
    // `scroll` is clamped at frame time (`clamp_drawer_scroll_to_terminal`),
    // not by the refresh itself: a frame must run before reading it back.
    ed.prepare_frame(&mut ctx);

    let rows = drawer_rows(&ed);
    assert_eq!(rows.len(), 2, "sanity: only the warning (B) drops");
    let drawer = ed.state.input.drawer().expect("drawer still open");
    assert_eq!(
        drawer.selected, 1,
        "sanity: refresh-index falls back to B's old row, now naming C"
    );
    assert_eq!(
        drawer.scroll, 0,
        "scroll must be pulled back in range, not left pointing past the shrunken list"
    );
}

/// Raising the floor past every visible diagnostic closes the drawer, the
/// same as fixing the last diagnostic does.
#[test]
fn drawer_closes_when_the_severity_floor_hides_everything() {
    let warning_only: DiagFixture = ((1, 0), (1, 2), 2, "just a warning");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[warning_only]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();
    assert!(ed.state.input.drawer().is_some(), "sanity: drawer open");

    type_cmd(&mut ed, ":set global lsp-diagnostics-min-severity=error");
    ed.settle();

    assert!(
        ed.state.input.drawer().is_none(),
        "hiding every row must close the drawer"
    );
    assert!(
        ed.state.views.drawer.read().is_none(),
        "the view must follow the closed model"
    );
}

/// A foreign replace must kill tracking: another owner's
/// `drawer-show-list!` fires `#f` to our callback with our own (still
/// current) token, so the next publish for our buffer must leave the
/// foreign rows alone instead of refreshing them.
#[test]
fn foreign_replace_kills_refresh_tracking() {
    let DiagSetup {
        mut ed,
        file,
        tmp,
        sid,
        _guard,
        _root,
    } = setup(&[DIAG_A, DIAG_B]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();

    // Evaled against the live host, not a fresh one: `run` would replace
    // `ed.scripting` and drop the refresh hook under test itself.
    let mut scripting = ed.scripting.take().expect("setup installs scripting");
    eval_with_real_host(
        &mut ed,
        &mut scripting,
        r#"(define-typed-command! "foreign" "" (lambda (pane)
             (drawer-show-list! pane (map (lambda (row) (cons row row)) (list "foreign")) (lambda (row tok) (if #f #f)))))"#,
        &tmp,
    );
    ed.scripting = Some(scripting);
    type_cmd(&mut ed, ":foreign");
    ed.settle();
    assert_eq!(drawer_rows(&ed), vec!["foreign".to_string()]);

    republish(&mut ed, sid, &file, &[DIAG_B]);

    assert_eq!(
        drawer_rows(&ed),
        vec!["foreign".to_string()],
        "tracking died with the replace: our publish must not refresh foreign rows"
    );
}

/// Each row's severity mark, its first character, takes that severity's
/// message color.
#[test]
fn drawer_rows_color_their_severity_mark() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup(&[
        ((0, 0), (0, 2), 1, "an error"),
        ((1, 0), (1, 2), 2, "a warning"),
        ((2, 0), (2, 2), 3, "an info"),
        ((3, 0), (3, 2), 4, "a hint"),
    ]);

    type_cmd(&mut ed, ":diagnostics");
    ed.settle();

    assert_drawer_styles(
        &mut ed,
        &[
            (
                NO_ROW_SCOPES,
                &[(0, 1, "diagnostic.error.message-text", None)],
            ),
            (
                NO_ROW_SCOPES,
                &[(0, 1, "diagnostic.warning.message-text", None)],
            ),
            (
                NO_ROW_SCOPES,
                &[(0, 1, "diagnostic.info.message-text", None)],
            ),
            (
                NO_ROW_SCOPES,
                &[(0, 1, "diagnostic.hint.message-text", None)],
            ),
        ],
    );
}
