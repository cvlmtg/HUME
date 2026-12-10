//! The code blocks of `user-manual/docs/scripting/scheme-crash-course.md`,
//! run in page order as the user's code. A form followed by `; → RESULT` must
//! give the first datum of `RESULT`, one followed by `; error:` must raise,
//! and any other form must run. `MockHost` knows the editor's own events, so
//! the page's `register-hook!` examples register as they would in HUME.

use std::collections::BTreeSet;
use std::ops::Range;

use super::*;

const PAGE: &str = include_str!("../../../user-manual/docs/scripting/scheme-crash-course.md");

/// What the page says about one top-level form.
enum Claim<'page> {
    /// `; → RESULT`: the text after the arrow, which starts with the value.
    Gives(&'page str),
    /// `; error: …`
    Raises,
    /// No result shown: the form only has to run.
    Runs,
}

struct Form<'page> {
    /// The page line the form ends on, counted from 1.
    line: usize,
    text: &'page str,
    claim: Claim<'page>,
}

/// The page line holding byte `offset`, counted from 1.
fn line_at(offset: usize) -> usize {
    PAGE[..offset].matches('\n').count() + 1
}

/// The byte range of each ```` ```scheme ```` block's code.
fn blocks() -> Vec<Range<usize>> {
    let mut blocks = Vec::new();
    let mut open = None;
    let mut offset = 0;
    for line in PAGE.split_inclusive('\n') {
        match (open, line.trim_end()) {
            (None, "```scheme") => open = Some(offset + line.len()),
            (Some(start), "```") => {
                blocks.push(start..offset);
                open = None;
            }
            _ => {}
        }
        offset += line.len();
    }
    assert!(open.is_none(), "the page ends inside a code block");
    blocks
}

/// The `; →` or `; error:` comment on the rest of the line after `end`, or
/// alone on the line after it, with the page line it sits on.
fn annotation(end: usize) -> Option<(usize, &'static str)> {
    let mut lines = PAGE[end..].split('\n');
    let rest = lines.next().unwrap_or_default();
    let (line, comment) = if rest.trim().is_empty() {
        (line_at(end) + 1, lines.next().unwrap_or_default())
    } else {
        (line_at(end), rest)
    };
    let text = comment.trim_start().strip_prefix(';')?.trim();
    (text.starts_with('→') || text.starts_with("error:")).then_some((line, text))
}

/// Every top-level form of the page's code blocks, in page order. Panics on
/// a `; →` or `; error:` comment that follows no form.
fn forms() -> Vec<Form<'static>> {
    let mut forms = Vec::new();
    let mut claimed = BTreeSet::new();
    for block in blocks() {
        let ends = hume_scripting::testing::datum_ends(&PAGE[block.clone()]).unwrap_or_else(
            |(error, offset)| panic!("line {}: {error}", line_at(block.start + offset)),
        );
        let mut start = block.start;
        for end in ends.into_iter().map(|end| block.start + end) {
            let claim = match annotation(end) {
                Some((line, text)) => {
                    claimed.insert(line);
                    match text.strip_prefix('→') {
                        Some(result) => Claim::Gives(result.trim()),
                        None => Claim::Raises,
                    }
                }
                None => Claim::Runs,
            };
            forms.push(Form {
                line: line_at(end),
                text: &PAGE[start..end],
                claim,
            });
            start = end;
        }
        let mut offset = block.start;
        for line in PAGE[block.clone()].split_inclusive('\n') {
            let number = line_at(offset);
            assert!(
                !(line.contains("; →") || line.contains("; error:")) || claimed.contains(&number),
                "line {number}: the comment follows no form"
            );
            offset += line.len();
        }
    }
    forms
}

/// `form` without the blank and comment lines before it, for a message.
fn shown(form: &str) -> &str {
    let mut rest = form;
    while let Some((first, after)) = rest.split_once('\n') {
        let first = first.trim();
        if !(first.is_empty() || first.starts_with(';')) {
            break;
        }
        rest = after;
    }
    rest.trim()
}

/// `text` as a Scheme string literal.
fn string_literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

#[test]
fn each_crash_course_example_gives_what_the_page_shows() {
    let mut h = host();
    let mut mock = MockHost::new();
    for form in forms() {
        let (line, shown) = (form.line, shown(form.text));
        match form.claim {
            Claim::Gives(result) => {
                let check = format!(
                    "(let ((got {})) \
                       (unless (equal? got (read (open-input-string {}))) \
                         (error \"the example gives\" got)))",
                    form.text,
                    string_literal(result)
                );
                if let Err(error) = h.eval_source(&check, &mut mock) {
                    panic!("line {line}: {shown}\nshows {result}\n{error}");
                }
            }
            Claim::Raises => assert!(
                h.eval_source(form.text, &mut mock).is_err(),
                "line {line}: {shown} raises no error"
            ),
            Claim::Runs => {
                if let Err(error) = h.eval_source(form.text, &mut mock) {
                    panic!("line {line}: {shown}\n{error}");
                }
            }
        }
    }
}
