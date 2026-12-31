//! The status line, the message log, and what a script raised.

use hume_core::Severity;

use crate::editor::Editor;

/// The last status-line message, `""` when none is set.
pub(in crate::editor::tests) fn status(ed: &Editor) -> String {
    ed.state.status_msg.text().unwrap_or_default().to_owned()
}

/// `StatusElement::Custom(name)`'s rendered text for the focused buffer:
/// the render side of `(set-statusline-text! buffer name text)`.
pub(in crate::editor::tests) fn custom_text(ed: &Editor, name: &str) -> String {
    let colors = crate::statusline::colors::EditorColors::default();
    let statusline = ed.statusline();
    let (text, _) = crate::statusline::render_element(
        &crate::statusline::StatusElement::Custom(name.into()),
        &statusline,
        &colors,
        "",
    );
    text.into_owned()
}

/// The refusal of a change to `ed`'s focused buffer while it is read-only.
pub(in crate::editor::tests) fn read_only_refusal(ed: &Editor) -> String {
    format!("{} is read-only", ed.doc().display_name())
}

/// Whether the message log holds an error containing `needle`.
pub(in crate::editor::tests) fn has_error(ed: &Editor, needle: &str) -> bool {
    ed.state
        .message_log
        .entries()
        .any(|e| e.severity == Severity::Error && e.text.contains(needle))
}

/// The text of every error in the message log, oldest first.
pub(in crate::editor::tests) fn error_log(ed: &Editor) -> Vec<String> {
    log_at(ed, Severity::Error)
}

/// What the report of a script error names: its message, and the
/// expression it places the error at, which is the call that raised it.
/// The expression is read from the report's source line at the report's
/// column, up to the parenthesis that closes it.
pub(in crate::editor::tests) fn raised(report: &str) -> (String, String) {
    placed(report).unwrap_or_else(|| panic!("the report names no place: {report}"))
}

/// Whether an error of `errors` says `message` and was raised by a call of
/// `procedure`.
pub(in crate::editor::tests) fn raised_by(
    errors: &[String],
    procedure: &str,
    message: &str,
) -> bool {
    let call = format!("({procedure} ");
    errors
        .iter()
        .filter_map(|error| placed(error))
        .any(|(said, at)| said.contains(message) && at.starts_with(&call))
}

/// [`raised`], or `None` for a report that names no place.
pub(in crate::editor::tests) fn placed(report: &str) -> Option<(String, String)> {
    let mut lines = report.lines();
    let message = lines.next()?;
    let (place, source) = (lines.next()?, lines.next()?);
    let column: usize = place.rsplit(':').next()?.parse().ok()?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut expression = String::new();
    for c in source.chars().skip(column - 1) {
        expression.push(c);
        match c {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '(' if !in_string => depth += 1,
            ')' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    Some((message.to_owned(), expression))
}

/// The text of every warning in the message log, oldest first.
pub(in crate::editor::tests) fn warning_log(ed: &Editor) -> Vec<String> {
    log_at(ed, Severity::Warning)
}

/// The warnings logged that refuse something outside the editor.
pub(in crate::editor::tests) fn refusals(ed: &Editor) -> Vec<String> {
    warning_log(ed)
        .into_iter()
        .filter(|warning| warning.contains("refused"))
        .collect()
}

/// Whether `call` was refused for a file of an untrusted folder in view.
pub(in crate::editor::tests) fn refused(ed: &Editor, call: &str) -> bool {
    let refusal = format!("{call}: refused while a file in");
    refusals(ed).iter().any(|logged| logged.contains(&refusal))
}

pub(in crate::editor::tests) fn log_at(ed: &Editor, severity: Severity) -> Vec<String> {
    ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == severity)
        .map(|e| e.text.to_string())
        .collect()
}

/// Every logged message as `(severity, text)`, oldest first.
pub(in crate::editor::tests) fn log_entries(ed: &Editor) -> Vec<(Severity, &str)> {
    ed.state
        .message_log
        .entries()
        .map(|entry| (entry.severity, entry.text.as_str()))
        .collect()
}
