use std::collections::BTreeSet;

use super::editor::editor_host;
use super::gates::list::CALLS;
use super::*;
use crate::builtins::pane_needs;
use crate::testing::recording_host::RecordingHost;

/// The calls of the matrix list that name a name Steel declares a pane
/// argument for.
fn pane_calls() -> Vec<(&'static str, &'static str)> {
    let needs: BTreeSet<&str> = pane_needs().into_iter().map(|(name, _)| name).collect();
    CALLS
        .iter()
        .copied()
        .filter(|(name, _)| needs.contains(name))
        .collect()
}

#[test]
fn the_list_calls_each_exported_name_steel_declares_a_pane_for() {
    let exported: BTreeSet<&str> = LIBRARIES
        .iter()
        .flat_map(HumeLibrary::exported_names)
        .collect();
    let expected: BTreeSet<&str> = pane_needs()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| exported.contains(name))
        .collect();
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
