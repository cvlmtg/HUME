//! Sources: registration, what a source is handed, the token rules,
//! answers landing (or being dropped as stale), re-invocation, and how
//! several sources rank together.

use super::*;
use hume_editing::text::BufferText;
use hume_platform::dirs::Dirs;

// ── Invocation ────────────────────────────────────────────────────────────

#[test]
fn ctrl_space_invokes_a_registered_source_and_shows_its_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list (hashmap (make-default-comparator) "label" "second" "sortText" "b")
                 (hashmap (make-default-comparator) "label" "first" "sortText" "a")
                 (hashmap (make-default-comparator) "label" "third" "sortText" "c"))"#,
    );
    assert_eq!(
        menu_labels(&ed),
        vec!["first", "second", "third"],
        "with an empty token, items rank by sortText ascending"
    );
}

/// The proc receives the invocation id, the buffer, and the seeded prefix
/// (`'word` hands over the identifier run before the cursor).
#[test]
fn a_word_source_is_handed_the_word_before_the_cursor_as_its_prefix() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("ki-[x]>\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "test"
             (lambda (id pane prefix)
               (log! 'info (string-append "prefix:" prefix "|bid-ok:"
                             (if (equal? pane (focused-pane)) "yes" "no")))
               (completion-emit! id (list (hashmap (make-default-comparator) "label" "kitty_support"))))
             #:target 'buffer)"#,
    );
    assert_eq!(status(&ed), "prefix:ki|bid-ok:yes");
}

/// Each source's token is the buffer's word characters plus its own
/// `#:token-chars`, so two sources triggered together read different
/// prefixes off the same text.
#[test]
fn each_source_is_handed_a_prefix_read_with_its_own_token_chars() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("foo-ki-[x]>\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "dashed"
             (lambda (id pane prefix)
               (log! 'warning (string-append "dashed:" prefix))
               (completion-emit! id '()))
             #:target 'buffer #:token-chars "-")
           (register-completion-source! "plain"
             (lambda (id pane prefix)
               (log! 'warning (string-append "plain:" prefix))
               (completion-emit! id '()))
             #:target 'buffer)"#,
    );
    let logged: Vec<String> = ed
        .state
        .message_log
        .entries()
        .map(|e| e.text.clone())
        .collect();
    assert!(
        logged.iter().any(|t| t == "dashed:foo-ki"),
        "got: {logged:?}"
    );
    assert!(logged.iter().any(|t| t == "plain:ki"), "got: {logged:?}");
}

/// Typing a `#:token-chars` character extends the token instead of leaving
/// it, so the menu stays open and narrows to the dashed candidate.
#[test]
fn typing_a_token_char_keeps_the_menu_open_and_narrows_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &completion_source(
            "dashed",
            &completion_labels(&["foo-bar", "foo-baz", "other"]),
            "#:token-chars \"-\"",
        ),
    );
    for ch in "foo-ba".chars() {
        ed.feed_key(key(ch));
    }
    assert_eq!(menu_labels(&ed), vec!["foo-bar", "foo-baz"]);
}

/// An edit to another buffer, while the menu is open, shifts none of the
/// session's tokens: typing on still narrows from the token's own start.
#[test]
fn an_edit_to_another_buffer_leaves_the_open_menu_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[x]>\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &completion_source(
            "test",
            &completion_labels(&["foobar", "fobaz", "other"]),
            "",
        ),
    );
    type_chars(&mut ed, "fo");
    assert_eq!(
        menu_labels(&ed),
        vec!["fobaz", "foobar"],
        "setup: `fo` narrows the menu"
    );

    let other = ed.open_scratch(BufferText::from("abc\n"));
    let pid = ed.view.focused_pane();
    crate::editor::pane_state::try_ensure(
        &mut ed.state.panes.entries,
        &ed.state.buffers,
        &ed.view.panes,
        pid,
        other,
    )
    .expect("the focused pane is live");
    let (buffers, mut stores) = ed.state.edit_parts();
    crate::editor::doc_ops::apply_doc_edit(buffers, &mut stores, pid, other, |s| {
        hume_ops::edit::insert_str(s, "zzz")
    })
    .expect("the other buffer has no session open on it");
    assert_eq!(ed.state.buffers.get(other).text().to_string(), "zzzabc\n");

    ed.feed_key(key('o'));
    assert_eq!(menu_labels(&ed), vec!["foobar"]);
}

#[test]
fn ctrl_space_outside_insert_mode_only_reports() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        &completion_source("test", &completion_labels(&["x"]), ""),
    );
    ed.execute_keymap_command("completion-trigger", Count::UNTYPED, false);
    ed.settle();
    assert!(ed.state.input.buffer_completion().is_none());
    assert_eq!(status(&ed), "completion-trigger: only in Insert mode");
}

#[test]
fn ctrl_space_with_no_buffer_source_registered_reports() {
    let mut ed = editor_from("-[a]>bcdef\n");
    ed.feed_key(key('i'));
    trigger_completion(&mut ed);
    assert!(ed.state.input.buffer_completion().is_none());
    assert_eq!(status(&ed), "no completion sources for this buffer");
}

// ── Token rules: what the filter is seeded from, what accept replaces ─────

/// A prefix already typed before the trigger is filtered on immediately:
/// every candidate does not survive until some later keystroke narrows it.
#[test]
fn a_word_token_seeds_the_filter_from_the_word_before_the_cursor() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("ki-[x]>\n");
    insert_with_source(
        &mut ed,
        tmp.path(),
        &completion_labels(&["kitty_support", "AsMut", "f32"]),
    );
    assert_eq!(
        menu_labels(&ed),
        vec!["kitty_support"],
        "only the \"ki\" subsequence match survives the seeded filter"
    );
}

// ── Answers ───────────────────────────────────────────────────────────────

#[test]
fn an_empty_answer_closes_the_session_and_reports_no_completions() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_source(&mut ed, tmp.path(), "(list)");
    assert!(ed.state.input.buffer_completion().is_none());
    assert_eq!(status(&ed), "no completions");
}

/// While a source is pending the session is open (invisibly, with no rows):
/// the answer, not the trigger, decides whether there is anything to
/// show.
#[test]
fn the_session_is_open_but_empty_until_the_source_answers() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define pending-id #f)
           (register-completion-source! "test"
             (lambda (id pane prefix) (set! pending-id id))
             #:target 'buffer)
           (define-command! "answer" "" (lambda ()
             (completion-emit! pending-id (list (hashmap (make-default-comparator) "label" "late")))))"#,
    );
    let session = ed
        .state
        .input
        .buffer_completion()
        .expect("open while pending");
    assert!(session.is_pending());
    assert!(session.is_empty());
    ed.execute_keymap_command("answer", Count::UNTYPED, false);
    assert_eq!(menu_labels(&ed), vec!["late"]);
}

/// An answer for a superseded invocation (the source was called again
/// (a second trigger) before it answered the first) is dropped, never
/// merged into the newer call's slot.
#[test]
fn an_answer_to_a_superseded_invocation_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define calls '())
           (register-completion-source! "test"
             (lambda (id pane prefix) (set! calls (cons id calls)))
             #:target 'buffer)
           (define-command! "answer-first" "" (lambda ()
             (log! 'info (if (completion-emit! (cadr calls) (list (hashmap (make-default-comparator) "label" "stale")))
                             "applied" "dropped"))))
           (define-command! "answer-second" "" (lambda ()
             (completion-emit! (car calls) (list (hashmap (make-default-comparator) "label" "fresh")))))"#,
    );
    trigger_completion(&mut ed);
    ed.execute_keymap_command("answer-first", Count::UNTYPED, false);
    assert_eq!(status(&ed), "dropped");
    assert!(
        menu_labels(&ed).is_empty(),
        "the stale answer must not land"
    );
    ed.execute_keymap_command("answer-second", Count::UNTYPED, false);
    assert_eq!(menu_labels(&ed), vec!["fresh"]);
}

/// `#f` for the id is a stale id like any other: the answer is dropped
/// and the pending invocation keeps waiting for its own.
#[test]
fn an_answer_with_false_for_its_id_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "test"
             (lambda (id pane prefix) #t)
             #:target 'buffer)
           (define-command! "answer-false" "" (lambda ()
             (log! 'info (if (completion-emit! #f (list (hashmap (make-default-comparator) "label" "x")))
                             "applied" "dropped"))))"#,
    );
    ed.execute_keymap_command("answer-false", Count::UNTYPED, false);
    assert_eq!(status(&ed), "dropped");
    let session = ed
        .state
        .input
        .buffer_completion()
        .expect("open while pending");
    assert!(session.is_pending());
    assert!(session.is_empty());
}

/// A stale answer changes nothing (`session.contribute` returns `Ok(false)`
/// before touching `filtered`), so the settle path it would otherwise run
/// must not reset the menu's selection either. Only an answer that
/// actually re-ranks the list may do that.
#[test]
fn a_dropped_stale_answer_does_not_reset_the_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define calls '())
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! calls (cons id calls))
               (completion-emit! id (list (hashmap (make-default-comparator) "label" "foo") (hashmap (make-default-comparator) "label" "fox")) #:incomplete #t))
             #:target 'buffer)
           (define-command! "answer-stale" "" (lambda ()
             (log! 'info (if (completion-emit! (car (reverse calls)) (list (hashmap (make-default-comparator) "label" "OLD")))
                             "applied" "dropped"))))"#,
    );
    assert_eq!(menu_labels(&ed), vec!["foo", "fox"], "sanity");

    // Typing narrows the token and, since the last answer was incomplete,
    // reinvokes the source, so the first invocation (`calls`'s oldest id) is
    // now stale. This re-rank is a real one, so it legitimately resets the
    // selection; the test only asserts on what happens *after*.
    ed.feed_key(key('f'));
    ed.settle();
    assert_eq!(
        menu_labels(&ed),
        vec!["foo", "fox"],
        "sanity: still both, narrowed to \"f\""
    );

    // The user moves off row 0 on the settled, post-edit list.
    ed.feed_key(key_tab());
    assert_eq!(selected_row(&ed), 1, "sanity");

    // The stale first invocation's answer lands late.
    ed.execute_keymap_command("answer-stale", Count::UNTYPED, false);
    assert_eq!(status(&ed), "dropped");
    assert_eq!(
        selected_row(&ed),
        1,
        "a dropped answer changed nothing, so the selection must survive"
    );
}

/// The positive twin of the test above: a landing answer that *is* a live,
/// still-latest contribution (not stale, not dropped) resets the selection
/// to row 0: the row the user had scrolled to on the narrower ranking has
/// no guaranteed meaning against the wider one the new source's items
/// produce.
#[test]
fn a_landing_answer_resets_the_selection_to_row_zero() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define pending-id #f)
           (register-completion-source! "a"
             (lambda (id pane prefix)
               (completion-emit! id (list (hashmap (make-default-comparator) "label" "aaa") (hashmap (make-default-comparator) "label" "abc"))))
             #:target 'buffer)
           (register-completion-source! "b"
             (lambda (id pane prefix) (set! pending-id id))
             #:target 'buffer #:priority 10)
           (define-command! "answer-b" "" (lambda ()
             (completion-emit! pending-id (list (hashmap (make-default-comparator) "label" "zzz")))))"#,
    );
    assert_eq!(
        menu_labels(&ed),
        vec!["aaa", "abc"],
        "sanity: only source a has answered, b is still pending"
    );

    ed.feed_key(key_tab());
    assert_eq!(selected_row(&ed), 1, "sanity: moved off row 0");

    // b's answer is a fresh, still-latest contribution, not stale.
    ed.execute_keymap_command("answer-b", Count::UNTYPED, false);
    assert_eq!(
        menu_labels(&ed),
        vec!["zzz", "aaa", "abc"],
        "sanity: b's higher-priority item now ranks first"
    );
    assert_eq!(
        selected_row(&ed),
        0,
        "a live landing answer must reset the selection"
    );
}

/// An error in a callback that is not the source's own leaves the
/// source's request waiting for its answer.
#[test]
fn an_unrelated_error_leaves_a_buffer_request_waiting() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define saved #f)
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! saved id)
               (after! 0 (lambda () (error "boom"))))
             #:target 'buffer)
           (define-command! "late" "" (lambda ()
             (completion-emit! saved (list "late"))))"#,
    );
    ed.drain_async_sources();
    ed.settle();
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("boom")),
        "sanity: the timer raised"
    );
    ed.execute_keymap_command("late", Count::UNTYPED, false);
    assert_eq!(menu_labels(&ed), vec!["late"]);
}

/// A final answer closes its request: a second one for the same id is
/// dropped.
#[test]
fn a_second_final_answer_to_a_request_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define saved #f)
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! saved id)
               (completion-emit! id (list (hashmap (make-default-comparator) "label" "x") (hashmap (make-default-comparator) "label" "y"))))
             #:target 'buffer)
           (define-command! "again" "" (lambda ()
             (log! 'info (if (completion-emit! saved (list (hashmap (make-default-comparator) "label" "z"))) "landed" "dropped"))))"#,
    );
    ed.execute_keymap_command("again", Count::UNTYPED, false);
    assert_eq!(status(&ed), "dropped");
    assert_eq!(menu_labels(&ed), vec!["x", "y"]);
}

#[test]
fn an_answer_after_the_session_closed_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define saved #f)
           (register-completion-source! "test"
             (lambda (id pane prefix) (set! saved id))
             #:target 'buffer)
           (define-command! "late" "" (lambda ()
             (log! 'info (if (completion-emit! saved (list (hashmap (make-default-comparator) "label" "x"))) "applied" "dropped"))))"#,
    );
    ed.feed_key(key_esc());
    assert_eq!(
        ed.state.mode(),
        Mode::Normal,
        "sanity: Insert ended, session gone"
    );
    ed.execute_keymap_command("late", Count::UNTYPED, false);
    assert_eq!(status(&ed), "dropped");
    assert!(ed.state.input.buffer_completion().is_none());
}

/// The texts of the errors logged so far.
fn logged_errors(ed: &Editor) -> Vec<String> {
    ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == Severity::Error)
        .map(|e| e.text.to_string())
        .collect()
}

/// A hand-built item is checked strictly: a key that is no `CompletionItem`
/// field raises, and none of the answer's items apply.
#[test]
fn a_hand_built_item_with_an_unknown_key_raises_and_nothing_applies() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list "good" (hash "label" "bad" "insertTex" "x"))"#,
    );
    assert_eq!(menu_labels(&ed), Vec::<String>::new());
    let errors = logged_errors(&ed);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("item 1") && e.contains("insertTex")),
        "the error must name the item and the key; errors: {errors:?}"
    );
}

/// A hand-built item's value of the wrong type raises too.
#[test]
fn a_hand_built_item_with_a_wrong_typed_value_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_source(&mut ed, tmp.path(), r#"(list (hash "label" 5))"#);
    assert_eq!(menu_labels(&ed), Vec::<String>::new());
    let errors = logged_errors(&ed);
    assert!(
        errors.iter().any(|e| e.contains("item 0")),
        "the error must name the item; errors: {errors:?}"
    );
}

/// A malformed item in a server's response (missing the spec-required
/// `label`) must not take down the whole batch: the well-formed item next
/// to it still survives.
#[test]
fn a_malformed_item_is_skipped_with_a_trace_and_the_rest_survive() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list (json-parse "[{\"label\": \"good\"}, {\"kind\": 1}]"))"#,
    );
    assert_eq!(menu_labels(&ed), vec!["good"]);
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Trace && e.text.contains("skipped malformed item")),
        "must log a Trace entry for the skipped item, got: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

#[test]
fn an_all_malformed_answer_behaves_like_an_empty_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_source(
        &mut ed,
        tmp.path(),
        r#"(list (json-parse "[{\"kind\": 1}, {\"kind\": 2}]"))"#,
    );
    assert!(ed.state.input.buffer_completion().is_none());
    assert_eq!(status(&ed), "no completions");
}

// ── Re-invocation ─────────────────────────────────────────────────────────

fn counting_source(incomplete: &str) -> String {
    format!(
        r#"(define calls 0)
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! calls (+ calls 1))
               (completion-emit! id (list (hashmap (make-default-comparator) "label" "foobar")) #:incomplete {incomplete}))
             #:target 'buffer)
           (define-command! "report" "" (lambda () (log! 'info (number->string calls))))"#
    )
}

/// A whole answer holds for the token it was asked about and for what extends
/// it: typing on, and erasing what was typed since, filters it. Erasing into
/// that token asks again.
#[test]
fn erasing_into_the_token_a_source_was_asked_about_calls_it_again() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("fo-[\n]>");
    insert_with_script(&mut ed, tmp.path(), &counting_source("#f"));
    for (press, calls) in [
        (key('o'), "1"),
        (key_backspace(), "1"),
        (key_backspace(), "2"),
        (key('o'), "2"),
        (key_backspace(), "2"),
        (key_backspace(), "3"),
    ] {
        ed.feed_key(press);
        ed.settle();
        ed.execute_keymap_command("report", Count::UNTYPED, false);
        assert_eq!(status(&ed), calls, "at {:?}", ed.doc().text().to_string());
        assert_eq!(menu_labels(&ed), vec!["foobar"]);
    }
}

/// A source whose latest answer was `isIncomplete` is called again on every
/// keystroke: the LSP `isIncomplete` flow, with no hook for the plugin to
/// subscribe to.
#[test]
fn an_incomplete_source_is_reinvoked_on_each_keystroke() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(&mut ed, tmp.path(), &counting_source("#t"));
    ed.feed_key(key('f'));
    ed.settle();
    ed.feed_key(key('o'));
    ed.settle();
    ed.execute_keymap_command("report", Count::UNTYPED, false);
    assert_eq!(status(&ed), "3", "one trigger call plus one per keystroke");
}

/// A complete answer is final: typing re-ranks locally, never re-asks.
#[test]
fn a_complete_source_is_not_reinvoked_on_typing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(&mut ed, tmp.path(), &counting_source("#f"));
    ed.feed_key(key('f'));
    ed.settle();
    ed.execute_keymap_command("report", Count::UNTYPED, false);
    assert_eq!(status(&ed), "1");
    assert_eq!(
        menu_labels(&ed),
        vec!["foobar"],
        "re-ranked locally against \"f\""
    );
}

/// A source that raises instead of ever calling `completion-emit!` must not
/// be retried on every subsequent keystroke. Its call's own raise ends its
/// request, so it drops out of `sources_to_reinvoke` until a fresh explicit
/// trigger, instead of erroring again on every edit. A second, working
/// source registered alongside it stays open and unaffected: the raise
/// ends only the raising source's request.
#[test]
fn a_raising_source_is_not_retried_on_every_keystroke() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "ok"
             (lambda (id pane prefix) (completion-emit! id (list (hashmap (make-default-comparator) "label" "foo"))))
             #:target 'buffer)
           (register-completion-source! "boom"
             (lambda (id pane prefix) (error "boom"))
             #:target 'buffer)"#,
    );
    let error_count = |ed: &Editor| {
        ed.state
            .message_log
            .entries()
            .filter(|e| e.text.contains("boom"))
            .count()
    };
    assert_eq!(
        error_count(&ed),
        1,
        "sanity: the trigger's own batch failed once"
    );
    assert_eq!(
        menu_labels(&ed),
        vec!["foo"],
        "the working source's answer survives"
    );

    for ch in "def".chars() {
        ed.feed_key(key(ch));
        ed.settle();
    }
    assert_eq!(
        error_count(&ed),
        1,
        "a source that will never answer must not be retried on every \
         subsequent keystroke"
    );
}

// ── Answer parts ─────────────────────────────────────────────────────────────

/// A source answering with `parts`, a Scheme list expression, and `#:incomplete
/// incomplete`, counting its calls; `report` logs the count.
fn answering_source(parts: &str, incomplete: &str) -> String {
    format!(
        r#"(define calls 0)
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! calls (+ calls 1))
               (completion-emit! id {parts} #:incomplete {incomplete}))
             #:target 'buffer)
           (define-command! "report" "" (lambda () (log! 'info (number->string calls))))"#
    )
}

/// Typing `fo` with a source open, then reports how often it was called.
fn calls_after_typing(ed: &mut Editor) -> String {
    ed.feed_key(key('f'));
    ed.settle();
    ed.feed_key(key('o'));
    ed.settle();
    ed.execute_keymap_command("report", Count::UNTYPED, false);
    status(ed).to_string()
}

/// A bare `CompletionItem[]` response has no `isIncomplete` field of its
/// own, so an explicit `#:incomplete #t` still applies and the source is
/// reinvoked on the next keystroke.
#[test]
fn a_bare_array_part_honors_incomplete() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &answering_source(r#"(list (json-parse "[{\"label\": \"foobar\"}]"))"#, "#t"),
    );
    assert_eq!(
        calls_after_typing(&mut ed),
        "3",
        "one trigger call plus one per keystroke"
    );
}

/// A `CompletionList` marked incomplete makes the whole answer incomplete,
/// with no `#:incomplete` of its own.
#[test]
fn a_completion_list_part_is_incomplete_when_its_own_flag_is_set() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &answering_source(
            r#"(list (json-parse "{\"items\": [{\"label\": \"foobar\"}], \"isIncomplete\": true}")
                     (json-parse "{\"items\": [{\"label\": \"fooqux\"}], \"isIncomplete\": false}"))"#,
            "#f",
        ),
    );
    assert_eq!(calls_after_typing(&mut ed), "3");
}

/// An explicit `#:incomplete #t` applies even when every list says it is
/// complete: the answer is incomplete if anything says so.
#[test]
fn an_explicit_incomplete_applies_over_a_complete_list() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &answering_source(
            r#"(list (json-parse "{\"items\": [{\"label\": \"foobar\"}], \"isIncomplete\": false}"))"#,
            "#t",
        ),
    );
    assert_eq!(calls_after_typing(&mut ed), "3");
}

/// One answer can mix plain labels, item hashmaps, and whole responses: each
/// response's items join the others.
#[test]
fn completion_emit_decodes_a_mixed_items_list() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "test"
             (lambda (id pane prefix)
               (completion-emit! id
                 (list "plain"
                       (hashmap (make-default-comparator) "label" "hashed")
                       (json-parse "[{\"label\": \"arrayed\"}]")
                       (json-parse "{\"items\": [{\"label\": \"listed\"}]}"))))
             #:target 'buffer)"#,
    );
    let mut got = menu_labels(&ed);
    got.sort();
    assert_eq!(got, vec!["arrayed", "hashed", "listed", "plain"]);
}

/// A part that is neither an item nor a `textDocument/completion` response
/// (here, an object with no `items` or `label`) raises rather than
/// completing nothing.
#[test]
fn a_part_that_is_neither_an_item_nor_a_response_raises() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "test"
             (lambda (id pane prefix)
               (completion-emit! id (list (json-parse "{\"isIncomplete\": false}"))))
             #:target 'buffer)"#,
    );
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("completion-emit!")),
        "expected a raised completion-emit! error in the message log"
    );
}

/// A buffer source's token is the word before the cursor, so it cannot
/// name a span of its own.
#[test]
fn a_span_from_a_buffer_source_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "test"
             (lambda (id pane prefix)
               (completion-emit! id (list "plain") #:span (hashmap (make-default-comparator) 'start-char 0 'end-char 0)))
             #:target 'buffer)"#,
    );
    assert!(menu_labels(&ed).is_empty());
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("#:span")),
        "expected a raised #:span error in the message log"
    );
}

/// Each part replaces the one before it, and the session waits for the
/// last.
#[test]
fn a_buffer_source_may_answer_in_parts() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define saved #f)
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! saved id)
               (completion-emit! id (list "plain") #:more #t))
             #:target 'buffer)
           (define-command! "last" "" (lambda ()
             (completion-emit! saved (list "plain" "plainer"))))"#,
    );
    assert_eq!(menu_labels(&ed), vec!["plain"]);
    let pending = |ed: &Editor| {
        ed.state
            .input
            .buffer_completion()
            .is_some_and(|s| s.is_pending())
    };
    assert!(pending(&ed));
    ed.execute_keymap_command("last", Count::UNTYPED, false);
    assert_eq!(menu_labels(&ed), vec!["plain", "plainer"]);
    assert!(!pending(&ed));
}

/// A buffer source's insert texts are plain words, so it has no first-Tab
/// prefix of its own to name.
#[test]
fn a_prefix_from_a_buffer_source_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "test"
             (lambda (id pane prefix)
               (completion-emit! id (list "plain") #:prefix "pl"))
             #:target 'buffer)"#,
    );
    assert!(menu_labels(&ed).is_empty());
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("#:prefix")),
        "expected a raised #:prefix error in the message log"
    );
}

/// The old answer stays ranked (against the new token text) until the
/// re-invocation's own answer lands, so the menu never blinks empty.
#[test]
fn a_reinvoked_source_keeps_its_rows_until_the_new_answer_lands() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define calls 0)
           (register-completion-source! "test"
             (lambda (id pane prefix)
               (set! calls (+ calls 1))
               (when (= calls 1)
                 (completion-emit! id (list (hashmap (make-default-comparator) "label" "foo") (hashmap (make-default-comparator) "label" "bar")) #:incomplete #t)))
             #:target 'buffer)"#,
    );
    ed.feed_key(key('f'));
    ed.settle();
    let session = ed.state.input.buffer_completion().expect("still open");
    assert!(session.is_pending(), "the second call is in flight");
    assert_eq!(
        menu_labels(&ed),
        vec!["foo"],
        "the first answer, narrowed to \"f\""
    );
}

/// A pending source whose call saw the document *before* an edit is
/// superseded by a fresh call against the document after it.
#[test]
fn a_pending_source_is_reinvoked_after_an_edit_and_its_old_call_goes_stale() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define ids '())
           (register-completion-source! "test"
             (lambda (id pane prefix) (set! ids (cons (cons id prefix) ids)))
             #:target 'buffer)
           (define-command! "answer-old" "" (lambda ()
             (log! 'info (if (completion-emit! (car (cadr ids)) (list (hashmap (make-default-comparator) "label" "x"))) "applied" "dropped"))))
           (define-command! "prefixes" "" (lambda ()
             (log! 'info (string-join (map cdr (reverse ids)) ","))))"#,
    );
    ed.feed_key(key('f'));
    ed.settle();
    ed.execute_keymap_command("prefixes", Count::UNTYPED, false);
    assert_eq!(status(&ed), ",f", "the second call saw the typed \"f\"");
    ed.execute_keymap_command("answer-old", Count::UNTYPED, false);
    assert_eq!(status(&ed), "dropped");
}

// ── Several sources ───────────────────────────────────────────────────────

fn two_sources(a: &str, b: &str) -> String {
    format!(
        r#"(register-completion-source! "a"
             (lambda (id pane prefix) (completion-emit! id {a}))
             #:target 'buffer)
           (register-completion-source! "b"
             (lambda (id pane prefix) (completion-emit! id {b}))
             #:target 'buffer #:priority 10)"#
    )
}

/// Items from two sources rank together by one score: a contiguous-prefix
/// match from the second outranks a scattered match from the first
/// regardless of arrival order or sortText.
#[test]
fn two_sources_rank_together_by_score() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("rn-[ ]>\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &two_sources(
            r#"(list (hashmap (make-default-comparator) "label" "random" "sortText" "a"))"#,
            r#"(list (hashmap (make-default-comparator) "label" "rnorm" "sortText" "z"))"#,
        ),
    );
    assert_eq!(menu_labels(&ed), vec!["rnorm", "random"]);
}

/// Priority is a tiebreaker applied *before* sortText: on a score tie the
/// higher-priority source's item ranks first even when its label sorts
/// last.
#[test]
fn priority_breaks_a_score_tie_before_sort_text() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &two_sources(
            r#"(list (hashmap (make-default-comparator) "label" "aaa"))"#,
            r#"(list (hashmap (make-default-comparator) "label" "zzz"))"#,
        ),
    );
    assert_eq!(menu_labels(&ed), vec!["zzz", "aaa"]);
}

#[test]
fn top_carries_the_contributing_source_name() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &format!(
            "{}\n{}",
            completion_source("test-source", &completion_labels(&["x"]), ""),
            r#"(define-command! "src" "" (lambda ()
                 (log! 'info (hashmap-ref (car (completion-top 1)) 'source))))"#
        ),
    );
    ed.execute_keymap_command("src", Count::UNTYPED, false);
    assert_eq!(status(&ed), "test-source");
}

/// An item's kind reads as its LSP number and its detail as a string, each
/// `#f` on an item that has none.
#[test]
fn top_carries_the_kind_number_and_the_detail_or_false() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &format!(
            "{}\n{}",
            completion_source(
                "test-source",
                r#"(list (hashmap (make-default-comparator) "label" "alpha" "kind" 3 "detail" "fn alpha()")
                         (hashmap (make-default-comparator) "label" "beta"))"#,
                ""
            ),
            r#"(define-command! "top" "" (lambda ()
                 (log! 'info (text-of (map (lambda (item)
                                             (list (hashmap-ref item 'label)
                                                   (hashmap-ref item 'kind)
                                                   (hashmap-ref item 'detail)))
                                           (completion-top 2))))))"#
        ),
    );
    ed.execute_keymap_command("top", Count::UNTYPED, false);
    assert_eq!(status(&ed), r#"(("alpha" 3 "fn alpha()") ("beta" #f #f))"#);
}

/// A trigger char invokes the `Buffer` source registered under its name
/// (via `set-completion-triggers!`) into the open session. The other
/// source's token does not include the typed char, so its answer is dropped;
/// backspacing the char away crosses the trigger source's new token and
/// leaves the session with nothing.
#[test]
fn a_trigger_char_reinvokes_only_its_own_source_into_the_open_session() {
    let tmp = tempfile::tempdir().unwrap();
    // A space, not a word char, right before the cursor, so both sources'
    // `'word` token starts empty, so neither has a filter yet.
    let mut ed = editor_from("-[ ]>bcdef\n");
    let lang = ed.state.config.languages.intern("rust");
    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).language = Some(lang);
    insert_with_script(
        &mut ed,
        tmp.path(),
        r#"(define dot-calls 0)
           (register-completion-source! "dot"
             (lambda (id pane prefix)
               (set! dot-calls (+ dot-calls 1))
               (completion-emit! id (list (hashmap (make-default-comparator) "label" (string-append "dot" (number->string dot-calls))))))
             #:target 'buffer)
           (register-completion-source! "other"
             (lambda (id pane prefix) (completion-emit! id (list (hashmap (make-default-comparator) "label" "other"))))
             #:target 'buffer)
           ;; Same eval as the "dot" registration above: `register-
           ;; completion-source!` only queues an `Effect`, applied after
           ;; this whole eval returns, and `set-completion-triggers!`
           ;; is queued too (`Effect::SetTriggers`), so the
           ;; two apply in emission order rather than racing each other.
           (set-completion-triggers! "rust" "dot" (list #\.))"#,
    );
    assert_eq!(menu_labels(&ed), vec!["dot1", "other"]);

    ed.feed_key(key('.'));
    ed.settle();
    assert_eq!(
        menu_labels(&ed),
        vec!["dot2"],
        "the dot source answered afresh at the new cursor; \"other\"'s token would \
         hold \".\", so its answer is dropped"
    );
    ed.feed_key(key_backspace());
    ed.settle();
    assert!(
        ed.state.input.buffer_completion().is_none(),
        "the dot source's token (the cursor after \".\") was crossed and dropped"
    );
}

/// A trigger char with no source registered under its name leaves an open
/// session alone (beyond the ordinary refilter) and opens none.
#[test]
fn a_trigger_char_nobody_registered_for_does_nothing() {
    let mut ed = editor_from("-[a]>bcdef\n");
    let lang = ed.state.config.languages.intern("rust");
    let bid = ed.focused_buffer_id();
    ed.state.buffers.get_mut(bid).language = Some(lang);
    ed.feed_key(key('i'));
    ed.feed_key(key('.'));
    ed.settle();
    assert!(ed.state.input.buffer_completion().is_none());
    assert_eq!(ed.doc().text().to_string(), ".abcdef\n");
}

/// Ctrl-Space with the menu already up re-invokes every source into the
/// same session. The layer it re-pushes is what keeps the completion key
/// handler's "a bound command dismisses the session" rule from eating it.
#[test]
fn ctrl_space_with_the_menu_up_reinvokes_and_keeps_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(&mut ed, tmp.path(), &counting_source("#f"));
    ed.feed_key(key_tab());
    trigger_completion(&mut ed);
    assert_eq!(menu_labels(&ed), vec!["foobar"]);
    ed.execute_keymap_command("report", Count::UNTYPED, false);
    assert_eq!(status(&ed), "2");
    assert_eq!(selected_row(&ed), 0, "a fresh layer starts at row 0");
}

// ── Registration ──────────────────────────────────────────────────────────

#[test]
fn re_registering_a_name_replaces_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &format!(
            "{}\n{}",
            completion_source("test", &completion_labels(&["old"]), ""),
            completion_source("test", &completion_labels(&["new"]), ""),
        ),
    );
    assert_eq!(menu_labels(&ed), vec!["new"]);
}

/// A Scheme `'buffer` source registered under `"path"` (the same name the
/// native `Minibuf` source `:e` completion uses) lands as a second,
/// independent source rather than a collision: `Buffer` and `Minibuf`
/// sources live in separate namespaces, so registering one never touches
/// the other, and `:e`'s own path completion is unaffected.
#[test]
fn the_same_name_in_both_namespaces_is_two_independent_sources() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hello.txt"), b"").unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        dir.path(),
        r#"(register-completion-source! "path"
             (lambda (id pane prefix) (completion-emit! id '()))
             #:target 'buffer)"#,
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a second namespace's registration under a taken name is not an error: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
    assert!(
        ed.state
            .config
            .completion_sources
            .buffer_id_of("path")
            .is_some(),
        "the buffer-namespace registration landed"
    );
    ed.handle_key(key(':'));
    type_chars(&mut ed, &format!("e {}/hel", dir.path().display()));
    ed.handle_key(key_tab());
    assert_eq!(
        minibuf_input(&ed),
        format!("e {}/hello.txt", dir.path().display()),
        "the native minibuf path source still serves `:e`, untouched by the buffer one"
    );
}

/// A registration inside an init that then fails is never applied: the
/// `Effect` is dropped with everything else the failed eval queued.
#[test]
fn a_registration_in_a_failed_init_is_never_applied() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    let init_path = tmp.path().join("init.scm");
    std::fs::write(
        &init_path,
        format!(
            "{}\n(error \"boom\")",
            completion_source("test", &completion_labels(&["x"]), "")
        ),
    )
    .unwrap();
    let mut host = bare_host(&Dirs::none());
    let err = {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect_err("the init must fail");
    ed.apply_script_effects(err.effects);
    ed.scripting = Some(host);
    assert!(
        ed.state
            .config
            .completion_sources
            .buffer_id_of("test")
            .is_none(),
        "the failed init's registration must not have been applied"
    );
}

#[test]
fn reload_config_forgets_a_script_source() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    run(
        &mut ed,
        tmp.path(),
        &completion_source("test", &completion_labels(&["x"]), ""),
    );
    assert!(
        ed.state
            .config
            .completion_sources
            .buffer_id_of("test")
            .is_some()
    );
    ed.reset_config_state();
    assert!(
        ed.state
            .config
            .completion_sources
            .buffer_id_of("test")
            .is_none(),
        "the registry is rebuilt from the natives on reload"
    );
    assert!(
        ed.state
            .config
            .completion_sources
            .minibuf_id_of("path")
            .is_some(),
        "…and the natives are still there"
    );
}

// ── Sessions that outlive their buffer ────────────────────────────────────

/// The `:` line's own Tab completion must not be affected by any of this:
/// a `Minibuf` session, never a `Buffer` one, opens for `:e <Tab>`.
#[test]
fn minibuffer_tab_completion_opens_a_minibuf_session() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("hello.rs"), "").unwrap();
    std::fs::write(tmp.path().join("world.rs"), "").unwrap();
    let mut ed = editor_from("-[x]>\n");
    ed.handle_key(key(':'));
    type_chars(&mut ed, &format!("e {}/", tmp.path().display()));
    ed.handle_key(key_tab());
    assert!(
        ed.state.input.minibuf_completion().is_some(),
        "2+ path candidates must open a popup"
    );
    assert!(ed.state.input.buffer_completion().is_none());
}

#[test]
fn a_buffer_switch_dismisses_the_session_at_settle() {
    let mut ed = open_headless(None);
    ed.feed_key(key('i'));
    type_chars(&mut ed, "hello");
    open_completion_session(&mut ed, &["candidate"]);
    assert!(ed.state.input.buffer_completion().is_some(), "sanity: open");

    let other = ed.open_scratch(BufferText::from("other\n"));
    ed.enter_buffer(FocusedPane::current(&ed.view), other);
    ed.settle();
    assert!(
        ed.state.input.buffer_completion().is_none(),
        "settling must dismiss the session once its pane shows a different buffer"
    );
}

// ── A script typed command's declared completer ─────────────────────────────

/// `define-typed-command! … #:complete "path"`: a Scheme `:` command gets
/// the same argument completion a built-in declares.
#[test]
fn a_script_typed_command_can_declare_a_native_completer() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hello.txt"), b"").unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "look" "" (lambda (pane arg) (log! 'info arg)) #:complete "path")"#,
    );
    ed.handle_key(key(':'));
    type_chars(&mut ed, &format!("look {}/hel", dir.path().display()));
    ed.handle_key(key_tab());
    assert_eq!(
        minibuf_input(&ed),
        format!("look {}/hello.txt", dir.path().display())
    );
}

/// A `'minibuf` script source, named by a script typed command: the whole
/// `:` completion path with no native code involved.
#[test]
fn a_script_minibuf_source_completes_a_typed_commands_argument() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(register-completion-source! "names"
             (lambda (id input cursor)
               (completion-emit! id (list (hashmap (make-default-comparator) "label" "alice") (hashmap (make-default-comparator) "label" "bob"))))
             #:target 'minibuf #:match 'string)
           (define-typed-command! "greet" "" (lambda (pane arg) (log! 'info arg)) #:complete "names")"#,
    );
    ed.handle_key(key(':'));
    type_chars(&mut ed, "greet al");
    ed.handle_key(key_tab());
    ed.settle();
    assert_eq!(
        minibuf_input(&ed),
        "greet alice",
        "the sole prefix match lands silently once the async source answers"
    );
    assert!(ed.state.input.buffer_completion().is_none());
}

/// A completer naming a `'buffer` source can't serve the `:` line: the
/// name simply doesn't exist in the `Minibuf` namespace `#:complete` looks
/// in, so this is indistinguishable from any other stale/unregistered
/// name: Tab does nothing beyond the same Trace line, never a panic or a
/// wrong-target session.
#[test]
fn a_buffer_source_named_as_a_completer_is_ignored_with_a_trace() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[h]>ello\n");
    run(
        &mut ed,
        tmp.path(),
        &format!(
            "{}\n{}",
            completion_source("words", &completion_labels(&["x"]), ""),
            r#"(define-typed-command! "greet" "" (lambda (pane arg) (log! 'info arg)) #:complete "words")"#
        ),
    );
    ed.handle_key(key(':'));
    type_chars(&mut ed, "greet a");
    ed.handle_key(key_tab());
    assert!(ed.state.input.buffer_completion().is_none());
    assert_eq!(minibuf_input(&ed), "greet a");
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Trace && e.text.contains("no completion source named")),
        "got: {:?}",
        ed.state.message_log.entries().collect::<Vec<_>>()
    );
}

// ── #:cancel ─────────────────────────────────────────────────────────────────

/// A `'buffer` source that never answers, whose `#:cancel` logs whether it
/// was handed the id of the source's first call.
const NEVER_ANSWERS: &str = r#"(define first-id #f)
   (register-completion-source! "never"
     (lambda (id pane prefix) (unless first-id (set! first-id id)))
     #:target 'buffer
     #:cancel (lambda (id)
                (log! 'info (if (equal? id first-id) "cancelled-first" "cancelled-other"))))"#;

#[test]
fn editing_past_a_call_in_flight_cancels_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(&mut ed, tmp.path(), NEVER_ANSWERS);
    assert_eq!(status(&ed), "");
    ed.feed_key(key('x'));
    ed.settle();
    assert_eq!(status(&ed), "cancelled-first");
}

#[test]
fn escape_cancels_a_call_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(&mut ed, tmp.path(), NEVER_ANSWERS);
    ed.feed_key(key_esc());
    ed.settle();
    assert_eq!(status(&ed), "cancelled-first");
}

#[test]
fn accepting_cancels_the_calls_still_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[\n]>");
    insert_with_script(
        &mut ed,
        tmp.path(),
        &format!(
            "{NEVER_ANSWERS}\n{}",
            completion_source(
                "words",
                r#"(list (hashmap (make-default-comparator) "label" "foo"))"#,
                ""
            )
        ),
    );
    assert_eq!(menu_labels(&ed), ["foo"]);
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.doc().text().to_string(), "foo\n");
    assert_eq!(status(&ed), "cancelled-first");
}

#[test]
fn reloading_the_config_never_runs_a_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdef\n");
    insert_with_script(&mut ed, tmp.path(), NEVER_ANSWERS);
    ed.reset_config_state();
    ed.settle();
    assert_eq!(status(&ed), "");
}
