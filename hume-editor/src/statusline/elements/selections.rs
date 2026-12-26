use hume_engine::types::ResolvedStyle;
use std::borrow::Cow;

use super::StatuslineElement;
use crate::statusline::HumeStatusline;
use crate::statusline::colors::EditorColors;

pub(in crate::statusline) struct SelectionsElement;

impl StatuslineElement for SelectionsElement {
    /// The primary selection's 1-based position in document order, and how
    /// many selections there are.
    type Data<'a> = (usize, usize);

    fn read<'a>(editor: &'a HumeStatusline<'_>) -> Self::Data<'a> {
        let view = editor.current_view();
        (view.primary().index() + 1, view.len())
    }

    fn format<'a>(
        (current, total): Self::Data<'a>,
        colors: &EditorColors,
    ) -> (Cow<'a, str>, ResolvedStyle) {
        let text = if total > 1 {
            Cow::Owned(format!("⌶ {current}/{total}"))
        } else {
            Cow::Borrowed("")
        };
        (text, colors.statusline)
    }
}
