// `picker-source-spawn!` end-to-end through real script source with a real
// spawned child (`sh`), unix-only. See `picker_source_script.rs` (portable)
// for the token-gate/raise-path coverage that never actually spawns
// anything, and `unix/picker_source.rs` for the Rust-only drain coverage
// that skips Scheme entirely.

use std::time::{Duration, Instant};

use super::*;
use hume_engine::pipeline::RenderContext;

fn editor_with(source: &str) -> (Editor, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(&mut ed, tmp.path(), source);
    (ed, tmp)
}

#[test]
fn happy_path_streams_lines_and_accept_returns_the_raw_line() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (log! 'info (text-of x))))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "printf 'a\nb\nc\n'"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-it");

    drain_until_picker_total(&mut ed, 3);

    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 12);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    ed.feed_key(key_enter()); // top-ranked row (insertion order, empty query) is "a"
    ed.settle();

    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "a",
        "on-select must receive the raw streamed line as payload (display == payload)"
    );
    assert!(ed.state.input.picker().is_none());
}

#[test]
fn streamed_rows_go_through_render() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (log! 'info (text-of x))))
                                  #:render (lambda (rows budget query)
                                             (map (lambda (row) (string-append "<" (cdr row) ">")) rows))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "printf 'a\nb\n'"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-it");

    drain_until_picker_total(&mut ed, 2);
    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 12);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    assert_eq!(
        picker_view_rows(&ed),
        [Some("<a>".to_string()), Some("<b>".to_string())]
    );
}

#[test]
fn render_gets_a_nul_line_shown_with_a_colon_and_its_raw_payload() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))
                                  #:render (lambda (rows budget query)
                                             (map (lambda (row)
                                                    (string-append (car row) "|"
                                                                   (number->string (string-length (cdr row)))))
                                                  rows))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "printf 'a\\000b\\n'"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-it");

    drain_until_picker_total(&mut ed, 1);
    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 12);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    assert_eq!(picker_view_rows(&ed), [Some("a:b|3".to_string())]);
}

#[test]
fn nul_delimited_source_splits_on_nul() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "printf 'a\\0b'") #:nul #t)))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-it");

    drain_until_picker_total(&mut ed, 2);

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(picker.window(10).collect::<Vec<_>>(), vec!["a", "b"]);
}

#[test]
fn nonzero_exit_reports_a_status_message() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "echo boom >&2; exit 4"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    ed.state.status_msg.clear();
    call(&mut ed, "spawn-it");

    drain_until(&mut ed, |ed| ed.state.status_msg.text().is_some());

    let msg = ed.state.status_msg.text().unwrap().to_owned();
    assert!(msg.contains("boom"), "got: {msg}");
}

#[test]
fn ok_exit_codes_silences_the_allowlisted_code_but_not_others() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "spawn-no-matches" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "exit 1") #:ok-exit-codes '(0 1))))
        (define-command! "spawn-bad-regex" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "echo boom >&2; exit 2") #:ok-exit-codes '(0 1))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-no-matches");
    assert!(
        ed.state.input.picker().is_some_and(|p| p.has_source()),
        "spawn must have attached a source; otherwise the drain_until below \
         would pass vacuously on the very first poll"
    );
    drain_until(&mut ed, source_detached);
    assert!(
        ed.state.status_msg.text().is_none(),
        "an allowlisted exit code (rg's 'no matches') must not report"
    );

    call(&mut ed, "spawn-bad-regex");
    drain_until(&mut ed, |ed| ed.state.status_msg.text().is_some());
    let msg = ed.state.status_msg.text().unwrap().to_owned();
    assert!(
        msg.contains("boom"),
        "a non-allowlisted exit code must still report, got: {msg}"
    );
}

#[test]
fn picker_source_stop_kills_the_child_and_no_further_rows_land() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sh"
            (list "-c" "for i in 1 2 3 4 5 6 7 8 9 10; do echo $i; sleep 0.2; done"))))
        (define-command! "stop-it" "" (lambda ()
          (picker-source-stop! tok)))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-it");

    drain_until(&mut ed, |ed| {
        ed.state.input.picker().is_some_and(|p| p.total_len() >= 1)
    });

    let pid = ed
        .state
        .input
        .picker()
        .unwrap()
        .source_pid_for_test()
        .expect("source attached");

    call(&mut ed, "stop-it");
    let stopped_total = ed.state.input.picker().unwrap().total_len();

    // Give the (now-dead) child's would-be remaining output a real window to
    // land, then confirm nothing did.
    std::thread::sleep(Duration::from_millis(500));
    ed.settle();

    assert!(
        !ed.state.input.picker().unwrap().has_source(),
        "picker-source-stop! must detach the source"
    );
    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        stopped_total,
        "no further rows may land once the source is stopped"
    );

    assert!(
        !is_alive(pid),
        "picker-source-stop! must kill its source child"
    );
}

#[test]
fn respawn_reports_an_already_exited_outgoing_source() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "spawn-first" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "echo boom >&2; exit 2"))))
        (define-command! "spawn-second" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "exit 0"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    ed.state.status_msg.clear();
    call(&mut ed, "spawn-first");

    // Poll the child's own OS exit status directly, never `ed.settle()`
    // here, which would drain and report it through the ordinary disconnect
    // path this test races ahead of with a respawn.
    let deadline = Instant::now() + Duration::from_secs(2);
    while !ed
        .state
        .input
        .picker()
        .unwrap()
        .source_has_exited_for_test()
    {
        assert!(Instant::now() < deadline, "first child never exited");
        std::thread::sleep(Duration::from_millis(5));
    }

    call(&mut ed, "spawn-second");

    let msg = ed
        .state
        .status_msg
        .text()
        .map(str::to_owned)
        .expect("a re-spawn must report the outgoing source's exit if it had already exited");
    assert!(msg.contains("boom"), "got: {msg}");
}

#[test]
fn respawn_does_not_report_a_still_running_outgoing_source() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "spawn-first" "" (lambda ()
          (picker-source-spawn! tok "sleep" (list "30"))))
        (define-command! "spawn-second" "" (lambda ()
          (picker-source-spawn! tok "sh" (list "-c" "exit 0"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    ed.state.status_msg.clear();
    call(&mut ed, "spawn-first");

    call(&mut ed, "spawn-second"); // supersedes the still-running `sleep 30`

    assert!(
        ed.state.status_msg.text().is_none(),
        "a still-running source superseded mid-stream must not report a spurious exit"
    );
}

#[test]
fn picker_close_kills_the_source_child() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (log! 'info (text-of x))))))))
        (define-command! "spawn-it" "" (lambda ()
          (picker-source-spawn! tok "sleep" (list "30"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "spawn-it");

    let pid = ed
        .state
        .input
        .picker()
        .unwrap()
        .source_pid_for_test()
        .expect("source attached");

    ed.state.status_msg.clear();
    let started = Instant::now();
    ed.feed_key(key_esc());
    ed.settle();
    // `sleep 30` makes a broken kill observable two ways: the liveness
    // check below (a wait()-only Drop still reaps it, just 30s later) AND
    // (the check that actually catches that case fast) Esc itself must not
    // block for the child's remaining lifetime.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "closing the picker must not block on the source child's lifetime, took {:?}",
        started.elapsed()
    );

    assert!(ed.state.input.picker().is_none());
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "#f",
        "on-select must fire with #f exactly once on close"
    );

    assert!(
        !is_alive(pid),
        "closing the picker must kill its source child"
    );

    // Keep interacting past the terminal action.
    ed.feed_key(key('i'));
    ed.feed_key(key('Z'));
    ed.feed_key(key_esc());
    ed.settle();
    let bid = ed.focused_buffer_id();
    let text = ed.state.buffers.get(bid).text().to_string();
    assert!(
        text.contains('Z'),
        "keys after close must behave as plain input"
    );
}

#[test]
fn live_picker_seed_spawns_keystroke_respawns_and_backspace_to_empty_clears() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (log! 'info (text-of x))))
            #:query "a"
            #:debounce-ms 0
            #:source (picker-command-source
              (lambda (q)
                (and (not (equal? q ""))
                     (list "sh" "-c" (string-append "printf 'row-" q "\n'")))))))))
        "#,
    );
    type_cmd(&mut ed, ":go");

    drain_until_picker_total(&mut ed, 1);
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["row-a"],
        "the #:query seed must have spawned synchronously"
    );

    ed.feed_key(key('b'));
    // The stop half runs immediately, before the debounced respawn, the same
    // ordering the portable
    // `live_picker_keystroke_keeps_previous_rows_until_the_new_search_delivers`
    // test pins without a real spawn. The previous pattern's row stays on
    // screen, not cleared, until the new search's own first batch swaps it
    // in below.
    ed.settle();
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["row-a"],
        "the previous pattern's row must survive the keystroke, not clear immediately"
    );
    assert!(
        ed.state.input.picker().unwrap().is_pending(),
        "a live query change must mark the session pending even before the \
         debounced respawn fires"
    );

    drain_until(&mut ed, |ed| {
        ed.state
            .input
            .picker()
            .is_some_and(|p| p.window(10).collect::<Vec<_>>() == vec!["row-ab"])
    });

    ed.feed_key(key_backspace());
    ed.feed_key(key_backspace());
    // Two settles, as the portable debounce-ms-0 tests document: the first
    // drains the two queued wrapped-callback calls (stopping the source,
    // arming then re-arming the 0ms timer for the latest, now-empty,
    // query); the second lets that surviving timer fire, calling
    // #:source with "" here, which returns #f, which is what actually
    // clears the rows (see `picker-command-source`'s #f branch in
    // `hume-scripting`'s `editor.scm`).
    ed.settle();
    ed.settle();
    assert!(
        !ed.state.input.picker().unwrap().has_source(),
        "backspacing to empty must leave no source attached"
    );
    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        0,
        "backspacing to empty must clear rows and spawn nothing new"
    );
}

#[test]
fn live_picker_spawn_through_a_superseded_query_token_is_refused() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
            #:debounce-ms 100000
            #:source (lambda (token q) (if #f #f))))))
        (define-command! "spawn-old" "" (lambda ()
          (log! 'info (text-of (picker-source-spawn! tok "sh" (list "-c" "printf 'a\n'"))))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    ed.feed_key(key('a'));
    ed.settle();
    call(&mut ed, "spawn-old");

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert!(!ed.state.input.picker().unwrap().has_source());
}

#[test]
fn live_picker_requery_with_no_output_clears_the_previous_rows() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define-typed-command! "go" "" (lambda (pane)
          (picker-show-live! pane (test-picker-keys (lambda (x) (log! 'info (text-of x))))
            #:query "a"
            #:debounce-ms 0
            #:source (picker-command-source
              (lambda (q)
                (and (not (equal? q ""))
                     (if (equal? q "a")
                         (list "sh" "-c" "printf 'row-a\n'")
                         (list "sh" "-c" "exit 1"))))
              #:ok-exit-codes '(0 1)))))
        "#,
    );
    type_cmd(&mut ed, ":go");

    drain_until_picker_total(&mut ed, 1);
    assert_eq!(
        ed.state
            .input
            .picker()
            .unwrap()
            .window(10)
            .collect::<Vec<_>>(),
        vec!["row-a"],
        "the #:query seed must have spawned synchronously"
    );

    // "az" spawns `sh -c "exit 1"`: an allowlisted (`#:ok-exit-codes '(0 1)`)
    // but silent exit. It never delivers a batch to swap the old row out
    // (`PickerSession::push`'s `take_supersede` branch), so
    // `drain_picker_source`'s disconnect-with-nothing-delivered check is
    // what has to clear it instead; see `picker_source.rs`'s doc.
    ed.feed_key(key('z'));
    ed.settle();
    ed.settle();

    drain_until(&mut ed, |ed| {
        ed.state.input.picker().is_some_and(|p| p.total_len() == 0)
    });
    assert!(
        !ed.state.input.picker().unwrap().has_source(),
        "a requery source that delivers nothing must leave no source attached once it exits"
    );
    assert!(
        !ed.state.input.picker().unwrap().is_pending(),
        "the disconnect-clear must also end the pending window, not just empty the rows"
    );
}

// ── An item key typed ahead of a source's rows ───────────────────────────────

/// `:go` opening a picker over a source that prints `one` and `two` after a
/// pause, long enough for keys to be typed before any row is read.
fn picker_over_a_late_source() -> (Editor, tempfile::TempDir) {
    let (mut ed, tmp) = editor_with(
        r#"
        (define-typed-command! "go" "" (lambda (pane)
          (picker-source-spawn!
            (picker-show! pane '() (test-picker-keys (lambda (x) (log! 'info (text-of "picked" x)))))
            "sh" (list "-c" "sleep 0.2; printf 'one\ntwo\n'"))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    (ed, tmp)
}

#[test]
fn an_item_key_typed_ahead_of_a_source_gets_its_first_match() {
    let (mut ed, _tmp) = picker_over_a_late_source();

    ed.feed_key(key('t'));
    ed.feed_key(key_enter());
    ed.settle();
    assert!(
        ed.picker_key_waits(),
        "nothing matches yet and the source still runs"
    );

    drain_until(&mut ed, |ed| ed.state.input.picker().is_none());

    assert_eq!(ed.state.status_msg.text(), Some("picked two"));
}

#[test]
fn an_item_key_gets_no_item_once_a_source_ends_without_a_match() {
    let (mut ed, _tmp) = picker_over_a_late_source();

    ed.feed_key(key('z'));
    ed.feed_key(key_enter());
    ed.settle();
    assert!(ed.picker_key_waits());

    drain_until(&mut ed, |ed| ed.state.input.picker().is_none());

    assert_eq!(
        ed.state.status_msg.text(),
        Some("picked #f"),
        "no more rows are coming, so the binding runs with no item"
    );
}
