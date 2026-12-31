//! A well-formed call of every procedure that checks a buffer or pane
//! value, with what the procedure needs of it: one list hume-scripting
//! checks against a closed buffer and hume-editor checks against a real
//! editor's panes.

/// What a procedure needs from its buffer or pane argument, in increasing
/// order of demand: an open buffer, an open buffer with a pane to act
/// through when the value names one, a pane that still shows its buffer, or
/// the focused pane. The first two take a buffer value or a pane value, the
/// last two a pane value only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaneNeed {
    Buffer,
    Requester,
    Shown,
    Focused,
}

/// The need of each procedure that checks a buffer or pane value and a call
/// of it on a pane value bound to `p`, so only that value can make it raise.
const PANE_PROBES: &[(PaneNeed, &str)] = &[
    (PaneNeed::Buffer, "(buffer-path p)"),
    (PaneNeed::Buffer, "(buffer-display-path p)"),
    (PaneNeed::Buffer, "(buffer-name p)"),
    (PaneNeed::Buffer, "(buffer-dirty? p)"),
    (PaneNeed::Buffer, "(buffer-read-only? p)"),
    (PaneNeed::Buffer, "(buffer-text p)"),
    (PaneNeed::Buffer, "(buffer-line-count p)"),
    (PaneNeed::Buffer, "(buffer-char-count p)"),
    (PaneNeed::Buffer, "(buffer-lines p)"),
    (PaneNeed::Buffer, "(buffer-generation p)"),
    (PaneNeed::Buffer, r#"(buffer-search p (regex "x"))"#),
    (PaneNeed::Buffer, r#"(word-search-pattern p "x")"#),
    (PaneNeed::Buffer, "(buffer-undo-tree p)"),
    (PaneNeed::Buffer, "(buffer-panes p)"),
    (PaneNeed::Buffer, "(char-offset->line p 0)"),
    (PaneNeed::Buffer, "(line->char-offset p 0)"),
    (PaneNeed::Buffer, "(close-buffer! p)"),
    (PaneNeed::Buffer, "(trust-ask! p)"),
    (
        PaneNeed::Buffer,
        r#"(set-buffer-option! p "indent-width" 4)"#,
    ),
    (PaneNeed::Buffer, r#"(get-buffer-option p "indent-width")"#),
    (PaneNeed::Buffer, r#"(attach-keymap! p "keys")"#),
    (PaneNeed::Buffer, r#"(detach-keymap! p "keys")"#),
    (PaneNeed::Buffer, "(key-commands p)"),
    (PaneNeed::Buffer, r#"(diff-buffer-lines p "")"#),
    (PaneNeed::Buffer, "(buffer-revision-diff p 0)"),
    (PaneNeed::Buffer, "(buffer-changes-since p #f)"),
    (
        PaneNeed::Buffer,
        r#"(syntax-captures p "markdown" "(atx_heading) @h")"#,
    ),
    (PaneNeed::Shown, "(fold-start? p 0)"),
    (
        PaneNeed::Buffer,
        r#"(lsp-notify! p "m" (hashmap (make-default-comparator)))"#,
    ),
    (PaneNeed::Buffer, "(lsp-servers p)"),
    (PaneNeed::Buffer, "(lsp-route p #:feature 'hover)"),
    (PaneNeed::Buffer, "(lsp-document-params p)"),
    (
        PaneNeed::Buffer,
        r#"(lsp-position->char-offset p (hashmap (make-default-comparator) "line" 0 "character" 0))"#,
    ),
    (
        PaneNeed::Buffer,
        r#"(lsp-range->char-range p
             (hashmap (make-default-comparator) "start" (hashmap (make-default-comparator) "line" 0 "character" 0) "end" (hashmap (make-default-comparator) "line" 0 "character" 0)))"#,
    ),
    (PaneNeed::Buffer, "(lsp-stop! p)"),
    (PaneNeed::Buffer, "(lsp-restart! p)"),
    (
        PaneNeed::Buffer,
        r#"(set-attachment-hook-triggers! p "src" "server" 'completion (list #\.))"#,
    ),
    (
        PaneNeed::Buffer,
        r#"(set-attachment-completion-triggers! p "src" "server" 'completion (list #\.))"#,
    ),
    (PaneNeed::Buffer, r#"(set-inlay-hints! p "src" (list))"#),
    (PaneNeed::Buffer, r#"(register-sign-source! p "src" 0)"#),
    (PaneNeed::Buffer, r#"(unregister-sign-source! p "src")"#),
    (PaneNeed::Buffer, r#"(set-signs! p "src" (list))"#),
    (PaneNeed::Buffer, r#"(set-virtual-lines! p "src" (list))"#),
    (PaneNeed::Buffer, r#"(set-eol-text! p "src" (list))"#),
    (
        PaneNeed::Buffer,
        r#"(set-extra-highlights! p "src" (list))"#,
    ),
    (PaneNeed::Buffer, r#"(set-conceals! p "src" (list))"#),
    (
        PaneNeed::Buffer,
        r#"(set-line-backgrounds! p "src" (list))"#,
    ),
    (PaneNeed::Buffer, r#"(set-statusline-text! p "src" "text")"#),
    (PaneNeed::Requester, "(apply-text-edits! p (list))"),
    (
        PaneNeed::Requester,
        "(apply-workspace-edit! p (hashmap (make-default-comparator)))",
    ),
    (PaneNeed::Requester, "(edit-text! p (list))"),
    (
        PaneNeed::Requester,
        r#"(lsp-request! p "m" (hashmap (make-default-comparator)) (lambda (e r) #t))"#,
    ),
    (
        PaneNeed::Requester,
        r#"(lsp-request-all! p "m" (hashmap (make-default-comparator)) (lambda (e r) #t))"#,
    ),
    (PaneNeed::Buffer, "(lsp-cancel! p #f)"),
    (PaneNeed::Shown, "(pane-cursor-line p)"),
    (PaneNeed::Shown, "(pane-selections p)"),
    (PaneNeed::Shown, "(symbol-under-cursor p)"),
    (PaneNeed::Shown, "(pane-selections-linewise? p)"),
    (PaneNeed::Shown, "(pane-selections-charwise? p)"),
    (PaneNeed::Shown, "(pane-viewport-range p)"),
    (PaneNeed::Buffer, "(buffer-viewport-ranges p)"),
    (PaneNeed::Shown, "(switch-to-buffer! p p)"),
    (PaneNeed::Shown, "(focus-pane! p)"),
    (
        PaneNeed::Shown,
        "(goto-location! p (hashmap (make-default-comparator) 'target p 'char-offset 0))",
    ),
    (PaneNeed::Shown, "(goto-revision! p 0)"),
    (PaneNeed::Shown, "(lsp-position-params p)"),
    (PaneNeed::Shown, "(track-position! p)"),
    (PaneNeed::Shown, "(lsp-primary-range-params p)"),
    (PaneNeed::Shown, "(lsp-linewise-ranges-params p)"),
    (
        PaneNeed::Focused,
        r#"(prompt-show! p "label" (lambda (s) s))"#,
    ),
    (PaneNeed::Focused, r#"(popup-show! p "text")"#),
    (
        PaneNeed::Focused,
        r#"(menu-show! p (list (cons "a" 'a)) (lambda (i token) i))"#,
    ),
    (
        PaneNeed::Focused,
        r#"(drawer-show-list! p (list (cons "a" 'a)) (lambda (i t) i))"#,
    ),
    (
        PaneNeed::Focused,
        r#"(picker-show! p (list) (hashmap (make-default-comparator) "esc" (lambda (i t) (picker-close! t))))"#,
    ),
    (
        PaneNeed::Focused,
        r#"(picker-show-live! p (hashmap (make-default-comparator) "esc" (lambda (i t) (picker-close! t))) #:source (lambda (t q) q))"#,
    ),
    (PaneNeed::Focused, r#"(insert-key! p "tab")"#),
    (PaneNeed::Focused, "(split-pane! p p)"),
    (PaneNeed::Focused, r#"(paste-text! p "x")"#),
    (PaneNeed::Focused, r#"(run-command-as-key! p "move-left")"#),
    (PaneNeed::Focused, "(lsp-show-status! p)"),
];

/// Every probe as the procedure it calls, that procedure's need, and the
/// call.
pub fn pane_probes() -> Vec<(&'static str, PaneNeed, &'static str)> {
    PANE_PROBES
        .iter()
        .map(|&(need, expr)| {
            let name = expr[1..]
                .split_whitespace()
                .next()
                .expect("a probe calls a procedure");
            (name, need, expr)
        })
        .collect()
}
