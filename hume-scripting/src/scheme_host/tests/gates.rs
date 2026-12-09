use std::collections::BTreeSet;

use super::*;
use crate::builtins::{Kind, gates};

pub(super) mod list;

use list::CALLS;

/// The text of a `cmd` call refused where the session has no editor state.
const CMD_REFUSAL: &str = "not available during init evaluation";

/// The text of a `config` call refused from a command body.
const CONFIG_REFUSAL: &str =
    "only valid during init.scm or plugin load, not from a script command body";

/// Every name a library compiled into HUME exports that `builtins::gates`
/// names.
fn gated_exports() -> BTreeSet<&'static str> {
    let named: BTreeSet<&str> = gates().into_iter().map(|(name, _)| name).collect();
    LIBRARIES
        .iter()
        .filter(|library| library.runtime_file().is_none())
        .flat_map(HumeLibrary::exported_names)
        .filter(|name| named.contains(name))
        .collect()
}

#[test]
fn the_list_calls_exactly_the_exported_names_the_builtins_name() {
    let listed: Vec<&str> = CALLS.iter().map(|&(name, _)| name).collect();
    assert_eq!(
        listed.iter().copied().collect::<BTreeSet<_>>(),
        gated_exports()
    );
    assert_eq!(
        listed.len(),
        gated_exports().len(),
        "a name is listed twice"
    );
    for &(name, call) in CALLS {
        let opens = format!("({name}");
        assert!(
            call.starts_with(&opens) && call[opens.len()..].starts_with([' ', ')']),
            "{call} does not call {name}"
        );
    }
}

#[test]
fn the_cmd_natives_are_the_ones_the_builtins_table_gates_as_cmd() {
    let kinds: Vec<(&str, Kind)> = gates();
    let cmds: BTreeSet<&str> = gated_exports()
        .into_iter()
        .filter(|name| kinds.contains(&(*name, Kind::Cmd)))
        .collect();
    assert_eq!(
        cmds,
        BTreeSet::from([
            "after!",
            "apply-text-edits!",
            "apply-workspace-edit!",
            "attach-keymap!",
            "buffer-changes-since",
            "buffer-char-count",
            "buffer-cursor-line",
            "buffer-dirty?",
            "buffer-display-path",
            "buffer-generation",
            "buffer-line-count",
            "buffer-lines",
            "buffer-live?",
            "buffer-name",
            "buffer-panes",
            "buffer-path",
            "buffer-read-only?",
            "buffer-revision-diff",
            "buffer-search",
            "buffer-selections",
            "buffer-text",
            "buffer-undo-tree",
            "buffer-viewport-ranges",
            "buffers",
            "cancel-async!",
            "cancel-timer!",
            "char-offset->line",
            "close-buffer!",
            "close-drawer!",
            "close-menu!",
            "close-popup!",
            "completion-accept!",
            "completion-dismiss!",
            "completion-emit!",
            "completion-top",
            "detach-keymap!",
            "diagnostic-counts",
            "diagnostics-for-buffer",
            "diff-buffer-lines",
            "drawer-selection",
            "edit-text!",
            "focused-pane",
            "fold-start?",
            "get-buffer-option",
            "goto-location!",
            "goto-revision!",
            "insert-key!",
            "keep-tracked-position!",
            "line->char-offset",
            "live-picker!",
            "lsp-cancel!",
            "lsp-capabilities",
            "lsp-capability",
            "lsp-document-params",
            "lsp-linewise-ranges-params",
            "lsp-locations->merged-places",
            "lsp-locations->places",
            "lsp-notify!",
            "lsp-position->char-offset",
            "lsp-position-params",
            "lsp-primary-range-params",
            "lsp-range->char-range",
            "lsp-request!",
            "lsp-request-all!",
            "lsp-restart!",
            "lsp-route",
            "lsp-server-status",
            "lsp-servers",
            "lsp-show-status!",
            "lsp-stop!",
            "on-next-char!",
            "open-buffer!",
            "pane-live?",
            "panes",
            "parsed-text-captures",
            "paste-text!",
            "path-programs",
            "picker!",
            "picker-close!",
            "picker-move!",
            "picker-push!",
            "picker-replace!",
            "picker-source-spawn!",
            "picker-source-stop!",
            "prompt!",
            "register-sign-source!",
            "selections-charwise?",
            "selections-linewise?",
            "set-attachment-completion-triggers!",
            "set-attachment-hook-triggers!",
            "set-buffer-option!",
            "set-conceals!",
            "set-eol-text!",
            "set-extra-highlights!",
            "set-inlay-hints!",
            "set-line-backgrounds!",
            "set-register-prefix!",
            "set-signs!",
            "set-statusline-text!",
            "set-virtual-lines!",
            "show-drawer-list!",
            "show-menu!",
            "show-popup!",
            "show-read-only-buffer!",
            "spawn-async!",
            "switch-to-buffer!",
            "symbol-under-cursor",
            "syntax-captures",
            "track-position!",
            "tracked-position-params",
            "untrack-position!",
            "unregister-sign-source!",
            "update-drawer-list!",
            "viewport-range",
            "word-search-pattern",
        ])
    );
}

/// Where a run is, by what `EvalMode`'s table says each mode is.
#[derive(Clone, Copy, Debug)]
enum Mode {
    Init,
    PluginLoad,
    PluginActivation,
    Command,
}

/// The first line of the report `call` ends in, or `None` when it returns,
/// run in `mode`.
fn ending(host: &mut SchemeHost, editor: &mut SiteHost, mode: Mode, call: &str) -> Option<String> {
    let (session, in_body) = match mode {
        Mode::Init => (EvalSession::Init, false),
        Mode::PluginLoad => (EvalSession::Init, true),
        Mode::PluginActivation => (EvalSession::Runtime, true),
        Mode::Command => (EvalSession::Runtime, false),
    };
    if in_body {
        host.attribution.push_body(entry());
    }
    let ran = host.eval_as(
        "test",
        call,
        session,
        Provenance::own(Owner::User),
        1000,
        editor,
    );
    if in_body {
        host.attribution.pop_body();
    }
    match ran.outcome {
        Ok(_) => None,
        Err(Halted::Error(report)) => report.lines().next().map(str::to_owned),
        Err(other) => panic!("{call} ends in {other:?}"),
    }
}

#[test]
fn every_call_ends_in_the_gate_of_its_kind_in_each_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, _) = host();
    let mut editor = site(&dir);
    run_on(
        &mut host,
        &mut editor,
        "(import (hume editor) (hume fs) (hume platform) (hume process) (hume text) (srfi 128))",
    );
    run_on(&mut host, &mut editor, "(define p #f) (define k #f)");
    let kinds = gates();
    for &(name, call) in CALLS {
        let kind = kinds
            .iter()
            .find_map(|&(gated, kind)| (gated == name).then_some(kind))
            .unwrap_or_else(|| panic!("{name} is not in the builtins table"));
        for mode in [
            Mode::Init,
            Mode::PluginLoad,
            Mode::PluginActivation,
            Mode::Command,
        ] {
            let refusal = match (kind, mode) {
                (Kind::Cmd, Mode::Init | Mode::PluginLoad) => Some(CMD_REFUSAL),
                (Kind::Config, Mode::Command) => Some(CONFIG_REFUSAL),
                _ => None,
            };
            let ended = ending(&mut host, &mut editor, mode, call);
            match refusal {
                Some(text) => assert_eq!(ended.as_deref(), Some(text), "{call} in {mode:?}"),
                None => assert!(
                    ended
                        .as_deref()
                        .is_none_or(|line| line != CMD_REFUSAL && line != CONFIG_REFUSAL),
                    "{call} in {mode:?} ends in {ended:?}"
                ),
            }
        }
    }
}
