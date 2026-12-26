// The script surface for the fuzzy picker:
// (picker-show! pane items keymap #:prompt "…") / (picker-show-live! pane keymap #:source …) /
// (picker-push! token items) / (picker-replace! token items) /
// (picker-move! token count) / (picker-close! token).
// The Rust store/widget/key-handling underneath is covered by
// `tests/picker.rs`, which builds sessions directly. This file exercises
// the builtins themselves end to end through real script source, mirroring
// `lsp_drawer.rs`'s `run`/`arm_*` pattern.
//
// The picker is full-modal: once one is open, the `Picker` layer sits above
// every mode layer and handles every event itself, so a raw `:command`
// typed via `type_cmd` never reaches the minibuffer: it's swallowed as
// picker query input instead. Tests that need to invoke a
// *second* named command while a picker is already open (pushing into it,
// closing it, replacing it) go through `execute_keymap_command` instead,
// bypassing key routing entirely, the same tool `sync_dispatch.rs` uses to
// invoke a named command directly. This also matches the realistic trigger
// for those scenarios: a script-level call (async callback, a bound
// command), not a keystroke a full-modal picker would eat.

use hume_grid::Rect;

use super::*;
use hume_core::TruncateEnd;
use hume_engine::pipeline::RenderContext;

fn editor_with(source: &str) -> (Editor, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");
    run(&mut ed, tmp.path(), source);
    (ed, tmp)
}

// ── picker-show! opens a session and returns its token ─────────────────────────

#[test]
fn picker_bang_opens_session_and_returns_its_token() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (log! 'info (text-of (picker-show! pane (list (cons "one" "p1") (cons "two" "p2"))
               (test-picker-keys (lambda (x) (log! 'info (text-of x))))
               #:prompt "sel: ")))))"#,
    );
    type_cmd(&mut ed, ":go");

    let session = ed
        .state
        .input
        .picker()
        .expect("picker-show! must open a session");
    assert_eq!(session.total_len(), 2);
    assert_eq!(session.prompt(), "sel: ");

    let logged_token: u64 = ed
        .state
        .status_msg
        .text()
        .unwrap()
        .to_owned()
        .parse()
        .expect("picker-show! must return the token as an integer");
    assert_eq!(
        hume_core::HostToken::from_script(logged_token),
        session.token()
    );
}

// ── #:truncate ──────────────────────────────────────────────────────────

#[test]
fn picker_bang_truncate_defaults_to_head() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (if #f #f))))))"#,
    );
    type_cmd(&mut ed, ":go");

    let session = ed
        .state
        .input
        .picker()
        .expect("picker-show! must open a session");
    assert_eq!(session.truncate(), TruncateEnd::Head);
}

#[test]
fn picker_bang_truncate_tail_reaches_the_session() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (if #f #f))) #:truncate 'tail)))"#,
    );
    type_cmd(&mut ed, ":go");

    let session = ed
        .state
        .input
        .picker()
        .expect("picker-show! must open a session");
    assert_eq!(session.truncate(), TruncateEnd::Tail);
}

#[test]
fn picker_bang_truncate_rejects_an_unknown_symbol() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (if #f #f))) #:truncate 'middle)))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "an unrecognized #:truncate value must not open a picker"
    );
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("'head") && msg.contains("'tail"),
        "error should name both accepted values, got {msg:?}"
    );
}

#[test]
fn live_picker_bang_truncate_tail_reaches_the_session() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:source (picker-command-source (lambda (q) #f)) #:truncate 'tail)))"#,
    );
    type_cmd(&mut ed, ":go");

    let session = ed
        .state
        .input
        .picker()
        .expect("picker-show-live! must open a session");
    assert_eq!(session.truncate(), TruncateEnd::Tail);
}

// ── keymap ───────────────────────────────────────────────────────────────

#[test]
fn a_binding_gets_the_selected_item_and_the_token_and_leaves_the_picker_open() {
    let (mut ed, _tmp) = editor_with(
        r#"(define tok #f)
           (define-typed-command! "go" "" (lambda (pane)
             (set! tok (picker-show! pane (list (cons "one" "p1"))
               (hashmap (make-default-comparator) "ctrl-t" (lambda (item token)
                 (log! 'info (text-of (equal? token tok) item))))))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_ctrl('t'));
    ed.settle();

    assert!(
        ed.state.input.picker().is_some(),
        "a binding that does not call picker-close! leaves the picker open"
    );
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#t p1");
}

#[test]
fn a_binding_closes_the_picker_with_picker_close() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1"))
               (hashmap (make-default-comparator) "ctrl-t" (lambda (item token)
                 (picker-close! token)
                 (log! 'info (text-of item)))))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_ctrl('t'));
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "p1");
}

#[test]
fn picker_move_moves_the_selection_by_rows_through_a_binding() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "a" 1) (cons "b" 2) (cons "c" 3))
               (hashmap (make-default-comparator) "j" (lambda (item token) (picker-move! token 2))
                     "k" (lambda (item token) (picker-move! token -1 #:by 'row))))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key('j'));
    ed.settle();
    assert_eq!(ed.state.input.picker().unwrap().selected(), 2);
    ed.feed_key(key('k'));
    ed.settle();
    assert_eq!(ed.state.input.picker().unwrap().selected(), 1);
    assert_eq!(
        ed.state.input.picker().unwrap().query(),
        "",
        "a bound character does not type"
    );
}

#[test]
fn picker_move_rejects_an_unknown_step() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "a" 1))
               (hashmap (make-default-comparator) "j" (lambda (item token) (picker-move! token 1 #:by 'line))))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key('j'));
    ed.settle();

    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("'row") && msg.contains("'page") && msg.contains("'half-page"),
        "error should name every accepted step, got {msg:?}"
    );
}

#[test]
fn keymap_accepts_the_short_modifier_form() {
    // "c-v" (short) must parse to the same KeyEvent as "ctrl-v" (the form
    // every combinator and doc in this codebase writes), pinned here since
    // nothing in-tree exercises the short form otherwise.
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1"))
               (hashmap (make-default-comparator) "c-v" (lambda (item token) (log! 'info (text-of item)))))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_ctrl('v'));
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "p1");
}

/// Opens `:go`, whose picker takes `keymap`, and returns the error it raised.
fn keymap_error(keymap: &str) -> String {
    let (mut ed, _tmp) = editor_with(&format!(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) {keymap})))"#
    ));
    type_cmd(&mut ed, ":go");
    assert!(
        ed.state.input.picker().is_none(),
        "a bad keymap must not open a picker"
    );
    ed.state.status_msg.text().unwrap_or_default().to_owned()
}

#[test]
fn keymap_must_be_a_hashmap() {
    let msg = keymap_error(r#"(list (cons "ctrl-t" (lambda (item token) 1)))"#);
    assert!(
        msg.contains("keymap"),
        "error names the keymap, got {msg:?}"
    );
}

#[test]
fn keymap_rejects_a_non_callable_binding() {
    let msg = keymap_error(r#"(hashmap (make-default-comparator) "ctrl-t" "not-a-proc")"#);
    assert!(
        msg.contains("keymap"),
        "error names the keymap, got {msg:?}"
    );
}

#[test]
fn keymap_rejects_a_multi_key_spec() {
    let msg = keymap_error(r#"(hashmap (make-default-comparator) "z f" (lambda (item token) 1))"#);
    assert!(
        msg.contains("exactly one key"),
        "error should explain the one-chord requirement, got {msg:?}"
    );
}

#[test]
fn keymap_rejects_two_specs_naming_the_same_key() {
    let msg = keymap_error(
        r#"(hashmap (make-default-comparator) "ctrl-n" (lambda (item token) 1) "c-n" (lambda (item token) 2))"#,
    );
    assert!(
        msg.contains("\"ctrl-n\"") && msg.contains("\"c-n\""),
        "error names both specs, got {msg:?}"
    );
}

#[test]
fn picker_bang_without_a_keymap_raises() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(ed.state.input.picker().is_none());
    assert!(
        ed.state.status_msg.text().is_some(),
        "the missing argument is reported"
    );
}

#[test]
fn an_empty_keymap_leaves_only_typing() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (hashmap (make-default-comparator)))))"#,
    );
    type_cmd(&mut ed, ":go");

    for k in [key_enter(), key_esc(), key_ctrl('t'), key('o')] {
        ed.feed_key(k);
    }
    ed.settle();

    let session = ed.state.input.picker().expect("no key closes it");
    assert_eq!(session.query(), "o");
    assert!(ed.state.status_msg.text().is_none());
}

// ── #:on-close ───────────────────────────────────────────────────────────

#[test]
fn on_close_fires_once_after_the_closing_binding() {
    let (mut ed, _tmp) = editor_with(
        r#"(define seen '())
           (define (note! x) (set! seen (cons x seen)) (log! 'info (text-of (reverse seen))))
           (define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1"))
               (hashmap (make-default-comparator) "enter" (lambda (item token) (picker-close! token) (picker-close! token) (note! item)))
               #:on-close (lambda () (note! 'closed)))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.state.input.picker().is_none());
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        r#"("p1" closed)"#
    );
}

#[test]
fn on_close_must_take_no_arguments() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (hashmap (make-default-comparator)) #:on-close (lambda (x) x))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(ed.state.input.picker().is_none());
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("#:on-close"),
        "error names #:on-close, got {msg:?}"
    );
}

// ── End-to-end: open, type a query, accept, keep interacting ─────────────

#[test]
fn end_to_end_accept_fires_payload_then_normal_editing_resumes() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1") (cons "two" "p2"))
               (test-picker-keys (lambda (x) (log! 'info (text-of x)))))))"#,
    );
    type_cmd(&mut ed, ":go");

    let mut ctx = RenderContext::new();
    ed.resize_terminal(40, 12);
    ed.settle();
    ed.prepare_frame(&mut ctx);

    ed.feed_key(key('t'));
    ed.feed_key(key('w'));
    ed.feed_key(key_enter());
    ed.settle();

    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "p2");
    assert!(ed.state.input.picker().is_none());

    // Don't stop at the terminal action: keep interacting
    // and confirm ordinary editing resumes with no further callback fire.
    ed.state.status_msg.clear();
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());
    ed.settle();

    assert!(
        ed.state.status_msg.text().is_none(),
        "no further callback should fire after the picker already closed"
    );
    let bid = ed.focused_buffer_id();
    let text = ed.state.buffers.get(bid).text().to_string();
    assert!(
        text.contains('X'),
        "typing after accept must edit the buffer, got {text:?}"
    );
}

// ── picker-push!: applies on a matching token, #f otherwise ────────────────

#[test]
fn picker_push_bang_applies_matching_token_and_rejects_stale_or_no_picker() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (log! 'info (text-of x))))))))
        (define-command! "push-real" "" (lambda ()
          (log! 'info (text-of (picker-push! tok (list (cons "two" "p2")))))))
        (define-command! "push-stale" "" (lambda ()
          (log! 'info (text-of (picker-push! (+ tok 1) (list (cons "three" "p3")))))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.state.input.picker().unwrap().total_len(), 1);

    call(&mut ed, "push-real");
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#t");
    assert_eq!(ed.state.input.picker().unwrap().total_len(), 2);

    call(&mut ed, "push-stale");
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        2,
        "a stale-token push must not apply"
    );

    ed.feed_key(key_esc());
    ed.settle();
    assert!(ed.state.input.picker().is_none());

    call(&mut ed, "push-real");
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "#f",
        "pushing after the picker closed must be a silent #f, not an error"
    );
    assert!(ed.state.input.picker().is_none());
}

// ── picker-show! over an already-open picker fires the old #:on-close once ───────

#[test]
fn opening_a_second_picker_fires_the_first_on_close_exactly_once() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go-a" "" (lambda (pane)
             (picker-show! pane (list (cons "a-item" "pa")) (test-picker-keys (lambda (x) (log! 'info (text-of "A:" x))))
               #:on-close (lambda () (log! 'info "A closed")))))
           (define-command! "go-b" "" (lambda (pane)
             (picker-show! pane (list (cons "b-item" "pb")) (test-picker-keys (lambda (x) (log! 'info (text-of "B:" x)))))))"#,
    );
    type_cmd(&mut ed, ":go-a");
    call(&mut ed, "go-b");

    assert_eq!(
        pending_calls(&ed).len(),
        1,
        "replacing the open picker must queue exactly one callback (the old one's #:on-close)"
    );
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "A closed");

    ed.state.status_msg.clear();
    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "B: pb");
    assert!(ed.state.input.picker().is_none());
}

// ── picker-close!: fires #:on-close once, idempotent, keeps working after ──

#[test]
fn picker_close_bang_fires_on_close_once_and_is_idempotent() {
    let (mut ed, _tmp) = editor_with(
        r#"(define tok #f)
           (define-typed-command! "go" "" (lambda (pane)
             (set! tok (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (log! 'info (text-of x))))
               #:on-close (lambda () (log! 'info "closed"))))))
           (define-command! "close-it" "" (lambda () (picker-close! tok)))"#,
    );
    type_cmd(&mut ed, ":go");
    assert!(ed.state.input.picker().is_some());

    call(&mut ed, "close-it");
    assert!(ed.state.input.picker().is_none());
    assert_eq!(pending_calls(&ed).len(), 1);

    call(&mut ed, "close-it");
    assert_eq!(
        pending_calls(&ed).len(),
        1,
        "closing an already-closed picker must not queue a second callback"
    );

    ed.settle();
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "closed");

    // Keep interacting past the terminal action.
    ed.state.status_msg.clear();
    ed.feed_key(key('i'));
    ed.feed_key(key('Z'));
    ed.feed_key(key_esc());
    ed.settle();

    assert!(
        ed.state.status_msg.text().is_none(),
        "no further callback must fire"
    );
    let bid = ed.focused_buffer_id();
    let text = ed.state.buffers.get(bid).text().to_string();
    assert!(
        text.contains('Z'),
        "keys after close must behave as plain input"
    );
}

// ── picker-close!: scoped close ignores a picker it didn't open ────

#[test]
fn picker_close_bang_with_a_stale_token_leaves_a_later_picker_open() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok-a #f)
        (define-typed-command! "go-a" "" (lambda (pane)
          (set! tok-a (picker-show! pane (list (cons "a-item" "pa")) (test-picker-keys (lambda (x) (log! 'info (text-of "A:" x))))))))
        (define-command! "go-b" "" (lambda (pane)
          (picker-show! pane (list (cons "b-item" "pb")) (test-picker-keys (lambda (x) (log! 'info (text-of "B:" x)))))))
        (define-command! "close-a" "" (lambda () (picker-close! tok-a)))
        "#,
    );
    type_cmd(&mut ed, ":go-a");
    // Replaces A with B.
    call(&mut ed, "go-b");
    ed.settle();
    ed.state.status_msg.clear();

    // A's stale token must not touch B's picker, even though B is what's
    // open right now: the bug this token exists to prevent.
    call(&mut ed, "close-a");
    assert!(
        ed.state.input.picker().is_some(),
        "a stale #:token close must be a no-op, not close whatever picker is open"
    );
    assert!(
        ed.state.status_msg.text().is_none(),
        "no callback should fire for a stale-token close"
    );

    ed.feed_key(key_enter());
    ed.settle();
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "B: pb",
        "B's own Enter binding must still run normally"
    );
}

// ── items must be pairs ─────────────────────────────────────────────────────

#[test]
fn picker_bang_rejects_items_that_are_no_pairs_naming_the_arg() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (vector "a" "b")) (test-picker-keys (lambda (x) (if #f #f))))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "malformed items must not open a picker"
    );
    let errors = error_log(&ed);
    assert!(
        raised_by(
            &errors,
            "picker-show!",
            r#"items 0: expected (display . payload) #("a" "b")"#
        ),
        "error should name the offending argument, got {errors:?}"
    );
}

// ── #f payload is reserved for no item, not a legal item ───────────────────

#[test]
fn picker_bang_rejects_hash_f_payload() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "a" #f)) (test-picker-keys (lambda (x) (if #f #f))))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "a #f payload must not open a picker"
    );
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("reserved"),
        "error should explain #f is reserved for no item, got {msg:?}"
    );
}

// ── Regression: picker accept mid-frame switching to a shorter buffer ──────

#[test]
fn picker_accept_switching_to_shorter_buffer_mid_frame_does_not_panic() {
    let tmp = tempfile::tempdir().unwrap();
    // Buffer A: cursor (head) at char 499, far beyond buffer B's length.
    let mut ed = editor_from(&format!("{}-[x]>\n", "a".repeat(499)));

    let small = tmp.path().join("small.md");
    std::fs::write(&small, "hi\n").unwrap();
    let path = script_path(&small);

    // A picker handler that opens a file and switches to it.
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (picker-show! pane (list (cons "small" {path}))
                   (test-picker-keys (lambda (p) (when p (switch-to-buffer! pane (open-buffer! p))))))))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    assert!(ed.state.input.picker().is_some(), "sanity: picker open");

    let rect = Rect::new(0, 0, 40, 12);
    let _ = ed.render_to_buf(rect);

    // Accept: Enter queues its binding as a PendingWork::Call.
    ed.feed_key(key_enter());

    // The next prepare_frame drains the callback (switching the pane to the
    // 3-char buffer) then renders, with the engine selection mirror taken
    // from buffer B: A's head (499) lies past the end of B's 3-char rope.
    let _ = ed.render_to_buf(rect);

    let bid = ed.focused_buffer_id();
    assert_eq!(ed.state.buffers.get(bid).text().to_string(), "hi\n");

    let pid = ed.view.focused_pane();
    let pane = &ed.view.panes[pid];
    assert_eq!(pane.buffer_id(), bid);
    assert_eq!(
        pane.selections
            .as_ref()
            .expect("a written mirror")
            .primary()
            .cursor
            .offset(),
        co(0),
        "rendered mirror must reflect buffer B's fresh selection, not A's stale head"
    );
}

// ── Regression: mid-frame switch must scroll the new buffer, same frame ───

#[test]
fn picker_accept_switching_buffers_mid_frame_scrolls_new_buffer_into_view() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bc\n");

    // A buffer tall enough that "go to last line" lands well below a 12-row pane.
    let content: String = (0..100).map(|n| format!("line {n}\n")).collect();
    let tall = tmp.path().join("tall.md");
    std::fs::write(&tall, &content).unwrap();
    let path = script_path(&tall);

    // The Enter binding switches buffers, then jumps to the last line. Both must
    // land on the NEW buffer within the same prepare_frame the switch runs in.
    run(
        &mut ed,
        tmp.path(),
        &format!(
            r#"(define-typed-command! "go" "" (lambda (pane)
                 (picker-show! pane (list (cons "tall" {path}))
                   (test-picker-keys (lambda (p) (when p (let ((new-bid (open-buffer! p)))
                     (switch-to-buffer! pane new-bid)
                     (call! "goto-last-line" (focused-pane)))))))))"#
        ),
    );
    type_cmd(&mut ed, ":go");
    assert!(ed.state.input.picker().is_some(), "sanity: picker open");

    let rect = Rect::new(0, 0, 40, 12);
    let _ = ed.render_to_buf(rect);

    // Accept: Enter queues its binding as a PendingWork::Call.
    ed.feed_key(key_enter());

    // The next prepare_frame drains the callback (switch + goto-last-line on
    // the tall buffer) then must scroll *that* buffer into view before
    // rendering, not the pane's viewport from before the switch.
    let _ = ed.render_to_buf(rect);

    let pid = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();
    assert_eq!(
        ed.state.buffers.get(bid).text().to_string(),
        content,
        "sanity: switched to the tall buffer"
    );

    let cursor_char = ed
        .state
        .panes
        .entries
        .seeded(pid, bid)
        .view(ed.state.buffers.get(bid).text())
        .primary()
        .head()
        .offset();
    let rope = ed.state.buffers.get(bid).text().rope();
    let cursor_line = hume_rope::lines::char_to_ropey_line(rope, cursor_char).index();

    let height = usize::from(ed.pane_size(pid).height());
    let top = ed.pane_viewport(pid).top().line.index();
    let bottom = top + height;
    assert!(
        top > 0,
        "pane must have scrolled down for a last-line cursor in a 100-line buffer, got top_line=0"
    );
    assert!(
        cursor_line >= top && cursor_line < bottom,
        "cursor line {cursor_line} must be visible in viewport [{top}, {bottom}) after a mid-frame switch"
    );
}

// ── Direct host-impl call: the `lsp: None` construction arm ────────────────

#[test]
fn direct_host_impl_open_push_and_close_with_no_lsp_borrow() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::{PickerCommonOpts, PickerFeedMode, PickerOpts, UiWrites};

    let mut ed = editor_from("-[a]>bc\n");

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let token = host
        .picker_show(
            hume_scripting::host::FocusedHandle::for_test(pane),
            vec![(
                "one".to_string(),
                hume_scripting::Rooted::for_test(marker("p1")),
            )],
            Vec::new(),
            PickerOpts {
                common: PickerCommonOpts {
                    on_close: Some(hume_scripting::Callback::for_test(
                        hume_scripting::ScriptValue::Bool(false),
                    )),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap()
        .expect("no `.` is in progress");
    assert!(ed.state.input.picker().is_some());

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    assert!(!host.picker_feed(
        hume_core::HostToken::mint(),
        vec![(
            "x".to_string(),
            hume_scripting::Rooted::for_test(hume_scripting::ScriptValue::Bool(false))
        )],
        PickerFeedMode::Append
    ));
    assert_eq!(ed.state.input.picker().unwrap().total_len(), 1);

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.picker_close(token);
    assert!(ed.state.input.picker().is_none());
    assert_eq!(pending_calls(&ed).len(), 1);

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.picker_close(token);
    assert_eq!(
        pending_calls(&ed).len(),
        1,
        "closing with no picker open must be a no-op"
    );
}

#[test]
fn direct_host_impl_picker_close_with_a_stale_token_is_a_no_op() {
    use crate::editor::host_impl::EditorHostImpl;
    use hume_scripting::host::PickerOpts;

    let mut ed = editor_from("-[a]>bc\n");

    let pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    let token = host
        .picker_show(
            hume_scripting::host::FocusedHandle::for_test(pane),
            vec![(
                "one".to_string(),
                hume_scripting::Rooted::for_test(marker("p1")),
            )],
            Vec::new(),
            PickerOpts::default(),
        )
        .unwrap()
        .expect("no `.` is in progress");

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.picker_close(hume_core::HostToken::mint());
    assert!(
        ed.state.input.picker().is_some(),
        "a mismatched token must not close the open picker"
    );
    assert!(pending_calls(&ed).is_empty());

    let _pane = focused_pane(&ed);
    let mut host = EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.picker_close(token);
    assert!(
        ed.state.input.picker().is_none(),
        "the matching token must close it"
    );
}

// ── picker-show! does not wire up live-requery keywords ─────────────────────────

#[test]
fn picker_bang_refuses_an_on_query_change_keyword() {
    // `picker-show!` takes no `#:on-query-change`: live requery is `picker-show-live!`'s.
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (if #f #f)))
               #:on-query-change (lambda (q) (log! 'info "must never fire")))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert!(ed.state.input.picker().is_none());
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("unknown keyword argument") && msg.contains("#:on-query-change"),
        "{msg:?}"
    );
}

// ── picker-show-live!: #:query seed spawns synchronously ─────────────────────────

#[test]
fn live_picker_seed_spawn_is_synchronous_and_not_debounced() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:query "seed" #:debounce-ms 100000
               #:source (picker-command-source (lambda (q) (log! 'info (string-append "q=" q)) #f)))))"#,
    );
    ed.state.status_msg.clear();
    type_cmd(&mut ed, ":go");

    // No settle() at all: the seed spawn runs synchronously inside
    // picker-show-live! itself, before the command that called it even returns.
    assert_eq!(
        ed.state.status_msg.text().unwrap().to_owned(),
        "q=seed",
        "the #:query seed must run #:source synchronously, not wait out a \
         100000ms debounce window or a settle() drain"
    );
}

#[test]
fn live_picker_empty_seed_runs_no_source() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:source (picker-command-source (lambda (q) (log! 'info (string-append "q=" q)) #f)))))"#,
    );
    type_cmd(&mut ed, ":go");
    assert!(
        ed.state.status_msg.text().is_none(),
        "an empty (default) #:query must not run #:source on open"
    );
}

// ── picker-show-live!: keystrokes stop immediately, requery debounced ──

#[test]
fn live_picker_keystroke_keeps_previous_rows_until_the_new_search_delivers() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
            #:debounce-ms 100000
            #:source (picker-command-source (lambda (q) (log! 'info (string-append "q=" q)) #f))))))
        (define-command! "seed-row" "" (lambda ()
          (picker-push! tok (list (cons "one" "p1")))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "seed-row");
    assert_eq!(ed.state.input.picker().unwrap().total_len(), 1);

    ed.feed_key(key('a'));
    ed.settle();

    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        1,
        "the previous pattern's rows must stay on screen through the whole \
         100000ms debounce window, not clear immediately on the keystroke"
    );
    assert!(
        ed.state.input.picker().unwrap().is_pending(),
        "a live query change must mark the session pending even while the \
         stale rows are still the only ones on screen"
    );
    assert!(
        ed.state.status_msg.text().is_none(),
        "the debounced #:source itself must not have run yet"
    );
}

/// A live picker with `#:debounce-ms 0` and `source`, holding one row of an
/// earlier query, after a keystroke whose debounced requery has fired.
fn requeried_over_a_stale_row(source: &str) -> (Editor, tempfile::TempDir) {
    let (mut ed, tmp) = live_picker_over_a_stale_row(source);

    ed.feed_key(key('a'));
    // Two settles, same as every other debounce-ms-0 test here: the first
    // drains the query-change callback (stop, arm the 0ms timer), the
    // second lets that timer fire and run `#:source`.
    ed.settle();
    ed.settle();
    (ed, tmp)
}

#[test]
fn live_picker_debounced_requery_raise_clears_stale_rows_and_unsticks_pending() {
    // `#:source` raising after the debounce (a bad user source, or
    // `picker-source-spawn!` itself failing to spawn) must not stick the
    // session in the "requery in flight" state forever. The previous
    // pattern's now-orphaned rows must clear and `is_pending` must settle
    // back to false, the same outcome a successful requery with nothing to
    // show reaches.
    let (ed, _tmp) =
        requeried_over_a_stale_row(r#"(picker-command-source (lambda (q) (error "boom")))"#);

    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        0,
        "a raise on the debounced requery must still drop the previous \
         pattern's stale rows"
    );
    assert!(
        !ed.state.input.picker().unwrap().is_pending(),
        "a raise on the debounced requery must not leave the session \
         permanently marked as a requery in flight"
    );
}

#[test]
fn live_picker_debounced_requery_native_raise_clears_rows_and_reaches_the_user() {
    // The raise comes from a native (`picker-source-spawn!` on a missing
    // binary). The timer-dispatched requery has no outer handler, so
    // its own handler's re-raise reaches the user.
    let (ed, _tmp) = requeried_over_a_stale_row(
        r#"(picker-command-source (lambda (q) (list "definitely-not-a-real-binary-xyz")))"#,
    );

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(picker.total_len(), 0);
    assert!(!picker.is_pending());
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("cannot run 'definitely-not-a-real-binary-xyz'"),
        "the spawn failure must reach the user, got {msg:?}"
    );
}

#[test]
fn live_picker_rapid_keystrokes_collapse_to_one_trailing_source_call_with_the_latest_query() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:debounce-ms 0
               #:source (picker-command-source (lambda (q) (log! 'warning (string-append "fired:" q)) #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key('a'));
    ed.feed_key(key('b'));
    ed.feed_key(key('c'));
    // First settle() drains the three queued wrapped-callback calls, each
    // cancelling the last and re-arming the 0ms debounce timer, leaving one
    // freshly-armed timer that this same settle() pass, having already run
    // its own drain_async_sources before draining pending_work, doesn't yet
    // see as due. A second settle() catches it.
    ed.settle();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert_eq!(
        log.matches("fired:").count(),
        1,
        "three rapid keystrokes must collapse to one trailing fire, not one per keystroke: {log:?}"
    );
    assert!(
        log.contains("fired:abc"),
        "the one fire must carry the latest query, not an earlier keystroke's: {log:?}"
    );
}

#[test]
fn live_picker_backspace_to_empty_cancels_a_pending_nonempty_spawn() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:debounce-ms 0
               #:source (picker-command-source (lambda (q)
                 (unless (equal? q "") (log! 'warning (string-append "spawned:" q)))
                 #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key('a'));
    ed.feed_key(key_backspace());
    // Two settles, as above: the first drains the two queued wrapped-
    // callback calls (arming, then re-arming, the 0ms timer); the second
    // lets the surviving timer fire, so a timer backspace failed to cancel
    // would fire too.
    ed.settle();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(
        !log.contains("spawned:a"),
        "backspacing to empty before the window elapses must cancel the earlier \
         non-empty keystroke's pending fire, not let it spawn a stale search: {log:?}"
    );
    assert!(
        log.is_empty(),
        "the surviving empty-query fire must itself be a no-op: {log:?}"
    );
}

// ── picker-show-live!: never locally fuzzy-filters ────────────────────────────────

#[test]
fn live_picker_rows_keep_source_order_regardless_of_query() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
            #:query "zzz-does-not-fuzzy-match-anything"
            #:debounce-ms 100000
            #:source (picker-command-source (lambda (q) #f))))))
        (define-command! "seed-rows" "" (lambda ()
          (picker-push! tok (list (cons "b" "b") (cons "a" "a") (cons "c" "c")))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "seed-rows");

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(
        picker.window(10).collect::<Vec<_>>(),
        vec!["b", "a", "c"],
        "a live session must never locally fuzzy-filter, even against a query that \
         would fuzzy-match nothing"
    );
}

// ── picker-show-live!: token scopes picker-close! same as picker-show! ────────────────

#[test]
fn live_picker_token_scopes_picker_close() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (log! 'info (text-of x))))
            #:source (picker-command-source (lambda (q) #f))))))
        (define-command! "close-stale" "" (lambda ()
          (picker-close! (+ tok 1))))
        (define-command! "close-real" "" (lambda ()
          (picker-close! tok)))
        "#,
    );
    type_cmd(&mut ed, ":go");

    call(&mut ed, "close-stale");
    assert!(
        ed.state.input.picker().is_some(),
        "a stale-token close must leave the live picker open"
    );

    call(&mut ed, "close-real");
    assert!(ed.state.input.picker().is_none());
}

// ── picker-show-live! validation ───────────────────────────────────────────────

#[test]
fn live_picker_rejects_a_non_callable_source() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f))) #:source '())))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "a non-callable #:source must be rejected before opening a picker"
    );
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("#:source"),
        "error should name the offending argument, got {msg:?}"
    );
}

#[test]
fn live_picker_rejects_a_negative_debounce_ms() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:debounce-ms -1 #:source (picker-command-source (lambda (q) #f)))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "a negative #:debounce-ms must be rejected"
    );
}

#[test]
fn live_picker_source_fills_the_picker_from_the_query() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:query "ab"
               #:source (lambda (token q)
                          (picker-replace! token
                            (map (lambda (c) (cons c c)) (list q (string-append q q))))))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        2,
        "the seed query must run the source, which replaces the rows"
    );
}

#[test]
fn command_source_rejects_a_non_callable_argv_for() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:source (picker-command-source '()))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "a non-callable argv-for must be rejected before opening a picker"
    );
    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("argv-for"),
        "error should name the offending argument, got {msg:?}"
    );
}

#[test]
fn live_picker_requires_source() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f))))))"#,
    );
    type_cmd(&mut ed, ":go");

    assert!(
        ed.state.input.picker().is_none(),
        "picker-show-live! without #:source must error before opening a picker"
    );
}

#[test]
fn command_source_rejects_an_argv_for_return_that_is_not_an_argv_list() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:query "seed"
               #:source (picker-command-source (lambda (q) 42)))))"#,
    );
    type_cmd(&mut ed, ":go");

    let msg = ed.state.status_msg.text().unwrap_or_default().to_owned();
    assert!(
        msg.contains("picker-command-source"),
        "an argv-for return that isn't #f or an argv list must raise naming picker-command-source, got {msg:?}"
    );
    // The raise happens after `%picker-show-live!` has already installed the
    // session. `picker-show-live!` never returns a token to bind, but the
    // picker itself is left open (Esc still closes it), not torn down.
    assert!(
        ed.state.input.picker().is_some(),
        "a seed-spawn raise must leave the already-opened picker in place"
    );
}

#[test]
fn live_picker_feeds_through_a_superseded_query_token_are_refused() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
            #:debounce-ms 100000
            #:source (lambda (token q) (if #f #f))))))
        (define-command! "seed-row" "" (lambda ()
          (picker-push! tok (list (cons "one" "p1")))))
        (define-command! "push-old" "" (lambda ()
          (log! 'info (text-of (picker-push! tok (list (cons "two" "p2")))))))
        (define-command! "replace-old" "" (lambda ()
          (log! 'info (text-of (picker-replace! tok '())))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    call(&mut ed, "seed-row");
    ed.feed_key(key('a'));
    ed.settle();

    for command in ["push-old", "replace-old"] {
        call(&mut ed, command);
        assert_eq!(
            ed.state.status_msg.text().unwrap().to_owned(),
            "#f",
            "{command}"
        );
        let picker = ed.state.input.picker().unwrap();
        assert_eq!(
            picker.total_len(),
            1,
            "{command}: a feed for a superseded query must not touch the rows"
        );
        assert!(
            picker.is_pending(),
            "{command}: a refused feed must not settle the session: the current query's answer has not arrived"
        );
    }
}

#[test]
fn live_picker_source_feeds_the_query_it_was_called_for() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
               #:debounce-ms 0
               #:source (lambda (token q) (picker-replace! token (list (cons q q)))))))"#,
    );
    type_cmd(&mut ed, ":go");
    ed.feed_key(key('a'));
    ed.settle();
    ed.settle();

    let picker = ed.state.input.picker().unwrap();
    assert_eq!(picker.window(10).collect::<Vec<_>>(), vec!["a"]);
    assert!(!picker.is_pending());
}

#[test]
fn live_picker_close_through_the_opening_token_works_after_typing() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
            #:debounce-ms 100000
            #:source (lambda (token q) (if #f #f))))))
        (define-command! "close-it" "" (lambda () (picker-close! tok)))
        "#,
    );
    type_cmd(&mut ed, ":go");
    ed.feed_key(key('a'));
    ed.settle();
    call(&mut ed, "close-it");

    assert!(ed.state.input.picker().is_none());
}

#[test]
fn live_picker_close_and_stop_through_a_superseded_query_token_are_refused() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok-a #f)
        (define tok-b #f)
        (define-typed-command! "go" "" (lambda (pane)
          (picker-show-live! pane (test-picker-keys (lambda (x) (if #f #f)))
            #:debounce-ms 0
            #:source (lambda (token q)
                       (if (equal? q "a") (set! tok-a token) (set! tok-b token))))))
        (define-command! "stop-a" "" (lambda () (picker-source-stop! tok-a)))
        (define-command! "close-a" "" (lambda () (picker-close! tok-a)))
        (define-command! "close-b" "" (lambda () (picker-close! tok-b)))
        "#,
    );
    type_cmd(&mut ed, ":go");
    ed.feed_key(key('a'));
    ed.settle();
    ed.settle();
    ed.feed_key(key('b'));
    ed.settle();
    ed.settle();

    call(&mut ed, "stop-a");
    call(&mut ed, "close-a");
    assert!(
        ed.state.input.picker().is_some(),
        "an earlier query's token must not close the picker"
    );

    call(&mut ed, "close-b");
    assert!(ed.state.input.picker().is_none());
}

#[test]
fn picker_replace_bang_swaps_items_instead_of_appending() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (x) (log! 'info (text-of x))))))))
        (define-command! "replace-real" "" (lambda ()
          (log! 'info (text-of (picker-replace! tok (list (cons "two" "p2")))))))
        (define-command! "replace-stale" "" (lambda ()
          (log! 'info (text-of (picker-replace! (+ tok 1) (list (cons "three" "p3")))))))
        "#,
    );
    type_cmd(&mut ed, ":go");
    assert_eq!(ed.state.input.picker().unwrap().total_len(), 1);

    call(&mut ed, "replace-real");
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#t");
    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        1,
        "replace must swap the item list, not append to it"
    );

    call(&mut ed, "replace-stale");
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert_eq!(
        ed.state.input.picker().unwrap().total_len(),
        1,
        "a stale-token replace must not apply"
    );
}

#[test]
fn picker_source_stop_bang_matches_the_real_token_and_rejects_a_stale_one() {
    // No source needs to be attached: the token guard is the whole contract
    // under test, and `picker-source-stop!` returns whether `token` matched
    // the open session regardless of whether a source was actually
    // attached (see `UiHost::picker_source_stop`'s doc).
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '() (test-picker-keys (lambda (x) (if #f #f)))))))
        (define-command! "stop-stale" "" (lambda ()
          (log! 'info (text-of (picker-source-stop! (+ tok 1))))))
        (define-command! "stop-real" "" (lambda ()
          (log! 'info (text-of (picker-source-stop! tok)))))
        "#,
    );
    type_cmd(&mut ed, ":go");

    call(&mut ed, "stop-stale");
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#f");
    assert!(
        ed.state.input.picker().is_some(),
        "a stale-token stop must not touch the open picker"
    );

    call(&mut ed, "stop-real");
    assert_eq!(ed.state.status_msg.text().unwrap().to_owned(), "#t");
    assert!(
        ed.state.input.picker().is_some(),
        "picker-source-stop! must not close the picker, only detach its source"
    );
}

// ── Regression: binding-driven mode change is observed the same pass ─────

/// A keymap binding runs as a queued `PendingWork::Call`, not inline. If it
/// enters Insert, `detect_mode_change`'s diff (run at the top of every
/// `drain_pending_work` pass, not just once before the loop) must catch
/// the change on the very next pass and fire `on-mode-changed` within the
/// same `settle()`, not a frame later.
#[test]
fn picker_binding_entering_insert_fires_on_mode_change_within_the_same_settle() {
    let (mut ed, _tmp) = editor_with(
        r#"(define-typed-command! "go" "" (lambda (pane)
             (picker-show! pane (list (cons "one" "p1")) (test-picker-keys (lambda (p) (call! "insert-at-selection-start" (focused-pane)))))))
           (register-hook! 'on-mode-changed (lambda (old new) (log! 'trace "mode-changed")))"#,
    );
    type_cmd(&mut ed, ":go");
    assert!(ed.state.input.picker().is_some(), "sanity: picker open");

    ed.feed_key(key_enter()); // accept: queues the binding, does not run it

    let mode_changed_count = |ed: &Editor| {
        ed.state
            .message_log
            .entries()
            .filter(|e| e.severity == Severity::Trace && e.text == "mode-changed")
            .count()
    };
    let before = mode_changed_count(&ed);

    ed.settle(); // drains the binding (enters Insert) and the resulting hook, in one call

    assert_eq!(
        ed.state.mode(),
        Mode::Insert,
        "sanity: the binding's insert-at-selection-start must have run"
    );
    assert_eq!(
        mode_changed_count(&ed),
        before + 1,
        "on-mode-changed must fire within the same settle() that ran the binding, not a frame later"
    );
}

// ── Widget-token builtins treat an opener's `#f` (didn't open) as stale ───

/// `popup-show!`/`menu-show!`/`show-drawer!`/`picker-show!` document returning
/// `#f` when the open was dropped, and every closer/updater documents a
/// stale token as a no-op (`plugin-api.md`'s "A stale token … is a no-op").
/// `#f` is the stale case, so every one of these nine builtins must treat
/// it the same way, not raise.
#[test]
fn widget_token_builtins_treat_a_false_token_as_stale_not_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>bcdefghijklmnop\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-typed-command! "go" "" (lambda (pane)
             (popup-close! #f)
             (menu-close! #f)
             (drawer-close! #f)
             (picker-close! #f)
             (call! "move-right" pane)
             (when (not (drawer-update-list! #f (map (lambda (row) (cons row row)) (list "a")) (lambda (x tok) x) #:selected 0))
               (call! "move-right" pane))
             (when (not (drawer-selection #f))
               (call! "move-right" pane))
             (when (not (picker-push! #f (list (cons "a" "p"))))
               (call! "move-right" pane))
             (when (not (picker-replace! #f (list (cons "a" "p"))))
               (call! "move-right" pane))
             (when (not (picker-source-spawn! #f "true" (list)))
               (call! "move-right" pane))
             (when (not (picker-source-stop! #f))
               (call! "move-right" pane))))"#,
    );

    type_cmd(&mut ed, ":go");
    ed.settle();

    assert_eq!(
        state(&ed),
        "abcdefg-[h]>ijklmnop\n",
        "none of the 9 builtins may raise on a stale/false token, and each \
         of the 6 that return a value must answer the stale case, not a live one"
    );
}

// ── A binding that takes the item waits for the rows of its query ────────────

/// A live picker opened by `:go` whose `Enter` logs the item it is handed
/// and whose `Esc` closes it, holding the row `stale` of an earlier query.
/// `source` is its `#:source`; `tok` names the picker and `seed-row` is how
/// the stale row got in.
fn live_picker_over_a_stale_row(source: &str) -> (Editor, tempfile::TempDir) {
    let (mut ed, tmp) = editor_with(&format!(
        r#"
        (define tok #f)
        (define feed #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show-live! pane
            (test-picker-keys (lambda (x) (log! 'info (text-of "picked" x))))
            #:debounce-ms 0
            #:source {source}))))
        (define-command! "seed-row" "" (lambda ()
          (picker-push! tok (list (cons "stale" "stale")))))
        (define-command! "deliver" "" (lambda ()
          (picker-replace! feed (list (cons "late" "late")))))
        (define-command! "close" "" (lambda () (picker-close! tok)))
        "#
    ));
    type_cmd(&mut ed, ":go");
    call(&mut ed, "seed-row");
    assert_eq!(ed.state.input.picker().unwrap().total_len(), 1);
    (ed, tmp)
}

/// The source of a picker whose rows are the query itself, fed at once.
const ECHO_SOURCE: &str = "(lambda (token q) (picker-replace! token (list (cons q q))))";

/// The source of a picker that keeps the token for `deliver` to feed later.
const LATER_SOURCE: &str = "(lambda (token q) (set! feed token))";

#[test]
fn an_item_key_typed_ahead_of_a_live_requery_gets_the_row_of_its_query() {
    let (mut ed, _tmp) = live_picker_over_a_stale_row(ECHO_SOURCE);

    ed.feed_key(key('a'));
    ed.settle();
    ed.feed_key(key_enter());

    assert!(
        ed.picker_key_waits(),
        "the requery for `a` is still out, so Enter waits"
    );
    assert_ne!(ed.state.status_msg.text(), Some("picked stale"));

    ed.settle();

    assert_eq!(
        ed.state.status_msg.text(),
        Some("picked a"),
        "Enter acts on the row of the query typed before it"
    );
    assert!(ed.state.input.picker().is_none(), "the binding closed it");
}

#[test]
fn an_item_key_waits_until_a_later_callback_delivers_the_rows() {
    let (mut ed, _tmp) = live_picker_over_a_stale_row(LATER_SOURCE);

    ed.feed_key(key('a'));
    ed.settle();
    ed.feed_key(key_enter());
    ed.settle();
    ed.settle();

    assert!(ed.picker_key_waits(), "nothing delivered yet");
    assert!(ed.state.status_msg.text().is_none());

    call(&mut ed, "deliver");
    ed.settle();

    assert_eq!(ed.state.status_msg.text(), Some("picked late"));
    assert!(!ed.picker_key_waits());
}

#[test]
fn a_picker_key_runs_at_once_while_the_rows_are_due() {
    let (mut ed, _tmp) = live_picker_over_a_stale_row(LATER_SOURCE);

    ed.feed_key(key('a'));
    ed.settle();
    assert!(ed.state.input.picker().unwrap().rows_due());
    ed.feed_key(key_esc());
    ed.settle();

    assert!(
        ed.state.input.picker().is_none(),
        "a binding of the token alone does not wait for rows"
    );
}

#[test]
fn closing_the_picker_ends_the_wait_of_its_key() {
    let (mut ed, _tmp) = live_picker_over_a_stale_row(LATER_SOURCE);

    ed.feed_key(key('a'));
    ed.settle();
    ed.feed_key(key_enter());
    assert!(ed.picker_key_waits());

    call(&mut ed, "close");
    ed.settle();

    assert!(!ed.picker_key_waits());
    assert!(
        ed.state.status_msg.text().is_none(),
        "the waiting binding never ran"
    );
}

#[test]
fn an_item_key_typed_into_a_pending_picker_waits_for_its_first_rows() {
    let (mut ed, _tmp) = editor_with(
        r#"
        (define tok #f)
        (define-typed-command! "go" "" (lambda (pane)
          (set! tok (picker-show! pane '()
            (test-picker-keys (lambda (x) (log! 'info (text-of "picked" x))))
            #:pending #t))))
        (define-command! "feed" "" (lambda ()
          (picker-push! tok (list (cons "one" "p1")))))
        "#,
    );
    type_cmd(&mut ed, ":go");

    ed.feed_key(key_enter());
    ed.settle();

    assert!(ed.picker_key_waits(), "no row has arrived to accept");
    assert!(ed.state.status_msg.text().is_none());

    call(&mut ed, "feed");
    ed.settle();

    assert_eq!(ed.state.status_msg.text(), Some("picked p1"));
}

// ── Later input is held while a picker key waits ─────────────────────────────

use crate::editor::pipe_run::{WaitConsole, WaitEvent};

/// A console of a wait under a held clock: each `next` returns the next of
/// `events`, or with none left moves the clock on by the timeout it is
/// given, as sleeping through it would.
struct ClockConsole {
    clock: crate::editor::clock::Clock,
    events: std::collections::VecDeque<WaitEvent>,
}

impl ClockConsole {
    fn install(ed: &mut Editor, events: impl IntoIterator<Item = WaitEvent>) {
        ed.state.clock.hold();
        ed.inline_wait_console = Some(Box::new(Self {
            clock: ed.state.clock.clone(),
            events: events.into_iter().collect(),
        }));
    }
}

impl WaitConsole for ClockConsole {
    fn next(&mut self, timeout: Option<std::time::Duration>) -> std::io::Result<WaitEvent> {
        if let Some(event) = self.events.pop_front() {
            return Ok(event);
        }
        self.clock
            .advance(timeout.expect("a wait with no event left has a deadline to sleep to"));
        Ok(WaitEvent::Woken)
    }
}

/// `:go` opening a live picker whose rows follow the query after `debounce`
/// milliseconds, and the keys of a macro that opens it, types `a`, accepts
/// and then deletes in the buffer.
fn replayed_pick(debounce: u32, source: &str) -> (Editor, tempfile::TempDir) {
    let (mut ed, tmp) = editor_with(&format!(
        r#"
        (define feed #f)
        (define-typed-command! "go" "" (lambda (pane)
          (picker-show-live! pane
            (test-picker-keys (lambda (x) (log! 'warning (text-of "picked" x))))
            #:debounce-ms {debounce}
            #:source {source})))
        "#
    ));
    let keys = [
        key(':'),
        key('g'),
        key('o'),
        key_enter(),
        key('a'),
        key_enter(),
        key('d'),
    ];
    ed.state.macros.enqueue(&keys, Count::UNTYPED);
    (ed, tmp)
}

#[test]
fn a_replay_waits_for_the_rows_before_its_next_key() {
    let (mut ed, _tmp) = replayed_pick(50, ECHO_SOURCE);
    ClockConsole::install(&mut ed, []);

    ed.drain_replay_queue();

    assert!(
        ed.state.message_log.entries().any(|e| e.text == "picked a"),
        "Enter accepted the row of the query the macro typed"
    );
    assert!(ed.state.input.picker().is_none());
    assert_eq!(
        ed.doc().serialized(),
        "bc\n",
        "the key after Enter ran in the buffer, after the pick"
    );
}

#[test]
fn an_interrupt_stops_the_wait_and_the_replay() {
    let (mut ed, _tmp) = replayed_pick(0, LATER_SOURCE);
    ClockConsole::install(&mut ed, [WaitEvent::Interrupt]);

    ed.drain_replay_queue();

    assert!(!ed.picker_key_waits(), "the interrupt dropped the key");
    let picker = ed.state.input.picker().expect("the picker stays open");
    assert_eq!(picker.query(), "a", "the keys after the wait were dropped");
    assert_eq!(ed.doc().serialized(), "abc\n");
    assert_eq!(ed.state.message_log.totals(), (0, 0), "nothing was picked");
}

#[test]
fn input_read_while_a_key_waits_is_kept_in_order_and_ctrl_c_stops_the_wait() {
    let (mut ed, _tmp) = live_picker_over_a_stale_row(LATER_SOURCE);
    ed.feed_key(key('a'));
    ed.settle();
    ed.feed_key(key_enter());
    assert!(ed.picker_key_waits());

    ed.hold_input(TerminalEvent::Key(key('x').key()));
    ed.hold_input(TerminalEvent::Paste("y".to_owned()));

    assert_eq!(
        ed.input_backlog,
        [
            TerminalEvent::Key(key('x').key()),
            TerminalEvent::Paste("y".to_owned())
        ]
    );
    assert_eq!(ed.state.input.picker().unwrap().query(), "a");
    assert!(ed.picker_key_waits());

    ed.hold_input(TerminalEvent::Key(key_ctrl('c').key()));

    assert!(!ed.picker_key_waits(), "Ctrl-c stops the wait");
    assert_eq!(ed.input_backlog.len(), 2, "Ctrl-c itself is not kept");
    assert!(ed.state.input.picker().is_some(), "the picker stays open");
}
