use hume_engine::theme::Theme;
use hume_engine::types::ResolvedStyle;
use hume_grid::Rgb;

use super::scope_headers::drawn_pane;
use super::*;

/// Two panes show one buffer with a cursor on lines 0 and 2, the primary on
/// line 2.
#[test]
fn every_cursor_line_is_numbered_selected_in_the_focused_pane_only() {
    let mut ed = editor_from("-[a]>\nb\nc\nd\n");
    let (plain, selected) = (Rgb(1, 1, 1), Rgb(2, 2, 2));
    let fg = |fg| ResolvedStyle {
        fg: Some(fg),
        ..Default::default()
    };
    ed.view.theme = Theme::new(
        [
            ("ui.linenr", fg(plain)),
            ("ui.linenr.selected", fg(selected)),
        ]
        .into(),
    );
    let cursors = [(0, 0), (4, 4)];
    // `:split` builds a pane's gutter, which `editor_from`'s own pane lacks.
    let unfocused = vsplit_focused(&mut ed);
    select(&mut ed, &cursors, 1);
    let focused = vsplit_focused(&mut ed);
    select(&mut ed, &cursors, 1);
    let buf = ed.render_to_buf(hume_grid::Rect::new(0, 0, 120, 25));

    // The color of the number on each of the first four rows.
    let number_colors = |pid| {
        let (rect, gutter) = drawn_pane(&ed, &buf, pid);
        [0, 1, 2, 3].map(|row| {
            (rect.x..rect.x + gutter)
                .map(|x| &buf[(x, rect.y + row)])
                .find(|cell| cell.text().starts_with(|c: char| c.is_ascii_digit()))
                .expect("the row shows a line number")
                .style()
                .fg
                .expect("the number has a color")
        })
    };
    assert_eq!(number_colors(focused), [selected, plain, selected, plain]);
    assert_eq!(number_colors(unfocused), [plain; 4]);
}

/// The gutter's style covers the cursor line's tint, whichever pane has
/// focus, on wrapped rows too. A scope's own background covers the gutter's.
#[test]
fn the_gutter_scopes_style_the_gutter_of_every_text_row() {
    let bg = |n| ResolvedStyle {
        bg: Some(Rgb(n, n, n)),
        ..Default::default()
    };
    let (pane, tint, plain, selected, number) = (bg(1), bg(2), bg(3), bg(4), bg(5));
    let mut ed = editor_from(&format!("-[a]>\n{}\nc\n", "b".repeat(80)));
    let unfocused = vsplit_focused(&mut ed);
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 0 });
    select(&mut ed, &[(0, 0), (2, 2)], 0);
    let focused = vsplit_focused(&mut ed);
    pin_wrap(&mut ed, hume_engine::pane::WrapMode::Soft { width: 0 });
    select(&mut ed, &[(0, 0), (2, 2)], 0);

    // The background of the gutter's last cell on each of the first rows:
    // line 0, line 1 and its wrapped row, line 2, and below the text.
    let mut gutter_bgs = |scopes: &[(&'static str, ResolvedStyle)]| {
        let base = [("ui.background", pane), ("ui.cursorline.primary", tint)];
        ed.view.theme = Theme::new(base.iter().chain(scopes).copied().collect());
        let buf = ed.render_to_buf(hume_grid::Rect::new(0, 0, 200, 25));
        [focused, unfocused].map(|pid| {
            let (rect, gutter) = drawn_pane(&ed, &buf, pid);
            [0, 1, 2, 3, 4].map(|row| ResolvedStyle {
                bg: buf[(rect.x + gutter - 1, rect.y + row)].style().bg,
                ..Default::default()
            })
        })
    };

    let [on_focused, on_unfocused] =
        gutter_bgs(&[("ui.gutter", plain), ("ui.gutter.selected", selected)]);
    assert_eq!(on_focused, [selected, selected, selected, plain, pane]);
    assert_eq!(on_unfocused[0], on_unfocused[1]);
    assert_ne!(on_unfocused[0], on_unfocused[3]);

    let [with_plain_only, _] = gutter_bgs(&[("ui.gutter", plain)]);
    assert_eq!(with_plain_only, [plain, plain, plain, plain, pane]);

    let [with_neither, _] = gutter_bgs(&[]);
    assert_eq!(with_neither, [tint, pane, pane, pane, pane]);

    let [with_number, _] = gutter_bgs(&[("ui.gutter", plain), ("ui.linenr", number)]);
    assert_eq!(with_number[3], number);
}
