use std::sync::Arc;

use hume_core::{
    ConfigOrigin, FeatureFilter, HostToken, ListEntry, ListTier, LspFeature, LspFeatureSet,
    LspServerConfig, ServerName,
};
use hume_lsp::backend::ServerId;
use hume_lsp::client::ServerState;
use hume_rope::column::GraphemeCol;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_rope::position_encoding::PositionEncoding;
use serde_json::json;

use super::editor::editor_host;
use super::edits::server;
use super::*;
use crate::host::{FocusedHandle, LocationPlace, Place, PlaceCol, SupersedeKeys};
use crate::json::JsonHandle;
use crate::procedures::lsp::LSP_NOTIFICATION_EVENT;
use crate::testing::recording_host::{Call, RecordingHost};
use crate::types::{
    DocSpan, LspServerStatusEntry, LspServerTarget, Params, PendingLspServerOp, RequestMode,
    RequestParams, WhenUnavailable,
};
use crate::{DocPos, DocRange, DocUri, Effect, ServerRef};

/// The text of a `config` call refused from a command body.
const CONFIG_REFUSAL: &str =
    "only valid during init.scm or plugin load, not from a script command body";

/// The server the tests' `(open-server)` names.
fn ra_lint() -> ServerRef {
    ServerRef {
        id: ServerId(4),
        name: server_name("ra-lint"),
    }
}

fn server_name(name: &str) -> ServerName {
    ServerName::parse(name).expect("a valid server name")
}

/// The host and an editor with `ra-lint` attached to its buffers.
fn host_with_server() -> (SchemeHost, RecordingHost) {
    let mut editor = RecordingHost::new();
    editor.servers = vec![ra_lint()];
    (editor_host(), editor)
}

/// `(hashmap (make-default-comparator) <pairs>)`.
fn hash(pairs: &str) -> String {
    format!("(hashmap (make-default-comparator) {pairs})")
}

/// The effects `source` queues as a command body.
fn queued(host: &mut SchemeHost, editor: &mut RecordingHost, source: &str) -> Vec<Effect> {
    let ran = run_session_on(host, editor, source);
    ran.outcome
        .unwrap_or_else(|halted| panic!("{source:?} halts: {halted:?}"));
    ran.effects
}

/// The one effect `source` queues.
fn only_effect(host: &mut SchemeHost, editor: &mut RecordingHost, source: &str) -> Effect {
    let mut effects = queued(host, editor, source);
    assert_eq!(effects.len(), 1, "{source}: {effects:?}");
    effects.remove(0)
}

fn server_op(effect: Effect) -> PendingLspServerOp {
    let Effect::LspServerOp(op) = effect else {
        panic!("a server operation is queued: {effect:?}");
    };
    op
}

fn features(of: &[LspFeature]) -> LspFeatureSet {
    of.iter().copied().collect()
}

const TWO_ARGUMENTS: &str = "(lambda (err result) 1)";

#[test]
fn request_params_name_null_and_any_other_symbol_as_json() {
    let (mut host, mut editor) = host_with_server();
    let Effect::LspRequest(request) = only_effect(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-request! (open-pane) \"m\" {} {TWO_ARGUMENTS})",
            hash("'a 'null 'b 'foo")
        ),
    ) else {
        panic!("a request is queued");
    };
    let RequestParams::Shared(params) = request.params else {
        panic!("one params for every server");
    };
    assert_eq!(params, Params::Json(json!({"a": null, "b": "foo"})));
}

#[test]
fn capabilities_that_are_json_null_read_back_as_the_symbol_null() {
    let (mut host, mut editor) = host_with_server();
    editor.capabilities = Some(Arc::new(json!(null)));
    holds_on(
        &mut host,
        &mut editor,
        "(eq? (lsp-capabilities (open-server)) 'null)",
    );
}

#[test]
fn a_server_registers_with_the_defaults_of_each_keyword_it_leaves_out() {
    let (mut host, mut editor) = host_with_server();
    let op = server_op(only_effect(
        &mut host,
        &mut editor,
        r#"(register-lsp-server! "ra" #:command "ra-bin")"#,
    ));
    let PendingLspServerOp::Register(registration) = op else {
        panic!("a registration is queued: {op:?}");
    };
    assert_eq!(registration.name, server_name("ra"));
    assert_eq!(registration.origin, ConfigOrigin::User);
    assert_eq!(
        registration.config,
        LspServerConfig {
            command: "ra-bin".to_owned(),
            args: Vec::new(),
            init_options: None,
            settings: None,
            env: Vec::new(),
        }
    );
}

#[test]
fn a_server_registers_with_each_keyword_it_is_given() {
    let (mut host, mut editor) = host_with_server();
    let op = server_op(only_effect(
        &mut host,
        &mut editor,
        &format!(
            r#"(register-lsp-server! "ra" #:command "ra-bin" #:args '("--stdio" "-v")
                 #:init-options {} #:settings {} #:env '(("K" . "V") ("A" . "B")))"#,
            hash("'a 1"),
            hash("'b 'null")
        ),
    ));
    let PendingLspServerOp::Register(registration) = op else {
        panic!("a registration is queued: {op:?}");
    };
    assert_eq!(
        registration.config,
        LspServerConfig {
            command: "ra-bin".to_owned(),
            args: vec!["--stdio".to_owned(), "-v".to_owned()],
            init_options: Some(json!({"a": 1})),
            settings: Some(json!({"b": null})),
            env: vec![
                ("K".to_owned(), "V".to_owned()),
                ("A".to_owned(), "B".to_owned())
            ],
        }
    );
}

#[test]
fn a_registration_without_its_command_or_with_a_keyword_it_lacks_is_refused_by_the_binder() {
    let (mut host, mut editor) = host_with_server();
    let missing = refusal_on(&mut host, &mut editor, r#"(register-lsp-server! "ra")"#);
    assert!(missing.starts_with("missing keyword argument"), "{missing}");
    assert!(missing.contains("#:command"), "{missing}");
    assert!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(register-lsp-server! "ra" #:command "x" #:nope 1)"#
        )
        .contains("unknown keyword")
    );
    for (call, expected) in [
        (
            r#"(register-lsp-server! "" #:command "x")"#,
            "name: ".to_owned(),
        ),
        (
            r#"(register-lsp-server! "ra" #:command 5)"#,
            "#:command: expected a string 5".to_owned(),
        ),
        (
            r#"(register-lsp-server! "ra" #:command "x" #:args '(1))"#,
            "#:args: expected a string 1".to_owned(),
        ),
        (
            r#"(register-lsp-server! "ra" #:command "x" #:env '(1))"#,
            "#:env: expected each entry to be (\"KEY\" . \"VALUE\") 1".to_owned(),
        ),
    ] {
        let text = refusal_on(&mut host, &mut editor, call);
        assert!(text.starts_with(&expected), "{call}: {text}");
    }
    assert!(queued(&mut host, &mut editor, "1").is_empty());
}

#[test]
fn a_server_is_unregistered_and_reads_as_registered_through_the_queued_operations() {
    let (mut host, mut editor) = host_with_server();
    let effects = queued(&mut host, &mut editor, r#"(unregister-lsp-server! "ra")"#);
    let [Effect::LspServerOp(PendingLspServerOp::Unregister { name, origin })] = effects.as_slice()
    else {
        panic!("one unregistration: {effects:?}");
    };
    assert_eq!(*name, server_name("ra"));
    assert_eq!(*origin, ConfigOrigin::User);
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal? (list (lsp-server-registered? "ra")
                        (begin (register-lsp-server! "ra" #:command "x")
                               (lsp-server-registered? "ra"))
                        (begin (unregister-lsp-server! "ra")
                               (lsp-server-registered? "ra")))
                  '(#f #t #f))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(lsp-server-registered? 5)"),
        "name: expected a string 5"
    );
}

/// A queued unregistration of a lower origin than the registration it names
/// does not apply, so the query does not count it. An operation on another
/// name and a stop change no answer.
#[test]
fn the_registered_query_counts_only_the_queued_operations_that_apply() {
    let (mut host, mut editor) = host_with_server();
    holds_on(
        &mut host,
        &mut editor,
        r#"(equal?
             (list (begin (register-lsp-server! "ra" #:command "x")
                          (begin-activation!)
                          (unregister-lsp-server! "ra")
                          (finish-activation! #t)
                          (lsp-server-registered? "ra"))
                   (begin (unregister-lsp-server! "ra")
                          (lsp-server-registered? "ra"))
                   (begin (register-lsp-server! "other" #:command "x")
                          (lsp-server-registered? "ra"))
                   (begin (lsp-stop! "ra")
                          (lsp-server-registered? "ra")))
             '(#t #f #f #f))"#,
    );
}

/// A registration and a list rank by the code that makes them: a plugin
/// body's are the plugin's.
#[test]
fn a_plugin_bodys_registration_and_server_lists_carry_the_plugins_origin() {
    let (mut host, mut editor) = host_with_server();
    let effects = queued(
        &mut host,
        &mut editor,
        &in_body(
            r#"(register-lsp-server! "ra" #:command "x")
               (set-language-servers! "rust" (list "ra"))
               (set-default-language-servers! "rust" (list "ra"))"#,
        ),
    );
    let origins: Vec<ConfigOrigin> = effects
        .iter()
        .map(|effect| match effect {
            Effect::LspServerOp(PendingLspServerOp::Register(registration)) => registration.origin,
            Effect::LspServerOp(PendingLspServerOp::SetLanguageServers { origin, .. }) => *origin,
            other => panic!("{other:?} is no registration or list"),
        })
        .collect();
    assert_eq!(origins, [ConfigOrigin::Plugin; 3]);
}

/// A document or a position has no JSON of its own: it is encoded for the
/// server a request goes to, so a place that keeps JSON refuses it.
#[test]
fn a_document_value_is_refused_where_plain_json_is_kept() {
    let (mut host, mut editor) = host_with_server();
    let refusal = refusal_on(
        &mut host,
        &mut editor,
        r#"(register-lsp-server! "ra" #:command "x" #:settings (lsp-document-params (open-pane)))"#,
    );
    assert!(
        refusal.starts_with(
            "#:settings: a document or position value can only be sent through lsp-request!, \
             lsp-request-all! or lsp-notify! "
        ),
        "{refusal}"
    );
}

#[test]
fn the_registered_query_raises_on_a_host_with_no_language_servers_whatever_is_queued() {
    let mut host = editor_host();
    assert_eq!(
        refusal(
            &mut host,
            r#"(register-lsp-server! "ra" #:command "x") (lsp-server-registered? "ra")"#
        ),
        "not supported by this host"
    );
}

#[test]
fn a_language_server_list_is_queued_at_its_tier_and_false_clears_it() {
    let (mut host, mut editor) = host_with_server();
    let effects = queued(
        &mut host,
        &mut editor,
        &format!(
            r#"(set-language-servers! "rust" (list "ra" {} {}))
               (set-default-language-servers! "rust" #f)"#,
            hash("'name \"lint\" 'only-features '(hover format)"),
            // A data file spells a feature as a string.
            hash("'name \"fmt\" 'except-features '(\"completion\")"),
        ),
    );
    let [
        Effect::LspServerOp(PendingLspServerOp::SetLanguageServers {
            language,
            tier,
            origin,
            entries,
            ..
        }),
        Effect::LspServerOp(PendingLspServerOp::SetLanguageServers {
            tier: default_tier,
            entries: default_entries,
            ..
        }),
    ] = effects.as_slice()
    else {
        panic!("two list writes: {effects:?}");
    };
    assert_eq!(language, "rust");
    assert_eq!(*tier, ListTier::Explicit);
    assert_eq!(*origin, ConfigOrigin::User);
    assert_eq!(
        entries.as_deref(),
        Some(
            [
                ListEntry {
                    name: server_name("ra"),
                    filter: FeatureFilter::All,
                },
                ListEntry {
                    name: server_name("lint"),
                    filter: FeatureFilter::Only(features(&[LspFeature::Hover, LspFeature::Format])),
                },
                ListEntry {
                    name: server_name("fmt"),
                    filter: FeatureFilter::Except(features(&[LspFeature::Completion])),
                },
            ]
            .as_slice()
        )
    );
    assert_eq!(*default_tier, ListTier::Default);
    assert_eq!(*default_entries, None);
}

#[test]
fn a_language_server_list_is_refused_where_an_entry_is_malformed_or_a_server_is_listed_twice() {
    let (mut host, mut editor) = host_with_server();
    for (call, expected) in [
        (
            format!(
                r#"(set-language-servers! "rust" (list {}))"#,
                hash("'name \"ra\" 'only-features '(hover) 'except-features '(format)")
            ),
            "entries: 'ra' gives both 'only-features and 'except-features",
        ),
        (
            r#"(set-language-servers! "rust" '("ra" "ra"))"#.to_owned(),
            "entries: 'ra' is listed twice",
        ),
        (
            format!(
                r#"(set-language-servers! "rust" (list {}))"#,
                hash("'name \"ra\" 'only-features '(nope)")
            ),
            "entries 'only-features: expected 'format",
        ),
        (
            format!(
                r#"(set-language-servers! "rust" (list {}))"#,
                hash("'only-features '(hover)")
            ),
            "entries: missing 'name",
        ),
        (
            format!(
                r#"(set-language-servers! "rust" (list {}))"#,
                hash("'name \"ra\" 'nope 1")
            ),
            "entries: unknown key 'nope",
        ),
        (
            r#"(set-language-servers! "rust" '(5))"#.to_owned(),
            "entries: expected a string 5",
        ),
        (
            r#"(set-default-language-servers! "rust" 5)"#.to_owned(),
            "entries: expected a proper list 5",
        ),
        (
            r#"(set-language-servers! 5 '())"#.to_owned(),
            "language: expected a string 5",
        ),
    ] {
        let text = refusal_on(&mut host, &mut editor, &call);
        assert!(text.starts_with(expected), "{call}: {text}");
    }
}

#[test]
fn the_servers_of_a_language_read_through_the_queued_lists_and_registrations() {
    let (mut host, mut editor) = host_with_server();
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(register-lsp-server! "ra" #:command "x")
               (register-lsp-server! "lint" #:command "y")
               (set-language-servers! "rust" (list "ra" {} "unregistered"))
               (let ((servers (lsp-language-servers "rust")))
                 (and (= (length servers) 2)
                      (equal? (hashmap-ref (car servers) 'name) "ra")
                      (not (hashmap-contains? (car servers) 'only-features))
                      (equal? (hashmap-ref (cadr servers) 'name) "lint")
                      (equal? (hashmap-ref (cadr servers) 'only-features) '(hover))
                      (null? (lsp-language-servers "go"))))"#,
            hash("'name \"lint\" 'only-features '(hover)"),
        ),
    );
}

/// The servers of a language follow every queued registration change after
/// the list was written, and an explicit list outranks a default one.
#[test]
fn the_servers_of_a_language_follow_later_registrations_and_the_explicit_list() {
    let (mut host, mut editor) = host_with_server();
    let names = |source: &str| {
        format!(
            "(begin {source} (map (lambda (server) (hashmap-ref server 'name)) \
             (lsp-language-servers \"rust\")))"
        )
    };
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(equal? {} '())"#,
            names(
                r#"(register-lsp-server! "ra" #:command "x")
                   (set-language-servers! "rust" (list "ra"))
                   (unregister-lsp-server! "ra")"#
            )
        ),
    );
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(equal? {} '("ra"))"#,
            names(
                r#"(register-lsp-server! "ra" #:command "x")
                   (set-language-servers! "rust" (list "ra"))
                   (unregister-lsp-server! "ra")
                   (register-lsp-server! "ra" #:command "x")"#
            )
        ),
    );
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            r#"(equal? {} '("ra"))"#,
            names(
                r#"(register-lsp-server! "ra" #:command "x")
                   (register-lsp-server! "lint" #:command "y")
                   (set-default-language-servers! "rust" (list "lint"))
                   (set-language-servers! "rust" (list "ra"))"#
            )
        ),
    );
}

#[test]
fn a_request_queues_with_the_defaults_of_each_keyword_it_leaves_out() {
    let (mut host, mut editor) = host_with_server();
    let Effect::LspRequest(request) = only_effect(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-request! (open-pane) \"x/custom\" {} {TWO_ARGUMENTS})",
            hash("'a 1")
        ),
    ) else {
        panic!("a request is queued");
    };
    assert_eq!(request.bid, editor.first_buffer());
    assert_eq!(request.method, "x/custom");
    assert!(matches!(request.mode, RequestMode::Single));
    assert!(matches!(
        &request.params,
        RequestParams::Shared(params) if *params == Params::Json(json!({"a": 1}))
    ));
    assert_eq!(request.route, crate::types::RouteSpec::default());
    assert_eq!(request.when_unavailable, WhenUnavailable::Error);
    assert!(!request.allow_stale);
    assert_eq!(request.supersede, None);
    assert_eq!(request.require_focus, None);
    assert!(request.tracked.is_none());
    assert!(editor.reads.borrow().is_empty());
}

#[test]
fn a_request_queues_with_each_keyword_it_is_given() {
    let (mut host, mut editor) = host_with_server();
    let Effect::LspRequest(request) = only_effect(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-request! (open-pane) \"x/custom\" {} {TWO_ARGUMENTS}
               #:feature 'hover #:to (open-server) #:unavailable 'empty #:allow-stale #t
               #:supersede (lsp-supersede-key) #:require-focus #t #:tracked 5)",
            hash("'a 1")
        ),
    ) else {
        panic!("a request is queued");
    };
    assert_eq!(
        request.route,
        crate::types::RouteSpec {
            feature: Some(LspFeature::Hover),
            to: Some(ra_lint()),
        }
    );
    assert_eq!(request.when_unavailable, WhenUnavailable::Empty);
    assert!(request.allow_stale);
    assert_eq!(request.supersede, Some(SupersedeKeys::default().mint()));
    assert_eq!(request.require_focus, Some(editor.pane().pane()));
    assert_eq!(
        *editor.reads.borrow(),
        [Call::LspMethodFeature("x/custom".to_owned())]
    );
    assert_eq!(
        editor.calls,
        [Call::HoldTrackedPosition(
            hume_core::HostToken::from_script(5)
        )]
    );
}

#[test]
fn a_request_refuses_a_callback_of_another_count_and_an_option_of_the_wrong_kind() {
    let (mut host, mut editor) = host_with_server();
    let params = hash("'a 1");
    for name in ["lsp-request!", "lsp-request-all!"] {
        for (tail, expected) in [
            (
                "(lambda (err) 1)".to_owned(),
                "callback: expected a procedure that accepts 2 arguments",
            ),
            ("5".to_owned(), "callback: expected a procedure 5"),
            (
                format!("{TWO_ARGUMENTS} #:unavailable 'maybe"),
                "#:unavailable: expected 'error or 'empty",
            ),
            (
                format!("{TWO_ARGUMENTS} #:feature 'nope"),
                "#:feature: expected 'format",
            ),
            (
                format!("{TWO_ARGUMENTS} #:allow-stale 1"),
                "#:allow-stale: expected a boolean 1",
            ),
            (
                format!("{TWO_ARGUMENTS} #:supersede 1"),
                "#:supersede: expected a supersede key 1",
            ),
            (
                format!("{TWO_ARGUMENTS} #:require-focus 1"),
                "#:require-focus: expected a boolean 1",
            ),
            (
                format!("{TWO_ARGUMENTS} #:tracked -1"),
                "#:tracked: expected a non-negative exact integer -1",
            ),
        ] {
            let call = format!("({name} (open-pane) \"x/custom\" {params} {tail})");
            let text = refusal_on(&mut host, &mut editor, &call);
            assert!(text.starts_with(expected), "{call}: {text}");
        }
    }
    let text = refusal_on(
        &mut host,
        &mut editor,
        &format!("(lsp-request! (open-pane) \"x/custom\" {params} {TWO_ARGUMENTS} #:to 5)"),
    );
    assert_eq!(text, "#:to: expected a language server 5");
    let text = refusal_on(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-request-all! (open-pane) \"m\" {params} {TWO_ARGUMENTS} #:to (open-server))"
        ),
    );
    assert!(text.contains("unknown keyword"), "{text}");
    let text = refusal_on(
        &mut host,
        &mut editor,
        &format!("(lsp-request! (open-pane) \"m\" {params} {TWO_ARGUMENTS} #:nope 1)"),
    );
    assert!(text.contains("unknown keyword"), "{text}");
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            &format!("(lsp-request! (open-pane) \"x/custom\" #t {TWO_ARGUMENTS})")
        ),
        "params: expected a hashmap or JSON handle #t"
    );
    assert!(queued(&mut host, &mut editor, "1").is_empty());
}

/// `#:require-focus` watches the pane the request was made through, which
/// a buffer value does not name.
#[test]
fn a_request_that_requires_focus_refuses_a_buffer_value() {
    let (mut host, mut editor) = host_with_server();
    let params = hash("'a 1");
    for name in ["lsp-request!", "lsp-request-all!"] {
        let call = format!(
            "({name} (pane-buffer (open-pane)) \"x/custom\" {params} {TWO_ARGUMENTS}
               #:require-focus #t)"
        );
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call),
            "#:require-focus needs a pane, but was given a buffer",
            "{call}"
        );
    }
}

#[test]
fn a_request_to_every_server_takes_shared_params_or_one_pair_per_server() {
    let (mut host, mut editor) = host_with_server();
    let Effect::LspRequest(shared) = only_effect(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-request-all! (open-pane) \"m\" {} {TWO_ARGUMENTS})",
            hash("'a 1")
        ),
    ) else {
        panic!("a request is queued");
    };
    assert!(matches!(shared.mode, RequestMode::All));
    assert_eq!(shared.route, crate::types::RouteSpec::default());
    assert!(matches!(
        &shared.params,
        RequestParams::Shared(params) if *params == Params::Json(json!({"a": 1}))
    ));
    assert_eq!(shared.when_unavailable, WhenUnavailable::Error);
    assert!(!shared.allow_stale);
    assert_eq!(shared.supersede, None);
    assert_eq!(shared.require_focus, None);
    assert!(shared.tracked.is_none());

    let Effect::LspRequest(per_server) = only_effect(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-request-all! (open-pane) \"m\" (list (cons (open-server) {})) {TWO_ARGUMENTS}
               #:feature 'hover #:unavailable 'empty #:allow-stale #t
               #:supersede (lsp-supersede-key) #:require-focus #t #:tracked 2)",
            hash("'b 2")
        ),
    ) else {
        panic!("a request is queued");
    };
    let RequestParams::PerServer(pairs) = &per_server.params else {
        panic!("one params per server");
    };
    assert_eq!(
        pairs.as_slice(),
        [(ra_lint(), Params::Json(json!({"b": 2})))]
    );
    assert_eq!(per_server.route.feature, Some(LspFeature::Hover));
    assert_eq!(per_server.when_unavailable, WhenUnavailable::Empty);
    assert!(per_server.allow_stale);
    assert_eq!(per_server.supersede, Some(SupersedeKeys::default().mint()));
    assert_eq!(per_server.require_focus, Some(editor.pane().pane()));
    assert_eq!(
        *editor.reads.borrow(),
        [Call::LspMethodFeature("m".to_owned())]
    );
    assert_eq!(
        editor.calls,
        [Call::HoldTrackedPosition(
            hume_core::HostToken::from_script(2)
        )]
    );

    for (params, expected) in [
        ("'()", "params: the (server . params) list is empty"),
        (
            "(list (cons (open-server) 1) (cons (open-server) 2))",
            "params: 'ra-lint' is listed twice",
        ),
        (
            "(list 5)",
            "params: expected each entry to be (server . params) 5",
        ),
        (
            "(list (cons 5 1))",
            "params: expected each entry to be (server . params)",
        ),
    ] {
        let text = refusal_on(
            &mut host,
            &mut editor,
            &format!("(lsp-request-all! (open-pane) \"m\" {params} {TWO_ARGUMENTS})"),
        );
        assert!(text.starts_with(expected), "{params}: {text}");
    }
}

#[test]
fn a_notification_queues_with_the_defaults_of_each_keyword_it_leaves_out_and_with_each_it_is_given()
{
    let (mut host, mut editor) = host_with_server();
    let Effect::LspNotify(plain) = only_effect(
        &mut host,
        &mut editor,
        &format!("(lsp-notify! (open-pane) \"x/note\" {})", hash("'a 1")),
    ) else {
        panic!("a notification is queued");
    };
    assert_eq!(plain.bid, editor.first_buffer());
    assert_eq!(plain.method, "x/note");
    assert_eq!(plain.params, Params::Json(json!({"a": 1})));
    assert_eq!(plain.route, crate::types::RouteSpec::default());

    let Effect::LspNotify(routed) = only_effect(
        &mut host,
        &mut editor,
        &format!(
            "(lsp-notify! (open-pane) \"x/note\" {} #:feature 'hover #:to (open-server))",
            hash("'a 1")
        ),
    ) else {
        panic!("a notification is queued");
    };
    assert_eq!(
        routed.route,
        crate::types::RouteSpec {
            feature: Some(LspFeature::Hover),
            to: Some(ra_lint()),
        }
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(lsp-notify! (open-pane) 5 '())"),
        "method: expected a string 5"
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(lsp-notify! (open-pane) \"m\" #f)"),
        "params: expected a hashmap or JSON handle #f"
    );
    let text = refusal_on(
        &mut host,
        &mut editor,
        "(lsp-notify! (open-pane) \"m\" '() #:nope 1)",
    );
    assert!(text.contains("unknown keyword"), "{text}");
}

#[test]
fn a_route_reads_the_servers_a_feature_or_method_reaches_and_why_it_reaches_none() {
    let (mut host, mut editor) = host_with_server();
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((by-feature (lsp-route (open-pane) #:feature 'hover))
                 (by-method (lsp-route (open-pane) #:method "textDocument/hover")))
             (and (= (length (hashmap-ref by-feature 'servers)) 1)
                  (not (hashmap-ref by-feature 'err))
                  (= (length (hashmap-ref by-method 'servers)) 1)))"#,
    );
    holds_on(
        &mut host,
        &mut editor,
        r#"(= (length (hashmap-ref (lsp-route (open-pane) #:feature 'hover #:method "x/custom")
                                  'servers))
             1)"#,
    );
    let buffer = editor.first_buffer();
    assert_eq!(
        *editor.reads.borrow(),
        [
            Call::LspRoute {
                buffer,
                feature: Some(LspFeature::Hover),
                method: None,
            },
            Call::LspRoute {
                buffer,
                feature: None,
                method: Some("textDocument/hover".to_owned()),
            },
            Call::LspMethodFeature("x/custom".to_owned()),
            Call::LspRoute {
                buffer,
                feature: Some(LspFeature::Hover),
                method: Some("x/custom".to_owned()),
            },
        ]
    );

    let (mut host, mut editor) = (editor_host(), RecordingHost::new());
    holds_on(
        &mut host,
        &mut editor,
        "(let ((route (lsp-route (open-pane) #:feature 'hover)))
           (and (null? (hashmap-ref route 'servers))
                (eq? (hashmap-ref (hashmap-ref route 'err) 'kind) 'unavailable)))",
    );
    for (call, expected) in [
        ("(lsp-route (open-pane))", "give #:feature or #:method"),
        (
            "(lsp-route (open-pane) #:feature 'nope)",
            "#:feature: expected 'format",
        ),
        (
            "(lsp-route (open-pane) #:method 5)",
            "#:method: expected a string 5",
        ),
        ("(lsp-route (open-pane) #:nope 1)", "unknown keyword"),
    ] {
        let text = refusal_on(&mut host, &mut editor, call);
        assert!(text.contains(expected), "{call}: {text}");
    }
}

#[test]
fn a_capability_is_read_for_a_feature_or_a_method_and_is_false_for_none() {
    let (mut host, mut editor) = host_with_server();
    run_on(&mut host, &mut editor, "(import (hume text))");
    holds_on(
        &mut host,
        &mut editor,
        "(and (not (lsp-capabilities (open-server)))
              (not (lsp-capability (open-server) #:feature 'hover)))",
    );
    editor.capabilities = Some(Arc::new(json!({"hoverProvider": true})));
    holds_on(
        &mut host,
        &mut editor,
        r#"(and (json-ref (lsp-capabilities (open-server)) "hoverProvider")
                (json-ref (lsp-capability (open-server) #:feature 'hover) "hoverProvider")
                (json-ref (lsp-capability (open-server) #:method "textDocument/hover")
                          "hoverProvider"))"#,
    );
    let server = ServerId(4);
    assert_eq!(
        *editor.reads.borrow(),
        [
            Call::LspCapabilities(server),
            Call::LspCapability {
                server,
                feature: Some(LspFeature::Hover),
                method: None,
            },
            Call::LspCapabilities(server),
            Call::LspCapability {
                server,
                feature: Some(LspFeature::Hover),
                method: None,
            },
            Call::LspCapability {
                server,
                feature: None,
                method: Some("textDocument/hover".to_owned()),
            },
        ]
    );
    for (call, expected) in [
        (
            "(lsp-capability (open-server))",
            "give exactly one of #:feature and #:method",
        ),
        (
            r#"(lsp-capability (open-server) #:feature 'hover #:method "m")"#,
            "give exactly one of #:feature and #:method",
        ),
        (
            "(lsp-capabilities 5)",
            "server: expected a language server 5",
        ),
        (
            "(lsp-capability 5 #:feature 'hover)",
            "server: expected a language server 5",
        ),
    ] {
        assert_eq!(refusal_on(&mut host, &mut editor, call), expected, "{call}");
    }
    let text = refusal_on(
        &mut host,
        &mut editor,
        "(lsp-capability (open-server) #:feature 'hover #:nope 1)",
    );
    assert!(text.contains("unknown keyword"), "{text}");
}

#[test]
fn the_servers_of_a_buffer_and_their_names_and_status_are_read_from_the_host() {
    let (mut host, mut editor) = host_with_server();
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((servers (lsp-servers (open-pane))))
             (and (= (length servers) 1)
                  (equal? (lsp-server-name (car servers)) "ra-lint")
                  (equal? (lsp-server-name (open-server)) "ra-lint")
                  (equal? (car servers) (open-server))))"#,
    );
    assert_eq!(
        *editor.reads.borrow(),
        [Call::LspServers(editor.first_buffer())]
    );
    editor.statuses = vec![LspServerStatusEntry {
        name: server_name("ra-lint"),
        languages: vec!["rust".to_owned(), "toml".to_owned()],
        root: "/work".into(),
        state: ServerState::Starting,
        pending: 3,
        encoding: PositionEncoding::Utf8,
    }];
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((status (car (lsp-server-status))))
             (and (equal? (hashmap-ref status 'name) "ra-lint")
                  (equal? (hashmap-ref status 'languages) '("rust" "toml"))
                  (equal? (hashmap-ref status 'root) "/work")
                  (eq? (hashmap-ref status 'state) 'starting)
                  (= (hashmap-ref status 'pending) 3)))"#,
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(lsp-server-name 5)"),
        "server: expected a language server 5"
    );
}

/// The first line of the report of `source`, run as init code.
/// What the registry holds for notification hooks: each handler's methods
/// and whether it takes `done`.
fn notification_handlers(host: &SchemeHost) -> Vec<(Option<Vec<String>>, bool)> {
    host.registries
        .hooks
        .handlers_for(LSP_NOTIFICATION_EVENT)
        .iter()
        .map(|entry| {
            (
                entry.keys.as_deref().map(<[String]>::to_vec),
                entry.takes_done,
            )
        })
        .collect()
}

#[test]
fn a_notification_hook_registers_for_one_method_or_a_list_and_checks_the_events_count() {
    let (mut host, mut editor) = host_with_server();
    host.eval(
        "test",
        r#"(register-lsp-notification-hook! "window/logMessage" (lambda (server method params) 1))
           (register-lsp-notification-hook! '("a" "b") (lambda (server method params) 1))"#,
        1000,
        &mut editor,
    )
    .outcome
    .expect("the hooks register");
    assert_eq!(
        notification_handlers(&host),
        [
            (Some(vec!["window/logMessage".to_owned()]), false),
            (Some(vec!["a".to_owned(), "b".to_owned()]), false),
        ]
    );
    for (call, expected) in [
        (
            r#"(register-lsp-notification-hook! "m" (lambda (server) 1))"#,
            "proc: expected a procedure that accepts 3 arguments",
        ),
        (
            r#"(register-lsp-notification-hook! "m" 5)"#,
            "proc: expected a procedure 5",
        ),
        (
            "(register-lsp-notification-hook! '() (lambda (s m p) 1))",
            "methods must not be empty",
        ),
        (
            "(register-lsp-notification-hook! 5 (lambda (s m p) 1))",
            "methods: expected a string or a list of strings 5",
        ),
    ] {
        let text = init_refusal_on(&mut host, &mut editor, call);
        assert!(text.starts_with(expected), "{call}: {text}");
    }
    assert_eq!(notification_handlers(&host).len(), 2);
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(register-lsp-notification-hook! "m" (lambda (server method params) 1))"#
        ),
        CONFIG_REFUSAL
    );
}

/// What each stop (`restarts` false) or restart `source` queues acts on.
fn targets(
    host: &mut SchemeHost,
    editor: &mut RecordingHost,
    source: &str,
    restarts: bool,
) -> Vec<LspServerTarget> {
    queued(host, editor, source)
        .into_iter()
        .map(|effect| match (restarts, server_op(effect)) {
            (false, PendingLspServerOp::Stop { target })
            | (true, PendingLspServerOp::Restart { target, .. }) => target,
            (_, op) => panic!("{source} queues {op:?}"),
        })
        .collect()
}

#[test]
fn a_stop_and_a_restart_name_a_server_a_buffer_or_a_server_name() {
    let (mut host, mut editor) = host_with_server();
    for (restarts, source) in [
        (
            false,
            r#"(lsp-stop! (open-server)) (lsp-stop! (open-pane)) (lsp-stop! "ra") (lsp-stop! 'lint)"#,
        ),
        (
            true,
            r#"(lsp-restart! (open-server)) (lsp-restart! (open-pane)) (lsp-restart! "ra")
               (lsp-restart! 'lint)"#,
        ),
    ] {
        let targets = targets(&mut host, &mut editor, source, restarts);
        let [
            LspServerTarget::Server(server),
            LspServerTarget::Buffer(buffer),
            LspServerTarget::Name(first),
            LspServerTarget::Name(second),
        ] = targets.as_slice()
        else {
            panic!("a server, a buffer and two names: {targets:?}");
        };
        assert_eq!(*server, ServerId(4), "{source}");
        assert_eq!(*buffer, editor.first_buffer(), "{source}");
        assert_eq!(
            (first, second),
            (&server_name("ra"), &server_name("lint")),
            "{source}"
        );
    }
    for (call, expected) in [
        (
            "(lsp-stop! 5)",
            "target: expected a server, a buffer, a pane or a server name 5",
        ),
        (
            "(lsp-restart! 5)",
            "target: expected a server, a buffer, a pane or a server name 5",
        ),
        (r#"(lsp-stop! "")"#, "target: "),
        (r#"(lsp-restart! "a b")"#, "target: "),
        ("(lsp-stop! (closed-pane))", "target: invalid buffer id "),
        ("(lsp-restart! (closed-pane))", "target: invalid buffer id "),
    ] {
        let text = refusal_on(&mut host, &mut editor, call);
        assert!(text.starts_with(expected), "{call}: {text}");
    }
}

#[test]
fn the_status_view_opens_on_the_focused_pane() {
    let (mut host, mut editor) = host_with_server();
    let op = server_op(only_effect(
        &mut host,
        &mut editor,
        "(lsp-show-status! (open-pane))",
    ));
    assert!(matches!(
        op,
        PendingLspServerOp::ShowStatus { pane } if pane == FocusedHandle::for_test(editor.pane())
    ));
}

#[test]
fn a_supersede_key_is_new_each_call_and_a_cancel_names_the_buffer_and_key() {
    let (mut host, mut editor) = host_with_server();
    let effects = queued(
        &mut host,
        &mut editor,
        "(define first (lsp-supersede-key))
         (define second (lsp-supersede-key))
         (lsp-cancel! (open-pane) first)
         (lsp-cancel! (open-pane) second)",
    );
    let mut keys = SupersedeKeys::default();
    let expected = [keys.mint(), keys.mint()];
    let [
        Effect::LspCancel { bid, key },
        Effect::LspCancel {
            bid: second_bid,
            key: second_key,
        },
    ] = effects.as_slice()
    else {
        panic!("two cancels: {effects:?}");
    };
    assert_eq!(
        (*bid, *key, *second_bid, *second_key),
        (
            editor.first_buffer(),
            expected[0],
            editor.first_buffer(),
            expected[1]
        )
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(lsp-cancel! (open-pane) 5)"),
        "key: expected a supersede key 5"
    );
}

/// `params` with the entries of every object in key order: a hashmap lists
/// its entries in no order a test relies on.
fn in_key_order(params: Params) -> Params {
    match params {
        Params::Object(mut entries) => {
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Params::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, in_key_order(value)))
                    .collect(),
            )
        }
        Params::Array(items) => Params::Array(items.into_iter().map(in_key_order).collect()),
        other => other,
    }
}

/// The params of the one notification that sends `value`.
fn notified(host: &mut SchemeHost, editor: &mut RecordingHost, value: &str) -> Params {
    let source = format!("(lsp-notify! (open-pane) \"m\" {value})");
    let Effect::LspNotify(notify) = only_effect(host, editor, &source) else {
        panic!("a notification is queued");
    };
    in_key_order(notify.params)
}

fn object(entries: Vec<(&str, Params)>) -> Params {
    Params::Object(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// `{"uri" <document of buffer>}`.
fn document(buffer: hume_core::BufferId) -> Params {
    object(vec![(
        "uri",
        Params::Doc(DocSpan::Uri(DocUri::new(buffer))),
    )])
}

#[test]
fn the_params_calls_build_hashmaps_that_hold_the_document_position_and_ranges() {
    let (mut host, mut editor) = host_with_server();
    let buffer = editor.first_buffer();
    editor.edit(buffer, "hello\nworld");
    editor.linewise = true;
    let text = editor.buffers[0].text.clone();
    let first = DocRange::new(
        buffer,
        &text,
        text.covering(ExclusiveRange::new(CharOffset::new(0), CharOffset::new(1)))
            .expect("a cluster"),
    );
    for (call, expected) in [
        (
            "(lsp-document-params (open-pane))",
            object(vec![("textDocument", document(buffer))]),
        ),
        (
            "(lsp-position-params (open-pane))",
            object(vec![
                (
                    "position",
                    Params::Doc(DocSpan::Pos(DocPos::new(buffer, &text, CharOffset::new(0)))),
                ),
                ("textDocument", document(buffer)),
            ]),
        ),
        (
            "(lsp-primary-range-params (open-pane))",
            object(vec![
                ("range", Params::Doc(DocSpan::Range(first))),
                ("textDocument", document(buffer)),
            ]),
        ),
        (
            "(lsp-linewise-ranges-params (open-pane))",
            object(vec![
                (
                    "ranges",
                    Params::Array(vec![Params::Doc(DocSpan::Range(first))]),
                ),
                ("textDocument", document(buffer)),
            ]),
        ),
    ] {
        assert_eq!(notified(&mut host, &mut editor, call), expected, "{call}");
    }
    assert_eq!(
        *editor.reads.borrow(),
        [
            Call::LspPositionParams(editor.pane()),
            Call::LspPrimaryRangeParams(editor.pane()),
            Call::LspLinewiseRangesParams(editor.pane()),
        ]
    );
}

#[test]
fn the_linewise_ranges_are_none_when_no_selection_is_linewise() {
    let (mut host, mut editor) = host_with_server();
    let buffer = editor.first_buffer();
    assert_eq!(
        notified(
            &mut host,
            &mut editor,
            "(lsp-linewise-ranges-params (open-pane))"
        ),
        object(vec![
            ("ranges", Params::Json(json!([]))),
            ("textDocument", document(buffer)),
        ])
    );
}

/// The token `source` evaluates to.
fn token_of(host: &mut SchemeHost, editor: &mut RecordingHost, source: &str) -> HostToken {
    let rooted = run_on(host, editor, source);
    read_rooted(host, &rooted, |_, value| match value {
        Value::Fixnum(raw) => HostToken::from_script(u64::try_from(raw).expect("a token")),
        other => panic!("{source} is no token: {other:?}"),
    })
}

/// A request an on-paste handler makes is refused before it takes a hold on
/// its tracked position, so the refusal does not release the position.
#[test]
fn a_refused_request_leaves_its_tracked_position_held() {
    let (mut host, mut editor) = host_with_server();
    let token = token_of(
        &mut host,
        &mut editor,
        "(define t (track-position! (open-pane))) t",
    );
    run_on(
        &mut host,
        &mut editor,
        r#"(enter-paste-handler!)
           (guard (e (#t #f))
             (lsp-request! (open-pane) "m" (hashmap (make-default-comparator))
               (lambda (err res) #f) #:tracked t))"#,
    );
    assert!(!editor.released(token));
}

#[test]
fn a_tracked_position_is_read_back_by_its_token_until_it_is_released() {
    let (mut host, mut editor) = host_with_server();
    let buffer = editor.first_buffer();
    let token = token_of(
        &mut host,
        &mut editor,
        "(define t (track-position! (open-pane))) t",
    );
    let text = editor.buffers[0].text.clone();
    assert_eq!(
        notified(&mut host, &mut editor, "(tracked-position-params t)"),
        object(vec![
            (
                "position",
                Params::Doc(DocSpan::Pos(DocPos::new(buffer, &text, CharOffset::new(0)))),
            ),
            ("textDocument", document(buffer)),
        ])
    );
    run_on(&mut host, &mut editor, "(keep-tracked-position! t)");
    run_on(&mut host, &mut editor, "(untrack-position! t)");
    holds_on(
        &mut host,
        &mut editor,
        "(eq? (tracked-position-params t) #f)",
    );
    assert_eq!(
        editor.calls,
        [
            Call::TrackPosition(editor.pane()),
            Call::KeepTrackedPosition(token),
            Call::UntrackPosition(token),
        ]
    );
    assert_eq!(
        *editor.reads.borrow(),
        [
            Call::TrackedPositionParams(token),
            Call::TrackedPositionParams(token)
        ]
    );
}

#[test]
fn a_false_token_is_a_stale_one_and_any_other_non_integer_is_refused() {
    let (mut host, mut editor) = host_with_server();
    holds_on(
        &mut host,
        &mut editor,
        "(begin (keep-tracked-position! #f) (untrack-position! #f)
                (eq? (tracked-position-params #f) #f))",
    );
    assert_eq!(
        editor.calls,
        [
            Call::KeepTrackedPosition(HostToken::NONE),
            Call::UntrackPosition(HostToken::NONE),
        ]
    );
    for call in [
        "(tracked-position-params -1)",
        "(keep-tracked-position! -1)",
        "(untrack-position! -1)",
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, call),
            "token: expected a non-negative exact integer -1",
            "{call}"
        );
    }
}

/// An editor whose buffer holds `a`, a two-code-unit emoji and `b`: the
/// chars 0, 1 and 2, at the UTF-16 offsets 0, 1 and 3.
fn editor_with_an_emoji() -> RecordingHost {
    let mut editor = RecordingHost::new();
    let buffer = editor.first_buffer();
    editor.edit(buffer, "a\u{1F600}b");
    editor
}

/// What a server's answer is when it is no value to decode a position from.
const NO_ENCODING: &str = "not a value from an LSP server response: no encoding to decode a wire \
                           position with";

#[test]
fn a_wire_position_converts_in_the_encoding_of_the_server_that_sent_it() {
    let mut host = editor_host();
    let mut editor = editor_with_an_emoji();
    let position =
        |line: usize, character: usize| server(&json!({"line": line, "character": character}));
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(and (= (lsp-position->char-offset (open-pane) {}) 2)
                  (= (lsp-position->char-offset (open-pane) {}) 1)
                  (eq? (lsp-position->char-offset (open-pane) {}) #f))",
            position(0, 3),
            position(0, 1),
            position(5, 0),
        ),
    );
}

#[test]
fn a_position_that_is_no_server_value_is_refused() {
    let mut host = editor_host();
    let mut editor = editor_with_an_emoji();
    editor.capabilities = Some(Arc::new(json!({"line": 0, "character": 0})));
    let position = server(&json!({"line": 0, "character": 0}));
    for (call, expected) in [
        (
            "(lsp-position->char-offset (open-pane) 5)".to_owned(),
            "position: expected a JSON handle 5".to_owned(),
        ),
        (
            "(lsp-position->char-offset (open-pane) (lsp-capabilities (open-server)))".to_owned(),
            format!("position: {NO_ENCODING}"),
        ),
        (
            format!("(lsp-position->char-offset (closed-pane) {position})"),
            "buffer: invalid buffer id ".to_owned(),
        ),
    ] {
        let text = refusal_on(&mut host, &mut editor, &call);
        assert!(text.starts_with(&expected), "{call}: {text}");
    }
}

#[test]
fn a_wire_range_converts_to_half_open_chars_and_an_end_past_the_document_is_false() {
    let mut host = editor_host();
    let mut editor = editor_with_an_emoji();
    editor.capabilities = Some(Arc::new(json!({})));
    let range = |end_line: usize, end_character: usize| {
        server(&json!({
            "start": {"line": 0, "character": 1},
            "end": {"line": end_line, "character": end_character},
        }))
    };
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(let ((r (lsp-range->char-range (open-pane) {})))
               (and (= (hashmap-ref r 'start-char) 1)
                    (= (hashmap-ref r 'end-char) 2)
                    (eq? (lsp-range->char-range (open-pane) {}) #f)))",
            range(0, 3),
            range(5, 0),
        ),
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(lsp-range->char-range (open-pane) (lsp-capabilities (open-server)))"
        ),
        format!("range: {NO_ENCODING}")
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut editor,
            "(lsp-range->char-range (open-pane) 5)"
        ),
        "range: expected a JSON handle 5"
    );
}

#[test]
fn a_label_offset_pair_names_the_slice_of_the_label_in_the_servers_units() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    assert_eq!(
        text_on(
            &mut host,
            &mut editor,
            &format!(
                "(lsp-label-offsets->text \"ab\u{1F600}cd\" {})",
                server(&json!([2, 4]))
            )
        )
        .as_deref(),
        Some("\u{1F600}")
    );
    for (call, expected) in [
        (
            format!("(lsp-label-offsets->text \"ab\" {})", server(&json!([1]))),
            "offsets must be a two-element (start end) array, got 1 element(s)",
        ),
        (
            format!(
                "(lsp-label-offsets->text \"ab\" {})",
                server(&json!([0, -1]))
            ),
            "offsets: expected a non-negative integer, got -1",
        ),
        (
            format!("(lsp-label-offsets->text 5 {})", server(&json!([0, 1]))),
            "label: expected a string 5",
        ),
        (
            "(lsp-label-offsets->text \"ab\" (json-parse \"[0,1]\"))".to_owned(),
            "offsets: not a value from an LSP server response: no encoding to decode a wire \
             position with",
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call),
            expected,
            "{call}"
        );
    }
}

#[test]
fn a_location_pairs_a_uri_with_a_server_range_and_keeps_the_ranges_encoding() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.capabilities = Some(Arc::new(json!({})));
    let range = json!({
        "start": {"line": 1, "character": 2},
        "end": {"line": 1, "character": 4},
    });
    let location = json!({"uri": "file:///a.rs", "range": range});
    let call = format!("(lsp-location \"file:///a.rs\" {})", server(&range));
    assert_eq!(
        notified(&mut host, &mut editor, &call),
        Params::Json(location.clone())
    );
    for (native, encoding) in [
        ("server-json", PositionEncoding::Utf16),
        ("utf8-server-json", PositionEncoding::Utf8),
    ] {
        editor.places = vec![LocationPlace::Skipped];
        editor.reads.borrow_mut().clear();
        run_on(
            &mut host,
            &mut editor,
            &format!(
                "(lsp-locations->places (list (lsp-location \"file:///a.rs\" ({native} {:?}))))",
                range.to_string()
            ),
        );
        assert_eq!(
            *editor.reads.borrow(),
            [Call::LspLocationPlaces(vec![(
                JsonHandle::server_for_test(location.clone(), encoding),
                encoding
            )])],
            "{native}"
        );
    }
    for (call, expected) in [
        (
            "(lsp-location 5 (lsp-capabilities (open-server)))".to_owned(),
            "uri: expected a string 5".to_owned(),
        ),
        (
            "(lsp-location \"u\" 5)".to_owned(),
            "range: expected a JSON handle 5".to_owned(),
        ),
        (
            "(lsp-location \"u\" (lsp-capabilities (open-server)))".to_owned(),
            format!("range: {NO_ENCODING}"),
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, &call),
            expected,
            "{call}"
        );
    }
}

/// The wire location of the character `character` of line `line` of `path`.
fn wire_location(path: &str, line: usize, character: usize) -> serde_json::Value {
    json!({
        "uri": format!("file://{path}"),
        "range": {
            "start": {"line": line, "character": character},
            "end": {"line": line, "character": character + 1},
        },
    })
}

/// A row the host decodes a location of `path` to.
fn canned_place(path: &str, line: usize, col: PlaceCol) -> LocationPlace {
    LocationPlace::Found(Place {
        path: path.to_owned(),
        line,
        col,
        location: JsonHandle::server_for_test(
            wire_location(path, line, 7),
            PositionEncoding::Utf16,
        ),
    })
}

/// `(list <handle>...)` of `count` server locations.
fn locations(count: usize) -> String {
    let each = server(&wire_location("/a.rs", 4, 7));
    format!("(list {})", vec![each; count].join(" "))
}

#[test]
fn locations_become_one_place_each_with_a_false_for_one_that_has_none() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let buffer = editor.first_buffer();
    editor.places = vec![
        canned_place("/a.rs", 4, PlaceCol::Wire { character: 7 }),
        LocationPlace::Skipped,
        canned_place(
            "/b.rs",
            9,
            PlaceCol::Grapheme {
                buffer,
                col: GraphemeCol::new(2),
            },
        ),
    ];
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(let ((places (lsp-locations->places {})))
               (let ((a (car places)) (c (caddr places)))
                 (and (= (length places) 3)
                      (equal? (hashmap-ref a 'path) \"/a.rs\")
                      (= (hashmap-ref a 'line) 4)
                      (= (hashmap-ref a 'grapheme-col-or-wire) 7)
                      (eq? (hashmap-ref a 'buffer) #f)
                      (eq? (cadr places) #f)
                      (equal? (hashmap-ref c 'path) \"/b.rs\")
                      (= (hashmap-ref c 'line) 9)
                      (= (hashmap-ref c 'grapheme-col-or-wire) 2)
                      (equal? (buffer-name (hashmap-ref c 'buffer)) \"*scratch*\"))))",
            locations(3)
        ),
    );
    assert_eq!(
        notified(
            &mut host,
            &mut editor,
            &format!(
                "(hashmap-ref (car (lsp-locations->places {})) 'location)",
                locations(1)
            )
        ),
        Params::Json(wire_location("/a.rs", 4, 7))
    );
}

#[test]
fn merged_places_drop_the_skipped_and_the_repeated_and_count_the_skipped() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    editor.places = vec![
        canned_place("/a.rs", 4, PlaceCol::Wire { character: 7 }),
        LocationPlace::Skipped,
        canned_place("/a.rs", 4, PlaceCol::Wire { character: 7 }),
        canned_place("/a.rs", 5, PlaceCol::Wire { character: 7 }),
    ];
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(let ((merged (lsp-locations->merged-places {})))
               (and (= (hashmap-ref merged 'skipped) 1)
                    (equal? (map (lambda (place) (hashmap-ref place 'line))
                                 (hashmap-ref merged 'places))
                            '(4 5))))",
            locations(4)
        ),
    );
}

#[test]
fn locations_are_a_proper_list_of_server_handles() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for name in ["lsp-locations->places", "lsp-locations->merged-places"] {
        for (call, expected) in [
            (format!("({name} 5)"), "locs: expected a proper list 5"),
            (
                format!("({name} (list 5))"),
                "locs: expected a JSON handle 5",
            ),
        ] {
            assert_eq!(
                refusal_on(&mut host, &mut editor, &call),
                expected,
                "{call}"
            );
        }
    }
}
