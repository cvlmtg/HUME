use std::sync::Arc;

use hume_core::{Count, HostToken, OptionValue, ServerName};
use hume_editing::hunk::ChangeHunk;
use hume_lsp::backend::ServerId;
use hume_platform::dirs::Dirs;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

use crate::json::{JsonHandle, WireOrigin};
use crate::testing::null_host::NullHost;
use crate::testing::test_support::default_pane;
use crate::types::LspErrKind;
use crate::{Callback, ScriptCall, ScriptValue, ScriptingHost};

/// Each kind the editor builds, with a Scheme test over `v` that holds for
/// the value a script should receive. Built with no host in reach.
fn editor_built() -> Vec<(&'static str, ScriptValue)> {
    let server = crate::ServerRef {
        id: ServerId(7),
        name: ServerName::parse("ra").expect("a valid server name"),
    };
    let json = |value| ScriptValue::Json {
        value: Arc::new(value),
        origin: WireOrigin::Local,
    };
    vec![
        ("(eq? v #t)", ScriptValue::Bool(true)),
        ("(and (integer? v) (= v 42))", ScriptValue::Int(42)),
        ("(char=? v #\\q)", ScriptValue::Char('q')),
        (
            r#"(and (string? v) (equal? v "text"))"#,
            ScriptValue::String("text".to_owned()),
        ),
        (
            r#"(and (list? v) (equal? v (list 1 "a")))"#,
            ScriptValue::List(vec![
                ScriptValue::Int(1),
                ScriptValue::String("a".to_owned()),
            ]),
        ),
        ("(null? v)", ScriptValue::List(Vec::new())),
        (
            r#"(and (= (hash-ref v 'a) 1) (equal? (hash-ref v 'b) "x"))"#,
            ScriptValue::Hash(vec![
                ("a", ScriptValue::Int(1)),
                ("b", ScriptValue::String("x".to_owned())),
            ]),
        ),
        (
            r#"(and (equal? (car v) "d") (= (cdr v) 2))"#,
            ScriptValue::Pair(
                Box::new(ScriptValue::String("d".to_owned())),
                Box::new(ScriptValue::Int(2)),
            ),
        ),
        (
            "(and (pane? v) (buffer-key v) #t)",
            ScriptValue::Pane(default_pane()),
        ),
        (
            r##"(equal? (to-string v) "#<lsp-server ra>")"##,
            ScriptValue::Server(server),
        ),
        ("(void? v)", json(serde_json::Value::Null)),
        (
            r#"(= (json-ref v "a") 1)"#,
            json(serde_json::json!({"a": 1})),
        ),
        ("(= v 5)", json(serde_json::json!(5))),
        ("(= v 9)", ScriptValue::Token(HostToken::from_script(9))),
        (
            r#"(and (equal? (hash-ref v 'kind) 'server)
                    (equal? (hash-ref v 'message) "boom")
                    (= (hash-ref v 'code) -32600))"#,
            ScriptValue::LspErr {
                kind: LspErrKind::Server,
                message: "boom".to_owned(),
                code: Some(-32600),
            },
        ),
        (
            "(and (symbol? v) (equal? v 'normal))",
            ScriptValue::Symbol("normal"),
        ),
        (
            r#"(and (equal? (json-ref v "a") 1)
                    (= (json-ref v "a") 1))"#,
            ScriptValue::JsonHandle(JsonHandle::new(serde_json::json!({"a": 1}))),
        ),
        (
            r#"(= (json-ref v 0) 7)"#,
            ScriptValue::JsonHandle(JsonHandle::new(serde_json::json!([7]))),
        ),
        (
            "(and (not (string? v)) (json-contains? v))",
            ScriptValue::JsonHandle(JsonHandle::new(serde_json::json!("label"))),
        ),
        (
            "(and (= (hash-ref v 'start-line) 3) (= (hash-ref v 'end-line) 5))",
            ScriptValue::LineRange(ExclusiveRange::new(
                ContentLine::new(3),
                ContentLine::new(5),
            )),
        ),
        ("(eq? v #f)", ScriptValue::ABSENT),
        ("(null? v)", ScriptValue::Hunks(vec![])),
        (
            r#"(and (list? v)
                    (= (length v) 2)
                    (= (hash-ref (car v) 'new-start-line) 4)
                    (equal? (hash-ref (car v) 'new-lines) (list "x")))"#,
            ScriptValue::Hunks(vec![hunk(4, "x"), hunk(9, "y")]),
        ),
        ("(eq? v #t)", ScriptValue::Setting(OptionValue::Bool(true))),
        ("(= v 4)", ScriptValue::Setting(OptionValue::Int(4))),
        (
            r#"(equal? v "soft")"#,
            ScriptValue::Setting(OptionValue::Str("soft".to_owned())),
        ),
        (
            r#"(equal? v (list "a" "b"))"#,
            ScriptValue::Setting(OptionValue::List(vec!["a".to_owned(), "b".to_owned()])),
        ),
        ("(= v 0)", ScriptValue::Count(Count::UNTYPED)),
        ("(= v 7)", ScriptValue::Count(Count::typed(7))),
        (
            r#"(and (equal? (hash-ref v 'stdout) "out")
                    (equal? (hash-ref v 'stderr) "err")
                    (eq? (hash-ref v 'exit) #f))"#,
            ScriptValue::Process {
                stdout: "out".to_owned(),
                stderr: "err".to_owned(),
                status: None,
            },
        ),
        (
            "(= (hash-ref v 'exit) 3)",
            ScriptValue::Process {
                stdout: String::new(),
                stderr: String::new(),
                status: Some(exit_status(3)),
            },
        ),
    ]
}

/// A hunk adding the line `text` at `line` of the new text.
fn hunk(line: usize, text: &str) -> ChangeHunk {
    ChangeHunk {
        old_start: ContentLine::new(line),
        new_start: ContentLine::new(line),
        old_lines: Vec::new(),
        new_lines: vec![text.to_owned()],
        words: None,
    }
}

/// The status of a process that exited with `code`.
#[cfg(unix)]
fn exit_status(code: i32) -> std::process::ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    // A wait status keeps the exit code in its second byte.
    std::process::ExitStatus::from_raw(code << 8)
}

/// The status of a process that exited with `code`.
#[cfg(windows)]
fn exit_status(code: u32) -> std::process::ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(code)
}

/// A callback that raises unless `test` holds for its one argument `v`.
fn checking(host: &mut ScriptingHost, test: &str) -> Callback {
    let source = format!(r#"(lambda (v) (if {test} #t (error "got" v)))"#);
    let proc = host
        .eval_source_for_value(&source, &mut NullHost)
        .expect("the check evaluates");
    Callback::of_user(proc)
}

#[test]
fn a_call_receives_each_editor_built_value_as_its_scheme_shape() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    for (test, value) in editor_built() {
        let call = ScriptCall::new(checking(&mut host, test), vec![value.clone()]);
        let result = host.run_script_calls(vec![call], &mut NullHost);
        assert!(result.is_ok(), "{value:?} fails {test}: {result:?}");
    }
}

#[test]
fn a_held_value_reaches_the_call_as_the_value_the_script_handed_over() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    host.eval_source("(define handed (list 1 2))", &mut NullHost)
        .expect("the definition evaluates");
    let handed = host
        .eval_source_for_value("handed", &mut NullHost)
        .expect("the variable reads");
    let call = ScriptCall::new(
        checking(&mut host, "(eq? v handed)"),
        vec![ScriptValue::Held(handed)],
    );

    let result = host.run_script_calls(vec![call], &mut NullHost);

    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn a_queued_call_builds_each_argument_once_and_none_it_holds() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let held = host
        .eval_source_for_value("(list 1)", &mut NullHost)
        .expect("the list evaluates");
    let proc = host
        .eval_source_for_value("(lambda args #t)", &mut NullHost)
        .expect("the proc evaluates");
    let callback = Callback::of_user(proc);
    let call = ScriptCall::new(
        callback,
        vec![
            ScriptValue::Int(1),
            ScriptValue::String("s".to_owned()),
            ScriptValue::Held(held),
            ScriptValue::Bool(false),
        ],
    );
    let before = host.converter.built();

    host.run_script_calls(vec![call], &mut NullHost)
        .expect("the call runs");

    assert_eq!(host.converter.built() - before, 3);
}

#[test]
fn a_render_call_builds_each_item_once() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let render = host
        .eval_source_for_value(
            "(lambda (rows budget) (map (lambda (row) \"r\") rows))",
            &mut NullHost,
        )
        .expect("the render proc evaluates");
    let render = Callback::of_user(render);
    let rows = (0..4)
        .map(|place| (place, ScriptValue::String(format!("item {place}"))))
        .collect();
    let before = host.converter.built();

    let rendered = host
        .render_rows(&render, rows, 10, None, &mut NullHost)
        .expect("the render call runs");

    assert_eq!(rendered.len(), 4);
    assert_eq!(host.converter.built() - before, 4);
}

#[test]
fn a_command_call_receives_its_arguments_as_scheme_values() {
    let mut host = ScriptingHost::for_testing(&Dirs::none());
    let mut store = crate::testing::null_host::CommandStoreHost::default();
    host.eval_source(
        r#"(define-command! "probe" "doc"
             (lambda (count extend)
               (if (and (= count 4) (eq? extend #f)) #t (error "got" count extend))))"#,
        &mut store,
    )
    .expect("the command defines");
    let args = vec![
        ScriptValue::Count(Count::typed(4)),
        ScriptValue::Bool(false),
    ];

    let result = host.call_script_cmd_by_name("probe", args, &mut store);

    assert!(result.is_ok(), "{result:?}");
}
