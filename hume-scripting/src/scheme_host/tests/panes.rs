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
