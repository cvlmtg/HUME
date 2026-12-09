use std::path::PathBuf;

use hume_platform::path::AbsolutePath;

use super::editor::editor_host;
use super::*;
use crate::host::SelectionInfo;
use crate::testing::recording_host::RecordingHost;

/// A host with the buffers `*scratch*`, shown by the focused pane and by a
/// second pane, and `lib.rs`, a dirty read-only Rust file shown by a third.
fn editor_with_two_buffers() -> RecordingHost {
    let mut editor = RecordingHost::new();
    let scratch = editor.first_buffer();
    editor.open_pane(scratch);
    let lib = editor.open_buffer_named("lib.rs");
    editor.open_pane(lib);
    let canned = &mut editor.buffers[1];
    canned.path = Some(AbsolutePath::rooted("/work/src/lib.rs"));
    canned.dirty = true;
    canned.read_only = true;
    canned.language = Some("rust".to_owned());
    editor
}

/// Declares the test plugin's entry for `languages` and runs the next run
/// inside its body.
fn run_in_entry_for(host: &mut SchemeHost, languages: &[&str]) {
    host.registries.lazy_registry.declare(
        entry(),
        PathBuf::from("plugin.scm"),
        Vec::new(),
        languages
            .iter()
            .map(|language| (*language).to_owned())
            .collect(),
    );
    host.attribution.push_body(entry());
}

#[test]
fn pane_is_true_for_a_pane_value_and_for_nothing_else() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (eq? (pane? (open-pane)) #t)
                (eq? (pane? (car (buffers))) #t)
                (eq? (pane? (buffer-key (open-pane))) #f)
                (eq? (pane? 1) #f)
                (eq? (pane? #f) #f))"#,
    );
}

#[test]
fn each_selection_reader_reads_its_field_of_an_entry() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((backward '(9 3 3 10 #f)) (forward '(4 6 4 7 #t)))
             (and (= (selection-anchor backward) 9)
                  (= (selection-head backward) 3)
                  (= (selection-start-char backward) 3)
                  (= (selection-end-char backward) 10)
                  (eq? (selection-primary? backward) #f)
                  (= (selection-anchor forward) 4)
                  (= (selection-head forward) 6)
                  (= (selection-start-char forward) 4)
                  (= (selection-end-char forward) 7)
                  (eq? (selection-primary? forward) #t)))"#,
    );
}

#[test]
fn a_selection_reader_refuses_what_is_no_entry() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (call, text) in [
        (
            "(selection-anchor (cons 1 2))",
            "sel: expected a proper list (1 . 2)",
        ),
        ("(selection-head 5)", "sel: expected a proper list 5"),
        (
            "(selection-start-char '(1 2 3))",
            "sel: expected a buffer-selections entry (anchor head start end primary?) (1 2 3)",
        ),
        (
            "(selection-end-char '(1 2 3 4 #t 6))",
            "sel: expected a buffer-selections entry (anchor head start end primary?) (1 2 3 4 #t 6)",
        ),
        (
            "(selection-primary? '(1 2 -3 4 #t))",
            "sel: expected a buffer-selections entry (anchor head start end primary?) (1 2 -3 4 #t)",
        ),
        (
            "(selection-anchor '(1 2 3 4 1))",
            "sel: expected a buffer-selections entry (anchor head start end primary?) (1 2 3 4 1)",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), text, "{call}");
    }
}

#[test]
fn buffer_selections_lists_the_entries_the_readers_read() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.selections = vec![
        SelectionInfo {
            anchor: 9,
            head: 3,
            start: 3,
            end: 10,
            primary: true,
        },
        SelectionInfo {
            anchor: 12,
            head: 12,
            start: 12,
            end: 13,
            primary: false,
        },
    ];
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((sels (buffer-selections (open-pane))))
             (and (equal? sels '((9 3 3 10 #t) (12 12 12 13 #f)))
                  (equal? (map selection-head sels) '(3 12))
                  (equal? (map selection-primary? sels) '(#t #f))))"#,
    );
}

#[test]
fn the_selection_verdicts_are_the_hosts_two_answers() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.linewise = true;
    editor.charwise = false;
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (eq? (selections-linewise? (open-pane)) #t)
                (eq? (selections-charwise? (open-pane)) #f))"#,
    );
    editor.linewise = false;
    editor.charwise = true;
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (eq? (selections-linewise? (open-pane)) #f)
                (eq? (selections-charwise? (open-pane)) #t))"#,
    );
}

#[test]
fn a_call_is_refused_for_a_pane_that_is_not_shown_where_it_acts_through_the_pane() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        "(import (hume text)) (define p (car (buffers)))",
    );
    let calls = pane_calls_needing_a_shown_pane();
    assert!(!calls.is_empty());
    for (name, call) in calls {
        assert_eq!(
            refusal_on(&mut host, &mut editor, call),
            "the pane does not show the buffer",
            "{name}"
        );
    }
}

/// The calls whose pane rides an effect the editor checks when it applies
/// the effect, so the host is asked nothing about it at the call.
const PANE_CHECKED_WHEN_APPLIED: &[&str] = &["lsp-show-status!"];

/// The calls of the matrix list whose Steel entry needs a pane that shows the
/// buffer or is focused, and whose host method checks it at the call.
fn pane_calls_needing_a_shown_pane() -> Vec<(&'static str, &'static str)> {
    use crate::builtins::pane_needs;
    use crate::testing::pane_probes::PaneNeed;
    let shown: std::collections::BTreeSet<&str> = pane_needs()
        .into_iter()
        .filter(|&(_, need)| need >= PaneNeed::Shown)
        .map(|(name, _)| name)
        .collect();
    super::gates::list::CALLS
        .iter()
        .copied()
        .filter(|(name, _)| shown.contains(name) && !PANE_CHECKED_WHEN_APPLIED.contains(name))
        .collect()
}

#[test]
fn focused_pane_is_the_hosts_focused_pane_and_with_in_scope_only_when_the_caller_sees_it() {
    let mut host = editor_host();
    let mut editor = editor_with_two_buffers();
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (equal? (focused-pane) (open-pane))
                (equal? (focused-pane #:in-scope #f) (open-pane))
                (equal? (focused-pane #:in-scope #t) (open-pane)))"#,
    );
    run_in_entry_for(&mut host, &["rust"]);
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (equal? (focused-pane) (open-pane))
                (equal? (focused-pane #:in-scope #f) (open-pane))
                (eq? (focused-pane #:in-scope #t) #f))"#,
    );
    host.attribution.pop_body();
}

#[test]
fn focused_pane_refuses_an_in_scope_that_is_no_boolean() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(focused-pane #:in-scope 1)"),
        "#:in-scope: expected a boolean 1"
    );
}

#[test]
fn buffers_and_panes_list_what_the_caller_sees_in_open_order() {
    let mut host = editor_host();
    let mut editor = editor_with_two_buffers();
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (equal? (map buffer-name (buffers)) '("*scratch*" "lib.rs"))
                (equal? (map buffer-name (panes)) '("*scratch*" "*scratch*" "lib.rs"))
                (equal? (map pane? (buffers)) '(#t #t)))"#,
    );
    run_in_entry_for(&mut host, &["rust"]);
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (equal? (map buffer-name (buffers)) '("lib.rs"))
                (equal? (map buffer-name (panes)) '("lib.rs")))"#,
    );
    host.attribution.pop_body();
}

#[test]
fn buffer_panes_lists_the_panes_of_the_buffer_focused_first() {
    let mut host = editor_host();
    let mut editor = editor_with_two_buffers();
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((all (panes)))
             (and (equal? (buffer-panes (car all)) (list (car all) (cadr all)))
                  (equal? (buffer-panes (cadr all)) (list (car all) (cadr all)))
                  (equal? (buffer-panes (list-ref all 2)) (list (list-ref all 2)))
                  (equal? (buffer-panes (car (buffers))) (list (car all) (cadr all)))))"#,
    );
}

#[test]
fn the_buffer_key_of_two_panes_of_one_buffer_is_equal() {
    let mut host = editor_host();
    let mut editor = editor_with_two_buffers();
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((all (panes)))
             (and (eq? (equal? (car all) (cadr all)) #f)
                  (equal? (buffer-key (car all)) (buffer-key (cadr all)))
                  (eq? (equal? (buffer-key (car all)) (buffer-key (list-ref all 2))) #f)
                  (equal? (buffer-key (car all)) (buffer-key (car (buffers))))))"#,
    );
}

#[test]
fn the_buffer_key_of_a_pane_of_a_closed_buffer_is_made_and_is_no_pane() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (eq? (pane? (buffer-key (closed-pane))) #f)
                (equal? (buffer-key (closed-pane)) (buffer-key (closed-pane))))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(buffer-key 1)"),
        "pane: expected a pane 1"
    );
}

#[test]
fn the_buffer_readers_answer_with_the_hosts_buffer() {
    let mut host = editor_host();
    let mut editor = editor_with_two_buffers();
    let path = AbsolutePath::rooted("/work/src/lib.rs");
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(let ((scratch (car (buffers))) (lib (cadr (buffers))))
                 (and (eq? (buffer-path scratch) #f)
                      (equal? (buffer-path lib) {})
                      (equal? (buffer-name scratch) "*scratch*")
                      (equal? (buffer-name lib) "lib.rs")
                      (eq? (buffer-dirty? scratch) #f)
                      (eq? (buffer-dirty? lib) #t)
                      (eq? (buffer-read-only? scratch) #f)
                      (eq? (buffer-read-only? lib) #t)))"#,
            scheme_literal(&path)
        ),
    );
}

#[test]
fn buffer_display_path_with_no_base_is_the_display_form_and_with_one_is_relative_to_it() {
    let mut host = editor_host();
    let mut editor = editor_with_two_buffers();
    let path = AbsolutePath::rooted("/work/src/lib.rs");
    let base = AbsolutePath::rooted("/work");
    let other = AbsolutePath::rooted("/elsewhere");
    let inside = Path::new("src").join("lib.rs");
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(let ((lib (cadr (buffers))) (scratch (car (buffers))))
                 (and (equal? (buffer-display-path lib) {path})
                      (equal? (buffer-display-path lib #:relative #f) {path})
                      (equal? (buffer-display-path lib #:relative {base}) {inside})
                      (equal? (buffer-display-path lib #:relative {other}) {path})
                      (eq? (buffer-display-path scratch #:relative {base}) #f)))"#,
            path = scheme_literal(&path),
            base = scheme_literal(&base),
            other = scheme_literal(&other),
            inside = scheme_literal(&inside),
        ),
    );
}

#[test]
fn buffer_display_path_reads_its_base_before_it_checks_the_pane() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-display-path (open-pane) #:relative 5)"
        ),
        "#:relative: expected a string path 5"
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-display-path (closed-pane) #:relative 5)"
        ),
        "#:relative: expected a string path 5"
    );
    assert!(
        refusal_on(
            &mut host,
            &mut editor,
            "(buffer-display-path (closed-pane))"
        )
        .starts_with("pane: invalid buffer id ")
    );
}

#[test]
fn a_keyword_the_call_does_not_declare_is_refused() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (name, call) in [
        ("focused-pane", "(focused-pane #:bad #t)"),
        (
            "buffer-display-path",
            "(buffer-display-path (open-pane) #:bad #t)",
        ),
    ] {
        let text = refusal_on(&mut host, &mut editor, call);
        assert_eq!(
            text,
            format!("unknown keyword argument #<procedure {name}> #:bad"),
            "{call}"
        );
    }
}

#[test]
fn buffer_live_and_pane_live_answer_for_a_closed_buffer_and_never_raise() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (eq? (buffer-live? (open-pane)) #t)
                (eq? (pane-live? (open-pane)) #t)
                (eq? (buffer-live? (car (buffers))) #t)
                (eq? (pane-live? (car (buffers))) #f)
                (eq? (buffer-live? (closed-pane)) #f)
                (eq? (pane-live? (closed-pane)) #f))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(buffer-live? 1)"),
        "pane: expected a pane 1"
    );
}
