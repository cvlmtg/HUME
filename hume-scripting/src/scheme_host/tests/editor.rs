use std::path::Path;

use hume_core::Severity;

use super::*;
use crate::Effect;
use crate::testing::null_host::CommandStoreHost;

/// The names `(hume editor)` exports, by group.
const EDITOR_GROUPS: &[(&str, &[&str])] = &[
    ("Structured values", &["hash"]),
    (
        "Settings",
        &[
            "set-option!",
            "set-buffer-option!",
            "get-option",
            "get-buffer-option",
            "set-scope-styles!",
        ],
    ),
    (
        "Keys",
        &[
            "bind-key!",
            "unbind-key!",
            "attach-keymap!",
            "detach-keymap!",
            "set-register-prefix!",
        ],
    ),
    (
        "Registers",
        &["read-register", "write-register!", "register-name?"],
    ),
    (
        "Plugins",
        &[
            "declare-plugin!",
            "load-plugin!",
            "loaded-plugins",
            "declared-plugins",
            "declared-plugin-ref",
            "plugin-config",
            "plugin-dir",
        ],
    ),
    ("Hooks", &["register-hook!", "register-text-formatter!"]),
    (
        "Commands",
        &[
            "define-command!",
            "define-function!",
            "define-typed-command!",
            "call!",
            "command-plugin",
            "name-exists?",
            "key-commands",
            "run-command-as-key!",
        ],
    ),
    ("Messages and errors", &["log!", "error-text"]),
    (
        "Timers",
        &["after!", "cancel-timer!", "debounce", "debounce-by"],
    ),
    (
        "Panes, selections and which buffers exist",
        &[
            "pane?",
            "buffer?",
            "selection-anchor",
            "selection-head",
            "selection-start-char",
            "selection-end-char",
            "selection-primary?",
            "pane-selections",
            "pane-selections-linewise?",
            "pane-selections-charwise?",
            "focused-pane",
            "buffers",
            "panes",
            "buffer-panes",
            "pane-buffer",
            "buffer-path",
            "buffer-display-path",
            "buffer-name",
            "buffer-dirty?",
            "buffer-read-only?",
            "buffer-live?",
            "pane-live?",
            "trust-ask!",
        ],
    ),
    (
        "Buffer text, views, search, buffer actions and diffs",
        &[
            "buffer-text",
            "buffer-line-count",
            "buffer-char-count",
            "buffer-lines",
            "pane-cursor-line",
            "char-offset->line",
            "line->char-offset",
            "pane-viewport-range",
            "buffer-viewport-ranges",
            "buffer-generation",
            "buffer-search",
            "word-search-pattern",
            "symbol-under-cursor",
            "buffer-undo-tree",
            "find-buffer",
            "open-buffer!",
            "close-buffer!",
            "switch-to-buffer!",
            "read-only-buffer!",
            "split-pane!",
            "open-tab!",
            "focus-pane!",
            "diff-buffer-lines",
            "buffer-revision-diff",
            "buffer-changes-since",
        ],
    ),
    (
        "Edits and paste",
        &[
            "apply-text-edits!",
            "apply-workspace-edit!",
            "edit-text!",
            "goto-location!",
            "goto-revision!",
            "insert-key!",
            "paste-text!",
        ],
    ),
    (
        "Syntax and languages",
        &[
            "define-language!",
            "configure-language!",
            "register-grammar!",
            "%check-grammar!",
            "%grammar-optional-queries",
            "language-has-grammar?",
            "syntax-captures",
            "parsed-text-captures",
            "fold-start?",
            "bundled-languages",
            "language-script-buffer",
        ],
    ),
    (
        "Completion",
        &[
            "register-completion-source!",
            "completion-emit!",
            "completion-top",
            "completion-accept!",
            "completion-dismiss!",
            "set-completion-triggers!",
            "set-attachment-completion-triggers!",
            "set-hook-triggers!",
            "set-attachment-hook-triggers!",
        ],
    ),
    (
        "Decorations and diagnostics",
        &[
            "set-inlay-hints!",
            "register-sign-source!",
            "unregister-sign-source!",
            "set-signs!",
            "set-virtual-lines!",
            "set-eol-text!",
            "set-extra-highlights!",
            "set-conceals!",
            "set-line-backgrounds!",
            "set-statusline-text!",
            "buffer-diagnostics",
            "buffer-diagnostic-counts",
            "diagnostic-glyph",
        ],
    ),
    (
        "Language servers",
        &[
            "register-lsp-server!",
            "unregister-lsp-server!",
            "set-language-servers!",
            "set-default-language-servers!",
            "lsp-language-servers",
            "lsp-stop!",
            "lsp-restart!",
            "lsp-show-status!",
            "lsp-request!",
            "lsp-request-all!",
            "lsp-notify!",
            "register-lsp-notification-hook!",
            "lsp-capabilities",
            "lsp-capability",
            "lsp-servers",
            "lsp-route",
            "lsp-server-name",
            "lsp-server-status",
            "lsp-server-registered?",
            "lsp-supersede-key",
            "lsp-cancel!",
        ],
    ),
    (
        "Request params, tracked positions and conversions",
        &[
            "lsp-document-params",
            "lsp-position-params",
            "lsp-primary-range-params",
            "lsp-linewise-ranges-params",
            "track-position!",
            "tracked-position-params",
            "untrack-position!",
            "keep-tracked-position!",
            "lsp-position->char-offset",
            "lsp-range->char-range",
            "lsp-label-offsets->text",
            "lsp-location",
            "lsp-locations->places",
            "lsp-locations->merged-places",
        ],
    ),
    (
        "Widgets",
        &[
            "prompt-show!",
            "on-next-char!",
            "popup-show!",
            "popup-close!",
            "menu-show!",
            "menu-close!",
            "drawer-show-list!",
            "drawer-close!",
            "drawer-update-list!",
            "drawer-selection",
            "picker-show!",
            "picker-show-live!",
            "picker-push!",
            "picker-replace!",
            "picker-source-spawn!",
            "picker-source-stop!",
            "picker-close!",
            "picker-move!",
            "picker-command-source",
        ],
    ),
];

/// Every name of [`EDITOR_GROUPS`].
pub(super) fn names() -> Vec<&'static str> {
    EDITOR_GROUPS
        .iter()
        .flat_map(|&(_, names)| names.iter().copied())
        .collect()
}

/// The effects of `source` run as init code on `editor`, whose host
/// imports `(hume editor)`.
pub(super) fn init_effects(editor: &mut dyn EditorHost, source: &str) -> Vec<Effect> {
    let mut host = editor_host();
    let ran = host.eval("test", source, 1000, editor);
    ran.outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
    ran.effects
}

/// A host whose interaction environment imports `(hume editor)`.
pub(super) fn editor_host() -> SchemeHost {
    let (mut host, _) = host();
    host.eval(
        "import",
        "(import (hume editor) (srfi 128))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the library imports");
    host
}

#[test]
fn hash_pairs_each_key_with_the_value_after_it() {
    let mut host = editor_host();
    assert_eq!(
        fixnum(&mut host, r#"(hashmap-ref (hash 'a 1 'b "two") 'a)"#),
        1
    );
    assert_eq!(
        string_or_false(&mut host, r#"(hashmap-ref (hash 'a 1 'b "two") 'b)"#).as_deref(),
        Some("two")
    );
    assert_eq!(
        fixnum(&mut host, r#"(hashmap-size (hash 'a 1 'b "two"))"#),
        2
    );
    assert_eq!(fixnum(&mut host, "(hashmap-size (hash))"), 0);
}

#[test]
fn hash_keeps_every_pair_of_any_count() {
    let mut host = editor_host();
    for pairs in 1..=7 {
        let args: String = (0..pairs).map(|i| format!(" 'k{i} {i}")).collect();
        let last = pairs - 1;
        assert_eq!(
            fixnum(&mut host, &format!("(hashmap-size (hash{args}))")),
            pairs,
            "{pairs} pairs"
        );
        assert_eq!(
            fixnum(&mut host, &format!("(hashmap-ref (hash{args}) 'k{last})")),
            last,
            "{pairs} pairs"
        );
    }
}

#[test]
fn the_error_text_of_an_error_object_is_its_message_then_its_irritants_as_written() {
    let mut host = editor_host();
    assert_eq!(
        string_or_false(
            &mut host,
            r#"(guard (e (#t (error-text e))) (error "bad" 1 "x"))"#
        )
        .as_deref(),
        Some(r#"bad 1 "x""#)
    );
}

#[test]
fn the_error_text_of_any_other_value_is_what_display_prints() {
    let mut host = editor_host();
    assert_eq!(
        string_or_false(&mut host, "(error-text 'sym)").as_deref(),
        Some("sym")
    );
    assert_eq!(
        string_or_false(&mut host, r#"(error-text "s")"#).as_deref(),
        Some("s")
    );
    assert_eq!(
        string_or_false(&mut host, r#"(error-text '(1 "a" #\b))"#).as_deref(),
        Some("(1 a b)")
    );
}

#[test]
fn the_first_line_of_a_report_is_the_error_text_of_the_same_error() {
    let mut host = editor_host();
    let long = "(make-string 5000 #\\a)";
    for raise in [
        r#"(error "bad" 1 "x")"#.to_owned(),
        format!(r#"(error "long" "short" {long} 3)"#),
    ] {
        let caught = string_or_false(
            &mut host,
            &format!("(guard (e (#t (error-text e))) {raise})"),
        )
        .expect("the text of the error");
        assert_eq!(refusal(&mut host, &raise), caught, "{raise}");
    }
}

#[test]
fn log_queues_the_message_then_the_irritants_at_the_severity() {
    let mut host = editor_host();
    host.eval("test", r#"(log! 'warning "n" 1 "x")"#, 1000, &mut NullHost)
        .outcome
        .expect("the call returns");
    assert_eq!(
        host.take_pending_messages(),
        [(Severity::Warning, r#"n 1 "x""#.to_owned())]
    );
}

#[test]
fn log_takes_each_severity_by_name() {
    let mut host = editor_host();
    for (name, severity) in Severity::NAMED {
        host.eval(
            "test",
            &format!(r#"(log! '{name} "m")"#),
            1000,
            &mut NullHost,
        )
        .outcome
        .expect("the call returns");
        assert_eq!(
            host.take_pending_messages(),
            [(severity, "m".to_owned())],
            "'{name}"
        );
    }
}

#[test]
fn log_refuses_a_severity_outside_the_names_and_a_message_that_is_no_string() {
    let mut host = editor_host();
    assert_eq!(
        refusal(&mut host, r#"(log! 'loud "n")"#),
        "severity: expected 'info, 'warning, 'error, or 'trace loud"
    );
    assert_eq!(
        refusal(&mut host, "(log! 'info 5)"),
        "message: expected a string 5"
    );
    assert!(host.take_pending_messages().is_empty());
}

#[test]
fn name_exists_answers_from_the_registry_and_the_libraries_and_evaluates_nothing() {
    let mut host = editor_host();
    let mut store = CommandStoreHost::with_natives(&["native-command"]);
    for name in ["native-command", "error-text", "read-file", "buffer-text"] {
        holds_on(&mut host, &mut store, &format!("(name-exists? {name:?})"));
    }
    run_on(&mut host, &mut store, "(define (defined-at-top-level) 1)");
    for name in ["car", "no-such-command", "defined-at-top-level"] {
        holds_on(
            &mut host,
            &mut store,
            &format!("(not (name-exists? {name:?}))"),
        );
    }
}

/// The first run of a host already answers for what the Scheme of HUME's
/// compiled-in libraries exports.
#[test]
fn name_exists_answers_for_library_scheme_in_a_hosts_first_run() {
    let (mut host, _) = host();
    holds_on(
        &mut host,
        &mut NullHost,
        r#"(and (name-exists? "debounce") (name-exists? "read-data-file"))"#,
    );
}

#[test]
fn a_host_without_a_command_registry_has_no_command() {
    let mut host = editor_host();
    holds_on(
        &mut host,
        &mut NullHost,
        "(not (name-exists? \"no-such-command\"))",
    );
}

/// The text of the test sources of the scheme host, but for the file of the
/// matrix list, which names every call by definition.
fn test_sources() -> Vec<String> {
    fn collect(dir: &Path, sources: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("the test directory reads") {
            let path = entry.expect("an entry reads").path();
            if path.is_dir() {
                collect(&path, sources);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && path.file_name().is_some_and(|name| name != "list.rs")
            {
                sources.push(std::fs::read_to_string(&path).expect("a test source reads"));
            }
        }
    }
    let scheme_host = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/scheme_host");
    let mut sources =
        vec![std::fs::read_to_string(scheme_host.join("tests.rs")).expect("tests.rs reads")];
    collect(&scheme_host.join("tests"), &mut sources);
    sources
}

/// Whether `source` holds a call of `name`: `(name` followed by a space, a
/// closing parenthesis or the end of the line.
fn calls(source: &str, name: &str) -> bool {
    let call = format!("({name}");
    source.match_indices(&call).any(|(at, _)| {
        source[at + call.len()..]
            .chars()
            .next()
            .is_none_or(|next| next.is_whitespace() || next == ')')
    })
}

#[test]
fn every_exported_name_of_the_library_is_called_by_a_test() {
    let sources = test_sources();
    let uncalled: Vec<&str> = names()
        .into_iter()
        .filter(|name| !sources.iter().any(|source| calls(source, name)))
        .collect();
    assert!(uncalled.is_empty(), "no test calls {uncalled:?}");
}
