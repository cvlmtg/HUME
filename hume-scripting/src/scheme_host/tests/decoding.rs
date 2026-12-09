use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};

use hume_editing::text::BufferText;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_scheme::{Arity, Error, LibraryNamePart, Native, Opaque};

use super::*;
use crate::builtins::ids::ScriptPane;
use crate::json::JsonHandle;
use crate::testing::test_support::{default_bid, default_pane};
use crate::types::{DocSpan, Params};
use crate::{DocPos, DocRange, DocUri};

/// Params a test native encoded. Two are equal when they are the same
/// encoding.
#[derive(Clone)]
struct Encoded {
    id: u64,
    params: Params,
}

impl PartialEq for Encoded {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Encoded {}

impl std::hash::Hash for Encoded {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Opaque for Encoded {
    fn write(&self, out: &mut String) {
        out.push_str("#<encoded>");
    }
}

const DIRECTIONS: &[(&str, i64)] = &[("up", 1), ("down", 2), ("left", 3)];

fn string(heap: &mut Heap, text: String) -> Value {
    Value::String(heap.alloc_string(text))
}

fn d_string(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let text = decode::string(heap, arguments[0], "text")?.into_owned();
    Ok(string(heap, text))
}

/// `(d-text v)`: [`decode::text`], which reads a string and no symbol.
fn d_text(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let text = decode::text(heap, arguments[0], "text")?.into_owned();
    Ok(string(heap, text))
}

fn d_symbol(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let name = decode::symbol(heap, arguments[0], "name")?.to_owned();
    Ok(Value::Symbol(heap.intern(&name)))
}

fn d_direction(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    decode::symbol_of(heap, arguments[0], "direction", DIRECTIONS).map(Value::Fixnum)
}

fn d_integer(_: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    decode::integer(arguments[0], "count").map(Value::Fixnum)
}

fn d_natural(_: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let n = decode::non_negative(arguments[0], "count")?;
    Ok(Value::Fixnum(n as i64))
}

fn d_boolean(_: &mut ScriptCtx<'_>, _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    decode::boolean(arguments[0], "flag").map(Value::Bool)
}

/// `(d-optional-string v)`: the symbol `absent` for `#f`, else the string.
fn d_optional_string(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = decode::optional(arguments[0], |value| {
        decode::string(heap, value, "text").map(Cow::into_owned)
    })?;
    Ok(match text {
        None => Value::Symbol(heap.intern("absent")),
        Some(text) => string(heap, text),
    })
}

fn d_path(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let path = decode::path(heap, arguments[0], "file")?;
    Ok(string(
        heap,
        path.to_str().expect("a UTF-8 path").to_owned(),
    ))
}

/// `(d-pane v)`: the pane `v` holds, as a new opaque value.
fn d_pane(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let pane = decode::opaque::<ScriptPane>(heap, arguments[0], "pane")?;
    Ok(heap.alloc_opaque(pane))
}

/// `(d-list v)`: the elements of the proper list `v`, reversed.
fn d_list(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let mut items = decode::list(heap, arguments[0], "items")?;
    items.reverse();
    Ok(heap.alloc_list(&items))
}

/// `(d-hashmap v)`: the entries of the hashmap `v` as an association list
/// of key strings, sorted by key.
fn d_hashmap(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let mut entries: Vec<(String, Value)> = decode::hashmap(heap, arguments[0], "table")?
        .into_iter()
        .map(|(key, value)| (key.text.into_owned(), value))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let pairs: Vec<Value> = entries
        .into_iter()
        .map(|(key, value)| {
            let key = string(heap, key);
            Value::Pair(heap.alloc_pair(key, value))
        })
        .collect();
    Ok(heap.alloc_list(&pairs))
}

/// `(d-params v)`: the params `v` encodes to, as an opaque value.
fn d_params(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    static ENCODINGS: AtomicU64 = AtomicU64::new(0);
    let params = decode::params(heap, arguments[0], "payload")?;
    let id = ENCODINGS.fetch_add(1, Ordering::Relaxed);
    Ok(heap.alloc_opaque(Encoded { id, params }))
}

fn make_doc_pos(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let text = BufferText::from("0123456789\n");
    Ok(heap.alloc_opaque(DocPos::new(default_bid(), &text, CharOffset::new(3))))
}

fn make_doc_range(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let text = BufferText::from("0123456789\n");
    let range = text
        .covering(ExclusiveRange::new(CharOffset::new(2), CharOffset::new(5)))
        .expect("the range holds a cluster");
    Ok(heap.alloc_opaque(DocRange::new(default_bid(), &text, range)))
}

fn make_doc_uri(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(heap.alloc_opaque(DocUri::new(default_bid())))
}

/// A host whose interaction environment imports the library `(test decode)`
/// of the natives above, and `(srfi 128)`.
fn decoding_host() -> SchemeHost {
    let (mut host, _) = host();
    host.interpreter.define_library(
        &[
            LibraryNamePart::Identifier("test".into()),
            LibraryNamePart::Identifier("decode".into()),
        ],
        &[
            Native::<ScriptEmbedding>::new("d-string", Arity::Exactly(1), d_string),
            Native::<ScriptEmbedding>::new("d-text", Arity::Exactly(1), d_text),
            Native::<ScriptEmbedding>::new("d-symbol", Arity::Exactly(1), d_symbol),
            Native::<ScriptEmbedding>::new("d-direction", Arity::Exactly(1), d_direction),
            Native::<ScriptEmbedding>::new("d-integer", Arity::Exactly(1), d_integer),
            Native::<ScriptEmbedding>::new("d-natural", Arity::Exactly(1), d_natural),
            Native::<ScriptEmbedding>::new("d-boolean", Arity::Exactly(1), d_boolean),
            Native::<ScriptEmbedding>::new(
                "d-optional-string",
                Arity::Exactly(1),
                d_optional_string,
            ),
            Native::<ScriptEmbedding>::new("d-path", Arity::Exactly(1), d_path),
            Native::<ScriptEmbedding>::new("d-pane", Arity::Exactly(1), d_pane),
            Native::<ScriptEmbedding>::new("d-list", Arity::Exactly(1), d_list),
            Native::<ScriptEmbedding>::new("d-hashmap", Arity::Exactly(1), d_hashmap),
            Native::<ScriptEmbedding>::new("d-params", Arity::Exactly(1), d_params),
            Native::<ScriptEmbedding>::new("make-doc-pos", Arity::Exactly(0), make_doc_pos),
            Native::<ScriptEmbedding>::new("make-doc-range", Arity::Exactly(0), make_doc_range),
            Native::<ScriptEmbedding>::new("make-doc-uri", Arity::Exactly(0), make_doc_uri),
        ],
    );
    host.eval(
        "import",
        "(import (test decode) (srfi 128))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the test library imports");
    host
}

/// The params `source` encodes to.
fn encoded(host: &mut SchemeHost, source: &str) -> Params {
    value_of(host, source, |heap, value| {
        heap.opaque::<Encoded>(value)
            .unwrap_or_else(|| panic!("{source} gives no encoding"))
            .params
            .clone()
    })
}

#[test]
fn a_string_decoder_reads_a_symbol_as_its_name() {
    let mut host = decoding_host();
    for source in [
        "(string=? (d-string 'name) \"name\")",
        "(string=? (d-optional-string 'name) \"name\")",
        "(string=? (d-text \"name\") \"name\")",
    ] {
        holds(&mut host, source);
    }
}

#[test]
fn a_decoder_accepts_its_kind_and_gives_the_value() {
    let mut host = decoding_host();
    for source in [
        r#"(string=? (d-string "héllo") "héllo")"#,
        r#"(eq? (d-symbol 'name) 'name)"#,
        "(= (d-direction 'down) 2)",
        "(= (d-integer -7) -7)",
        "(= (d-natural 0) 0)",
        "(= (d-natural 42) 42)",
        "(eq? (d-boolean #f) #f)",
        "(eq? (d-boolean #t) #t)",
        r#"(string=? (d-path "a/../b c/é") "a/../b c/é")"#,
        "(eq? (d-optional-string #f) 'absent)",
        r#"(string=? (d-optional-string "x") "x")"#,
        "(equal? (d-list '(1 2 3)) '(3 2 1))",
        "(equal? (d-list '()) '())",
    ] {
        holds(&mut host, source);
    }
    assert_holds(
        &mut host,
        "(lambda (p) (equal? (d-pane p) p))",
        vec![ScriptValue::Pane(default_pane())],
    );
}

#[test]
fn a_value_of_another_kind_is_refused_naming_the_parameter_with_the_value_as_irritant() {
    let mut host = decoding_host();
    for (source, expected) in [
        ("(d-string 5)", "text: expected a string 5"),
        ("(d-text 'x)", "text: expected a string x"),
        (r#"(d-symbol "x")"#, r#"name: expected a symbol "x""#),
        ("(d-integer 1.5)", "count: expected an exact integer 1.5"),
        ("(d-boolean 1)", "flag: expected a boolean 1"),
        ("(d-path 5)", "file: expected a string path 5"),
        ("(d-optional-string 5)", "text: expected a string 5"),
        ("(d-optional-string '(a))", "text: expected a string (a)"),
        ("(d-pane \"x\")", r#"pane: expected a pane "x""#),
    ] {
        assert_eq!(refusal(&mut host, source), expected, "{source}");
    }
    let other_handle = refusal(&mut host, "(d-pane (make-doc-uri))");
    assert!(
        other_handle.starts_with("pane: expected a pane #<doc-uri "),
        "{other_handle}"
    );
}

#[test]
fn a_symbol_outside_the_set_is_refused_with_the_names_of_the_set() {
    let mut host = decoding_host();
    for source in ["(d-direction 'sideways)", "(d-direction 5)"] {
        let line = refusal(&mut host, source);
        assert!(
            line.starts_with("direction: expected 'up, 'down, or 'left "),
            "{line}"
        );
    }
    assert_eq!(
        refusal(&mut host, "(d-direction 'sideways)"),
        "direction: expected 'up, 'down, or 'left sideways"
    );
}

#[test]
fn a_negative_integer_is_refused_as_a_non_negative_one() {
    let mut host = decoding_host();
    assert_eq!(
        refusal(&mut host, "(d-natural -3)"),
        "count: expected a non-negative exact integer -3"
    );
}

#[test]
fn an_improper_or_circular_list_is_refused() {
    let mut host = decoding_host();
    assert_eq!(
        refusal(&mut host, "(d-list '(1 . 2))"),
        "items: expected a proper list (1 . 2)"
    );
    let circular = refusal(
        &mut host,
        "(let ((l (list 1 2))) (set-cdr! (cdr l) l) (d-list l))",
    );
    assert!(
        circular.starts_with("items: expected a proper list "),
        "{circular}"
    );
    assert!(refusal(&mut host, "(d-list 5)").starts_with("items: expected a proper list 5"));
}

#[test]
fn a_hashmap_of_another_comparator_reads_with_symbol_and_string_keys() {
    let mut host = decoding_host();
    let other = "(make-comparator (lambda (x) #t) equal? #f (lambda (x) 0))";
    holds(
        &mut host,
        &format!(
            r#"(equal? (d-hashmap (hashmap {other} 'b 2 "a" 1))
                       '(("a" . 1) ("b" . 2)))"#
        ),
    );
    holds(
        &mut host,
        "(equal? (d-hashmap (hashmap (make-default-comparator) 'k 1)) '((\"k\" . 1)))",
    );
    let number_key = refusal(
        &mut host,
        &format!("(d-hashmap (hashmap {other} 'a 1 5 2))"),
    );
    assert!(
        number_key.starts_with("table: expected a hashmap with symbol or string keys "),
        "{number_key}"
    );
    assert!(
        refusal(&mut host, "(d-hashmap '((a . 1)))")
            .starts_with("table: expected a hashmap with symbol or string keys ((a . 1))")
    );
}

#[test]
fn scheme_data_encodes_to_the_json_written_by_hand() {
    let mut host = decoding_host();
    let params = encoded(
        &mut host,
        r#"(let ((c (make-default-comparator)))
             (d-params (hashmap c
               'name "x"
               'items (list 1 "a" 2.5 #t #f (list))
               'nested (hashmap c "k" (list 'v 'null)))))"#,
    );
    assert_eq!(
        params,
        Params::Json(serde_json::json!({
            "name": "x",
            "items": [1, "a", 2.5, true, false, []],
            "nested": { "k": ["v", null] },
        }))
    );
}

#[test]
fn json_decoded_and_encoded_again_is_the_same_json() {
    let mut host = decoding_host();
    for text in [
        r#"{"k":[1,2.5,"s",null,true,{"z":[]}],"e":{},"s":"héllo"}"#,
        "[]",
        "[[1],[[2]]]",
        r#""text""#,
        "-4",
        "null",
    ] {
        let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
        let params = encoded(
            &mut host,
            &format!("(d-params (decode-json \"{escaped}\"))"),
        );
        let expected: serde_json::Value = serde_json::from_str(text).expect("valid JSON");
        assert_eq!(params, Params::Json(expected), "{text}");
    }
}

#[test]
fn a_symbol_encodes_to_its_name_and_null_to_null() {
    let mut host = decoding_host();
    assert_eq!(
        encoded(&mut host, "(d-params 'null)"),
        Params::Json(serde_json::Value::Null)
    );
    assert_eq!(
        encoded(&mut host, "(d-params 'foo)"),
        Params::Json(serde_json::json!("foo"))
    );
}

#[test]
fn a_value_with_no_json_form_is_refused_naming_its_kind() {
    let mut host = decoding_host();
    for (source, kind) in [
        ("(d-params +inf.0)", "a non-finite number"),
        ("(d-params +nan.0)", "a non-finite number"),
        ("(d-params (lambda (x) x))", "a procedure"),
        ("(d-params (list 1 (vector 2)))", "a vector"),
        ("(d-params (list 'a #\\x))", "a character"),
        ("(d-params (d-params 1))", "an opaque value"),
    ] {
        let line = refusal(&mut host, source);
        assert!(
            line.starts_with(&format!("payload: cannot convert {kind} to JSON")),
            "{source}: {line}"
        );
    }
}

#[test]
fn a_hashmap_key_that_is_no_symbol_or_string_is_refused_when_encoding() {
    let mut host = decoding_host();
    let line = refusal(
        &mut host,
        "(d-params (hashmap (make-default-comparator) 5 2))",
    );
    assert!(
        line.starts_with("payload: expected a hashmap with symbol or string keys "),
        "{line}"
    );
}

#[test]
fn a_list_that_contains_itself_is_refused() {
    let mut host = decoding_host();
    let through_car = refusal(
        &mut host,
        "(let ((l (list 1 2))) (set-car! l l) (d-params l))",
    );
    assert!(
        through_car.starts_with("payload: cannot convert a value nested deeper than 127 levels"),
        "{through_car}"
    );
    let through_cdr = refusal(
        &mut host,
        "(let ((l (list 1 2))) (set-cdr! (cdr l) l) (d-params l))",
    );
    assert!(
        through_cdr.starts_with("payload: cannot convert an improper or circular list to JSON"),
        "{through_cdr}"
    );
}

#[test]
fn nesting_is_refused_where_serde_json_stops_parsing() {
    let mut host = decoding_host();
    for depth in [126, 127, 128, 129] {
        let nested = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        let parses = serde_json::from_str::<serde_json::Value>(&nested).is_ok();
        let source = format!(
            "(d-params (let loop ((n {depth}) (v '())) (if (= n 1) v (loop (- n 1) (list v)))))"
        );
        let result = host.eval("depth", &source, 1000, &mut NullHost).outcome;
        assert_eq!(result.is_ok(), parses, "nesting of {depth}");
    }
}

#[test]
fn a_boolean_as_the_whole_argument_is_refused_and_a_nested_one_encodes() {
    let mut host = decoding_host();
    assert_eq!(
        refusal(&mut host, "(d-params #t)"),
        "payload: expected a hashmap or JSON handle #t"
    );
    assert_eq!(
        refusal(&mut host, "(d-params #f)"),
        "payload: expected a hashmap or JSON handle #f"
    );
    assert_eq!(
        encoded(&mut host, "(d-params (list #t #f))"),
        Params::Json(serde_json::json!([true, false]))
    );
}

#[test]
fn a_document_span_the_editor_hands_over_decodes_to_the_same_span() {
    let mut host = decoding_host();
    let text = BufferText::from("0123456789\n");
    let range = text
        .covering(ExclusiveRange::new(CharOffset::new(2), CharOffset::new(5)))
        .expect("the range holds a cluster");
    for span in [
        DocSpan::Uri(DocUri::new(default_bid())),
        DocSpan::Pos(DocPos::new(default_bid(), &text, CharOffset::new(3))),
        DocSpan::Range(DocRange::new(default_bid(), &text, range)),
    ] {
        let callback = captured(&mut host, 1, "d-params");
        let result = host
            .call(
                ScriptCall::new(callback, vec![ScriptValue::Doc(span)]),
                1000,
                &mut NullHost,
            )
            .outcome
            .expect("the call returns");
        let params = read_rooted(&host, &result, |heap, value| {
            heap.opaque::<Encoded>(value)
                .expect("an encoding")
                .params
                .clone()
        });
        assert_eq!(params, Params::Doc(span));
    }
}

#[test]
fn a_handle_encodes_to_its_json_and_a_position_to_a_document_span() {
    let mut host = decoding_host();
    let callback = captured(&mut host, 1, "d-params");
    let handle = JsonHandle::new(serde_json::json!({"a": [1, 2]}));
    let params = host
        .call(
            ScriptCall::new(callback, vec![ScriptValue::JsonHandle(handle)]),
            1000,
            &mut NullHost,
        )
        .outcome
        .expect("the call returns");
    let encoded_handle = read_rooted(&host, &params, |heap, value| {
        heap.opaque::<Encoded>(value)
            .expect("an encoding")
            .params
            .clone()
    });
    assert_eq!(
        encoded_handle,
        Params::Json(serde_json::json!({"a": [1, 2]}))
    );

    host.eval("pos", "(define pos (make-doc-pos))", 1000, &mut NullHost)
        .outcome
        .expect("the position is made");
    let pos = value_of(&mut host, "pos", |heap, value| {
        *heap.opaque::<DocPos>(value).expect("a position")
    });
    assert_eq!(
        encoded(&mut host, "(d-params pos)"),
        Params::Doc(DocSpan::Pos(pos))
    );
    host.eval(
        "range",
        "(define range (make-doc-range))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the range is made");
    let range = value_of(&mut host, "range", |heap, value| {
        *heap.opaque::<DocRange>(value).expect("a range")
    });
    assert_eq!(
        encoded(&mut host, "(d-params range)"),
        Params::Doc(DocSpan::Range(range))
    );
    assert_eq!(
        encoded(&mut host, "(d-params (list (make-doc-uri)))"),
        Params::Array(vec![Params::Doc(DocSpan::Uri(DocUri::new(default_bid())))])
    );
    assert_eq!(
        encoded(&mut host, "(d-params (list pos 'a))"),
        Params::Array(vec![
            Params::Doc(DocSpan::Pos(pos)),
            Params::Json(serde_json::json!("a"))
        ])
    );
}
