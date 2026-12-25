// Diagnostic gutter signs, placed by `core:lsp` itself through `set-signs!`
// (source `"lsp-diagnostics"`); see `runtime/plugins/core/lsp/lib/diagnostics.scm`'s
// `lsp/refresh-diagnostic-decorations!`. Shares `setup_diagnostics` with
// `lsp_diagnostics_inline.rs` (hoisted to `tests/unix/mod.rs`), since both
// decorations are driven by the same `on-diagnostics-changed` hook.
//
// Plugin-only signs (no diagnostics involved) are covered by the portable
// `tests/lsp_signs.rs` instead. This file is only for the diagnostic
// source itself and its interaction with an ordinary plugin sign.

use super::*;
use crate::editor::settings::{SettingText, SignColumnConfig};
use hume_engine::providers::HighlightTier;

#[test]
fn error_line_gets_a_sign_with_the_error_scope() {
    let diag: DiagFixture = ((0, 2), (0, 5), 1, "boom");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[diag]);
    let pid = ed.view.focused_pane();
    render(&mut ed);

    let error_scope = ed
        .view
        .registry
        .get("error")
        .expect("interned by the write side");

    let signs = pane_signs(&ed, pid);
    assert_eq!(signs.len(), 1);
    let sign = signs[&hume_rope::line::ContentLine::new(0)]
        .first()
        .expect("one sign on the error line");
    assert_eq!(&*sign.text, "●");
    assert_eq!(sign.scope, error_scope);
    assert_eq!(
        sign.slot, 0,
        "diagnostics are this buffer's only sign channel: slot 0"
    );
}

#[test]
fn sign_and_buffer_text_use_different_scopes_for_the_same_severity() {
    // The gutter glyph and the text span it marks are different render
    // surfaces: the editing-area scope (`diagnostic.error`) carries an
    // `underline` modifier meant for the text span, which the sign column
    // must not inherit. Regression guard for the two surfaces ever being
    // pointed at each other's scope.
    let diag: DiagFixture = ((0, 2), (0, 5), 1, "boom");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[diag]);
    let pid = ed.view.focused_pane();
    render(&mut ed);

    let gutter_scope = ed
        .view
        .registry
        .get("error")
        .expect("interned by the sign write side");
    let text_scope = ed
        .view
        .registry
        .get("diagnostic.error")
        .expect("interned by the highlight write side");
    assert_ne!(
        gutter_scope, text_scope,
        "gutter and buffer-text diagnostics must resolve to distinct scopes"
    );

    let signs = pane_signs(&ed, pid);
    let sign = signs[&hume_rope::line::ContentLine::new(0)]
        .first()
        .expect("one sign on the error line");
    assert_eq!(sign.scope, gutter_scope);

    let highlights = ed.state.panes.entries[pid]
        .render
        .highlights(HighlightTier::Diagnostic);
    assert!(
        highlights
            .iter()
            .any(|&(_, _, _, scope)| scope == text_scope),
        "buffer-text diagnostic highlight must carry the editing-area scope"
    );
}

#[test]
fn error_beats_warning_on_the_same_line() {
    let warning: DiagFixture = ((0, 0), (0, 1), 2, "warn");
    let error: DiagFixture = ((0, 4), (0, 5), 1, "err");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[warning, error]);
    let pid = ed.view.focused_pane();
    render(&mut ed);
    let error_scope = scope(&ed, "error");

    let signs = pane_signs(&ed, pid);
    assert_eq!(signs.len(), 1, "one line, one merged sign");
    let sign = signs[&hume_rope::line::ContentLine::new(0)]
        .first()
        .expect("one sign on the line");
    assert_eq!(
        sign.scope, error_scope,
        "error must win over warning on the same line regardless of publish order"
    );
}

#[test]
fn multiline_diagnostic_marks_every_line_it_touches() {
    // "abc\ndef\n": a diagnostic covering char 2 ('c') through char 6 ('f'),
    // crossing the line-0/line-1 boundary.
    let diag: DiagFixture = ((0, 2), (1, 3), 1, "boom");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abc\ndef\n", &[diag]);
    let pid = ed.view.focused_pane();
    render(&mut ed);
    let signs = pane_signs(&ed, pid);
    assert_eq!(
        signs.len(),
        2,
        "both lines the diagnostic touches get a sign"
    );
    assert!(signs.contains_key(&hume_rope::line::ContentLine::new(0)));
    assert!(signs.contains_key(&hume_rope::line::ContentLine::new(1)));
}

/// `buffer-diagnostics`'s `"end-line"` field is one past the last line
/// the diagnostic touches, independent of its sign-placement consequence
/// above: a diagnostic on one line ends at the next line, one crossing a
/// line boundary ends after the last line it reaches, and an empty one
/// still covers the line it sits on. The span `lsp/diagnostic-signs`
/// expands over is `[start-line, end-line)`.
#[test]
fn end_line_is_one_past_the_last_line_the_diagnostic_touches() {
    let single: DiagFixture = ((0, 2), (0, 5), 1, "single-line");
    let multi: DiagFixture = ((0, 2), (1, 3), 1, "multi-line");
    let through_break: DiagFixture = ((0, 1), (1, 0), 1, "through-break");
    let empty: DiagFixture = ((1, 0), (1, 0), 1, "empty");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abc\ndef\n", &[single, multi, through_break, empty]);
    let bid = ed.focused_buffer_id();

    let entries =
        crate::editor::lsp::diagnostics::diagnostics_for_buffer(&mut ed.state, bid, None, None)
            .expect("buffer-diagnostics must not error");
    let lines = |msg: &str| {
        let entry = entries
            .iter()
            .find(|e| e.message == msg)
            .unwrap_or_else(|| panic!("missing diagnostic {msg:?}"));
        (entry.start_line.index(), entry.end_line.index())
    };

    assert_eq!(lines("single-line"), (0, 1));
    assert_eq!(lines("multi-line"), (0, 2));
    assert_eq!(
        lines("through-break"),
        (0, 1),
        "a range ending at the start of the next line stops at the newline"
    );
    assert_eq!(lines("empty"), (1, 2));
}

/// `(start_char, start_line, grapheme_col)` of the one diagnostic in `text`.
fn start_of(text: &str, diag: DiagFixture) -> (usize, usize, usize) {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics(text, &[diag]);
    let bid = ed.focused_buffer_id();
    let entries =
        crate::editor::lsp::diagnostics::diagnostics_for_buffer(&mut ed.state, bid, None, None)
            .expect("buffer-diagnostics must not error");
    let entry = &entries[0];
    (
        entry.start_char,
        entry.start_line.index(),
        entry.grapheme_col,
    )
}

/// A diagnostic on the empty line after the final line break is reported on
/// the last line's final line break, and its `'start-char` names that same
/// character, so a jump lands where the entry says.
#[test]
fn start_char_of_a_diagnostic_past_the_content_is_the_character_it_is_shown_on() {
    let at_eof: DiagFixture = ((2, 0), (2, 0), 1, "at-eof");
    // "abc\ndef\n": the final `\n` is char 7, line 1, grapheme column 3.
    assert_eq!(start_of("abc\ndef\n", at_eof), (7, 1, 3));
}

/// A diagnostic already on the last line's final line break keeps its offset.
#[test]
fn start_char_of_a_diagnostic_on_the_final_line_break_is_unchanged() {
    let at_line_end: DiagFixture = ((1, 3), (2, 0), 1, "unexpected newline");
    assert_eq!(start_of("abc\ndef\n", at_line_end), (7, 1, 3));
}

/// The clamp lands on a cluster start even when the last line ends in a
/// combining sequence.
#[test]
fn start_char_of_a_diagnostic_past_the_content_never_splits_a_cluster() {
    let at_eof: DiagFixture = ((2, 0), (2, 0), 1, "at-eof");
    // "ab\ne\u{301}\n": `e` is char 3, its combining mark char 4, the final
    // `\n` char 5, which is grapheme column 1 of line 1.
    assert_eq!(start_of("ab\ne\u{301}\n", at_eof), (5, 1, 1));
}

#[test]
fn zero_diagnostics_produce_no_signs() {
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[]);
    let bid = ed.focused_buffer_id();
    let pid = ed.view.focused_pane();
    render(&mut ed);
    assert!(pane_signs(&ed, pid).is_empty());
    assert_eq!(
        ed.state.config.decorations.sign_source_count(bid),
        0,
        "a buffer with no diagnostics ever published must never reserve a \
         gutter slot: core:lsp only registers from inside the function \
         that places or clears a diagnostic sign, and that never ran here"
    );
}

#[test]
fn gutter_width_is_the_default_when_a_diagnostic_exists() {
    let diag: DiagFixture = ((0, 0), (0, 1), 1, "boom");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[diag]);
    let pid = ed.view.focused_pane();
    render(&mut ed);
    assert_eq!(
        sign_column_width(&ed, pid),
        2,
        "a diagnostic exists: column shows at the default width"
    );
}

#[test]
fn gutter_width_auto_2_expands_when_signs_exist() {
    let diag: DiagFixture = ((0, 0), (0, 1), 1, "boom");
    let DiagSetup {
        mut ed,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[diag]);
    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).overrides.gutter_signs =
        Some(SignColumnConfig::parse("auto:2").unwrap());
    let pid = ed.view.focused_pane();
    render(&mut ed);
    assert_eq!(
        sign_column_width(&ed, pid),
        3,
        "auto:2 with signs = 2 sign slots + 1 padding = 3 cells"
    );
}

/// Diagnostic signs are placed through the same `set-signs!` path as any
/// other plugin sign (source `"lsp-diagnostics"`). This proves a
/// diagnostic sign and an unrelated plugin sign on the *same* line both
/// survive into one render, in priority order, sharing the one per-pane
/// sign map rather than two.
#[test]
fn diagnostic_and_plugin_sign_share_a_line_and_both_survive_the_merge() {
    let diag: DiagFixture = ((0, 0), (0, 1), 1, "boom");
    let DiagSetup {
        mut ed,
        tmp,
        _guard,
        _root,
        ..
    } = setup_diagnostics("abcdefgh\n", &[diag]);

    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).overrides.gutter_signs =
        Some(SignColumnConfig::parse("always:2").unwrap());

    run(
        &mut ed,
        &tmp,
        r#"(define-typed-command! "arm" "" (lambda (pane)
             (register-sign-source! pane "linter" 20)
             (set-signs! pane "linter" (list (hashmap (make-default-comparator) 'line 0 'text "!" 'scope "warn-scope")))))"#,
    );
    type_cmd(&mut ed, ":arm");

    let pid = ed.view.focused_pane();
    render(&mut ed);

    let rope = ed.state.buffers.get(bid).text().rope().clone();
    let gutter_ctx = hume_engine::providers::GutterCtx {
        mode: hume_engine::types::EditorMode::Normal,
        row: hume_engine::providers::GutterRow::Body {
            primary_head_line: hume_rope::line::ContentLine::new(0),
        },
        rope: &rope,
        inputs: ed.state.gutter_inputs(&ed.view, pid),
        fold: hume_engine::providers::FoldMark::None,
        is_cursor_line: false,
    };
    let col = ed.view.panes[pid]
        .providers
        .gutter_columns()
        .next()
        .expect("sign column registered first");
    let cells = col.render_cells(
        hume_engine::types::DisplayLineKind::LineStart {
            line_idx: hume_rope::line::RopeyLine::new(0),
        },
        &gutter_ctx,
    );
    assert_eq!(
        cells.len(),
        2,
        "always:2 keeps 2 slots; both the diagnostic sign and the plugin sign must survive"
    );
    assert_eq!(
        cells[0].as_str(),
        "!",
        "plugin sign priority 20 outranks the diagnostic's fixed priority 10: slot 0"
    );
    assert_eq!(
        cells[1].as_str(),
        "●",
        "diagnostic's fixed priority 10 resolves to slot 1"
    );
}

/// A source's slot comes from the registry, not from which signs are
/// actually visible this frame. A diagnostic scrolled out of view still
/// reserves its registered slot, so a lower-priority plugin sign on a
/// visible line doesn't slide into slot 0 just because the diagnostic isn't
/// sharing this particular frame with it.
#[test]
fn ladder_is_buffer_wide_not_viewport_restricted() {
    let content: String = "line\n".repeat(60);
    let diag: DiagFixture = ((50, 0), (50, 1), 1, "boom");
    let DiagSetup {
        mut ed,
        tmp,
        _guard,
        _root,
        ..
    } = setup_diagnostics(&content, &[diag]);

    run(
        &mut ed,
        &tmp,
        r#"(define-typed-command! "arm" "" (lambda (pane)
             (register-sign-source! pane "git-diff" 0)
             (set-signs! pane "git-diff" (list (hashmap (make-default-comparator) 'line 0 'text "+" 'scope "diff.plus")))))"#,
    );
    type_cmd(&mut ed, ":arm");

    let pid = ed.view.focused_pane();
    render(&mut ed);

    let signs = pane_signs(&ed, pid);
    assert!(
        !signs.contains_key(&hume_rope::line::ContentLine::new(50)),
        "the diagnostic on line 50 is scrolled out of the 25-row viewport"
    );
    let sign = signs[&hume_rope::line::ContentLine::new(0)]
        .first()
        .expect("plugin sign on line 0");
    assert_eq!(
        sign.slot, 1,
        "the off-screen diagnostic (registered at priority 10) still reserves \
         slot 0; the visible priority-0 git sign is pushed to slot 1"
    );
}

/// Regression: a stored diagnostic computed against the pre-reload text can
/// end up with offsets past the new (shorter) content. `:e!` must clear
/// diagnostics for the reloaded buffer and re-fire `on-diagnostics-changed`
/// so `core:lsp` clears the now-stale sign along with the EOL summary.
/// This proves the sign side of that hook does the same, not just the
/// text-highlight side `diagnostics::diagnostics_for_buffer` already guards
/// via its own end-of-file clamp.
#[test]
fn reload_to_shorter_text_clears_stale_diagnostics_and_does_not_panic() {
    // Wire end character 27: the original (longer) content's length, far
    // past the much shorter reloaded content's 4 chars below.
    let diag: DiagFixture = ((0, 0), (0, 27), 1, "boom");
    let DiagSetup {
        mut ed,
        file,
        _guard,
        _root,
        ..
    } = setup_diagnostics("one two three four five six\n", &[diag]);
    let bid = ed.focused_buffer_id();
    assert_eq!(
        ed.diagnostic_counts(bid),
        (1, 0),
        "seed diagnostic must land before the reload"
    );

    std::fs::write(&file, "one\n").unwrap();
    ed.execute_typed("e!", None).unwrap();
    ed.settle();

    assert_eq!(
        ed.diagnostic_counts(bid),
        (0, 0),
        "reload must clear diagnostics computed against the pre-reload text"
    );

    let pid = ed.view.focused_pane();
    render(&mut ed); // must not panic

    let signs = pane_signs(&ed, pid);
    assert!(
        signs.is_empty(),
        "no stale sign should remain after reload clears diagnostics"
    );
}

/// A buffer leaving the languages `core:lsp` is declared for keeps none of
/// its diagnostic marks: the plugin clears them and gives back its sign
/// slot, as the buffer's close would.
#[test]
fn a_buffer_leaving_core_lsps_languages_loses_its_diagnostic_marks() {
    let root = tempfile::tempdir().unwrap();
    let (mut rig, _guard) = rust_only_core_lsp_rig(
        root.path(),
        &marked_at_start("abcdefgh\n"),
        serde_json::json!({ "capabilities": {} }),
        None,
        |_, _| {},
    );
    let sid = rig.sid("rust-analyzer");
    let diag: DiagFixture = ((0, 2), (0, 5), 1, "boom");
    let msg = publish_diagnostics_notification(&rig.uri(), &[diag]);
    rig.push(sid, msg);
    rig.ed.settle();
    let bid = rig.bid;
    let marks = |ed: &Editor| {
        let store = &ed.state.config.decorations;
        (
            store.signs_for("lsp-diagnostics", bid).len(),
            store.eol_text_for_buffer(bid).count(),
            store.sign_source_count(bid),
        )
    };
    assert_eq!(marks(&rig.ed), (1, 1, 1), "sanity: the diagnostic is drawn");

    let markdown = rig.ed.state.config.languages.intern("markdown");
    rig.ed
        .set_buffer_language(bid, Some(markdown))
        .expect_open();
    pump_lsp(&mut rig.ed);

    assert_eq!(marks(&rig.ed), (0, 0, 0));
}
