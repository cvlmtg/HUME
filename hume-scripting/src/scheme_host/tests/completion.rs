use hume_core::{
    AnswerEnd, FirstTab, HostToken, LspFeature, MatchKind, NamedPrefix, TriggerListener,
};
use hume_lsp::backend::ServerId;
use serde_json::json;

use super::editor::{editor_host, init_effects};
use super::*;
use crate::Effect;
use crate::host::{EmittedWord, PendingCompletionSource, PendingTarget, RankedCompletion};
use crate::testing::recording_host::{Call, RecordingHost};
use crate::types::TriggerScope;

const THREE: &str = "(lambda (id pane prefix) 1)";

/// The first line of the report of `source`, run as init code.
fn init_refusal(source: &str) -> String {
    init_refusal_on(&mut editor_host(), &mut RecordingHost::new(), source)
}

/// The source `source` registers, run as init code.
fn registered(source: &str) -> PendingCompletionSource {
    let mut editor = RecordingHost::new();
    let mut effects = init_effects(&mut editor, source);
    let Some(Effect::RegisterCompletionSource(source)) = effects.pop() else {
        panic!("a source registration is queued");
    };
    assert!(effects.is_empty(), "one registration: {effects:?}");
    source
}

/// What a script chose of a `'buffer` source: `#:match`, `#:priority`,
/// `#:resolve`, `#:token-chars` and whether it has a `#:cancel`.
fn choices(source: &PendingCompletionSource) -> (MatchKind, i64, bool, String, bool) {
    let PendingTarget::Buffer {
        priority,
        resolve,
        token_chars,
        ..
    } = &source.target
    else {
        panic!("a 'buffer source: {source:?}");
    };
    (
        source.match_kind,
        *priority,
        *resolve,
        token_chars.clone(),
        source.cancel.is_some(),
    )
}

#[test]
fn a_source_registers_with_the_defaults_of_each_keyword_it_leaves_out() {
    let source = registered(&format!(
        r#"(register-completion-source! "src" {THREE} #:target 'buffer)"#
    ));
    assert_eq!(source.name, "src");
    assert_eq!(
        choices(&source),
        (MatchKind::Fuzzy, 0, false, String::new(), false)
    );
}

#[test]
fn a_source_registers_with_each_keyword_it_is_given_and_the_other_keywords_default() {
    let fuzzy = MatchKind::Fuzzy;
    let cases = [
        (
            "#:match 'string",
            (
                MatchKind::String {
                    case_sensitive: true,
                },
                0,
                false,
                String::new(),
                false,
            ),
        ),
        (
            "#:match 'delegated",
            (MatchKind::Delegated, 0, false, String::new(), false),
        ),
        ("#:priority 3", (fuzzy, 3, false, String::new(), false)),
        ("#:priority -2", (fuzzy, -2, false, String::new(), false)),
        ("#:resolve #t", (fuzzy, 0, true, String::new(), false)),
        (
            r#"#:token-chars "-$""#,
            (fuzzy, 0, false, "-$".to_owned(), false),
        ),
        (
            "#:cancel (lambda (id) 1)",
            (fuzzy, 0, false, String::new(), true),
        ),
    ];
    for (keyword, expected) in cases {
        let source = registered(&format!(
            r#"(register-completion-source! "src" {THREE} #:target 'buffer {keyword})"#
        ));
        assert_eq!(choices(&source), expected, "{keyword}");
    }
}

#[test]
fn a_minibuf_source_registers_with_its_cancel_and_no_buffer_options() {
    let source = registered(&format!(
        r#"(register-completion-source! "src" {THREE} #:target 'minibuf #:match 'delegated
             #:cancel (lambda (id) 1))"#
    ));
    assert!(matches!(source.target, PendingTarget::Minibuf));
    assert_eq!(source.match_kind, MatchKind::Delegated);
    assert!(source.cancel.is_some());
}

#[test]
fn a_source_with_no_target_or_an_undeclared_keyword_is_refused_by_the_binder() {
    let missing = init_refusal(&format!(r#"(register-completion-source! "src" {THREE})"#));
    assert!(missing.starts_with("missing keyword argument"), "{missing}");
    assert!(missing.contains("#:target"), "{missing}");
    assert!(
        init_refusal(&format!(
            r#"(register-completion-source! "src" {THREE} #:target 'buffer #:nope 1)"#
        ))
        .contains("unknown keyword")
    );
}

#[test]
fn a_source_refuses_a_procedure_of_the_wrong_arity_and_a_value_outside_a_keywords_kind() {
    let call = |rest: &str| format!(r#"(register-completion-source! "src" {rest})"#);
    for (source, expected) in [
        (
            call("(lambda (a b) 1) #:target 'buffer"),
            "proc: expected a procedure that accepts 3 arguments",
        ),
        (
            call(&format!("{THREE} #:target 'buffer #:cancel (lambda () 1)")),
            "#:cancel: expected a procedure that accepts 1 argument",
        ),
        (
            call(&format!("{THREE} #:target 'both")),
            "#:target: expected 'buffer or 'minibuf",
        ),
        (
            call(&format!("{THREE} #:target 'buffer #:match 'loose")),
            "#:match: expected 'fuzzy, 'string, or 'delegated",
        ),
        (
            call(&format!("{THREE} #:target 'buffer #:priority 1.5")),
            "#:priority: expected an exact integer",
        ),
        (
            call(&format!("{THREE} #:target 'buffer #:resolve 1")),
            "#:resolve: expected a boolean",
        ),
        (
            call(&format!("{THREE} #:target 'buffer #:token-chars 5")),
            "#:token-chars: expected a string",
        ),
        (
            call(&format!("{THREE} #:target 'buffer #:token-chars \"- \"")),
            "#:token-chars: cannot contain whitespace or newline: ' '",
        ),
        (
            r#"(register-completion-source! " " "#.to_owned() + THREE + " #:target 'buffer)",
            "name: expected a string that is not blank",
        ),
    ] {
        let text = init_refusal(&source);
        assert!(text.starts_with(expected), "{source}: {text}");
    }
}

#[test]
fn a_minibuf_source_refuses_the_options_only_a_buffer_source_takes() {
    for (keyword, expected) in [
        (
            "#:priority 1",
            "#:priority: only a 'buffer source can set this",
        ),
        (
            "#:resolve #t",
            "#:resolve: only a 'buffer source can set this",
        ),
        (
            r#"#:token-chars "x""#,
            "#:token-chars: only a 'buffer source can set this",
        ),
    ] {
        assert_eq!(
            init_refusal(&format!(
                r#"(register-completion-source! "src" {THREE} #:target 'minibuf {keyword})"#
            )),
            expected
        );
    }
}

/// The call `source` made on the host.
fn emit(source: &str) -> Call {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    holds_on(&mut host, &mut editor, source);
    let [call] = <[Call; 1]>::try_from(std::mem::take(&mut editor.calls))
        .unwrap_or_else(|calls| panic!("one host call: {calls:?}"));
    call
}

fn emitted(
    id: HostToken,
    parts: Vec<serde_json::Value>,
    incomplete: bool,
    end: AnswerEnd,
    word: EmittedWord,
) -> Call {
    Call::CompletionEmit {
        id,
        parts,
        incomplete,
        end,
        word,
    }
}

#[test]
fn an_answer_gives_the_host_the_defaults_of_each_keyword_it_leaves_out() {
    assert_eq!(
        emit(r#"(completion-emit! 7 '("a" "b"))"#),
        emitted(
            HostToken::from_script(7),
            vec![json!("a"), json!("b")],
            false,
            AnswerEnd::Final,
            EmittedWord::default()
        )
    );
}

#[test]
fn an_answer_gives_the_host_each_keyword_it_is_given_and_the_rest_default() {
    let id = HostToken::from_script(3);
    let word = |span: Option<std::ops::Range<usize>>, prefix| EmittedWord { span, prefix };
    for (keyword, expected) in [
        (
            "#:incomplete #t",
            emitted(id, vec![], true, AnswerEnd::Final, EmittedWord::default()),
        ),
        (
            "#:more #t",
            emitted(id, vec![], false, AnswerEnd::More, EmittedWord::default()),
        ),
        (
            "#:span (hashmap (make-default-comparator) 'start-char 2 'end-char 5)",
            emitted(
                id,
                vec![],
                false,
                AnswerEnd::Final,
                word(Some(2..5), FirstTab::Common),
            ),
        ),
        (
            "#:span #f",
            emitted(id, vec![], false, AnswerEnd::Final, EmittedWord::default()),
        ),
        (
            "#:prefix #f",
            emitted(
                id,
                vec![],
                false,
                AnswerEnd::Final,
                word(None, FirstTab::Nothing),
            ),
        ),
        (
            "#:prefix #t",
            emitted(id, vec![], false, AnswerEnd::Final, EmittedWord::default()),
        ),
        (
            r#"#:prefix "ab""#,
            emitted(
                id,
                vec![],
                false,
                AnswerEnd::Final,
                word(
                    None,
                    FirstTab::Named(NamedPrefix::new("ab".to_owned()).expect("a prefix")),
                ),
            ),
        ),
    ] {
        assert_eq!(
            emit(&format!("(completion-emit! 3 '() {keyword})")),
            expected,
            "{keyword}"
        );
    }
}

#[test]
fn an_answer_with_no_invocation_names_none_and_takes_items_as_handles_or_data() {
    assert_eq!(
        emit(
            r#"(completion-emit! #f (list "a"
                                         (hashmap (make-default-comparator) 'label "b")
                                         (server-json "[{\"label\": \"c\"}]")
                                         '("d")))"#
        ),
        emitted(
            HostToken::NONE,
            vec![
                json!("a"),
                json!({"label": "b"}),
                json!([{"label": "c"}]),
                json!(["d"]),
            ],
            false,
            AnswerEnd::Final,
            EmittedWord::default()
        )
    );
}

#[test]
fn an_answer_refuses_what_is_no_invocation_item_or_keyword_value() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (source, expected) in [
        (
            r#"(completion-emit! "x" '())"#,
            r#"id: expected a non-negative exact integer "x""#,
        ),
        (
            "(completion-emit! 1 (list #t))",
            "items: expected a hashmap or JSON handle #t",
        ),
        ("(completion-emit! 1 5)", "items: expected a proper list 5"),
        (
            "(completion-emit! 1 '() #:more 1)",
            "#:more: expected a boolean 1",
        ),
        (
            "(completion-emit! 1 '() #:incomplete 'yes)",
            "#:incomplete: expected a boolean yes",
        ),
        (
            "(completion-emit! 1 '() #:prefix 5)",
            "#:prefix: expected a string, #t or #f 5",
        ),
        (
            "(completion-emit! 1 '() #:span 5)",
            "#:span: expected a hashmap with keys from 'start-char 'end-char 5",
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, source),
            expected,
            "{source}"
        );
    }
    assert!(
        refusal_on(
            &mut host,
            &mut editor,
            r#"(completion-emit! 1 '() #:prefix "")"#
        )
        .starts_with("#:prefix would blank the word")
    );
    assert!(
        refusal_on(&mut host, &mut editor, "(completion-emit! 1 '() #:nope 1)")
            .contains("unknown keyword")
    );
    assert!(editor.calls.is_empty(), "{:?}", editor.calls);
}

#[test]
fn the_ranked_view_is_asked_for_as_many_items_as_the_script_names() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let ranked = |label: &str, kind, detail: Option<&str>| RankedCompletion {
        label: label.to_owned(),
        kind,
        detail: detail.map(str::to_owned),
        source: "words".to_owned(),
    };
    editor.completion_items = vec![
        ranked("a", Some(3), Some("fn a()")),
        ranked("b", None, None),
    ];
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((top (completion-top 1)))
             (and (= (length top) 1)
                  (equal? (hashmap-ref (car top) 'label) "a")
                  (= (hashmap-ref (car top) 'kind) 3)
                  (equal? (hashmap-ref (car top) 'detail) "fn a()")
                  (equal? (hashmap-ref (car top) 'source) "words")))"#,
    );
    holds_on(
        &mut host,
        &mut editor,
        r#"(let ((plain (cadr (completion-top 2))))
             (and (eq? (hashmap-ref plain 'kind) #f)
                  (eq? (hashmap-ref plain 'detail) #f)))"#,
    );
    holds_on(&mut host, &mut editor, "(= (length (completion-top 5)) 2)");
    holds_on(&mut host, &mut editor, "(null? (completion-top 0))");
    assert_eq!(
        refusal_on(&mut host, &mut editor, "(completion-top -1)"),
        "n: expected a non-negative exact integer -1"
    );
}

#[test]
fn accepting_and_dismissing_reach_the_host() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    run_on(
        &mut host,
        &mut editor,
        "(completion-accept! 2) (completion-dismiss!)",
    );
    assert_eq!(
        editor.calls,
        [Call::CompletionAccept(2), Call::CompletionDismiss]
    );
    assert_eq!(
        refusal_on(&mut host, &mut editor, r#"(completion-accept! "x")"#),
        r#"idx: expected a non-negative exact integer "x""#
    );
}

/// The effect `source` queues, run as init code.
fn triggers(source: &str) -> (TriggerListener, TriggerScope, Vec<char>) {
    let mut editor = RecordingHost::new();
    let mut effects = init_effects(&mut editor, source);
    let Some(Effect::SetTriggers {
        listener,
        scope,
        chars,
    }) = effects.pop()
    else {
        panic!("a trigger setting is queued");
    };
    assert!(effects.is_empty(), "one setting: {effects:?}");
    (listener, scope, chars)
}

#[test]
fn the_language_trigger_setters_queue_their_listener_kind_with_the_language_scope() {
    for (call, listener) in [
        ("set-hook-triggers!", TriggerListener::Hook("src".into())),
        (
            "set-completion-triggers!",
            TriggerListener::Completion("src".into()),
        ),
    ] {
        assert_eq!(
            triggers(&format!(r#"({call} "rust" "src" '(#\. #\:))"#)),
            (
                listener,
                TriggerScope::Language("rust".to_owned()),
                vec!['.', ':']
            ),
            "{call}"
        );
        assert_eq!(
            triggers(&format!(r#"({call} "rust" "src" '())"#)).2,
            Vec::<char>::new()
        );
    }
}

#[test]
fn the_language_trigger_setters_take_every_buffer_as_a_star() {
    for (call, listener) in [
        ("set-hook-triggers!", TriggerListener::Hook("src".into())),
        (
            "set-completion-triggers!",
            TriggerListener::Completion("src".into()),
        ),
    ] {
        assert_eq!(
            triggers(&format!(r#"({call} "*" "src" '(#\/))"#)),
            (listener, TriggerScope::EveryBuffer, vec!['/']),
            "{call}"
        );
    }
}

#[test]
fn the_attachment_trigger_setters_queue_their_listener_kind_with_the_attachment_scope() {
    for (source, listener) in [
        (
            r#"(set-attachment-hook-triggers! (open-pane) "src" (open-server) 'completion '(#\.))"#,
            TriggerListener::Hook("src".into()),
        ),
        (
            r#"(set-attachment-completion-triggers! (open-pane) "src" (open-server) 'completion '(#\.))"#,
            TriggerListener::Completion("src".into()),
        ),
    ] {
        let mut host = editor_host();
        let mut editor = RecordingHost::new();
        let ran = run_session_on(&mut host, &mut editor, source);
        ran.outcome.expect("the setter returns");
        let [
            Effect::SetTriggers {
                listener: queued,
                scope,
                chars,
            },
        ] = ran.effects.as_slice()
        else {
            panic!("one setting: {:?}", ran.effects);
        };
        assert_eq!(*queued, listener, "{source}");
        assert_eq!(
            *scope,
            TriggerScope::Attachment {
                buffer: editor.first_buffer(),
                server: ServerId(4),
                feature: LspFeature::Completion,
            },
            "{source}"
        );
        assert_eq!(chars, &['.'], "{source}");
    }
}

#[test]
fn the_language_trigger_setters_run_in_a_command_body() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    let ran = run_session_on(
        &mut host,
        &mut editor,
        r#"(set-hook-triggers! "rust" "src" '(#\.))"#,
    );
    ran.outcome.expect("the setter returns");
    assert_eq!(ran.effects.len(), 1);
}

#[test]
fn a_trigger_setter_refuses_what_is_no_language_source_server_feature_or_character_list() {
    let mut host = editor_host();
    let mut editor = RecordingHost::new();
    for (source, expected) in [
        (
            r#"(set-hook-triggers! 5 "src" '())"#,
            "language: expected a string 5",
        ),
        (
            r#"(set-hook-triggers! "rust" "  " '())"#,
            r#"source: expected a string that is not blank "  ""#,
        ),
        (
            r#"(set-completion-triggers! "rust" "  " '())"#,
            r#"source: expected a string that is not blank "  ""#,
        ),
        (
            r#"(set-attachment-hook-triggers! (open-pane) "  " (open-server) 'completion '())"#,
            r#"source: expected a string that is not blank "  ""#,
        ),
        (
            r#"(set-attachment-completion-triggers! (open-pane) "  " (open-server) 'completion '())"#,
            r#"source: expected a string that is not blank "  ""#,
        ),
        (
            r#"(set-completion-triggers! "rust" "src" '(1))"#,
            "chars: expected a list of characters (1)",
        ),
        (
            r#"(set-completion-triggers! "rust" "src" "x")"#,
            r#"chars: expected a proper list "x""#,
        ),
        (
            r#"(set-attachment-hook-triggers! (open-pane) "src" "rust" 'completion '())"#,
            r#"server: expected a language server "rust""#,
        ),
    ] {
        assert_eq!(
            refusal_on(&mut host, &mut editor, source),
            expected,
            "{source}"
        );
    }
    let feature = refusal_on(
        &mut host,
        &mut editor,
        r#"(set-attachment-hook-triggers! (open-pane) "src" (open-server) 'nonsense '())"#,
    );
    assert!(
        feature.starts_with("feature: expected 'format"),
        "{feature}"
    );
    assert!(feature.ends_with("nonsense"), "{feature}");
}
