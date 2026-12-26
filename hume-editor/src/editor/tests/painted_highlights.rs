//! The paint-only highlight bridges fill the text a pane paints and no
//! more: a match, diagnostic or plugin highlight right of an unwrapped
//! pane's last column gets no span.

use hume_engine::providers::HighlightTier;
use hume_rope::offset::CharOffset;

use super::*;

/// One 400-char line of `x` with a `Q` at each of `at`, open in an
/// unwrapped pane 80 columns wide with the cursor at its start: chars 5 and
/// 50 are on screen, 250 and 390 far right of it.
fn long_line_editor(at: &[usize]) -> Editor {
    let line: String = (0..400)
        .map(|i| if at.contains(&i) { 'Q' } else { 'x' })
        .collect();
    let mut ed = open_headless(None);
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::None);
    type_text(&mut ed, &line);
    select(&mut ed, &[(0, 0)], 0);
    ed
}

/// The focused pane's `tier` spans after a frame, as `(line, start byte,
/// end byte)`.
fn painted(ed: &mut Editor, tier: HighlightTier) -> Vec<(usize, usize, usize)> {
    render(ed);
    pane_highlight_bytes(ed, ed.view.focused_pane(), tier)
}

fn diagnostic(start: usize, end: usize) -> crate::editor::lsp::diagnostics::StoredDiag {
    crate::editor::lsp::diagnostics::StoredDiag {
        start: CharOffset::new(start),
        end: CharOffset::new(end),
        severity: hume_core::DiagSeverity::Error,
        message: "boom".to_owned(),
        code: None,
        source: None,
        raw: std::sync::Arc::new(serde_json::Value::Null),
        server: hume_scripting::ServerRef {
            id: hume_lsp::backend::ServerId(0),
            name: hume_core::ServerName::parse("test-server").unwrap(),
        },
        encoding: hume_rope::position_encoding::PositionEncoding::Utf16,
    }
}

#[test]
fn search_highlights_are_the_painted_matches() {
    let mut ed = long_line_editor(&[5, 50, 250, 390]);
    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).search_pattern =
        crate::editor::search::SearchPattern::compile("Q").ok();
    assert_eq!(
        painted(&mut ed, HighlightTier::SearchMatch),
        [(0, 5, 6), (0, 50, 51)]
    );
}

#[test]
fn diagnostic_highlights_are_the_painted_diagnostics() {
    let mut ed = long_line_editor(&[]);
    let bid = ed.focused_buffer_id();
    ed.state.buffer_positions.diagnostics.replace(
        hume_lsp::backend::ServerId(0),
        bid,
        vec![diagnostic(5, 6), diagnostic(60, 65), diagnostic(250, 251)],
    );
    assert_eq!(
        painted(&mut ed, HighlightTier::Diagnostic),
        [(0, 5, 6), (0, 60, 65)]
    );
}

#[test]
fn extra_highlights_are_the_painted_ones() {
    let mut ed = long_line_editor(&[]);
    let bid = ed.focused_buffer_id();
    let scope = ed.view.registry.intern("ui.selection");
    let entry = |start, end| hume_decorations::ExtraHighlightEntry {
        start: CharOffset::new(start),
        end: CharOffset::new(end),
        scope,
    };
    ed.state.config.decorations.set_extra_highlights(
        "test".to_owned(),
        bid,
        vec![entry(5, 6), entry(60, 65), entry(250, 251)],
    );
    assert_eq!(
        painted(&mut ed, HighlightTier::Extra),
        [(0, 5, 6), (0, 60, 65)]
    );
}

/// Source `b`'s highlight starts before source `a`'s, both left of a window
/// scrolled to the line's end, and both run through it. The earlier start
/// wins where two overlap, so what is painted is `b`'s, as it is with
/// nothing cut.
#[test]
fn a_highlight_cut_by_the_window_keeps_its_place_among_those_it_overlaps() {
    let mut ed = long_line_editor(&[]);
    select(&mut ed, &[(399, 399)], 0);
    let bid = ed.focused_buffer_id();
    let (first, second) = (
        ed.view.registry.intern("ui.selection"),
        ed.view.registry.intern("ui.cursor"),
    );
    let entry = |start, scope| hume_decorations::ExtraHighlightEntry {
        start: CharOffset::new(start),
        end: CharOffset::new(400),
        scope,
    };
    let decorations = &mut ed.state.config.decorations;
    decorations.set_extra_highlights("a".to_owned(), bid, vec![entry(10, first)]);
    decorations.set_extra_highlights("b".to_owned(), bid, vec![entry(5, second)]);
    render(&mut ed);
    let scopes: Vec<_> = pane_highlights(&ed, ed.view.focused_pane(), HighlightTier::Extra)
        .into_iter()
        .map(|span| span.scope)
        .collect();
    assert_eq!(scopes, [second]);
}
