//! One row of a scrolling list (drawer, menu, picker): its text, the parts
//! of it theme scopes style, and the scope that styles the whole row.
//!
//! A row's scope styles it while it is not selected; the selected row always
//! takes the list's selected-row style. A span names one scope for each case,
//! and neither falls back to the other: a color chosen to read on the list's
//! background can match the highlight's.

use std::sync::Arc;

use hume_core::TruncateEnd;
use hume_engine::render::Canvas;
use hume_engine::theme::Theme;
use hume_engine::types::{ResolvedStyle, ScopeId};
use hume_grid::Rect;
use hume_rope::spanned::{self, SpannedText};

/// The scopes that style one span of a list row: `scope` while the row is
/// not the selected one, `selected` while it is. With no `selected`, the
/// span's text takes the selected row's own style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanScopes {
    pub scope: ScopeId,
    pub selected: Option<ScopeId>,
}

impl SpanScopes {
    fn for_row(self, is_selected: bool) -> Option<ScopeId> {
        if is_selected {
            self.selected
        } else {
            Some(self.scope)
        }
    }
}

/// One list row: its text, the parts of it theme scopes style, and the scope
/// layered over the list's style for the whole row while it is not selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    content: SpannedText<SpanScopes>,
    scope: Option<ScopeId>,
}

impl ListRow {
    /// A row with no styled part.
    pub fn plain(text: String) -> Self {
        Self::styled(SpannedText::plain(text))
    }

    /// A row whose spans style parts of its text.
    pub fn styled(content: SpannedText<SpanScopes>) -> Self {
        Self {
            content,
            scope: None,
        }
    }

    /// This row with `scope`, if any, styling the whole of it.
    pub fn with_scope(self, scope: Option<ScopeId>) -> Self {
        Self { scope, ..self }
    }

    pub fn text(&self) -> &str {
        self.content.text()
    }

    /// This row cut to `budget` cells at its `cut` end, by
    /// [`truncate_spanned`](hume_rope::width::truncate_spanned).
    pub fn fit(self, budget: usize, cut: TruncateEnd) -> Self {
        Self {
            content: hume_rope::width::truncate_spanned(self.content, budget, cut),
            ..self
        }
    }

    /// This row cut to `budget` cells at its `cut` end, as [`Self::fit`]
    /// cuts it, sharing `self` when it already fits.
    pub fn fit_shared(self: &Arc<Self>, budget: usize, cut: TruncateEnd) -> Arc<Self> {
        if hume_rope::width::chrome_width(self.text()) <= budget {
            Arc::clone(self)
        } else {
            Arc::new(Self::clone(self).fit(budget, cut))
        }
    }

    /// This row followed by `after`, unstyled.
    pub(crate) fn append(self, after: &str) -> Self {
        Self {
            content: self.content.append(after),
            ..self
        }
    }

    /// The whole text as consecutive runs, each with the style it adds over
    /// the row's own: a span adds the style of its scope for a selected or
    /// unselected row, and the text between spans adds nothing.
    fn runs<'a>(
        &'a self,
        theme: &'a Theme,
        is_selected: bool,
    ) -> impl Iterator<Item = (&'a str, ResolvedStyle)> {
        spanned::runs(self.content.text(), self.content.spans()).map(move |(run, scopes)| {
            let style = scopes
                .and_then(|scopes| scopes.for_row(is_selected))
                .map_or_else(ResolvedStyle::default, |scope| theme.resolve_layer(scope));
            (run, style)
        })
    }
}

/// The styles a list paints its rows in.
#[derive(Clone, Copy)]
pub(crate) struct ListStyles {
    /// Every row's style, under its own scope.
    pub base: ResolvedStyle,
    /// Layered over `base` for the selected row.
    pub selected: ResolvedStyle,
}

impl ListStyles {
    /// The selected row's style: a color `selected` leaves unset stays the
    /// list's.
    pub fn selected_row(self) -> ResolvedStyle {
        self.base.layer(self.selected)
    }
}

/// Paint one list row over `area`, one cell row tall: the row's background
/// across it, then the row's runs up to its right edge, each layered over
/// the row's style. That is [`ListStyles::selected_row`] when `is_selected`,
/// else the row's own scope layered over the list's base style. A row that
/// is not selected and has no scope leaves the background as it is. `None`
/// is a row not rendered yet, which paints only its highlight.
pub(crate) fn draw_row(
    canvas: &mut Canvas,
    area: Rect,
    row: Option<&ListRow>,
    theme: &Theme,
    is_selected: bool,
    styles: ListStyles,
) {
    let own_style = if is_selected {
        Some(styles.selected_row())
    } else {
        row.and_then(|row| row.scope)
            .map(|scope| styles.base.layer(theme.resolve_layer(scope)))
    };
    if let Some(style) = own_style {
        canvas.fill_rect_bg(area, style);
    }
    let row_style = own_style.unwrap_or(styles.base);
    let runs = row
        .into_iter()
        .flat_map(|row| row.runs(theme, is_selected))
        .map(|(text, over)| (text, row_style.layer(over)));
    paint_styled_row(canvas, area.x, area.y, runs, area.right());
}

/// Paint `runs` left to right from `(x, y)`, each in its own style, stopping
/// at `right_edge`. Every row goes through it: a list's rows ([`draw_row`])
/// and a popup's lines in [`draw_menu_box`](crate::menu_box::draw_menu_box).
pub(crate) fn paint_styled_row<'a>(
    canvas: &mut Canvas,
    x: u16,
    y: u16,
    runs: impl IntoIterator<Item = (&'a str, ResolvedStyle)>,
    right_edge: u16,
) {
    let mut cx = x;
    for (run_text, run_style) in runs {
        cx = canvas.write_text_run(cx, y, run_text, run_style, right_edge);
    }
}

#[cfg(test)]
mod tests;
