//! A well-formed call of every procedure that checks a pane value, with
//! what the procedure needs of the pane: one list hume-scripting checks
//! against a closed buffer and hume-editor checks against a real editor's
//! panes.

/// What a procedure needs from a pane value, in increasing order of demand:
/// its buffer open, a pane hint beside an open buffer, a pane that still
/// shows that buffer, or the focused pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaneNeed {
    Buffer,
    Requester,
    Shown,
    Focused,
}

/// The need of each procedure that checks a pane value and a call of it on
/// a pane value bound to `p`, so only the pane can make it raise a pane
/// error.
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
    (
        PaneNeed::Buffer,
        r#"(set-buffer-option! p "indent-width" 4)"#,
    ),
    (PaneNeed::Buffer, r#"(get-buffer-option p "indent-width")"#),
    (PaneNeed::Buffer, r#"(attach-keymap! p "keys")"#),
    (PaneNeed::Buffer, r#"(detach-keymap! p "keys")"#),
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
    (PaneNeed::Shown, "(buffer-cursor-line p)"),
    (PaneNeed::Shown, "(buffer-selections p)"),
    (PaneNeed::Shown, "(symbol-under-cursor p)"),
    (PaneNeed::Shown, "(selections-linewise? p)"),
    (PaneNeed::Shown, "(selections-charwise? p)"),
    (PaneNeed::Shown, "(viewport-range p)"),
    (PaneNeed::Buffer, "(buffer-viewport-ranges p)"),
    (PaneNeed::Shown, "(switch-to-buffer! p p)"),
    (
        PaneNeed::Shown,
        r#"(show-read-only-buffer! p "name" "text")"#,
    ),
    (
        PaneNeed::Shown,
        "(goto-location! p (hashmap (make-default-comparator) 'target p 'char-offset 0))",
    ),
    (PaneNeed::Shown, "(goto-revision! p 0)"),
    (PaneNeed::Shown, "(lsp-position-params p)"),
    (PaneNeed::Shown, "(track-position! p)"),
    (PaneNeed::Shown, "(lsp-primary-range-params p)"),
    (PaneNeed::Shown, "(lsp-linewise-ranges-params p)"),
    (PaneNeed::Focused, r#"(prompt! p "label" (lambda (s) s))"#),
    (PaneNeed::Focused, r#"(show-popup! p "text")"#),
    (
        PaneNeed::Focused,
        r#"(show-menu! p (list (cons "a" 'a)) (lambda (i) i))"#,
    ),
    (
        PaneNeed::Focused,
        r#"(show-drawer-list! p (list (cons "a" 'a)) (lambda (i t) i))"#,
    ),
    (
        PaneNeed::Focused,
        r#"(picker! p (list) (hashmap (make-default-comparator) "esc" (lambda (i t) (picker-close! t))))"#,
    ),
    (
        PaneNeed::Focused,
        r#"(live-picker! p (hashmap (make-default-comparator) "esc" (lambda (i t) (picker-close! t))) #:source (lambda (t q) q))"#,
    ),
    (PaneNeed::Focused, r#"(insert-key! p "tab")"#),
    (PaneNeed::Focused, r#"(paste-text! p "x")"#),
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
