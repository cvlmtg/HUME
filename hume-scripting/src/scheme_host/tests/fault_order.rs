//! Which fault a call reports when it holds two: for every native that
//! takes a pane, each pair of faulty arguments, run on this host and on
//! Steel, blames the same argument.

use std::collections::BTreeSet;

use hume_rope::position_encoding::PositionEncoding;

use super::editor::editor_host;
use super::*;
use crate::ServerRef;
use crate::builtins::pane_needs;
use crate::json::JsonHandle;
use crate::testing::recording_host::RecordingHost;

/// An argument of a call: the text of a well-formed value, then of a value
/// refused alone, or `None` for an argument no value of which is refused
/// before the call runs.
type Argument = (&'static str, Option<&'static str>);

/// The pane argument: `o` shows an open buffer, `c` a buffer no editor has
/// open.
const PANE: Argument = ("o", Some("c"));

/// The text of a source argument, with a value no decoder takes.
const SOURCE: Argument = ("\"src\"", Some("101"));

/// Every native that takes a pane, with its arguments in call order. Within
/// an entry, no two refusals read alike.
const ENTRIES: &[(&str, &[Argument])] = &[
    (
        "set-buffer-option!",
        &[PANE, ("\"indent-width\"", Some("101")), ("4", None)],
    ),
    (
        "get-buffer-option",
        &[PANE, ("\"indent-width\"", Some("101"))],
    ),
    ("attach-keymap!", &[PANE, ("\"keys\"", Some("101"))]),
    ("detach-keymap!", &[PANE, ("\"keys\"", Some("101"))]),
    ("buffer-panes", &[PANE]),
    ("buffer-path", &[PANE]),
    (
        "buffer-display-path",
        &[PANE, ("#:relative #f", Some("#:relative 101"))],
    ),
    ("buffer-name", &[PANE]),
    ("buffer-dirty?", &[PANE]),
    ("buffer-read-only?", &[PANE]),
    ("buffer-text", &[PANE, ("#:range #f", Some("#:range 101"))]),
    ("buffer-line-count", &[PANE]),
    ("buffer-char-count", &[PANE]),
    ("buffer-lines", &[PANE, ("#:range #f", Some("#:range 101"))]),
    ("buffer-cursor-line", &[PANE]),
    ("buffer-selections", &[PANE]),
    ("char-offset->line", &[PANE, ("0", Some("\"x\""))]),
    ("line->char-offset", &[PANE, ("0", Some("\"x\""))]),
    (
        "close-buffer!",
        &[
            PANE,
            ("#:discard-unsaved #f", Some("#:discard-unsaved 101")),
        ],
    ),
    ("switch-to-buffer!", &[PANE, ("o", Some("101"))]),
    (
        "show-read-only-buffer!",
        &[PANE, ("\"name\"", Some("101")), ("\"text\"", Some("102"))],
    ),
    ("lsp-stop!", &[PANE]),
    ("lsp-restart!", &[PANE]),
    ("lsp-show-status!", &[PANE]),
    (
        "lsp-request!",
        &[
            PANE,
            ("\"m\"", Some("101")),
            ("(hash)", Some("car")),
            ("(lambda (e r) e)", Some("103")),
            ("#:feature #f", Some("#:feature 104")),
            ("#:to #f", Some("#:to 105")),
            ("#:unavailable 'error", Some("#:unavailable 106")),
            ("#:allow-stale #f", Some("#:allow-stale 107")),
            ("#:supersede #f", Some("#:supersede 108")),
            ("#:require-focus #f", Some("#:require-focus 109")),
            ("#:tracked #f", Some("#:tracked \"t\"")),
        ],
    ),
    (
        "lsp-request-all!",
        &[
            PANE,
            ("\"m\"", Some("101")),
            ("(hash)", Some("car")),
            ("(lambda (e r) e)", Some("103")),
            ("#:feature #f", Some("#:feature 104")),
            ("#:unavailable 'error", Some("#:unavailable 106")),
            ("#:allow-stale #f", Some("#:allow-stale 107")),
            ("#:supersede #f", Some("#:supersede 108")),
            ("#:require-focus #f", Some("#:require-focus 109")),
            ("#:tracked #f", Some("#:tracked \"t\"")),
        ],
    ),
    (
        "lsp-notify!",
        &[
            PANE,
            ("\"m\"", Some("101")),
            ("(hash)", Some("car")),
            ("#:feature #f", Some("#:feature 103")),
            ("#:to #f", Some("#:to 104")),
        ],
    ),
    ("lsp-servers", &[PANE]),
    (
        "lsp-route",
        &[
            PANE,
            ("#:feature 'hover", Some("#:feature 101")),
            ("#:method #f", Some("#:method 102")),
        ],
    ),
    ("lsp-cancel!", &[PANE, ("#f", Some("101"))]),
    ("lsp-document-params", &[PANE]),
    ("lsp-position-params", &[PANE]),
    ("track-position!", &[PANE]),
    ("lsp-primary-range-params", &[PANE]),
    ("lsp-linewise-ranges-params", &[PANE]),
    (
        "lsp-position->char-offset",
        &[PANE, ("position", Some("101"))],
    ),
    ("lsp-range->char-range", &[PANE, ("range", Some("101"))]),
    ("viewport-range", &[PANE]),
    ("buffer-viewport-ranges", &[PANE]),
    ("buffer-generation", &[PANE]),
    ("buffer-search", &[PANE, ("(regex \"a\")", Some("101"))]),
    ("word-search-pattern", &[PANE, ("\"a\"", Some("101"))]),
    ("buffer-undo-tree", &[PANE]),
    (
        "set-attachment-hook-triggers!",
        &[
            PANE,
            SOURCE,
            ("s", Some("102")),
            ("'completion", Some("103")),
            ("(list #\\.)", Some("104")),
        ],
    ),
    (
        "set-attachment-completion-triggers!",
        &[
            PANE,
            SOURCE,
            ("s", Some("102")),
            ("'completion", Some("103")),
            ("(list #\\.)", Some("104")),
        ],
    ),
    ("set-inlay-hints!", &[PANE, SOURCE, ("(list)", Some("102"))]),
    (
        "register-sign-source!",
        &[PANE, SOURCE, ("0", Some("\"x\""))],
    ),
    ("unregister-sign-source!", &[PANE, SOURCE]),
    ("set-signs!", &[PANE, SOURCE, ("(list)", Some("102"))]),
    (
        "set-virtual-lines!",
        &[PANE, SOURCE, ("(list)", Some("102"))],
    ),
    (
        "set-eol-text!",
        &[
            PANE,
            SOURCE,
            ("(list)", Some("102")),
            (
                "#:hide-on-insert-line #f",
                Some("#:hide-on-insert-line 103"),
            ),
        ],
    ),
    (
        "set-extra-highlights!",
        &[PANE, SOURCE, ("(list)", Some("102"))],
    ),
    (
        "set-conceals!",
        &[
            PANE,
            SOURCE,
            ("(list)", Some("102")),
            ("#:overlaps 'error", Some("#:overlaps 103")),
        ],
    ),
    (
        "set-line-backgrounds!",
        &[PANE, SOURCE, ("(list)", Some("102"))],
    ),
    (
        "set-statusline-text!",
        &[PANE, SOURCE, ("\"text\"", Some("102"))],
    ),
    (
        "apply-text-edits!",
        &[
            PANE,
            ("(list)", Some("101")),
            ("#:expect-generation #f", Some("#:expect-generation 102")),
        ],
    ),
    (
        "apply-workspace-edit!",
        &[
            PANE,
            ("ws", Some("101")),
            ("#:expect-generation #f", Some("#:expect-generation 102")),
        ],
    ),
    (
        "goto-location!",
        &[PANE, ("(hash 'target o 'char-offset 0)", Some("101"))],
    ),
    ("goto-revision!", &[PANE, ("0", Some("\"x\""))]),
    ("insert-key!", &[PANE, ("\"tab\"", Some("101"))]),
    ("paste-text!", &[PANE, ("\"x\"", Some("101"))]),
    (
        "edit-text!",
        &[
            PANE,
            ("(list)", Some("101")),
            ("#:expect-generation #f", Some("#:expect-generation 102")),
        ],
    ),
    ("selections-linewise?", &[PANE]),
    ("selections-charwise?", &[PANE]),
    (
        "prompt!",
        &[
            PANE,
            ("\"label\"", Some("101")),
            ("(lambda (s) s)", Some("102")),
            ("#:prefill \"\"", Some("#:prefill 103")),
        ],
    ),
    ("symbol-under-cursor", &[PANE]),
    (
        "show-popup!",
        &[
            PANE,
            ("\"text\"", Some("101")),
            ("#:anchor 'cursor", Some("#:anchor 102")),
            ("#:kind 'sticky", Some("#:kind 103")),
            ("#:lang #f", Some("#:lang 104")),
        ],
    ),
    (
        "show-menu!",
        &[
            PANE,
            ("(list (cons \"a\" 'a))", Some("101")),
            ("(lambda (i) i)", Some("102")),
        ],
    ),
    (
        "show-drawer-list!",
        &[
            PANE,
            ("(list (cons \"a\" 'a))", Some("101")),
            ("(lambda (i t) i)", Some("102")),
            ("#:selected 0", Some("#:selected \"x\"")),
            ("#:truncate 'tail", Some("#:truncate 104")),
            ("#:render #f", Some("#:render 105")),
        ],
    ),
    (
        "picker!",
        &[
            PANE,
            ("(list)", Some("101")),
            ("(hash \"esc\" (lambda (i t) i))", Some("102")),
            ("#:prompt \"\"", Some("#:prompt 103")),
            ("#:pending #f", Some("#:pending 104")),
            ("#:query \"\"", Some("#:query 105")),
            ("#:truncate 'head", Some("#:truncate 106")),
            ("#:render #f", Some("#:render 107")),
            ("#:on-close #f", Some("#:on-close 108")),
        ],
    ),
    (
        "live-picker!",
        &[
            PANE,
            ("(hash \"esc\" (lambda (i t) i))", Some("101")),
            ("#:source (lambda (t q) q)", Some("#:source 102")),
            ("#:prompt \"\"", Some("#:prompt 103")),
            ("#:query \"\"", Some("#:query 104")),
            ("#:debounce-ms 150", Some("#:debounce-ms -1")),
            ("#:truncate 'head", Some("#:truncate 106")),
            ("#:render #f", Some("#:render 107")),
            ("#:on-close #f", Some("#:on-close 108")),
        ],
    ),
    ("diff-buffer-lines", &[PANE, ("\"a\"", Some("101"))]),
    ("buffer-revision-diff", &[PANE, ("0", Some("\"x\""))]),
    ("buffer-changes-since", &[PANE, ("g", Some("101"))]),
    (
        "syntax-captures",
        &[
            PANE,
            ("\"markdown\"", Some("101")),
            ("\"(atx_heading) @h\"", Some("102")),
            ("#:ranges #f", Some("#:ranges 103")),
        ],
    ),
    ("fold-start?", &[PANE, ("0", Some("\"x\""))]),
];

/// The language server `(open-server)` names.
fn server() -> ServerRef {
    ServerRef {
        id: hume_lsp::backend::ServerId(4),
        name: hume_core::ServerName::parse("ra-lint").expect("a valid server name"),
    }
}

/// The server responses `ws`, `position` and `range` are bound to.
const WORKSPACE_EDIT: &str = r#"{"changes": {}}"#;
const POSITION: &str = r#"{"line": 0, "character": 0}"#;
const RANGE: &str = r#"{"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}"#;

/// A recording host with a second buffer, shown by the second pane, and
/// that buffer's id.
fn editor_with_two_panes() -> (RecordingHost, BufferId) {
    let mut editor = RecordingHost::new();
    let second = editor.open_buffer_named("second");
    editor.open_pane(second);
    (editor, second)
}

/// Binds `o` to the first pane, `c` to the second, and `g` to a generation
/// of the first pane's buffer.
const BIND_PANES: &str =
    "(set! o (car (panes))) (set! c (cadr (panes))) (set! g (buffer-generation o))";

/// The two hosts, each over its own editor, with `o` bound to a pane of an
/// open buffer, `c` to a pane of a buffer since closed, `g` to a generation
/// of `o`'s buffer, `s` to a language server and `ws` to a workspace edit
/// from a server, `position` to a position and `range` to a range from one.
struct Hosts {
    scheme: SchemeHost,
    scheme_editor: RecordingHost,
    steel: crate::ScriptingHost,
    steel_editor: RecordingHost,
    commands: usize,
}

impl Hosts {
    fn new() -> Self {
        let mut scheme = editor_host();
        let (mut scheme_editor, second) = editor_with_two_panes();
        run_on(
            &mut scheme,
            &mut scheme_editor,
            &format!(
                "(import (hume text))
                 (define (hash . entries) (apply hashmap (make-default-comparator) entries))
                 (define o #f) (define c #f) (define g #f)
                 {BIND_PANES}
                 (define s (open-server))
                 (define ws (server-json {WORKSPACE_EDIT:?}))
                 (define position (server-json {POSITION:?}))
                 (define range (server-json {RANGE:?}))"
            ),
        );
        scheme_editor.forget_buffer(second);
        let mut steel = crate::ScriptingHost::for_testing(&Dirs::none());
        steel.steel.register_value("s", server().into_steel_val());
        for (name, json) in [
            ("ws", WORKSPACE_EDIT),
            ("position", POSITION),
            ("range", RANGE),
        ] {
            let value = serde_json::from_str(json).expect("the tests pass JSON");
            let handle = JsonHandle::server_for_test(value, PositionEncoding::Utf16);
            steel.steel.register_value(name, handle.into_steel_val());
        }
        let (mut steel_editor, second) = editor_with_two_panes();
        steel
            .eval_source(
                &format!(
                    r#"(define o #f) (define c #f) (define g #f)
                       (define-command! "bind-panes" "doc" (lambda () {BIND_PANES}))"#
                ),
                &mut steel_editor,
            )
            .expect("the panes bind");
        steel
            .call_script_cmd_by_name("bind-panes", vec![], &mut steel_editor)
            .expect("the panes bind");
        steel_editor.forget_buffer(second);
        Self {
            scheme,
            scheme_editor,
            steel,
            steel_editor,
            commands: 0,
        }
    }

    /// The first line of this host's refusal of `call`, `None` when it
    /// runs.
    fn scheme(&mut self, call: &str) -> Option<String> {
        let Err(halted) = run_session_on(&mut self.scheme, &mut self.scheme_editor, call).outcome
        else {
            return None;
        };
        let Halted::Error(report) = halted else {
            panic!("{call} halts: {halted:?}");
        };
        report.lines().next().map(str::to_owned)
    }

    /// Steel's refusal of `call` run as a command body, `None` when it runs.
    fn steel(&mut self, call: &str) -> Option<String> {
        self.commands += 1;
        let name = format!("probe-{}", self.commands);
        self.steel
            .eval_source(
                &format!(r#"(define-command! "{name}" "doc" (lambda () {call}))"#),
                &mut self.steel_editor,
            )
            .expect("the probe command defines");
        self.steel
            .call_script_cmd_by_name(&name, vec![], &mut self.steel_editor)
            .err()
            .map(|error| error.message)
    }
}

/// The call of `name` with the arguments at `bad` faulty.
fn call(name: &str, arguments: &[Argument], bad: &[usize]) -> String {
    let texts: Vec<&str> = arguments
        .iter()
        .enumerate()
        .map(|(at, (valid, refused))| match refused {
            Some(refused) if bad.contains(&at) => *refused,
            _ => *valid,
        })
        .collect();
    format!("({name} {})", texts.join(" "))
}

/// The argument whose lone refusal reads as `refusal`.
fn blamed(refusals: &[Option<String>], refusal: &str) -> Option<usize> {
    refusals
        .iter()
        .position(|alone| alone.as_deref() == Some(refusal))
}

#[test]
fn the_entries_are_each_exported_name_steel_declares_a_pane_for() {
    let exported: BTreeSet<&str> = LIBRARIES
        .iter()
        .flat_map(HumeLibrary::exported_names)
        .collect();
    let expected: BTreeSet<&str> = pane_needs()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| exported.contains(name))
        .collect();
    let entries: BTreeSet<&str> = ENTRIES.iter().map(|(name, _)| *name).collect();
    assert_eq!(entries, expected);
}

#[test]
fn of_two_faulty_arguments_a_call_reports_the_one_steel_reports() {
    let mut hosts = Hosts::new();
    let mut unusable = Vec::new();
    let mut differing = Vec::new();
    for (name, arguments) in ENTRIES {
        let faulty: Vec<usize> = (0..arguments.len())
            .filter(|&at| arguments[at].1.is_some())
            .collect();
        let mut scheme_alone = vec![None; arguments.len()];
        let mut steel_alone = vec![None; arguments.len()];
        for &at in &faulty {
            let call = call(name, arguments, &[at]);
            scheme_alone[at] = hosts.scheme(&call);
            steel_alone[at] = hosts.steel(&call);
        }
        for (host, alone) in [("this host", &scheme_alone), ("Steel", &steel_alone)] {
            for &at in &faulty {
                match &alone[at] {
                    None => unusable.push(format!("{host} runs {}", call(name, arguments, &[at]))),
                    Some(text) if blamed(alone, text) != Some(at) => {
                        unusable.push(format!("{host} refuses two arguments alike: {text}"));
                    }
                    Some(_) => {}
                }
            }
        }
        for (index, &first) in faulty.iter().enumerate() {
            for &second in &faulty[index + 1..] {
                let call = call(name, arguments, &[first, second]);
                let scheme = hosts.scheme(&call).unwrap_or_default();
                let steel = hosts.steel(&call).unwrap_or_default();
                match (blamed(&scheme_alone, &scheme), blamed(&steel_alone, &steel)) {
                    (Some(this), Some(steel)) if this == steel => {}
                    (Some(this), Some(steel)) => differing.push(format!(
                        "{call}: Steel blames {}, this host {}",
                        arguments[steel].1.unwrap_or_default(),
                        arguments[this].1.unwrap_or_default()
                    )),
                    _ => unusable.push(format!(
                        "{call}: a refusal no lone fault reads as: {scheme} / {steel}"
                    )),
                }
            }
        }
    }
    assert!(
        unusable.is_empty(),
        "unusable entries:\n{}",
        unusable.join("\n")
    );
    assert!(differing.is_empty(), "{}", differing.join("\n"));
}
