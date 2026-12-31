//! Which fault a call reports when it holds two, for every native that
//! takes a pane.

use std::collections::BTreeSet;

use super::editor::editor_host;
use super::*;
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
    ("key-commands", &[PANE]),
    (
        "run-command-as-key!",
        &[PANE, ("\"move-left\"", Some("101"))],
    ),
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
    ("trust-ask!", &[PANE]),
    ("pane-cursor-line", &[PANE]),
    ("pane-selections", &[PANE]),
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
        "split-pane!",
        &[
            PANE,
            ("o", Some("101")),
            ("#:vertical #f", Some("#:vertical 102")),
        ],
    ),
    ("focus-pane!", &[PANE]),
    ("lsp-stop!", &[PANE]),
    ("lsp-restart!", &[PANE]),
    ("lsp-show-status!", &[PANE]),
    (
        "lsp-request!",
        &[
            PANE,
            ("\"m\"", Some("101")),
            ("(table)", Some("car")),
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
            ("(table)", Some("car")),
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
            ("(table)", Some("car")),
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
    ("pane-viewport-range", &[PANE]),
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
        &[PANE, ("(table 'target o 'char-offset 0)", Some("101"))],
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
    ("pane-selections-linewise?", &[PANE]),
    ("pane-selections-charwise?", &[PANE]),
    (
        "prompt-show!",
        &[
            PANE,
            ("\"label\"", Some("101")),
            ("(lambda (s) s)", Some("102")),
            ("#:prefill \"\"", Some("#:prefill 103")),
        ],
    ),
    ("symbol-under-cursor", &[PANE]),
    (
        "popup-show!",
        &[
            PANE,
            ("\"text\"", Some("101")),
            ("#:anchor 'cursor", Some("#:anchor 102")),
            ("#:kind 'sticky", Some("#:kind 103")),
            ("#:lang #f", Some("#:lang 104")),
        ],
    ),
    (
        "menu-show!",
        &[
            PANE,
            ("(list (cons \"a\" 'a))", Some("101")),
            ("(lambda (i t) i)", Some("102")),
        ],
    ),
    (
        "drawer-show-list!",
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
        "picker-show!",
        &[
            PANE,
            ("(list)", Some("101")),
            ("(table \"esc\" (lambda (i t) i))", Some("102")),
            ("#:prompt \"\"", Some("#:prompt 103")),
            ("#:pending #f", Some("#:pending 104")),
            ("#:query \"\"", Some("#:query 105")),
            ("#:truncate 'head", Some("#:truncate 106")),
            ("#:render #f", Some("#:render 107")),
            ("#:on-close #f", Some("#:on-close 108")),
        ],
    ),
    (
        "picker-show-live!",
        &[
            PANE,
            ("(table \"esc\" (lambda (i t) i))", Some("101")),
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

/// A host over its editor, with `o` bound to a pane of an open buffer, `c`
/// to a pane of a buffer since closed, `g` to a generation of `o`'s buffer,
/// `s` to a language server and `ws` to a workspace edit from a server,
/// `position` to a position and `range` to a range from one.
struct Probed {
    host: SchemeHost,
    editor: RecordingHost,
}

impl Probed {
    fn new() -> Self {
        let mut host = editor_host();
        let (mut editor, second) = editor_with_two_panes();
        run_on(
            &mut host,
            &mut editor,
            &format!(
                "(import (hume text))
                 (define (table . entries) (apply hashmap (make-default-comparator) entries))
                 (define o #f) (define c #f) (define g #f)
                 {BIND_PANES}
                 (define s (open-server))
                 (define ws (server-json {WORKSPACE_EDIT:?}))
                 (define position (server-json {POSITION:?}))
                 (define range (server-json {RANGE:?}))"
            ),
        );
        editor.forget_buffer(second);
        Self { host, editor }
    }

    /// The first line of the refusal of `call`, `None` when it runs.
    fn refusal(&mut self, call: &str) -> Option<String> {
        let Err(halted) = run_session_on(&mut self.host, &mut self.editor, call).outcome else {
            return None;
        };
        let Halted::Error(report) = halted else {
            panic!("{call} halts: {halted:?}");
        };
        report.lines().next().map(str::to_owned)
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

/// The entries whose faulty arguments are not blamed in call order: for
/// each, its faulty arguments by their place in the call, the one blamed
/// over every other first.
const BLAMED_FIRST: &[(&str, &[usize])] = &[
    ("set-buffer-option!", &[1, 0]),
    ("get-buffer-option", &[1, 0]),
    ("char-offset->line", &[1, 0]),
    ("line->char-offset", &[1, 0]),
    ("switch-to-buffer!", &[1, 0]),
    ("split-pane!", &[1, 2, 0]),
    ("lsp-request!", &[3, 0, 4, 5, 2, 1, 6, 7, 8, 9, 10]),
    ("lsp-request-all!", &[3, 0, 4, 2, 1, 5, 6, 7, 8, 9]),
    ("buffer-search", &[1, 0]),
    ("word-search-pattern", &[1, 0]),
    ("set-attachment-hook-triggers!", &[1, 0, 2, 3, 4]),
    ("set-attachment-completion-triggers!", &[1, 0, 2, 3, 4]),
    ("set-inlay-hints!", &[1, 0, 2]),
    ("register-sign-source!", &[1, 0, 2]),
    ("unregister-sign-source!", &[1, 0]),
    ("set-signs!", &[1, 0, 2]),
    ("set-virtual-lines!", &[1, 0, 2]),
    ("set-eol-text!", &[1, 0, 2, 3]),
    ("set-extra-highlights!", &[1, 0, 2]),
    ("set-conceals!", &[1, 0, 3, 2]),
    ("set-line-backgrounds!", &[1, 0, 2]),
    ("set-statusline-text!", &[1, 0, 2]),
    ("goto-revision!", &[1, 0]),
    ("prompt-show!", &[2, 0, 1, 3]),
    ("menu-show!", &[2, 0, 1]),
    ("drawer-show-list!", &[2, 0, 5, 1, 3, 4]),
    ("picker-show!", &[0, 1, 2, 4, 3, 5, 6, 7, 8]),
    ("picker-show-live!", &[2, 5, 0, 1, 3, 4, 6, 7, 8]),
    ("buffer-revision-diff", &[1, 0]),
    ("syntax-captures", &[1, 2, 0, 3]),
    ("fold-start?", &[1, 0]),
];

/// The faulty arguments of the entry `name` by their place in the call,
/// the one blamed over every other first.
fn blame_order(name: &str, arguments: &[Argument]) -> Vec<usize> {
    let faulty: Vec<usize> = (0..arguments.len())
        .filter(|&at| arguments[at].1.is_some())
        .collect();
    match BLAMED_FIRST.iter().find(|(entry, _)| *entry == name) {
        Some((_, order)) => {
            let mut sorted = order.to_vec();
            sorted.sort_unstable();
            assert_eq!(sorted, faulty, "{name}: the order names other arguments");
            order.to_vec()
        }
        None => faulty,
    }
}

#[test]
fn the_entries_are_the_procedures_that_check_a_pane() {
    let expected: BTreeSet<&str> = crate::testing::pane_probes::pane_probes()
        .into_iter()
        .map(|(name, _, _)| name)
        .collect();
    let entries: BTreeSet<&str> = ENTRIES.iter().map(|(name, _)| *name).collect();
    assert_eq!(entries, expected);
    for (name, _) in BLAMED_FIRST {
        assert!(entries.contains(name), "{name} is no entry");
    }
}

#[test]
fn of_two_faulty_arguments_a_call_reports_the_one_its_order_puts_first() {
    let mut probed = Probed::new();
    let mut unusable = Vec::new();
    let mut differing = Vec::new();
    for (name, arguments) in ENTRIES {
        let order = blame_order(name, arguments);
        let mut alone = vec![None; arguments.len()];
        for &at in &order {
            let call = call(name, arguments, &[at]);
            alone[at] = probed.refusal(&call);
            match &alone[at] {
                None => unusable.push(format!("{call} runs")),
                Some(text) if blamed(&alone, text) != Some(at) => {
                    unusable.push(format!("{call}: two arguments are refused alike: {text}"));
                }
                Some(_) => {}
            }
        }
        for (index, &first) in order.iter().enumerate() {
            for &second in &order[index + 1..] {
                let call = call(name, arguments, &[first, second]);
                let text = probed.refusal(&call).unwrap_or_default();
                match blamed(&alone, &text) {
                    Some(at) if at == first => {}
                    Some(at) => differing.push(format!(
                        "{call}: blames {}, not {}",
                        arguments[at].1.unwrap_or_default(),
                        arguments[first].1.unwrap_or_default()
                    )),
                    None => {
                        unusable.push(format!("{call}: a refusal no lone fault reads as: {text}"))
                    }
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
