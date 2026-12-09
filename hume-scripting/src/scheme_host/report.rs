//! The text a run halted by an error reports.

use std::path::Path;

use hume_platform::path::display_form;
use hume_rope::column::CharCol;
use hume_rope::grapheme::str_grapheme_col;
use hume_rope::width::ELLIPSIS;
use hume_scheme::{Error, Heap, PrintMode, Printed, Value, print};

use super::libraries::embedded_source;

/// How many bytes of printed text all the irritants of one error share.
const IRRITANT_LIMIT: usize = 4096;

/// `message`, then each of `irritants`, whose values live in `heap`, as
/// `write` prints it. The first irritant the limit cuts is followed by an
/// ellipsis and ends the list.
pub(super) fn message_line(heap: &Heap, message: &str, irritants: &[Value]) -> String {
    let mut text = String::from(message);
    let mut left = IRRITANT_LIMIT;
    for &irritant in irritants {
        text.push(' ');
        let start = text.len();
        let printed = print(heap, irritant, PrintMode::Write, &mut text, left);
        left -= text.len() - start;
        if printed == Printed::Cut {
            text.push_str(ELLIPSIS);
            break;
        }
    }
    text
}

/// The text `write` prints for `value`, which lives in `heap`, cut at the
/// irritant limit.
pub(super) fn written(heap: &Heap, value: Value) -> String {
    let mut text = String::new();
    if print(heap, value, PrintMode::Write, &mut text, IRRITANT_LIMIT) == Printed::Cut {
        text.push_str(ELLIPSIS);
    }
    text
}

/// What `(error-text value)` returns: for an error object, its
/// [`message_line`]; for any other value, the text `display` prints.
pub(super) fn error_text(heap: &Heap, value: Value) -> String {
    caught(heap, value, error_line)
}

/// What a contained failure logs for `value`, the object its handler
/// caught: for an error object, the [`report`] of its error, whose place is
/// in the frames above that handler; for any other value, the text
/// `display` prints.
pub(super) fn error_report(heap: &Heap, value: Value) -> String {
    caught(heap, value, report)
}

/// `text` of the error of the error object `value`, or, for any other
/// value, the text `display` prints.
fn caught(heap: &Heap, value: Value, text: fn(&Heap, &Error) -> String) -> String {
    match heap.error_of(value) {
        Some(error) => text(heap, &error),
        None => {
            let mut text = String::new();
            print(heap, value, PrintMode::Display, &mut text, usize::MAX);
            text
        }
    }
}

/// The first line of the report of `error`, whose irritants live in `heap`:
/// what `(error-text e)` returns for the error object a script catches.
pub(super) fn error_line(heap: &Heap, error: &Error) -> String {
    message_line(heap, error.message(), error.irritants())
}

/// The report of `error`, whose irritants live in `heap`, in up to three
/// lines:
///
/// 1. the [`message_line`] of the error.
/// 2. `source:line:column` of the innermost backtrace entry that has a
///    position in the script's own code, the column counted in grapheme
///    clusters. An error raised under a procedure of a library compiled
///    into HUME (`call!`, `load-plugin!`) is thereby placed at the script's
///    call of it. When no entry lies outside those libraries, the innermost
///    one with a position stands.
/// 3. the text of that line.
///
/// An error with no positioned entry has the first line alone.
pub(super) fn report(heap: &Heap, error: &Error) -> String {
    let mut text = error_line(heap, error);
    let positioned = |own: bool| {
        error.backtrace().iter().find_map(|location| {
            let source = location.source_name();
            (!own || !embedded_source(source)).then_some(())?;
            Some((source, location.position()?))
        })
    };
    if let Some((source, position)) = positioned(true).or_else(|| positioned(false)) {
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
