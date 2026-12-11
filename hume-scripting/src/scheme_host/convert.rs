//! A [`ScriptValue`] as the interpreter's value, and external JSON as
//! Scheme data.
//!
//! A value with named parts that a script receives is a hashmap over the
//! default comparator, with symbol keys, or string keys where it mirrors a
//! JSON object.

use hume_core::OptionValue;
use hume_editing::hunk::{ChangeHunk, LineSpan, WordSpans};
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_scheme::{Heap, Value};

use crate::ids::ScriptPane;
use crate::json::{Crossing, cross_root};
use crate::procedures::shapes::{
    END_CHAR, END_CHAR_COL, END_LINE, START_CHAR, START_CHAR_COL, START_LINE,
};
use crate::rooted::Held;
use crate::types::DocSpan;
use crate::{Rooted, ScriptValue};

/// What a script sees where there is no value: `#f`, as
/// [`ScriptValue::ABSENT`] is.
pub(super) const ABSENT: Value = Value::Bool(false);

/// `value` in `heap`. A `Held` value is read from its root, which the
/// conversion drops, so the caller roots the result before a collection can
/// run.
pub(super) fn script_value(heap: &mut Heap, value: ScriptValue) -> Value {
    match value {
        ScriptValue::Bool(b) => Value::Bool(b),
        ScriptValue::Int(n) => Value::Fixnum(n),
        ScriptValue::Char(c) => Value::Char(c),
        ScriptValue::String(s) => string(heap, s),
        ScriptValue::List(items) => {
            let items: Vec<Value> = items
                .into_iter()
                .map(|item| script_value(heap, item))
                .collect();
            heap.alloc_list(&items)
        }
        ScriptValue::Hash(entries) => {
            let entries: Vec<(Value, Value)> = entries
                .into_iter()
                .map(|(key, value)| {
                    let value = script_value(heap, value);
                    (Value::Symbol(heap.intern(key)), value)
                })
                .collect();
            heap.alloc_hashmap(&entries)
        }
        ScriptValue::StringKeyed(entries) => {
            let entries: Vec<(Value, Value)> = entries
                .into_iter()
                .map(|(key, value)| (string(heap, key.to_owned()), script_value(heap, value)))
                .collect();
            heap.alloc_hashmap(&entries)
        }
        ScriptValue::Pair(car, cdr) => {
            let car = script_value(heap, *car);
            let cdr = script_value(heap, *cdr);
            Value::Pair(heap.alloc_pair(car, cdr))
        }
        ScriptValue::Pane(pane) => heap.alloc_opaque(ScriptPane(pane)),
        ScriptValue::Server(server) => heap.alloc_opaque(server),
        ScriptValue::Doc(DocSpan::Uri(uri)) => heap.alloc_opaque(uri),
        ScriptValue::Doc(DocSpan::Pos(pos)) => heap.alloc_opaque(pos),
        ScriptValue::Doc(DocSpan::Range(range)) => heap.alloc_opaque(range),
        ScriptValue::Json { value, origin } => crossing(heap, cross_root(&value, origin)),
        ScriptValue::Null => Value::Symbol(heap.intern("null")),
        ScriptValue::Token(token) => Value::Fixnum(token.raw() as i64),
        ScriptValue::LspErr {
            kind,
            message,
            code,
        } => {
            let kind = Value::Symbol(heap.intern(kind.name()));
            let message = string(heap, message);
            let mut entries = vec![("kind", kind), ("message", message)];
            if let Some(code) = code {
                entries.push(("code", Value::Fixnum(code)));
            }
            hashmap(heap, entries)
        }
        ScriptValue::Process {
            stdout,
            stderr,
            status,
        } => {
            let stdout = string(heap, stdout);
            let stderr = string(heap, stderr);
            let exit = status
                .and_then(|status| status.code())
                .map_or(ABSENT, |code| Value::Fixnum(code.into()));
            hashmap(
                heap,
                [("stdout", stdout), ("stderr", stderr), ("exit", exit)],
            )
        }
        ScriptValue::Symbol(name) => Value::Symbol(heap.intern(name)),
        ScriptValue::JsonHandle(handle) => heap.alloc_opaque(handle),
        ScriptValue::CharRange(range) => char_range(heap, range),
        ScriptValue::LineRange(range) => hashmap(
            heap,
            [
                (START_LINE, integer(range.start.index())),
                (END_LINE, integer(range.end.index())),
            ],
        ),
        ScriptValue::Hunks(hunks) => {
            let hunks: Vec<Value> = hunks
                .into_iter()
                .map(|hunk| self::hunk(heap, hunk))
                .collect();
            heap.alloc_list(&hunks)
        }
        ScriptValue::Setting(value) => setting(heap, value),
        ScriptValue::Count(count) => integer(if count.is_typed() { count.get() } else { 0 }),
        ScriptValue::Held(held) => self::held(heap, &held),
    }
}

/// The value `held` holds, in `heap`: the one a script handed over, or the
/// one a test's stand-in spells.
pub(super) fn held(heap: &mut Heap, held: &Rooted) -> Value {
    match held.held() {
        Held::Root(root) => heap.rooted(root),
        #[cfg(any(test, feature = "test-util"))]
        Held::Data(value) => script_value(heap, value.clone()),
    }
}

/// How external JSON crosses: a container as a handle, a scalar through
/// [`json_value`].
pub(super) fn crossing(heap: &mut Heap, crossing: Crossing<'_>) -> Value {
    match crossing {
        Crossing::Handle(handle) => heap.alloc_opaque(handle),
        Crossing::Scalar(scalar) => json_value(heap, scalar),
    }
}

/// External JSON that crosses as a scalar, and HUME-authored JSON as a
/// whole: `null` is the symbol `null`, a number that is no `i64` the nearest
/// flonum, an array a list and an object a hashmap with string keys.
pub(super) fn json_value(heap: &mut Heap, value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Symbol(heap.intern("null")),
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Fixnum(i),
            None => Value::Flonum(
                n.as_f64()
                    .expect("serde_json::Number is f64-representable without arbitrary_precision"),
            ),
        },
        serde_json::Value::String(s) => string(heap, s.clone()),
        serde_json::Value::Array(items) => {
            let items: Vec<Value> = items.iter().map(|item| json_value(heap, item)).collect();
            heap.alloc_list(&items)
        }
        serde_json::Value::Object(map) => {
            let entries: Vec<(Value, Value)> = map
                .iter()
                .map(|(key, value)| (string(heap, key.clone()), json_value(heap, value)))
                .collect();
            heap.alloc_hashmap(&entries)
        }
    }
}

/// An option's value as `get-option` returns it.
fn setting(heap: &mut Heap, value: OptionValue) -> Value {
    match value {
        OptionValue::Bool(b) => Value::Bool(b),
        OptionValue::Int(n) => Value::Fixnum(n),
        OptionValue::Str(s) => string(heap, s),
        OptionValue::List(words) => string_list(heap, words),
        OptionValue::Sections(sections) => {
            let left = string_list(heap, sections.left);
            let center = string_list(heap, sections.center);
            let right = string_list(heap, sections.right);
            hashmap(heap, [("left", left), ("center", center), ("right", right)])
        }
    }
}

/// A changed hunk as `diff-lines` returns it.
fn hunk(heap: &mut Heap, hunk: ChangeHunk) -> Value {
    let old_end = hunk.old_start.advance(hunk.old_lines.len());
    let new_end = hunk.new_start.advance(hunk.new_lines.len());
    let old_lines = string_list(heap, hunk.old_lines);
    let new_lines = string_list(heap, hunk.new_lines);
    let words = hunk.words.map_or(ABSENT, |words| word_spans(heap, words));
    hashmap(
        heap,
        [
            ("old-start-line", integer(hunk.old_start.index())),
            ("old-end-line", integer(old_end.index())),
            ("new-start-line", integer(hunk.new_start.index())),
            ("new-end-line", integer(new_end.index())),
            ("old-lines", old_lines),
            ("new-lines", new_lines),
            ("words", words),
        ],
    )
}

fn word_spans(heap: &mut Heap, words: WordSpans) -> Value {
    let old: Vec<Value> = words
        .old
        .into_iter()
        .map(|span| line_span(heap, span))
        .collect();
    let old = heap.alloc_list(&old);
    let new: Vec<Value> = words
        .new
        .into_iter()
        .map(|range| char_range(heap, range))
        .collect();
    let new = heap.alloc_list(&new);
    hashmap(heap, [("old", old), ("new", new)])
}

fn line_span(heap: &mut Heap, span: LineSpan) -> Value {
    hashmap(
        heap,
        [
            ("line", integer(span.line.index())),
            (START_CHAR_COL, integer(span.start.index())),
            (END_CHAR_COL, integer(span.end.index())),
        ],
    )
}

/// A char range as the hashmap of its `start-char` and `end-char`.
fn char_range(heap: &mut Heap, range: ExclusiveRange<CharOffset>) -> Value {
    hashmap(
        heap,
        [
            (START_CHAR, integer(range.start.index())),
            (END_CHAR, integer(range.end.index())),
        ],
    )
}

pub(super) fn string(heap: &mut Heap, text: String) -> Value {
    Value::String(heap.alloc_string(text))
}

/// A list of `items`.
pub(super) fn string_list(heap: &mut Heap, items: Vec<String>) -> Value {
    let items: Vec<Value> = items.into_iter().map(|item| string(heap, item)).collect();
    heap.alloc_list(&items)
}

/// A hashmap with the symbol keys `entries` names.
fn hashmap<'k>(heap: &mut Heap, entries: impl IntoIterator<Item = (&'k str, Value)>) -> Value {
    let entries: Vec<(Value, Value)> = entries
        .into_iter()
        .map(|(key, value)| (Value::Symbol(heap.intern(key)), value))
        .collect();
    heap.alloc_hashmap(&entries)
}

/// A count, a depth or a position as the integer a script holds.
pub(super) fn integer(n: usize) -> Value {
    Value::Fixnum(i64::try_from(n).unwrap_or(i64::MAX))
}

/// The pair of a command's procedure and the depth the matching
/// `%leave-command!` restores, as `%enter-command!` answers.
pub(super) fn entered_command(heap: &mut Heap, proc: &Rooted, depth: usize) -> Value {
    let proc = held(heap, proc);
    Value::Pair(heap.alloc_pair(proc, integer(depth)))
}
