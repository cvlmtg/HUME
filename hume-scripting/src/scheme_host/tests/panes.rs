use std::collections::BTreeSet;

use super::editor::editor_host;
use super::gates::list::CALLS;
use super::*;
use crate::testing::pane_probes::pane_probes;
use crate::testing::recording_host::RecordingHost;

/// The calls of the matrix list that name a procedure that checks a pane
/// value.
fn pane_calls() -> Vec<(&'static str, &'static str)> {
    let needs: BTreeSet<&str> = pane_probes().into_iter().map(|(name, _, _)| name).collect();
    CALLS
        .iter()
        .copied()
        .filter(|(name, _)| needs.contains(name))
        .collect()
}

#[test]
fn the_list_calls_each_procedure_that_checks_a_pane() {
    let expected: BTreeSet<&str> = pane_probes().into_iter().map(|(name, _, _)| name).collect();
    let called: BTreeSet<&str> = pane_calls().into_iter().map(|(name, _)| name).collect();
    assert_eq!(called, expected);
}

/// The parameter a call names its pane by in its refusal.
fn pane_parameter(name: &str) -> &'static str {
    match name {
        "lsp-stop!" | "lsp-restart!" => "target",
        _ => "pane",
    }
}

#[test]
fn each_pane_call_refuses_a_pane_of_a_closed_buffer() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        "(import (hume text)) (define p (closed-pane)) (define k (lsp-supersede-key))",
    );
    for (name, call) in pane_calls() {
        let text = refusal_on(&mut host, &mut editor, call);
        assert!(
            text.starts_with(&format!("{}: invalid buffer id ", pane_parameter(name))),
            "{name}: {text}"
        );
    }
}

/// The manual's API tables mark a row's calls `shown` or `focused` in their
/// Pane column when the procedure needs that of its pane, so an unmarked
/// call works with a pane value that carries no pane.
#[test]
fn the_manual_marks_every_procedure_that_needs_a_shown_or_focused_pane() {
    use std::collections::BTreeMap;

    use crate::testing::pane_probes::PaneNeed;

    let pages = [
        include_str!("../../../../user-manual/docs/plugin-api.md"),
        include_str!("../../../../user-manual/docs/lsp-api.md"),
    ];
    let mut marked = BTreeMap::new();
    for page in pages {
        let mut in_pane_table = false;
        for line in page.lines() {
            if line == "| Call | Pane | Effect |" {
                in_pane_table = true;
                continue;
            }
            if !line.starts_with('|') {
                in_pane_table = false;
            }
            if !in_pane_table || line.starts_with("|--") {
                continue;
            }
            let mut cells = line[2..].splitn(3, " | ");
            let (names, pane) = (cells.next().unwrap_or(""), cells.next().unwrap_or(""));
            let need = match pane.trim() {
                "" => continue,
                "shown" => PaneNeed::Shown,
                "focused" => PaneNeed::Focused,
                other => panic!("unknown Pane value {other:?} in {line}"),
            };
            for name in names.split('`').skip(1).step_by(2) {
                marked.insert(name, need);
            }
        }
    }
    assert!(
        !marked.is_empty(),
        "the manual's pane tables were not found"
    );
    let needed: BTreeMap<&str, PaneNeed> = pane_probes()
        .into_iter()
        .filter(|&(_, need, _)| need >= PaneNeed::Shown)
        .map(|(name, need, _)| (name, need))
        .collect();
    assert_eq!(marked, needed);
}
