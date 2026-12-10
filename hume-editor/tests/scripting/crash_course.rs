//! The code blocks of `user-manual/docs/scripting/scheme-crash-course.md`,
//! run in page order as the user's code. A form followed by `; → VALUE` must
//! give `VALUE`, which may be followed by a `, ` note, one followed by
//! `; error:` must raise, and any other form must run. `MockHost` knows the
//! editor's own events, so the page's `register-hook!` examples register as
//! they would in HUME.

use hume_scripting::testing::datum_ends;

use super::doc_examples::scheme_blocks;
use super::*;

const PAGE: &str = include_str!("../../../user-manual/docs/scripting/scheme-crash-course.md");

/// What the page says about one top-level form.
#[derive(Clone, Copy)]
enum Claim<'page> {
    /// `; → VALUE`: the text after the arrow, which starts with the value.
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

/// The claim a comment makes, from the text after its `;`.
fn claim(comment: &str) -> Option<Claim<'_>> {
    let text = comment.trim();
    match text.strip_prefix('→') {
        Some(result) => Some(Claim::Gives(result.trim())),
        None => text.starts_with("error:").then_some(Claim::Raises),
    }
}

/// The claim of the comment on the rest of the line after `end`, or alone
/// on the line after it, with the page line it sits on.
fn annotation(end: usize) -> Option<(usize, Claim<'static>)> {
    let mut lines = PAGE[end..].split('\n');
    let rest = lines.next().unwrap_or_default();
    let (line, comment) = if rest.trim().is_empty() {
        (line_at(end) + 1, lines.next().unwrap_or_default())
    } else {
        (line_at(end), rest)
    };
    claim(comment.trim_start().strip_prefix(';')?).map(|claim| (line, claim))
}

/// The value at the start of `result`, which is all of it or is followed by
/// a `, ` note.
fn value(line: usize, result: &str) -> &str {
    let end = match datum_ends(result).next() {
        Some(Ok(end)) => end,
        _ => panic!("line {line}: `{result}` does not start with a value"),
    };
    let (value, note) = result.split_at(end);
    assert!(
        note.is_empty() || note.starts_with(", "),
        "line {line}: `{note}` follows the value `{value}`"
    );
    value
}

/// Every top-level form of the page's code blocks, in page order. Panics on
/// a `; →` or `; error:` comment that follows no form.
fn forms() -> Vec<Form<'static>> {
    let mut forms = Vec::new();
    for block in scheme_blocks(PAGE) {
        let mut start = block.start;
        let mut claimed = Vec::new();
        for end in datum_ends(&PAGE[block.clone()]) {
            let end = block.start
                + end.unwrap_or_else(|(error, offset)| {
                    panic!("line {}: {error}", line_at(block.start + offset))
                });
            let claim = match annotation(end) {
                Some((line, Claim::Gives(result))) => {
                    claimed.push(line);
                    Claim::Gives(value(line, result))
                }
                Some((line, claim)) => {
                    claimed.push(line);
                    claim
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
        let first = line_at(block.start);
        let annotated: Vec<usize> = PAGE[block.clone()]
            .lines()
            .enumerate()
            .filter(|(_, line)| {
                line.split_once(';')
                    .is_some_and(|(_, comment)| claim(comment).is_some())
            })
            .map(|(index, _)| first + index)
            .collect();
        assert_eq!(
            claimed, annotated,
            "the lines of the claims that follow a form, against those of every claim"
        );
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

#[test]
fn each_crash_course_example_gives_what_the_page_shows() {
    let mut h = host();
    let mut mock = MockHost::new();
    for form in forms() {
        let source = match form.claim {
            Claim::Gives(value) => format!(
                "(let ((got {})) \
                   (unless (equal? got '{value}) \
                     (error \"the page shows\" '{value} \"and the example gives\" got)))",
                form.text
            ),
            Claim::Raises | Claim::Runs => form.text.to_owned(),
        };
        let shown = shown(form.text);
        match (h.eval_source(&source, &mut mock), form.claim) {
            (Ok(_), Claim::Raises) => panic!("line {}: {shown} raises no error", form.line),
            (Err(error), Claim::Gives(_) | Claim::Runs) => {
                panic!("line {}: {shown}\n{error}", form.line)
            }
            _ => {}
        }
    }
}
