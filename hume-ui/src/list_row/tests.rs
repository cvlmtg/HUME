use std::collections::HashMap;
use std::sync::Arc;

use hume_core::TruncateEnd;
use hume_engine::render::Canvas;
use hume_engine::theme::{ScopeRegistry, Theme};
use hume_engine::types::ResolvedStyle;
use hume_grid::{Grid, Rect, Rgb};
use hume_rope::spanned::SpannedText;

use super::{ListRow, RowScopes, SpanScopes, draw_row, paint_styled_row};
use crate::symbols_in;

fn style() -> ResolvedStyle {
    ResolvedStyle::default()
}

fn scoped_row() -> ListRow {
    let mut registry = ScopeRegistry::new();
    ListRow::plain("abcdef".into()).with_scopes(RowScopes {
        scope: Some(registry.intern("diagnostic.warning.message-text")),
        selected: Some(registry.intern("diagnostic.warning.message")),
    })
}

#[test]
fn a_cut_keeps_the_rows_scopes() {
    let row = scoped_row();
    let scopes = row.scopes;
    assert_eq!(row.fit(3, TruncateEnd::Tail).scopes, scopes);
}

#[test]
fn an_append_keeps_the_rows_scopes() {
    let row = scoped_row();
    let scopes = row.scopes;
    assert_eq!(row.append("gh").scopes, scopes);
}

#[test]
fn a_shared_fit_shares_a_row_that_fits_and_cuts_one_that_does_not() {
    let row = Arc::new(scoped_row());

    let fits = row.fit_shared(6, TruncateEnd::Tail);
    assert!(Arc::ptr_eq(&fits, &row));

    let cut = row.fit_shared(3, TruncateEnd::Tail);
    assert_eq!(*cut, scoped_row().fit(3, TruncateEnd::Tail));
}

#[test]
fn styled_runs_stay_adjacent_when_a_run_holds_an_undrawable_grapheme() {
    // A zero-width space draws as nothing, so writing it into the cell
    // reserved for it would leave the terminal's cursor where it was and
    // slide the rest of the row one column left. It renders as its codepoint
    // instead (the same substitution buffer text gets), and the next run
    // begins after the whole placeholder.
    let mut buf = Grid::new(20, 3);
    let theme = Theme::default();
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    let runs: Vec<(String, ResolvedStyle)> = vec![
        ("a\u{200B}b".to_string(), style()),
        ("cd".to_string(), style()),
    ];
    paint_styled_row(
        &mut canvas,
        0,
        1,
        runs.iter().map(|(t, s)| (t.as_str(), *s)),
        20,
    );

    // The placeholder spans the columns reserved for it, and the second run
    // starts in the cell right after it.
    insta::assert_snapshot!(symbols_in(&buf, Rect::new(0, 1, 12, 1)), @"a<200b>bcd");
}

#[test]
fn styled_runs_stop_at_the_right_edge() {
    // Runs are bounded by the caller's edge, not by the terminal buffer's: a
    // row wider than its box must be clipped at the border rather than
    // written over it. A cluster that would straddle the edge is dropped
    // whole, never half-drawn.
    let mut buf = Grid::new(20, 3);
    let theme = Theme::default();
    let mut canvas = Canvas::new(&mut buf, theme.ui().invisible, None);
    let runs: Vec<(String, ResolvedStyle)> = vec![
        ("abc".to_string(), style()),
        ("\u{6F22}z".to_string(), style()),
    ];
    // Edge at 4: "abc" fills 0..3, and 漢 would need cells 3 and 4, so it is
    // dropped, leaving 'z' nowhere to start from either.
    paint_styled_row(
        &mut canvas,
        0,
        1,
        runs.iter().map(|(t, s)| (t.as_str(), *s)),
        4,
    );

    insta::assert_snapshot!(symbols_in(&buf, Rect::new(0, 1, 8, 1)), @"abc");
}

/// A span with no selected scope takes the selected row's own style, so a
/// theme's color for it cannot match the highlight's background.
#[test]
fn a_span_without_a_selected_scope_takes_the_selected_rows_style() {
    let colors = |fg, bg| ResolvedStyle {
        fg: Some(fg),
        bg: Some(bg),
        ..Default::default()
    };
    let span = colors(Rgb(1, 0, 0), Rgb(2, 0, 0));
    let selected = colors(Rgb(3, 0, 0), Rgb(4, 0, 0));
    let mut registry = ScopeRegistry::new();
    let scopes = SpanScopes {
        scope: registry.intern("ui.cursor.match.search"),
        selected: None,
    };
    let mut theme = Theme::new(HashMap::from([("ui.cursor.match.search", span)]));
    theme.bake(&registry);
    let row = ListRow::styled(SpannedText::new("abc".to_string(), vec![(1, 2, scopes)]).unwrap());
    let mut grid = Grid::new(3, 1);
    let mut canvas = Canvas::new(&mut grid, theme.ui().invisible, None);

    draw_row(
        &mut canvas,
        Rect::new(0, 0, 3, 1),
        Some(&row),
        &theme,
        true,
        selected,
        style(),
    );

    let shown = [0, 1, 2].map(|x| {
        let style = grid[(x, 0)].style();
        (style.fg, style.bg)
    });
    assert_eq!(shown, [(selected.fg, selected.bg); 3]);
}

/// A color the selected style leaves unset is the row's own, on its text and
/// on the rest of the highlight bar.
#[test]
fn a_selected_style_keeps_the_row_colors_it_does_not_set() {
    let (base_fg, base_bg) = (Some(Rgb(1, 0, 0)), Some(Rgb(2, 0, 0)));
    let (fg, bg) = (Some(Rgb(3, 0, 0)), Some(Rgb(4, 0, 0)));
    let colors = |fg, bg| ResolvedStyle {
        fg,
        bg,
        ..Default::default()
    };
    let theme = Theme::default();
    let row = ListRow::plain("a".into());

    for (selected, expected) in [
        (colors(fg, None), (fg, base_bg)),
        (colors(None, bg), (base_fg, bg)),
    ] {
        let mut grid = Grid::new(2, 1);
        let mut canvas = Canvas::new(&mut grid, theme.ui().invisible, None);
        draw_row(
            &mut canvas,
            Rect::new(0, 0, 2, 1),
            Some(&row),
            &theme,
            true,
            selected,
            colors(base_fg, base_bg),
        );
        let shown = [0, 1].map(|x| {
            let style = grid[(x, 0)].style();
            (style.fg, style.bg)
        });
        assert_eq!(shown, [expected, expected], "selected style {selected:?}");
    }
}

/// A row's scope paints its text and the cells past it, keeping the list's
/// colors where it sets none, and a span layers over it. The selected row
/// takes nothing from it, not even a color the selected style leaves unset.
#[test]
fn a_rows_scope_styles_the_whole_row_unless_it_is_selected() {
    let colors = |fg, bg| ResolvedStyle {
        fg,
        bg,
        ..Default::default()
    };
    let (base_fg, base_bg) = (Some(Rgb(1, 0, 0)), Some(Rgb(2, 0, 0)));
    let (row_fg, row_bg) = (Some(Rgb(3, 0, 0)), Some(Rgb(4, 0, 0)));
    let selected_bg = Some(Rgb(5, 0, 0));
    let span_fg = Some(Rgb(6, 0, 0));

    for (row_style, is_selected, text, span, past_text) in [
        (
            colors(row_fg, row_bg),
            false,
            (row_fg, row_bg),
            (span_fg, row_bg),
            row_bg,
        ),
        (
            colors(row_fg, None),
            false,
            (row_fg, base_bg),
            (span_fg, base_bg),
            base_bg,
        ),
        (
            colors(row_fg, row_bg),
            true,
            (base_fg, selected_bg),
            (base_fg, selected_bg),
            selected_bg,
        ),
    ] {
        let mut registry = ScopeRegistry::new();
        let span_scopes = SpanScopes {
            scope: registry.intern("span"),
            selected: None,
        };
        let row_scopes = RowScopes {
            scope: Some(registry.intern("row")),
            selected: None,
        };
        let mut theme = Theme::new(HashMap::from([
            ("span", colors(span_fg, None)),
            ("row", row_style),
        ]));
        theme.bake(&registry);
        let content = SpannedText::new("ab".to_string(), vec![(1, 2, span_scopes)]).unwrap();
        let row = ListRow::styled(content).with_scopes(row_scopes);
        let area = Rect::new(0, 0, 3, 1);
        let mut grid = Grid::new(3, 1);
        let mut canvas = Canvas::new(&mut grid, theme.ui().invisible, None);
        let base = colors(base_fg, base_bg);
        canvas.fill_rect_bg(area, base);

        draw_row(
            &mut canvas,
            area,
            Some(&row),
            &theme,
            is_selected,
            colors(None, selected_bg),
            base,
        );

        let case = format!("{row_style:?}, selected: {is_selected}");
        let shown = |x| {
            let style = grid[(x, 0)].style();
            (style.fg, style.bg)
        };
        assert_eq!(shown(0), text, "text: {case}");
        assert_eq!(shown(1), span, "span: {case}");
        assert_eq!(shown(2).1, past_text, "past the text: {case}");
    }
}
