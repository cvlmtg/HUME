use std::sync::Arc;

use hume_core::{Count, HostToken, OptionValue, ServerName};
use hume_editing::hunk::{ChangeHunk, LineSpan, WordSpans};
use hume_lsp::backend::ServerId;
use hume_rope::column::CharCol;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use super::*;
use crate::json::{JsonHandle, WireOrigin};
use crate::testing::test_support::{default_pane, default_pane_with_pane, exit_status};
use crate::types::LspErrKind;

fn json(value: serde_json::Value) -> ScriptValue {
    ScriptValue::Json {
        value: Arc::new(value),
        origin: WireOrigin::Local,
    }
}

#[test]
fn scalars_lists_and_pairs_cross_as_their_scheme_values() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r#"(lambda (b n c s l p t)
             (and (eq? b #t) (= n -5) (char=? c #\x) (string=? s "héllo")
                  (equal? l (list 1 "a" (list)))
                  (equal? p (list 1 2)) (= t 9)))"#,
        vec![
            ScriptValue::Bool(true),
            ScriptValue::Int(-5),
            ScriptValue::Char('x'),
            ScriptValue::String("héllo".into()),
            ScriptValue::List(vec![
                ScriptValue::Int(1),
                ScriptValue::String("a".into()),
                ScriptValue::List(vec![]),
            ]),
            ScriptValue::Pair(
                Box::new(ScriptValue::Int(1)),
                Box::new(ScriptValue::List(vec![ScriptValue::Int(2)])),
            ),
            ScriptValue::Token(HostToken::from_script(9)),
        ],
    );
    assert_holds(
        &mut host,
        "(lambda (p) (and (pair? p) (not (list? p)) (= (car p) 1) (= (cdr p) 2)))",
        vec![ScriptValue::Pair(
            Box::new(ScriptValue::Int(1)),
            Box::new(ScriptValue::Int(2)),
        )],
    );
}

#[test]
fn a_hash_is_a_hashmap_with_symbol_keys_and_a_symbol_is_the_interned_symbol() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r#"(lambda (h s)
             (and (hashmap? h)
                  (string=? (hashmap-ref h 'name) "x")
                  (= (hashmap-ref h 'n) 3)
                  (eq? s 'normal)))"#,
        vec![
            ScriptValue::Hash(vec![
                ("name", ScriptValue::String("x".into())),
                ("n", ScriptValue::Int(3)),
            ]),
            ScriptValue::Symbol("normal"),
        ],
    );
}

#[test]
fn a_string_keyed_hash_is_a_hashmap_read_with_a_string_key() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r#"(lambda (h)
             (and (hashmap? h)
                  (= (hashmap-ref h "n") 3)
                  (string=? (hashmap-ref (hashmap-ref h "inner") "k") "v")
                  (not (hashmap-contains? h 'n))))"#,
        vec![ScriptValue::StringKeyed(vec![
            ("n", ScriptValue::Int(3)),
            (
                "inner",
                ScriptValue::StringKeyed(vec![("k", ScriptValue::String("v".into()))]),
            ),
        ])],
    );
}

#[test]
fn a_held_value_is_the_value_itself_at_every_depth() {
    let (mut host, _) = host();
    host.eval(
        "define",
        "(define original (list 1 2))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the definition evaluates");
    let original = host
        .eval("read", "original", 1000, &mut NullHost)
        .outcome
        .expect("it reads");
    assert_holds(
        &mut host,
        "(lambda (h l m)
           (and (eq? h original) (eq? (car l) original)
                (eq? (hashmap-ref m 'k) original)))",
        vec![
            ScriptValue::Held(original.clone()),
            ScriptValue::List(vec![ScriptValue::Held(original.clone())]),
            ScriptValue::Hash(vec![("k", ScriptValue::Held(original))]),
        ],
    );
}

#[test]
fn equal_handles_are_equal_and_not_the_same_object() {
    let (mut host, _) = host();
    let server = || crate::ServerRef {
        id: ServerId(7),
        name: ServerName::parse("ra").expect("a valid server name"),
    };
    let handle = || JsonHandle::new(serde_json::json!({"a": 1}));
    let pairs = [
        [
            ScriptValue::Pane(default_pane()),
            ScriptValue::Pane(default_pane()),
        ],
        [
            ScriptValue::Pane(default_pane_with_pane()),
            ScriptValue::Pane(default_pane_with_pane()),
        ],
        [ScriptValue::Server(server()), ScriptValue::Server(server())],
        [
            ScriptValue::JsonHandle(handle()),
            ScriptValue::JsonHandle(handle()),
        ],
    ];
    for pair in pairs {
        assert_holds(
            &mut host,
            "(lambda (a b) (and (equal? a b) (not (eq? a b))))",
            pair.to_vec(),
        );
    }
}

#[test]
fn an_lsp_error_is_a_hashmap_with_a_code_only_for_a_server_error() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r#"(lambda (e)
             (and (eq? (hashmap-ref e 'kind) 'server)
                  (string=? (hashmap-ref e 'message) "boom")
                  (= (hashmap-ref e 'code) -32600)))"#,
        vec![ScriptValue::LspErr {
            kind: LspErrKind::Server,
            message: "boom".into(),
            code: Some(-32600),
        }],
    );
    assert_holds(
        &mut host,
        r#"(lambda (e)
             (and (eq? (hashmap-ref e 'kind) 'stopped)
                  (string=? (hashmap-ref e 'message) "gone")
                  (not (hashmap-contains? e 'code))))"#,
        vec![ScriptValue::LspErr {
            kind: LspErrKind::Stopped,
            message: "gone".into(),
            code: None,
        }],
    );
}

#[test]
fn a_process_is_a_hashmap_whose_exit_is_the_code_or_false() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r#"(lambda (p)
             (and (string=? (hashmap-ref p 'stdout) "out")
                  (string=? (hashmap-ref p 'stderr) "err")
                  (= (hashmap-ref p 'exit) 3)))"#,
        vec![ScriptValue::Process {
            stdout: "out".into(),
            stderr: "err".into(),
            status: Some(exit_status(3)),
        }],
    );
    assert_holds(
        &mut host,
        "(lambda (p) (eq? (hashmap-ref p 'exit) #f))",
        vec![ScriptValue::Process {
            stdout: String::new(),
            stderr: String::new(),
            status: None,
        }],
    );
}

#[test]
fn a_line_range_has_its_start_and_end_line() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        "(lambda (r) (and (= (hashmap-ref r 'start-line) 3) (= (hashmap-ref r 'end-line) 5)))",
        vec![ScriptValue::LineRange(ExclusiveRange::new(
            ContentLine::new(3),
            ContentLine::new(5),
        ))],
    );
}

#[test]
fn a_char_range_has_its_start_and_end_char() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        "(lambda (r) (and (= (hashmap-ref r 'start-char) 7) (= (hashmap-ref r 'end-char) 12)))",
        vec![ScriptValue::CharRange(ExclusiveRange::new(
            CharOffset::new(7),
            CharOffset::new(12),
        ))],
    );
}

fn hunk(words: Option<WordSpans>) -> ChangeHunk {
    ChangeHunk {
        old_start: ContentLine::new(2),
        new_start: ContentLine::new(4),
        old_lines: vec!["a".into(), "b".into()],
        new_lines: vec!["c".into()],
        words,
    }
}

#[test]
fn a_hunk_has_its_lines_and_its_words_or_false() {
    let (mut host, _) = host();
    let words = WordSpans {
        old: vec![LineSpan {
            line: ContentLine::new(3),
            start: CharCol::new(1),
            end: CharCol::new(5),
        }],
        new: vec![ExclusiveRange::new(CharOffset::new(7), CharOffset::new(9))],
    };
    assert_holds(
        &mut host,
        r#"(lambda (hunks)
             (let ((plain (car hunks)) (worded (cadr hunks)))
               (and (= (hashmap-ref plain 'old-start-line) 2)
                    (= (hashmap-ref plain 'old-end-line) 4)
                    (= (hashmap-ref plain 'new-start-line) 4)
                    (= (hashmap-ref plain 'new-end-line) 5)
                    (equal? (hashmap-ref plain 'old-lines) (list "a" "b"))
                    (equal? (hashmap-ref plain 'new-lines) (list "c"))
                    (eq? (hashmap-ref plain 'words) #f)
                    (let* ((w (hashmap-ref worded 'words))
                           (old (car (hashmap-ref w 'old)))
                           (new (car (hashmap-ref w 'new))))
                      (and (= (hashmap-ref old 'line) 3)
                           (= (hashmap-ref old 'start-char-col) 1)
                           (= (hashmap-ref old 'end-char-col) 5)
                           (= (hashmap-ref new 'start-char) 7)
                           (= (hashmap-ref new 'end-char) 9))))))"#,
        vec![ScriptValue::Hunks(vec![hunk(None), hunk(Some(words))])],
    );
}

#[test]
fn a_setting_crosses_as_its_kind() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r#"(lambda (b n s l m)
             (and (eq? b #t) (= n 4) (string=? s "soft")
                  (equal? l (list "a" "b"))
                  (equal? (hashmap-ref m 'left) (list "x"))
                  (equal? (hashmap-ref m 'center) (list))
                  (equal? (hashmap-ref m 'right) (list "y" "z"))))"#,
        vec![
            ScriptValue::Setting(OptionValue::Bool(true)),
            ScriptValue::Setting(OptionValue::Int(4)),
            ScriptValue::Setting(OptionValue::Str("soft".into())),
            ScriptValue::Setting(OptionValue::List(vec!["a".into(), "b".into()])),
            ScriptValue::Setting(OptionValue::Sections(hume_core::StatuslineSections {
                left: vec!["x".into()],
                center: vec![],
                right: vec!["y".into(), "z".into()],
            })),
        ],
    );
}

#[test]
fn a_count_is_zero_when_not_typed() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        "(lambda (none typed) (and (= none 0) (= typed 7)))",
        vec![
            ScriptValue::Count(Count::UNTYPED),
            ScriptValue::Count(Count::typed(7)),
        ],
    );
}

#[test]
fn a_null_value_is_the_symbol_null() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        "(lambda (v) (eq? v 'null))",
        vec![ScriptValue::Null],
    );
}

#[test]
fn external_json_crosses_as_a_handle_for_a_container_and_as_itself_for_a_scalar() {
    let (mut host, _) = host();
    assert_holds(
        &mut host,
        r##"(lambda (container scalar null-value)
             (let ((port (open-output-string)))
               (write container port)
               (and (string=? (get-output-string port) "#<json {\"a\":1}>")
                    (= scalar 5)
                    (eq? null-value 'null))))"##,
        vec![
            json(serde_json::json!({"a": 1})),
            json(serde_json::json!(5)),
            json(serde_json::Value::Null),
        ],
    );
}

/// Whether `source`, which reads its decoded JSON as `v`, holds.
fn decoded_holds(host: &mut SchemeHost, text: &str, test: &str) {
    let source = format!("(let ((v (decode-json {text:?}))) {test})");
    let holds = value_of(host, &source, |_, value| matches!(value, Value::Bool(true)));
    assert!(holds, "{text} does not satisfy {test}");
}

#[test]
fn json_decodes_to_scheme_data() {
    let (mut host, _) = host();
    decoded_holds(&mut host, "null", "(eq? v 'null)");
    decoded_holds(&mut host, "true", "(eq? v #t)");
    decoded_holds(&mut host, "-7", "(= v -7)");
    decoded_holds(&mut host, "\"s\"", r#"(string=? v "s")"#);
    decoded_holds(&mut host, "1.5", "(and (inexact? v) (= v 1.5))");
    decoded_holds(
        &mut host,
        "18446744073709551615",
        "(and (inexact? v) (= v 18446744073709551616.0))",
    );
    decoded_holds(&mut host, "[1, null]", "(equal? v (list 1 'null))");
    decoded_holds(
        &mut host,
        r#"{"a.b": [true], "c": {"d": 2}}"#,
        r#"(and (hashmap? v)
                (equal? (hashmap-ref v "a.b") (list #t))
                (= (hashmap-ref (hashmap-ref v "c") "d") 2))"#,
    );
}
