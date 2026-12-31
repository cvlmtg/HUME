// Requests routed among a buffer's servers when they are sent: feature,
// capability and `#:to` routing, deliveries to every routed server, and
// opaque positions encoded for each server.

use super::rig::{LspRig, RigSpec, TWO_RUST_SERVERS};
use super::*;
use hume_core::LspFeature;
use hume_lsp::backend::ServerId;
use hume_lsp::test_util::RecordingLspBackend;
use test_fixtures::unicode::ASTRAL;

const RA: ServerId = ServerId(0);
const LINT: ServerId = ServerId(1);

/// An `initialize` result advertising `capabilities` (merged over
/// incremental sync in `encoding`).
fn initialize(encoding: &str, capabilities: serde_json::Value) -> serde_json::Value {
    let mut caps = serde_json::json!({ "textDocumentSync": 2, "positionEncoding": encoding });
    caps.as_object_mut()
        .unwrap()
        .extend(capabilities.as_object().unwrap().clone());
    serde_json::json!({ "capabilities": caps })
}

/// `rust-analyzer` (`RA`) and `ra-lint` (`LINT`) answering `initialize`
/// with `ra` and `lint`; `script` adds each test's own answers.
fn backend(
    ra: serde_json::Value,
    lint: serde_json::Value,
    script: impl FnOnce(&mut RecordingLspBackend),
) -> RecordingLspBackend {
    let (mut backend, _, _) = RecordingLspBackend::new();
    backend.respond_to_server(RA, "initialize", ra);
    backend.respond_to_server(LINT, "initialize", lint);
    script(&mut backend);
    backend
}

fn spec(marked: &str) -> RigSpec<'_> {
    RigSpec::rust(marked).with_init(TWO_RUST_SERVERS)
}

/// Both servers running on `src/main.rs`.
fn two_servers(tmp: &tempfile::TempDir, backend: RecordingLspBackend) -> LspRig {
    LspRig::drained(tmp.path(), spec("-[f]>n main() {}\n"), backend)
}

fn hover_caps() -> serde_json::Value {
    serde_json::json!({ "hoverProvider": true })
}

/// A callback logging `(err result)` as one Warning: `err:<message>` or
/// `ok:<answer>`, where a string answer shows as itself, `null` as `null`
/// and anything else as `json`.
const LOG_ONE: &str = r#"(lambda (err res)
  (log! 'warning (if err
                  (string-append "err:" (hashmap-ref err 'message))
                  (string-append "ok:" (cond ((string? res) res) ((eq? res 'null) "null") (else "json"))))))"#;

/// A callback logging `(err results)` as one Warning: each server's name
/// and its error or answer, shown as [`LOG_ONE`] shows it, in order.
const LOG_ALL: &str = r#"(lambda (err results)
  (log! 'warning
    (if err
        (string-append "err:" (hashmap-ref err 'message))
        (apply string-append
          (map (lambda (r)
                 (string-append (lsp-server-name (hashmap-ref r 'server)) "="
                   (let ((e (hashmap-ref r 'err)))
                     (if e
                         (string-append "err:" (hashmap-ref e 'message))
                         (let ((v (hashmap-ref r 'result)))
                           (cond ((string? v) v) ((eq? v 'null) "null") (else "json")))))
                   ";"))
               results)))))"#;

/// Logs an `lsp-route` answer as one Warning: its servers' names, or
/// `<kind>:<message>` and its (empty) server list when it reaches none.
const LOG_ROUTE: &str = r#"(lambda (route)
  (let ((err (hashmap-ref route 'err)))
    (log! 'warning
          (if err
              (string-append (symbol->string (hashmap-ref err 'kind)) ":" (hashmap-ref err 'message)
                             " " (text-of (hashmap-ref route 'servers)))
              (text-of (map lsp-server-name (hashmap-ref route 'servers)))))))"#;

#[test]
fn lsp_route_filters_by_capability_and_list_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = LspRig::drained(
        tmp.path(),
        spec("-[f]>n main() {}\n").with_init(concat!(
            r#"(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")
(register-lsp-server! "ra-lint" #:command "ra-lint")
(register-lsp-server! "ra-extra" #:command "ra-extra")"#,
            "\n",
            r#"(set-language-servers! "rust" (list "rust-analyzer" (hashmap (make-default-comparator) 'name "ra-lint" 'except-features '(hover)) "ra-extra"))"#
        )),
        {
            let (mut backend, _, _) = RecordingLspBackend::new();
            backend.respond_to_server(RA, "initialize", initialize("utf-16", hover_caps()));
            backend.respond_to_server(LINT, "initialize", initialize("utf-16", hover_caps()));
            backend.respond_to_server(ServerId(2), "initialize", initialize("utf-16", serde_json::json!({})));
            backend
        },
    );

    rig.probe(&format!("({LOG_ROUTE} (lsp-route pane #:feature 'hover))"));
    rig.probe(r#"(log! 'warning (text-of (map lsp-server-name (lsp-servers pane))))"#);

    assert_eq!(
        rig.warnings(),
        vec![
            r#"("rust-analyzer")"#.to_string(),
            r#"("rust-analyzer" "ra-lint" "ra-extra")"#.to_string(),
        ]
    );
}

#[test]
fn lsp_handles_agrees_with_route_for_every_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = LspRig::drained(
        tmp.path(),
        spec("-[f]>n main() {}\n").with_init(concat!(
            r#"(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")
(register-lsp-server! "ra-lint" #:command "ra-lint")
(register-lsp-server! "ra-extra" #:command "ra-extra")"#,
            "\n",
            r#"(set-language-servers! "rust" (list "rust-analyzer" (hashmap (make-default-comparator) 'name "ra-lint" 'except-features '(hover)) "ra-extra"))"#
        )),
        {
            let (mut backend, _, _) = RecordingLspBackend::new();
            backend.respond_to_server(RA, "initialize", initialize("utf-16", hover_caps()));
            backend.respond_to_server(LINT, "initialize", initialize("utf-16", hover_caps()));
            backend.respond_to_server(ServerId(2), "initialize", initialize("utf-16", serde_json::json!({})));
            backend
        },
    );
    let sids = [RA, LINT, ServerId(2)];
    let agree = |rig: &LspRig| -> Vec<(bool, bool)> {
        sids.iter()
            .map(|&sid| {
                (
                    rig.ed.state.lsp_handles(rig.bid, sid, LspFeature::Hover),
                    rig.ed.state.lsp_routes_to(rig.bid, sid, LspFeature::Hover),
                )
            })
            .collect()
    };

    assert_eq!(agree(&rig), [(true, true), (false, false), (false, false)]);

    rig.crash(RA);
    assert_eq!(
        agree(&rig),
        [(false, false), (false, false), (false, false)]
    );
}

#[test]
fn ranges_formatting_needs_ranges_support() {
    let tmp = tempfile::tempdir().unwrap();
    let range_formatting = serde_json::json!({"documentRangeFormattingProvider": true});
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", range_formatting.clone()),
            initialize("utf-16", range_formatting),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/rangesFormatting" (hashmap (make-default-comparator) "ranges" '()) {LOG_ONE})"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:format is not supported by rust-analyzer, ra-lint".to_string()]
    );
}

#[test]
fn lsp_route_narrows_a_feature_by_method() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize(
                "utf-16",
                serde_json::json!({ "documentFormattingProvider": true }),
            ),
            initialize(
                "utf-16",
                serde_json::json!({
                    "documentFormattingProvider": true,
                    "documentRangeFormattingProvider": true,
                }),
            ),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"({LOG_ROUTE} (lsp-route pane #:method "textDocument/rangeFormatting"))"#
    ));

    assert_eq!(rig.warnings(), vec![r#"("ra-lint")"#.to_string()]);
}

#[test]
fn lsp_route_accepts_a_method_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", hover_caps()),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"({LOG_ROUTE} (lsp-route pane #:method "textDocument/hover"))"#
    ));

    assert_eq!(rig.warnings(), vec![r#"("ra-lint")"#.to_string()]);
}

#[test]
fn lsp_route_says_which_servers_are_still_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let (backend, _, _) = RecordingLspBackend::new();
    let mut rig = LspRig::open(tmp.path(), spec("-[f]>n main() {}\n"), backend);

    rig.probe(r#"(log! 'warning (text-of (map lsp-server-name (lsp-servers pane))))"#);
    rig.probe(&format!("({LOG_ROUTE} (lsp-route pane #:feature 'hover))"));

    assert_eq!(
        rig.warnings(),
        vec![
            r#"("rust-analyzer" "ra-lint")"#.to_string(),
            "unavailable:rust-analyzer, ra-lint still starting ()".to_string()
        ]
    );
}

#[test]
fn lsp_route_says_no_server_supports_the_feature() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!("({LOG_ROUTE} (lsp-route pane #:feature 'hover))"));

    assert_eq!(
        rig.warnings(),
        vec!["unavailable:hover is not supported by rust-analyzer, ra-lint ()".to_string()]
    );
}

#[test]
fn lsp_route_needs_a_feature_or_a_method() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |_| {},
        ),
    );

    rig.probe(&format!("({LOG_ROUTE} (lsp-route pane))"));

    assert!(rig.warnings().is_empty());
    let errors = error_log(&rig.ed);
    assert!(
        raised_by(&errors, "lsp-route", "give #:feature or #:method"),
        "{errors:?}"
    );
}

#[test]
fn lsp_route_rejects_an_unknown_feature() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |_| {},
        ),
    );

    rig.probe(&format!(
        "({LOG_ROUTE} (lsp-route pane #:feature 'hovering))"
    ));

    assert!(rig.warnings().is_empty());
    let errors = error_log(&rig.ed);
    assert!(raised_by(&errors, "lsp-route", "#:feature"), "{errors:?}");
}

#[test]
fn request_picks_the_first_admitting_running_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", hover_caps()),
            |b| b.respond_to_server(LINT, "textDocument/hover", serde_json::json!("lint")),
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE})"#
    ));

    assert!(rig.requests_to(RA, "textDocument/hover").is_empty());
    assert_eq!(rig.requests_to(LINT, "textDocument/hover").len(), 1);
    assert_eq!(rig.warnings(), vec!["ok:lint".to_string()]);
}

#[test]
fn request_without_a_route_goes_to_the_first_running_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to_server(RA, "custom/ping", serde_json::json!("pong")),
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ONE})"#
    ));

    assert_eq!(rig.requests_to(RA, "custom/ping").len(), 1);
    assert!(rig.requests_to(LINT, "custom/ping").is_empty());
    assert_eq!(rig.warnings(), vec!["ok:pong".to_string()]);
}

#[test]
fn request_to_a_starting_only_buffer_fails_with_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let (backend, _, _) = RecordingLspBackend::new();
    let mut rig = LspRig::open(tmp.path(), spec("-[f]>n main() {}\n"), backend);

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE})"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:rust-analyzer, ra-lint still starting".to_string()]
    );
    assert!(
        rig.requests
            .borrow()
            .iter()
            .all(|(_, m, _)| m == "initialize")
    );
}

#[test]
fn request_unsupported_by_every_server_names_them() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE})"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:hover is not supported by rust-analyzer, ra-lint".to_string()]
    );
}

#[test]
fn request_unavailable_empty_answers_void_without_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE} #:unavailable 'empty)"#
    ));

    assert_eq!(rig.warnings(), vec!["ok:null".to_string()]);
}

#[test]
fn request_all_unavailable_empty_answers_an_empty_list_without_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request-all! pane "textDocument/hover" (lsp-position-params pane) {LOG_ALL} #:unavailable 'empty)"#
    ));

    assert_eq!(rig.warnings(), vec![String::new()]);
}

#[test]
fn resolve_to_a_server_without_a_resolve_provider_is_unsupported() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize(
                "utf-16",
                serde_json::json!({ "codeActionProvider": { "resolveProvider": true } }),
            ),
            initialize("utf-16", serde_json::json!({ "codeActionProvider": true })),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "codeAction/resolve" (hashmap (make-default-comparator) "title" "t") {LOG_ONE}
             #:to (cadr (lsp-servers pane)))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:code-action is not supported by ra-lint".to_string()]
    );
}

#[test]
fn request_with_to_names_the_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |b| b.respond_to_server(LINT, "textDocument/hover", serde_json::json!(null)),
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE}
             #:to (cadr (lsp-servers pane)))"#
    ));

    assert!(rig.requests_to(RA, "textDocument/hover").is_empty());
    assert_eq!(rig.requests_to(LINT, "textDocument/hover").len(), 1);
}

#[test]
fn request_with_to_an_unattached_server_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |_| {},
        ),
    );
    rig.eval("(define *lint* #f)");
    rig.probe("(set! *lint* (cadr (lsp-servers pane)))");
    rig.stop("ra-lint");

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE} #:to *lint*)"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:ra-lint is not attached to this buffer".to_string()]
    );
}

#[test]
fn all_delivers_once_in_input_order() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| {
                b.respond_to_server(LINT, "custom/ping", serde_json::json!("b"));
                b.respond_to_server(RA, "custom/ping", serde_json::json!("a"));
            },
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL})"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["rust-analyzer=a;ra-lint=b;".to_string()]
    );
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
}

#[test]
fn all_member_timeout_fills_slot() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to_server(RA, "custom/ping", serde_json::json!("a")),
        ),
    );
    rig.ed.state.settings.lsp_request_timeout_ms = 0;

    rig.probe(&format!(
        r#"(lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL})"#
    ));
    rig.ed.settle();

    assert_eq!(
        rig.warnings(),
        vec!["rust-analyzer=a;ra-lint=err:timed out;".to_string()]
    );
}

#[test]
fn request_to_a_stopped_server_fills_its_slot_and_the_rest_still_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to_server(RA, "custom/ping", serde_json::json!("a")),
        ),
    );

    rig.eval(&format!(
        r#"(define-typed-command! "send" "" (lambda (pane) (lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL})))"#
    ));
    type_cmd(&mut rig.ed, ":send");
    rig.stop("ra-lint");
    rig.ed.settle();

    assert_eq!(
        rig.warnings(),
        vec!["rust-analyzer=a;ra-lint=err:server stopped before answering;".to_string()]
    );
}

#[test]
fn all_stale_anchor_drops_whole_delivery_and_releases_tracked() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| {
                b.respond_to_server(RA, "custom/ping", serde_json::json!("a"));
                b.respond_to_server(LINT, "custom/ping", serde_json::json!("b"));
            },
        ),
    );

    rig.eval("(define *tok* #f)");
    rig.eval(&format!(
        r#"(define-typed-command! "send" "" (lambda (pane)
             (set! *tok* (track-position! pane))
             (lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL} #:tracked *tok*)))"#
    ));
    type_cmd(&mut rig.ed, ":send");
    rig.ed.feed_key(key('i'));
    type_chars(&mut rig.ed, "x");
    rig.ed.feed_key(key_esc());
    rig.ed.settle();

    assert!(rig.warnings().is_empty());
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
    assert_eq!(rig.ed.state.lsp.callback_count_for_test(), 0);
    rig.probe(r#"(log! 'warning (if (tracked-position-params *tok*) "held" "released"))"#);
    assert_eq!(rig.warnings(), vec!["released".to_string()]);
}

#[test]
fn all_supersede_cancels_all_members() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| {
                b.respond_to("custom/ping", serde_json::json!("first"));
                b.respond_to("custom/ping", serde_json::json!("first"));
                b.respond_to("custom/ping", serde_json::json!("second"));
                b.respond_to("custom/ping", serde_json::json!("second"));
            },
        ),
    );

    rig.probe(&format!(
        r#"(let ((key (lsp-supersede-key)))
             (lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL} #:supersede key)
             (lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL} #:supersede key))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["rust-analyzer=second;ra-lint=second;".to_string()]
    );
    for sid in [RA, LINT] {
        assert_eq!(rig.sent(sid, "$/cancelRequest").len(), 1, "{sid:?}");
    }
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
}

/// Two minted keys name two keys: a request under one never cancels the
/// request under the other.
#[test]
fn requests_under_two_keys_do_not_cancel_each_other() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| {
                b.respond_to("custom/ping", serde_json::json!("first"));
                b.respond_to("custom/ping", serde_json::json!("second"));
            },
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede (lsp-supersede-key))
           (lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede (lsp-supersede-key))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["ok:first".to_string(), "ok:second".to_string()]
    );
    assert!(rig.sent(RA, "$/cancelRequest").is_empty());
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
}

/// A script request no server can take still cancels the request in flight
/// under its key: only the newer request's callback runs.
#[test]
fn an_unavailable_script_request_still_cancels_its_keys_holder() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.eval("(define *key* (lsp-supersede-key)) (define *lint* #f)");
    rig.probe("(set! *lint* (cadr (lsp-servers pane)))");
    rig.stop("ra-lint");

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede *key*)
           (lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede *key* #:to *lint*)"#
    ));

    let warnings = rig.warnings();
    assert!(
        matches!(warnings.as_slice(), [only] if only.starts_with("err:")),
        "{warnings:?}"
    );
    assert_eq!(rig.sent(RA, "$/cancelRequest").len(), 1);
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
    assert_eq!(rig.ed.state.lsp.callback_count_for_test(), 0);
}

/// The editor's own request no server can take still cancels the request in
/// flight under its key, as a script's does.
#[test]
fn an_unroutable_editor_request_still_cancels_its_keys_holder() {
    use crate::editor::lsp::{EditorDeliveryKey, RustDelivery};

    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.stop("ra-lint");
    let delivery = || RustDelivery {
        allow_stale: false,
        supersede: Some(EditorDeliveryKey::CompletionDoc),
    };

    for sid in [RA, LINT] {
        rig.ed.state.lsp_request_json(
            rig.bid,
            sid,
            "custom/ping",
            serde_json::json!({}),
            delivery(),
            Box::new(|_, _, _| {}),
        );
    }

    assert_eq!(rig.requests_to(RA, "custom/ping").len(), 1);
    assert!(rig.requests_to(LINT, "custom/ping").is_empty());
    assert_eq!(rig.sent(RA, "$/cancelRequest").len(), 1);
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
}

#[test]
fn delivery_count_leak_check_after_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.eval(&format!(
        r#"(define-typed-command! "send" "" (lambda (pane)
             (lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL} #:supersede (lsp-supersede-key))))"#
    ));
    type_cmd(&mut rig.ed, ":send");
    rig.stop("rust-analyzer");
    rig.stop("ra-lint");
    rig.ed.settle();

    assert_eq!(
        rig.warnings(),
        vec![
            "rust-analyzer=err:server stopped before answering;\
             ra-lint=err:server stopped before answering;"
                .to_string()
        ]
    );
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
    assert_eq!(rig.ed.state.lsp.callback_count_for_test(), 0);
}

#[test]
fn explicit_members_send_each_server_its_own_params() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to("custom/ping", serde_json::json!(null)),
        ),
    );

    rig.probe(&format!(
        r#"(let ((servers (lsp-servers pane)))
             (lsp-request-all! pane "custom/ping"
               (list (cons (cadr servers) (hashmap (make-default-comparator) "who" "lint"))
                     (cons (car servers) (hashmap (make-default-comparator) "who" "ra")))
               {LOG_ALL}))"#
    ));

    assert_eq!(
        rig.requests_to(RA, "custom/ping"),
        vec![serde_json::json!({ "who": "ra" })]
    );
    assert_eq!(
        rig.requests_to(LINT, "custom/ping"),
        vec![serde_json::json!({ "who": "lint" })]
    );
}

#[test]
fn notify_defaults_to_every_running_attached_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(r#"(lsp-notify! pane "custom/note" (hashmap (make-default-comparator) "n" 1))"#);
    rig.probe(r#"(lsp-notify! pane "custom/only" (hashmap (make-default-comparator)) #:to (cadr (lsp-servers pane)))"#);

    for sid in [RA, LINT] {
        assert_eq!(
            rig.sent(sid, "custom/note"),
            vec![serde_json::json!({ "n": 1 })],
            "{sid:?}"
        );
    }
    assert!(rig.sent(RA, "custom/only").is_empty());
    assert_eq!(rig.sent(LINT, "custom/only").len(), 1);
}

#[test]
fn doc_pos_params_serialize_in_each_servers_encoding() {
    let tmp = tempfile::tempdir().unwrap();
    let marked = format!("a{ASTRAL}-[b]>c\n");
    let mut rig = LspRig::drained(
        tmp.path(),
        spec(&marked),
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-8", serde_json::json!({})),
            |b| b.respond_to("custom/at", serde_json::json!(null)),
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request-all! pane "custom/at" (lsp-position-params pane) {LOG_ALL})"#
    ));

    let utf16 = 1 + ASTRAL.encode_utf16().count();
    let utf8 = 1 + ASTRAL.len();
    assert_eq!(
        rig.requests_to(RA, "custom/at")[0]["position"],
        serde_json::json!({ "line": 0, "character": utf16 })
    );
    assert_eq!(
        rig.requests_to(LINT, "custom/at")[0]["position"],
        serde_json::json!({ "line": 0, "character": utf8 })
    );
}

#[test]
fn doc_pos_for_another_buffer_fills_the_slot_with_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to("custom/at", serde_json::json!(null)),
        ),
    );
    rig.eval("(define *tok* #f)");
    rig.probe("(set! *tok* (track-position! pane))");
    rig.show_other_file();
    rig.ed.drain_lsp();

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/at"
             (hashmap-set (lsp-document-params pane)
                          "position" (hashmap-ref (tracked-position-params *tok*) "position"))
             {LOG_ONE})"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:lsp-request! params: position belongs to another buffer".to_string()]
    );
    assert!(rig.requests_to(RA, "custom/at").is_empty());
}

#[test]
fn doc_uri_for_another_buffer_fills_the_slot_with_an_error() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to("custom/at", serde_json::json!(null)),
        ),
    );
    rig.eval("(define *doc* #f)");
    rig.probe("(set! *doc* (lsp-document-params pane))");
    rig.show_other_file();
    rig.ed.drain_lsp();

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/at" *doc* {LOG_ONE})"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:lsp-request! params: document belongs to another buffer".to_string()]
    );
    assert!(rig.requests_to(RA, "custom/at").is_empty());
}

#[test]
fn doc_uri_serializes_as_the_uri_the_server_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to("custom/at", serde_json::json!(null)),
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/at" (lsp-document-params pane) {LOG_ONE})"#
    ));

    assert_eq!(
        rig.requests_to(RA, "custom/at")[0]["textDocument"]["uri"],
        serde_json::json!(rig.uri())
    );
}

/// A supersede key names one request per buffer: the same key used for
/// two buffers leaves both in flight.
#[test]
fn one_key_from_two_buffers_cancels_neither() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.eval("(define *key* (lsp-supersede-key)) (define *main* #f)");
    rig.probe("(set! *main* pane)");
    rig.show_other_file();
    rig.ed.drain_lsp();

    rig.probe(&format!(
        r#"(lsp-request! *main* "custom/slow" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede *key*)
           (lsp-request! pane "custom/slow" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede *key*)"#
    ));

    assert_eq!(rig.requests_to(RA, "custom/slow").len(), 2);
    assert!(rig.sent(RA, "$/cancelRequest").is_empty());
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 2);
}

#[test]
fn doc_pos_from_before_a_same_eval_edit_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = LspRig::drained(
        tmp.path(),
        spec("fn ma-[i]>n() {}\n"),
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(let ((params (lsp-position-params pane)))
             (call! "delete" pane)
             (lsp-request! pane "custom/at" params {LOG_ONE}))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec![
            "err:lsp-request! params: position is from an earlier version of the buffer"
                .to_string()
        ]
    );
    assert!(rig.requests_to(RA, "custom/at").is_empty());
}

#[test]
fn doc_pos_past_end_after_a_same_eval_delete_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = LspRig::drained(
        tmp.path(),
        spec("fn ma-[i]>n() {}\n"),
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(let ((params (lsp-position-params pane)))
             (call! "select-all" pane)
             (call! "delete" pane)
             (lsp-request! pane "custom/at" params {LOG_ONE}))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec![
            "err:lsp-request! params: position is from an earlier version of the buffer"
                .to_string()
        ]
    );
}

#[test]
fn tracked_position_params_needs_no_server() {
    let tmp = tempfile::tempdir().unwrap();
    let (backend, _, _) = RecordingLspBackend::new();
    let mut rig = LspRig::open(
        tmp.path(),
        RigSpec::rust("fn -[m]>ain() {}\n").with_init(""),
        backend,
    );
    assert!(rig.attached().is_empty());

    rig.probe(
        r#"(log! 'warning (if (hashmap-contains? (tracked-position-params (track-position! pane)) "position") "yes" "no"))"#,
    );

    assert_eq!(rig.warnings(), vec!["yes".to_string()]);
}

/// Sends `request` (`lsp-request!` or `lsp-request-all!`) holding a tracked
/// position on a buffer no server takes, and returns what its callback saw of
/// the position followed by what a later probe sees.
fn unavailable_tracked_lifetime(request: &str) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let (backend, _, _) = RecordingLspBackend::new();
    let mut rig = LspRig::open(
        tmp.path(),
        RigSpec::rust("fn -[m]>ain() {}\n").with_init(""),
        backend,
    );
    rig.eval("(define *tok* #f)");

    rig.probe(&format!(
        r#"(begin
             (set! *tok* (track-position! pane))
             ({request} pane "custom/ping" (hashmap (make-default-comparator))
               (lambda (err res)
                 (log! 'warning (if (tracked-position-params *tok*) "held" "released")))
               #:tracked *tok*))"#
    ));
    rig.probe(r#"(log! 'warning (if (tracked-position-params *tok*) "held" "released"))"#);

    rig.warnings()
}

#[test]
fn unavailable_callback_sees_its_tracked_position() {
    assert_eq!(
        unavailable_tracked_lifetime("lsp-request!"),
        vec!["held".to_string(), "released".to_string()]
    );
}

#[test]
fn unavailable_all_callback_sees_its_tracked_position() {
    assert_eq!(
        unavailable_tracked_lifetime("lsp-request-all!"),
        vec!["held".to_string(), "released".to_string()]
    );
}

#[test]
fn drain_cap_releases_tracked_position_of_dropped_callback() {
    let tmp = tempfile::tempdir().unwrap();
    let (backend, _, _) = RecordingLspBackend::new();
    let mut rig = LspRig::open(
        tmp.path(),
        RigSpec::rust("fn -[m]>ain() {}\n").with_init(""),
        backend,
    );
    // Each callback re-sends, so the cascade only ends when the drain cap
    // drops the batch holding the newest callback and its `*tok*`.
    rig.eval(
        r#"(define *tok* #f)
           (define (ping-forever pane)
             (set! *tok* (track-position! pane))
             (lsp-request! pane "custom/ping" (hashmap (make-default-comparator))
               (lambda (err res) (ping-forever pane))
               #:tracked *tok*))"#,
    );

    rig.probe("(ping-forever pane)");
    rig.probe(r#"(log! 'warning (if (tracked-position-params *tok*) "held" "released"))"#);

    assert_eq!(rig.warnings(), vec!["released".to_string()]);
}

/// A request queued by code that then raises is discarded with the rest of
/// what that code queued, and never calls back: the position it held is
/// released.
#[test]
fn a_request_discarded_with_its_failed_code_releases_its_tracked_position() {
    let tmp = tempfile::tempdir().unwrap();
    let (backend, _, _) = RecordingLspBackend::new();
    let mut rig = LspRig::open(
        tmp.path(),
        RigSpec::rust("fn -[m]>ain() {}\n").with_init(""),
        backend,
    );
    rig.eval("(define *tok* #f)");

    rig.probe(
        r#"(begin
             (set! *tok* (track-position! pane))
             (lsp-request! pane "custom/ping" (hashmap (make-default-comparator))
               (lambda (err res) (log! 'warning "called"))
               #:tracked *tok*)
             (error "the code fails after queuing the request"))"#,
    );
    rig.probe(r#"(log! 'warning (if (tracked-position-params *tok*) "held" "released"))"#);

    assert_eq!(rig.warnings(), vec!["released".to_string()]);
}

#[test]
fn notification_hook_receives_server_handle() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.eval(
        r#"(register-lsp-notification-hook! "custom/hello"
             (lambda (server method params) (log! 'warning (lsp-server-name server))))"#,
    );

    rig.push(
        LINT,
        hume_lsp::codec::Message::Notification {
            method: "custom/hello".to_string(),
            params: serde_json::json!({}),
        },
    );
    rig.ed.settle();

    assert_eq!(rig.warnings(), vec!["ra-lint".to_string()]);
}

/// A callback logging `err`'s `'kind` (and `'code` when there is one), or
/// `none`.
const LOG_KIND: &str = r#"(lambda (err res)
  (log! 'warning (if err
                  (string-append (symbol->string (hashmap-ref err 'kind))
                                 (if (hashmap-contains? err 'code)
                                     (string-append ":" (number->string (hashmap-ref err 'code)))
                                     ""))
                  "none")))"#;

#[test]
fn routing_failure_err_is_unavailable() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_KIND})"#
    ));

    assert_eq!(rig.warnings(), vec!["unavailable".to_string()]);
}

#[test]
fn server_error_err_carries_kind_and_code() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.fail_with_server(RA, "custom/ping", -32601, "no such method"),
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_KIND})"#
    ));

    assert_eq!(rig.warnings(), vec!["server:-32601".to_string()]);
}

#[test]
fn stopped_err_is_tagged() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.eval(&format!(
        r#"(define-typed-command! "send" "" (lambda (pane) (lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_KIND})))"#
    ));
    type_cmd(&mut rig.ed, ":send");
    rig.stop("rust-analyzer");
    rig.ed.settle();

    assert_eq!(rig.warnings(), vec!["stopped".to_string()]);
}

#[test]
fn timeout_err_is_tagged() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.ed.state.settings.lsp_request_timeout_ms = 0;

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_KIND})"#
    ));
    rig.ed.settle();

    assert_eq!(rig.warnings(), vec!["timeout".to_string()]);
}

#[test]
fn unsent_err_is_tagged() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.eval("(define *tok* #f)");
    rig.probe("(set! *tok* (track-position! pane))");
    rig.show_other_file();
    rig.ed.drain_lsp();

    rig.probe(&format!(
        r#"(lsp-request! pane "custom/at" (tracked-position-params *tok*) {LOG_KIND})"#
    ));

    assert_eq!(rig.warnings(), vec!["unsent".to_string()]);
}

#[test]
fn per_server_member_not_attached_is_unavailable() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to_server(RA, "custom/ping", serde_json::json!("a")),
        ),
    );
    rig.eval("(define *lint* #f)");
    rig.probe("(set! *lint* (cadr (lsp-servers pane)))");
    rig.stop("ra-lint");

    rig.probe(
        r#"(lsp-request-all! pane "custom/ping"
             (list (cons (car (lsp-servers pane)) (hashmap (make-default-comparator))) (cons *lint* (hashmap (make-default-comparator))))
             (lambda (err results)
               (log! 'warning (text-of (map (lambda (r)
                                             (let ((e (hashmap-ref r 'err)))
                                               (if e (symbol->string (hashmap-ref e 'kind)) "ok")))
                                           results)))))"#,
    );

    assert_eq!(rig.warnings(), vec![r#"("ok" "unavailable")"#.to_string()]);
}

/// `ra-lint` stopped, then one `lsp-request-all!` naming only it.
fn request_all_to_a_stopped_server(unavailable: &str) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );
    rig.eval("(define *lint* #f)");
    rig.probe("(set! *lint* (cadr (lsp-servers pane)))");
    rig.stop("ra-lint");

    rig.probe(&format!(
        r#"(lsp-request-all! pane "custom/ping" (list (cons *lint* (hashmap (make-default-comparator)))) {LOG_ALL}
             #:unavailable '{unavailable})"#
    ));
    rig.warnings()
}

#[test]
fn per_server_request_to_only_unavailable_servers_errors() {
    assert_eq!(
        request_all_to_a_stopped_server("error"),
        vec!["err:ra-lint is not attached to this buffer".to_string()]
    );
}

#[test]
fn per_server_request_to_only_unavailable_servers_answers_empty_when_asked() {
    assert_eq!(
        request_all_to_a_stopped_server("empty"),
        vec![String::new()]
    );
}

#[test]
fn per_server_request_keeps_its_feature_filter() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to_server(RA, "textDocument/hover", serde_json::json!("a")),
        ),
    );
    rig.ed.state.settings.lsp_request_timeout_ms = 0;

    rig.probe(
        r#"(lsp-request-all! pane "textDocument/hover"
             (map (lambda (s) (cons s (hashmap (make-default-comparator)))) (lsp-servers pane))
             (lambda (err results)
               (log! 'warning (text-of (map (lambda (r)
                                             (let ((e (hashmap-ref r 'err)))
                                               (if e (symbol->string (hashmap-ref e 'kind)) "ok")))
                                           results)))))"#,
    );
    rig.ed.settle();

    assert_eq!(rig.warnings(), vec![r#"("ok" "unavailable")"#.to_string()]);
}

#[test]
fn a_standard_method_is_routed_by_its_own_feature() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", serde_json::json!({})),
            |b| b.respond_to_server(RA, "textDocument/hover", serde_json::json!("a")),
        ),
    );
    rig.ed.state.settings.lsp_request_timeout_ms = 0;

    rig.probe(&format!(
        r#"(lsp-request-all! pane "textDocument/hover" (hashmap (make-default-comparator)) {LOG_ALL})"#
    ));
    rig.ed.settle();

    assert_eq!(
        rig.warnings(),
        vec!["rust-analyzer=a;".to_string()],
        "ra-lint advertises no hover, so the request is not sent to it"
    );
}

#[test]
fn a_superseding_request_that_reaches_no_server_still_cancels_the_one_in_flight() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(let ((key (lsp-supersede-key)))
             (lsp-request! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ONE} #:supersede key)
             (lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE} #:supersede key))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:hover is not supported by rust-analyzer, ra-lint".to_string()]
    );
    assert_eq!(rig.sent(RA, "$/cancelRequest").len(), 1);
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
}

#[test]
fn request_with_to_a_server_its_list_entry_excludes_names_the_exclusion() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = LspRig::drained(
        tmp.path(),
        spec("-[f]>n main() {}\n").with_init(concat!(
            r#"(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")
(register-lsp-server! "ra-lint" #:command "ra-lint")"#,
            "\n",
            r#"(set-language-servers! "rust" (list "rust-analyzer" (hashmap (make-default-comparator) 'name "ra-lint" 'except-features '(hover))))"#
        )),
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |_| {},
        ),
    );

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE}
             #:to (cadr (lsp-servers pane)))"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:hover is excluded for ra-lint by the language's server list".to_string()]
    );
}

#[test]
fn request_with_to_a_server_value_from_before_a_restart_says_it_is_stale() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |b| {
                b.respond_to_server(
                    ServerId(2),
                    "initialize",
                    initialize("utf-16", hover_caps()),
                )
            },
        ),
    );
    rig.eval("(define *ra* #f)");
    rig.probe("(set! *ra* (car (lsp-servers pane)))");
    rig.ed
        .apply_lsp_server_op(hume_scripting::PendingLspServerOp::Restart {
            target: hume_scripting::LspServerTarget::Name(
                hume_core::ServerName::parse("rust-analyzer").unwrap(),
            ),
            permit: hume_scripting::OutsidePermit::for_test(),
        });
    rig.ed.drain_lsp();

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE} #:to *ra*)"#
    ));

    assert_eq!(
        rig.warnings(),
        vec!["err:rust-analyzer was restarted; the server value taken before is stale".to_string()]
    );
}

#[test]
fn a_feature_on_a_standard_method_is_rejected_at_the_call() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |_| {},
        ),
    );

    rig.probe(
        r#"(for-each
             (lambda (thunk) (log! 'warning (guard (e (#t (error-text e))) (thunk))))
             (list
               (lambda () (lsp-request! pane "textDocument/hover" (hashmap (make-default-comparator)) (lambda (err res) (if #f #f)) #:feature 'completion))
               (lambda () (lsp-request-all! pane "textDocument/hover" (hashmap (make-default-comparator)) (lambda (err res) (if #f #f)) #:feature 'completion))
               (lambda () (lsp-notify! pane "textDocument/hover" (hashmap (make-default-comparator)) #:feature 'completion))
               (lambda () (lsp-route pane #:method "textDocument/hover" #:feature 'completion))))"#,
    );

    let warnings = rig.warnings();
    assert_eq!(warnings.len(), 4);
    for warning in &warnings {
        assert_eq!(
            warning,
            "textDocument/hover is a standard method of the 'hover feature; #:feature is for other methods"
        );
    }
}

#[test]
fn a_feature_on_a_custom_method_still_routes_by_it() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(
        r#"(lsp-notify! pane "custom/note" (hashmap (make-default-comparator)) #:feature 'hover)"#,
    );

    assert_eq!(rig.sent(RA, "custom/note").len(), 1);
    assert!(rig.sent(LINT, "custom/note").is_empty());
}

#[test]
fn a_notification_of_a_standard_method_is_routed_by_its_feature() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", serde_json::json!({})),
            |_| {},
        ),
    );

    rig.probe(r#"(lsp-notify! pane "textDocument/hover" (hashmap (make-default-comparator)))"#);

    assert_eq!(rig.sent(RA, "textDocument/hover").len(), 1);
    assert!(rig.sent(LINT, "textDocument/hover").is_empty());
}

#[test]
fn a_crashed_server_is_skipped_for_the_next_one() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = two_servers(
        &tmp,
        backend(
            initialize("utf-16", hover_caps()),
            initialize("utf-16", hover_caps()),
            |b| b.respond_to_server(LINT, "textDocument/hover", serde_json::json!("b")),
        ),
    );
    rig.crash(RA);

    rig.probe(&format!(
        r#"(lsp-request! pane "textDocument/hover" (lsp-position-params pane) {LOG_ONE})"#
    ));

    assert_eq!(rig.warnings(), vec!["ok:b".to_string()]);
    assert!(rig.requests_to(RA, "textDocument/hover").is_empty());
}

/// One delivery whose slots end as an answer, a timeout and a stop calls
/// back once, with each slot's own outcome in attachment order.
#[test]
fn one_delivery_can_mix_an_answer_a_timeout_and_a_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let init = format!(
        "{TWO_RUST_SERVERS}\n{}",
        r#"(register-lsp-server! "ra-extra" #:command "ra-extra")
(set-language-servers! "rust" '("rust-analyzer" "ra-lint" "ra-extra"))"#
    );
    let mut rig = LspRig::drained(
        tmp.path(),
        spec("-[f]>n main() {}\n").with_init(&init),
        backend(
            initialize("utf-16", serde_json::json!({})),
            initialize("utf-16", serde_json::json!({})),
            |b| {
                b.respond_to_server(
                    ServerId(2),
                    "initialize",
                    initialize("utf-16", serde_json::json!({})),
                );
                b.respond_to_server(RA, "custom/ping", serde_json::json!("a"));
            },
        ),
    );
    rig.eval(&format!(
        r#"(define-typed-command! "send" "" (lambda (pane) (lsp-request-all! pane "custom/ping" (hashmap (make-default-comparator)) {LOG_ALL})))"#
    ));

    type_cmd(&mut rig.ed, ":send");
    rig.stop("ra-extra");
    let timeout = rig.ed.state.settings.lsp_request_timeout_ms;
    rig.ed.state.clock.hold();
    rig.ed
        .state
        .clock
        .advance(std::time::Duration::from_millis(timeout as u64 + 1));
    rig.ed.settle();

    assert_eq!(
        rig.warnings(),
        vec![
            "rust-analyzer=a;ra-lint=err:timed out;ra-extra=err:server stopped before answering;"
                .to_string()
        ]
    );
    assert_eq!(rig.ed.state.lsp.delivery_count_for_test(), 0);
}
