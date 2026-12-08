//! The text a run halted by an error reports.

use std::path::Path;

use hume_platform::path::display_form;
use hume_rope::column::CharCol;
use hume_rope::grapheme::str_grapheme_col;
use hume_rope::width::ELLIPSIS;
use hume_scheme::{Error, Heap, PrintMode, Printed, print};

/// How many bytes of printed text all the irritants of one error share.
const IRRITANT_LIMIT: usize = 4096;

/// The report of `error`, whose irritants live in `heap`, in up to three
/// lines:
///
/// 1. the message, then each irritant as `write` prints it. The first
///    irritant the limit cuts is followed by an ellipsis and ends the list.
/// 2. `source:line:column` of the innermost backtrace entry that has a
///    position, the column counted in grapheme clusters.
/// 3. the text of that line.
///
/// An error with no positioned entry has the first line alone.
pub(super) fn report(heap: &Heap, error: &Error) -> String {
    let mut text = String::from(error.message());
    let mut left = IRRITANT_LIMIT;
    for &irritant in error.irritants() {
        text.push(' ');
        let start = text.len();
        let printed = print(heap, irritant, PrintMode::Write, &mut text, left);
        left -= text.len() - start;
        if printed == Printed::Cut {
            text.push_str(ELLIPSIS);
            break;
        }
    }
    let positioned = error
        .backtrace()
        .iter()
        .find_map(|location| Some((location.source_name(), location.position()?)));
    if let Some((source, position)) = positioned {
        let column = str_grapheme_col(position.line_text, CharCol::new(position.column - 1));
        text.push_str(&format!(
            "\n{}:{}:{}\n{}",
            display_form(Path::new(source)),
            position.line,
            column.number(),
            position.line_text
        ));
    }
    text
}
