use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use hume_lsp::backend::{LspBackend, ServerId};
use hume_lsp::codec::Message;
use hume_lsp::inline::InlineLspBackend;
use hume_lsp::transport::InboundEvent;
use hume_platform::dirs::Dirs;

use crate::editor::tests::lsp::bridge::bridge_initialize_result;

/// Two requests under one `#:supersede` key queued in the same command dispatch (so
/// both flush in one batch, the first still pending when the second sends):
/// the second must cancel the first: exactly one `$/cancelRequest` on the
/// wire, the first callback never fires, the second does, and neither the
/// callback nor its delivery leaks.
#[test]
fn supersede_cancels_the_prior_request_under_the_same_key() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = queued_supersede_rig(tmp.path());
    rig.eval(r#"(define-typed-command! "test-cmd" "" (lambda (pane) (send pane) (send pane)))"#);
    let sid = rig.sid("rust-analyzer");
    let ed = &mut rig.ed;

    type_cmd(ed, ":test-cmd");
    ed.drain_lsp();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(
        !log.contains("marker-A"),
        "the superseded request's callback must never fire: {log:?}"
    );
    assert!(
        log.contains("marker-B"),
        "the superseding request's callback must fire: {log:?}"
    );

    let cancels = rig.sent(sid, "$/cancelRequest");
    // Id 1 is `initialize`, so the superseded request is id 2.
    assert_eq!(
        cancels,
        vec![serde_json::json!({"id": 2})],
        "expected exactly one $/cancelRequest, for the superseded request"
    );

    assert_eq!(
        rig.ed.state.lsp.callback_count_for_test(),
        0,
        "the superseded request's callback must not leak"
    );
    assert_eq!(
        rig.ed.state.lsp.delivery_count_for_test(),
        0,
        "the superseded request's delivery must not leak"
    );
}

/// A rig whose server answers two completions, `A` then `B`, with a
/// `send` procedure sending a completion request under one `#:supersede`
/// key that logs its marker, `send-a` and `send-b` commands calling it, and
/// a `cancel-key` command cancelling that key.
fn queued_supersede_rig(tmp: &std::path::Path) -> LspRig {
    let (mut b, _, _) = RecordingLspBackend::new();
    b.respond_to("initialize", bridge_initialize_result());
    for marker in ["A", "B"] {
        b.respond_to(
            "textDocument/completion",
            serde_json::json!({ "marker": marker }),
        );
    }
    let mut rig = LspRig::drained(tmp, RigSpec::rust("-[a]>bcdef\n"), b);
    rig.eval(
        r#"(define key (lsp-supersede-key))
           (define (send pane)
             (lsp-request! pane "textDocument/completion" (hashmap (make-default-comparator))
               (lambda (err result) (log! 'trace (string-append "marker-" (json-ref result "marker"))))
               #:supersede key))
           (define-typed-command! "send-a" "" send)
           (define-typed-command! "send-b" "" send)
           (define-typed-command! "cancel-key" "" (lambda (pane) (lsp-cancel! pane key)))"#,
    );
    rig
}

/// An answer already queued when a new request under its key is sent is
/// superseded too: its callback never runs.
#[test]
fn supersede_drops_a_callback_whose_answer_was_already_queued() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = queued_supersede_rig(tmp.path());
    let ed = &mut rig.ed;

    type_cmd(ed, ":send-a");
    ed.drain_lsp();
    type_cmd(ed, ":send-b");
    ed.drain_lsp();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(!log.contains("marker-A"), "{log:?}");
    assert!(log.contains("marker-B"), "{log:?}");
}

/// `lsp-cancel!` drops a callback whose answer was already queued.
#[test]
fn cancel_drops_a_callback_whose_answer_was_already_queued() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = queued_supersede_rig(tmp.path());
    let ed = &mut rig.ed;

    type_cmd(ed, ":send-a");
    ed.drain_lsp();
    type_cmd(ed, ":cancel-key");
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(!log.contains("marker-A"), "{log:?}");
}

/// A request no server can take calls back without waiting, and a later
/// request under its key in the same dispatch supersedes that call too.
#[test]
fn supersede_drops_the_callback_of_a_request_no_server_took() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut b, _, _) = RecordingLspBackend::new();
    b.respond_to("initialize", bridge_initialize_result());
    b.respond_to("textDocument/completion", serde_json::json!({}));
    let mut rig = LspRig::drained(tmp.path(), RigSpec::rust("-[a]>bcdef\n"), b);
    rig.eval(
        r#"(define key (lsp-supersede-key))
           (define-typed-command! "test-cmd" "" (lambda (pane)
             (lsp-request! pane "textDocument/inlayHint" (hashmap (make-default-comparator))
               (lambda (err result) (log! 'trace "marker-unavailable"))
               #:unavailable 'empty
               #:supersede key)
             (lsp-request! pane "textDocument/completion" (hashmap (make-default-comparator))
               (lambda (err result) (log! 'trace "marker-served"))
               #:supersede key)))"#,
    );
    let ed = &mut rig.ed;

    type_cmd(ed, ":test-cmd");
    ed.drain_lsp();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(!log.contains("marker-unavailable"), "{log:?}");
    assert!(log.contains("marker-served"), "{log:?}");
}

/// A key is scoped to its buffer: a request under it for one buffer leaves
/// another buffer's queued answer to run.
#[test]
fn supersede_keeps_a_queued_callback_of_another_buffer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = queued_supersede_rig(tmp.path());
    let other = tmp.path().join("src/other.rs");
    std::fs::write(&other, "fn main() {}\n").unwrap();
    rig.eval(&format!(
        r#"(define-typed-command! "send-other" "" (lambda (pane)
             (lsp-request! (open-buffer! "{}") "textDocument/completion" (hashmap (make-default-comparator))
               (lambda (err result) #f)
               #:unavailable 'empty
               #:supersede key)))"#,
        other.display()
    ));
    let ed = &mut rig.ed;

    type_cmd(ed, ":send-a");
    ed.drain_lsp();
    type_cmd(ed, ":send-other");
    ed.drain_lsp();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(log.contains("marker-A"), "{log:?}");
}

/// A rig over a real file (so `Buffer.path()` is `Some(canonical)`) whose
/// running server answers one `textDocument/hover`, with `source(uri)`
/// evaluated in its host: `uri` is the `file://` URI a request's
/// `textDocument.uri` must use to hit the staleness check against the
/// rig's buffer.
fn setup_with_real_file(tmp: &std::path::Path, source: impl FnOnce(&str) -> String) -> Editor {
    let (mut b, _, _) = RecordingLspBackend::new();
    b.respond_to("initialize", bridge_initialize_result());
    b.respond_to("textDocument/hover", serde_json::json!({"contents": "ok"}));
    let mut rig = LspRig::drained(tmp, RigSpec::rust("-[a]>bcdef\n"), b);
    let uri = rig.uri();
    rig.eval(&source(&uri));
    rig.ed
}

/// Same setup as the two staleness tests below, but with no intervening
/// edit: the callback fires normally, so the harness itself isn't what
/// suppresses it there.
#[test]
fn callback_fires_normally_without_an_intervening_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup_with_real_file(tmp.path(), |uri| {
        format!(
            r#"(define-typed-command! "test-cmd" "" (lambda (pane)
                 (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator) "textDocument" (hashmap (make-default-comparator) "uri" "{uri}")) (lambda (err result)
                   (call! "move-right" pane)))))"#
        )
    });

    let before = state(&ed);
    type_cmd(&mut ed, ":test-cmd");
    ed.drain_lsp();
    ed.settle();

    assert_ne!(
        state(&ed),
        before,
        "callback must fire when the buffer never moved on"
    );
}

#[test]
fn stale_response_is_dropped_without_allow_stale() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup_with_real_file(tmp.path(), |uri| {
        format!(
            r#"(define-typed-command! "test-cmd" "" (lambda (pane)
                 (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator) "textDocument" (hashmap (make-default-comparator) "uri" "{uri}")) (lambda (err result)
                   (call! "move-right" pane)))))"#
        )
    });

    type_cmd(&mut ed, ":test-cmd");
    // Move the buffer's generation past what the request was sent against
    // (`:e` left focus on this buffer, so these keys land on it directly).
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());

    let before = state(&ed);
    ed.drain_lsp();
    ed.settle();

    assert_eq!(
        state(&ed),
        before,
        "a stale response (buffer moved on, no #:allow-stale) must be dropped silently"
    );
}

#[test]
fn allow_stale_delivers_despite_buffer_moving_on() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup_with_real_file(tmp.path(), |uri| {
        format!(
            r#"(define-typed-command! "test-cmd" "" (lambda (pane)
                 (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator) "textDocument" (hashmap (make-default-comparator) "uri" "{uri}")) (lambda (err result)
                   (call! "move-right" pane)) #:allow-stale #t)))"#
        )
    });

    type_cmd(&mut ed, ":test-cmd");
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());

    let before = state(&ed);
    ed.drain_lsp();
    ed.settle();

    assert_ne!(
        state(&ed),
        before,
        "#:allow-stale must opt out of the staleness drop"
    );
}

/// Same staleness drop as `stale_response_is_dropped_without_allow_stale`,
/// but with params that carry no `textDocument` at all, proving the check
/// is keyed off the request's own buffer argument (mandatory on every `lsp-request!`),
/// not off sniffing `params.textDocument.uri`.
#[test]
fn stale_response_without_text_document_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup_with_real_file(tmp.path(), |_uri| {
        r#"(define-typed-command! "test-cmd" "" (lambda (pane)
             (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator)) (lambda (err result)
               (call! "move-right" pane)))))"#
            .to_string()
    });

    type_cmd(&mut ed, ":test-cmd");
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());

    let before = state(&ed);
    ed.drain_lsp();
    ed.settle();

    assert_eq!(
        state(&ed),
        before,
        "params with no textDocument must still be dropped as stale; the \
         check reads the request's bid, not the wire params"
    );
}

/// `#:allow-stale` still opts out with no `textDocument` in params. This is
/// the counterpart of `stale_response_without_text_document_is_dropped`.
#[test]
fn allow_stale_without_text_document_delivers() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = setup_with_real_file(tmp.path(), |_uri| {
        r#"(define-typed-command! "test-cmd" "" (lambda (pane)
             (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator)) (lambda (err result)
               (call! "move-right" pane)) #:allow-stale #t)))"#
            .to_string()
    });

    type_cmd(&mut ed, ":test-cmd");
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());

    let before = state(&ed);
    ed.drain_lsp();
    ed.settle();

    assert_ne!(
        state(&ed),
        before,
        "#:allow-stale must opt out of the staleness drop even with no textDocument in params"
    );
}

/// A script command that edits the buffer (queuing an LSP `didChange`) and
/// then immediately fires an `lsp-request!` (the same shape as a
/// trigger-char hook firing right after the edit that triggered it) must
/// put the `didChange` on the wire *before* the request computed against
/// the edited text.
///
/// Opens the file the way `LspRig::open` does, over an `OrderedLogBackend`:
/// only one log holding requests and notifications together can answer the
/// ordering question.
#[test]
fn didchange_reaches_the_wire_before_a_same_dispatch_request() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::write(root.join("Cargo.toml"), b"").unwrap();
    let file = root.join("main.rs");
    std::fs::write(&file, "abcdef\n").unwrap();

    let mut ed = editor_from("-[\n]>");
    let (mut raw_backend, log) = OrderedLogBackend::new();
    raw_backend.respond_to(
        "initialize",
        serde_json::json!({ "capabilities": { "textDocumentSync": 2, "hoverProvider": true } }),
    );
    raw_backend.respond_to("textDocument/hover", serde_json::json!({"contents": "hi"}));
    // `apply-text-edits!` only accepts a server-tagged wire edit (via a
    // real response); this canned response is what the `:stash` dispatch
    // below turns into one, ahead of (and logged separately from) the
    // dispatch under test.
    raw_backend.respond_to(
        "test/textEdits",
        serde_json::json!([{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": "Z"}]),
    );
    ed.state.lsp = LspState::with_backend(Box::new(raw_backend));
    ed.state
        .config
        .languages
        .register_identity("rust", &["rs"], &[], &[])
        .unwrap();

    let mut host = bare_host(&Dirs::none());
    eval_with_real_host(
        &mut ed,
        &mut host,
        &format!(
            r#"{RUST_ANALYZER}
           (define stashed-edits (box #f))
           (define-typed-command! "stash" "" (lambda (pane)
             (lsp-request! pane "test/textEdits" (hashmap (make-default-comparator)) (lambda (err res) (set-box! stashed-edits res)))))
           (define-typed-command! "test-cmd" "" (lambda (pane)
             (apply-text-edits! pane (json-list (unbox stashed-edits)))
             (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator)) (lambda (err result) (if #f #f)))))"#
        ),
        &root,
    );
    ed.scripting = Some(host);
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    ed.settle();
    ed.drain_lsp();

    // Runs (and drains) as its own dispatch, well before the one under
    // test, so the didChange it sends doesn't pollute the log below.
    type_cmd(&mut ed, ":stash");
    ed.drain_lsp();
    ed.settle();
    log.borrow_mut().clear();

    type_cmd(&mut ed, ":test-cmd");

    let methods = log.borrow();
    assert_eq!(
        methods.as_slice(),
        ["textDocument/didChange", "textDocument/hover"],
        "the queued edit's didChange must reach the wire before the request \
         fired in the same dispatch, got: {methods:?}"
    );
}

/// Wraps `InlineLspBackend`, logging the method name of every `send()` call
/// (`Request` and `Notification` alike) into one shared, arrival-ordered
/// log. `RecordingLspBackend` (test_util) keeps requests and notifications
/// in two separate logs, which can't answer the ordering question "did the
/// didChange reach the wire before this request": only a single combined
/// log can.
struct OrderedLogBackend {
    inner: InlineLspBackend,
    log: Rc<RefCell<Vec<String>>>,
}

impl OrderedLogBackend {
    fn new() -> (Self, Rc<RefCell<Vec<String>>>) {
        let log = Rc::new(RefCell::new(Vec::new()));
        (
            Self {
                inner: InlineLspBackend::new(),
                log: log.clone(),
            },
            log,
        )
    }

    fn respond_to(&mut self, method: &str, result: serde_json::Value) {
        self.inner.respond_to(method, result);
    }
}

impl LspBackend for OrderedLogBackend {
    fn start_server(
        &mut self,
        cmd: &str,
        args: &[String],
        launch: hume_platform::process::Launch<'_>,
        env: &[(String, String)],
    ) -> std::io::Result<ServerId> {
        self.inner.start_server(cmd, args, launch, env)
    }

    fn send(&mut self, server: ServerId, msg: Message) {
        let method = match &msg {
            Message::Request { method, .. } => method.clone(),
            Message::Notification { method, .. } => method.clone(),
            Message::Response { .. } => "<response>".to_string(),
        };
        self.log.borrow_mut().push(method);
        self.inner.send(server, msg);
    }

    fn drain(&mut self) -> Vec<(ServerId, InboundEvent)> {
        self.inner.drain()
    }

    fn shutdown(&mut self, server: ServerId) {
        self.inner.shutdown(server);
    }
}
