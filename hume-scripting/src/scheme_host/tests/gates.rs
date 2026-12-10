use std::collections::BTreeSet;

use super::*;
use crate::testing::recording_host::RecordingHost;

pub(super) mod list;

use list::CALLS;

/// The text of a `cmd` call refused where the session has no editor state.
const CMD_REFUSAL: &str = "not available during init evaluation";

/// The text of a `config` call refused from a command body.
const CONFIG_REFUSAL: &str =
    "only valid during init.scm or plugin load, not from a script command body";

/// The procedures that act on editor state, which a config's top level
/// and a plugin body loaded from it have none of.
const CMD: &[&str] = &[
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
];

/// The private natives `(hume editor)` acts on editor state through, which
/// are refused where [`CMD`]'s procedures are.
const PRIVATE_CMD: &[&str] = &[
    "%apply-paste!",
    "%live-picker!",
    "%paste-event-plugins",
    "%paste-plan",
    "%paste-text!",
];

/// The procedures that change the configuration, which a command body
/// may not.
const CONFIG: &[&str] = &[
    "configure-language!",
    "define-command!",
    "define-language!",
    "define-typed-command!",
    "register-completion-source!",
    "register-hook!",
    "register-lsp-notification-hook!",
];

/// How a procedure is gated by where the run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Cmd,
    Config,
    Open,
}

fn kind_of(name: &str) -> Kind {
    if CMD.contains(&name) || PRIVATE_CMD.contains(&name) {
        Kind::Cmd
    } else if CONFIG.contains(&name) {
        Kind::Config
    } else {
        Kind::Open
    }
}

/// Every native a script can import: each library of natives exports its
/// private natives too, to a script that names it.
fn natives() -> BTreeSet<&'static str> {
    LIBRARIES
        .iter()
        .filter_map(HumeLibrary::natives)
        .flat_map(|natives| natives.exported.iter().chain(natives.private))
        .flat_map(|table| table.iter().map(HostNative::name))
        .collect()
}

#[test]
fn the_list_calls_each_name_once_and_every_gated_name() {
    let natives = natives();
    let (layers_host, _) = host();
    let exported: BTreeSet<&str> = LIBRARIES
        .iter()
        .filter(|library| library.runtime_file().is_none())
        .flat_map(|library| layers_host.layers.exported_names(library))
        .chain(natives.iter().copied())
        .collect();
    let listed: BTreeSet<&str> = CALLS.iter().map(|&(name, _)| name).collect();
    assert_eq!(listed.len(), CALLS.len(), "a name is listed twice");
    let unlisted: Vec<&str> = natives.difference(&listed).copied().collect();
    assert!(unlisted.is_empty(), "the list has no call of {unlisted:?}");
    for &(name, call) in CALLS {
        assert!(exported.contains(name), "no library exports {name}");
        let opens = format!("({name}");
        assert!(
            call.starts_with(&opens) && call[opens.len()..].starts_with([' ', ')']),
            "{call} does not call {name}"
        );
    }
    for gated in CMD.iter().chain(PRIVATE_CMD).chain(CONFIG) {
        assert!(listed.contains(gated), "the list has no call of {gated}");
    }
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
fn ending(
    host: &mut SchemeHost,
    editor: &mut RecordingHost,
    mode: Mode,
    call: &str,
) -> Option<String> {
    let (session, inside) = match mode {
        Mode::Init => (EvalSession::Init, false),
        Mode::PluginLoad => (EvalSession::Init, true),
        Mode::PluginActivation => (EvalSession::Runtime, true),
        Mode::Command => (EvalSession::Runtime, false),
    };
    let source = if inside {
        in_body(call)
    } else {
        call.to_owned()
    };
    let ran = host.eval_as(
        "test",
        &source,
        session,
        Provenance::own(Owner::User),
        1000,
        editor,
    );
    match ran.outcome {
        Ok(_) => None,
        Err(Halted::Error(report)) => report.lines().next().map(str::to_owned),
        Err(other) => panic!("{call} ends in {other:?}"),
    }
}

/// A host whose scripts import every library a call of [`CALLS`] needs.
fn matrix_host() -> SchemeHost {
    let (mut host, _) = host();
    run_on(
        &mut host,
        &mut RecordingHost::new(),
        "(import (hume editor) (hume %editor) (hume fs) (hume platform) (hume process) (hume text) (srfi 128))",
    );
    host
}

#[test]
fn every_call_ends_in_the_gate_of_its_kind_in_each_mode() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = matrix_host();
    let mut wrong = Vec::new();
    for &(name, call) in CALLS {
        let mut editor = recording(&mut host, &dir);
        let kind = kind_of(name);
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
            let as_expected = match refusal {
                Some(text) => ended.as_deref() == Some(text),
                None => ended
                    .as_deref()
                    .is_none_or(|line| line != CMD_REFUSAL && line != CONFIG_REFUSAL),
            };
            if !as_expected {
                wrong.push(format!("{call} in {mode:?} ends in {ended:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A write refused inside an `on-paste` handler.
const CANNOT_CHANGE: &str = "the editor cannot be changed while an on-paste handler runs";

/// The background work a call is refused inside an `on-paste` handler.
const NOT_AVAILABLE: &str = "not available while an on-paste handler runs";

/// A recording editor whose working directory is `dir`, on which `p` names
/// a pane of the focused buffer and `k` a supersede key, with nothing
/// recorded yet.
fn recording(host: &mut SchemeHost, dir: &tempfile::TempDir) -> RecordingHost {
    let mut editor = RecordingHost::new();
    editor.cwd = Some(AbsolutePath::canonicalize(dir.path()).expect("the dir exists"));
    run_on(
        host,
        &mut editor,
        "(define p (open-pane)) (define k (lsp-supersede-key))",
    );
    editor.calls.clear();
    editor
}

#[test]
fn no_call_changes_the_editor_inside_an_on_paste_handler() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = matrix_host();
    for &(_, call) in CALLS {
        let mut editor = recording(&mut host, &dir);
        let free = run_session_on(&mut host, &mut editor, call);
        let writes = !editor.calls.is_empty() || !free.effects.is_empty();

        let mut editor = recording(&mut host, &dir);
        let source = format!("(begin (enter-paste-handler!) {call})");
        let restricted = run_session_on(&mut host, &mut editor, &source);
        assert_eq!(editor.calls, [], "{call} changes the editor");
        assert!(restricted.effects.is_empty(), "{call} queues an effect");
        if writes {
            let ended = restricted
                .outcome
                .map_or_else(|halted| report_line(halted, call), |_| String::new());
            assert!(
                [CANNOT_CHANGE, NOT_AVAILABLE].contains(&ended.as_str()),
                "{call} ends in {ended:?}"
            );
        }
    }
}
