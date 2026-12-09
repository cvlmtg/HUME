//! Each handle type as an opaque value, on a bare interpreter.

use hume_core::{HostToken, PaneId, ServerName};
use hume_editing::text::BufferText;
use hume_lsp::backend::ServerId;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_scheme::{Heap, Interpreter, Opaque, PrintMode, Printed, Value, print};

use super::*;
use crate::json::JsonHandle;

/// What one handle type does as an opaque value.
struct Checked {
    /// The text `write` prints for the value.
    text: String,
    /// `(list (equal? a b) (eq? a b) <hashmap keyed by a, read by b> (equal? a other))`.
    identity: String,
}

fn written(heap: &Heap, value: Value) -> String {
    let mut out = String::new();
    let printed = print(heap, value, PrintMode::Write, &mut out, usize::MAX);
    assert!(matches!(printed, Printed::Whole));
    out
}

/// Runs `value`, a clone of it and `other` through Scheme.
fn check<T: Opaque + Clone>(value: T, other: T) -> Checked {
    let mut interpreter = Interpreter::new();
    interpreter
        .eval(
            &mut (),
            "setup",
            "(import (scheme base) (srfi 128) (srfi 146 hash))",
        )
        .unwrap_or_else(|_| panic!("the imports evaluate"));
    let procedure = {
        let evaluated = interpreter
            .eval(
                &mut (),
                "procedure",
                "(lambda (a b c) \
                   (list (equal? a b) (eq? a b) \
                         (hashmap-ref/default \
                           (hashmap (make-default-comparator) a 'found) b 'none) \
                         (equal? a c)))",
            )
            .unwrap_or_else(|_| panic!("the procedure evaluates"));
        let value = *evaluated.get();
        evaluated.root(value)
    };
    let [a, b, c] = [value.clone(), value, other]
        .map(|held| interpreter.make_rooted(|heap| heap.alloc_opaque(held)));
    let text = written(interpreter.heap(), interpreter.heap().rooted(&a));
    let outcome = interpreter
        .call(&mut (), &procedure, &[&a, &b, &c])
        .unwrap_or_else(|_| panic!("the procedure runs"));
    let identity = written(outcome.heap(), *outcome.get());
    Checked { text, identity }
}

#[test]
fn every_handle_prints_its_text_and_compares_by_content() {
    let [buffer, other_buffer] = hume_core::fresh_ids::<hume_core::BufferId, 2>();
    let [pane, other_pane] = hume_core::fresh_ids::<PaneId, 2>();
    let text = BufferText::from("0123456789\n");
    let range = |text: &BufferText, start, end| {
        text.covering(ExclusiveRange::new(
            CharOffset::new(start),
            CharOffset::new(end),
        ))
        .expect("the range holds a cluster")
    };
    let server = |id, name| ServerRef {
        id: ServerId(id),
        name: ServerName::parse(name).expect("a server name"),
    };
    let tokens = [HostToken::from_script(1), HostToken::from_script(2)];
    let mut timers = hume_core::TimerIds::default();
    let timer_ids = [timers.mint(), timers.mint()];

    let checked = [
        check(
            ScriptPane(PaneHandle::with_pane(buffer, pane)),
            ScriptPane(PaneHandle::with_pane(buffer, other_pane)),
        ),
        check(
            ScriptPane(PaneHandle::buffer_only(buffer)),
            ScriptPane(PaneHandle::buffer_only(other_buffer)),
        ),
        check(ScriptBufferKey(buffer), ScriptBufferKey(other_buffer)),
        check(server(1, "alpha"), server(2, "beta")),
        check(
            TimerHandle::new(timer_ids[0]),
            TimerHandle::new(timer_ids[1]),
        ),
        check(JobHandle::from_raw(3), JobHandle::from_raw(4)),
        check(SupersedeKey::from_raw(5), SupersedeKey::from_raw(6)),
        check(ParsedText(tokens[0]), ParsedText(tokens[1])),
        check(
            BufferGeneration {
                buffer,
                generation: 7,
            },
            BufferGeneration {
                buffer,
                generation: 8,
            },
        ),
        check(DocUri::new(buffer), DocUri::new(other_buffer)),
        check(
            DocPos::new(buffer, &text, CharOffset::new(3)),
            DocPos::new(buffer, &text, CharOffset::new(4)),
        ),
        check(
            DocRange::new(buffer, &text, range(&text, 2, 5)),
            DocRange::new(buffer, &text, range(&text, 1, 3)),
        ),
        check(
            JsonHandle::new(serde_json::json!({"a": [1, 2], "b": null})),
            JsonHandle::new(serde_json::json!([1])),
        ),
    ];

    for case in &checked {
        assert_eq!(case.identity, "(#t #f found #f)", "{}", case.text);
    }
    let texts: Vec<&str> = checked.iter().map(|case| case.text.as_str()).collect();
    insta::assert_debug_snapshot!(texts, @r##"
    [
        "#<pane buffer=4294967297 pane=4294967297>",
        "#<pane buffer=4294967297>",
        "#<buffer-key 4294967297>",
        "#<lsp-server alpha>",
        "#<timer 0>",
        "#<job 3>",
        "#<supersede-key 5>",
        "#<parsed-text 1>",
        "#<buffer-generation buffer=4294967297 7>",
        "#<doc-uri buffer=4294967297>",
        "#<doc-pos buffer=4294967297 offset=3>",
        "#<doc-range buffer=4294967297 2..5>",
        "#<json {\"a\":[1,2],\"b\":null}>",
    ]
    "##);
}

/// Handles of two kinds are never equal, whatever they hold.
#[test]
fn a_timer_and_a_job_with_one_id_are_not_equal() {
    let mut interpreter = Interpreter::new();
    interpreter
        .eval(&mut (), "setup", "(import (scheme base))")
        .unwrap_or_else(|_| panic!("the import evaluates"));
    let procedure = {
        let evaluated = interpreter
            .eval(&mut (), "procedure", "(lambda (a b) (equal? a b))")
            .unwrap_or_else(|_| panic!("the procedure evaluates"));
        let value = *evaluated.get();
        evaluated.root(value)
    };
    let timer = TimerHandle::new(hume_core::TimerIds::default().mint());
    let job = JobHandle::from_raw(timer.raw());
    let timer = interpreter.make_rooted(|heap| heap.alloc_opaque(timer));
    let job = interpreter.make_rooted(|heap| heap.alloc_opaque(job));
    let outcome = interpreter
        .call(&mut (), &procedure, &[&timer, &job])
        .unwrap_or_else(|_| panic!("the procedure runs"));
    assert!(matches!(*outcome.get(), Value::Bool(false)));
}
