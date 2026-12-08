//! `(hume text)`: regexes, words, widths, diffs and JSON.

use std::sync::Arc;

use hume_core::TruncateEnd;
use hume_editing::hunk::text_hunks;
use hume_editing::text::BufferContent;
use hume_ops::search::find_all_str_matches;
use hume_scheme::{Arity, Error, Heap, Native, Value};

use super::raise;
use crate::ScriptValue;
use crate::json::{JsonHandle, WireOrigin, cross_root};
use crate::procedures::text::{
    HUNKS_KEY, NEW_END_CHAR_KEY, NEW_START_CHAR_KEY, NEW_TEXT_KEY, OLD_END_CHAR_KEY,
    OLD_START_CHAR_KEY, OLD_TEXT_KEY, ScriptRegex, WordChange, changed_words, common_prefix,
    split_words,
};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

pub(super) const NAME: &[&str] = &["hume", "text"];

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("regex", Arity::Exactly(1), regex),
    Native::<ScriptEmbedding>::new("string-matches", Arity::Exactly(2), string_matches),
    Native::<ScriptEmbedding>::new("split-words", Arity::Exactly(2), split_words_native),
    Native::<ScriptEmbedding>::new(
        "string-common-prefix",
        Arity::Exactly(1),
        string_common_prefix,
    ),
    Native::<ScriptEmbedding>::new("string-fit", Arity::Exactly(3), string_fit),
    Native::<ScriptEmbedding>::new("string-width", Arity::Exactly(1), string_width),
    Native::<ScriptEmbedding>::new("diff-lines", Arity::Exactly(2), diff_lines),
    Native::<ScriptEmbedding>::new("diff-words", Arity::Exactly(2), diff_words),
    Native::<ScriptEmbedding>::new("json-parse", Arity::Exactly(1), json_parse),
    Native::<ScriptEmbedding>::new("json-ref", Arity::AtLeast(2), json_ref),
    Native::<ScriptEmbedding>::new("json-contains?", Arity::AtLeast(1), json_contains),
    Native::<ScriptEmbedding>::new("json-ref-or", Arity::AtLeast(3), json_ref_or),
    Native::<ScriptEmbedding>::new("json-list", Arity::Exactly(1), json_list),
    Native::<ScriptEmbedding>::new("json-array?", Arity::Exactly(1), is_json_array),
    Native::<ScriptEmbedding>::new("json-object?", Arity::Exactly(1), is_json_object),
];

/// `(regex pattern)`: see [`ScriptRegex::compile`].
fn regex(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let pattern = decode::string(heap, arguments[0], "pattern")?;
    let regex = ScriptRegex::compile(&pattern).map_err(raise)?;
    Ok(heap.alloc_opaque(regex))
}

/// `(string-matches text re)`: the `(start . end)` char offsets, end
/// exclusive, of every match of `re` in `text`, in order.
fn string_matches(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = decode::string(heap, arguments[0], "text")?;
    let re = decode::opaque::<ScriptRegex>(heap, arguments[1], "re")?;
    let pairs = find_all_str_matches(&text, re.regex())
        .into_iter()
        .map(|range| {
            let chars = range.chars();
            ScriptValue::Pair(
                Box::new(ScriptValue::Int(chars.start.index() as i64)),
                Box::new(ScriptValue::Int(chars.end.index() as i64)),
            )
        })
        .collect();
    Ok(convert::script_value(heap, ScriptValue::List(pairs)))
}

/// `(split-words line word-chars)`: see [`split_words`].
fn split_words_native(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let line = decode::string(heap, arguments[0], "line")?;
    let word_chars = decode::string(heap, arguments[1], "word-chars")?;
    let words = split_words(&line, &word_chars).map_err(raise)?;
    Ok(convert::script_value(
        heap,
        ScriptValue::List(words.into_iter().map(ScriptValue::String).collect()),
    ))
}

/// `(string-common-prefix strings)`: see [`common_prefix`].
fn string_common_prefix(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let strings = decode::strings(heap, arguments[0], "strings")?;
    let prefix = common_prefix(&strings).to_owned();
    Ok(Value::String(heap.alloc_string(prefix)))
}

/// `(string-width s)`: the terminal cells `s` takes as a list row shows it.
fn string_width(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let s = decode::string(heap, arguments[0], "s")?;
    Ok(Value::Fixnum(hume_rope::width::chrome_width(&s) as i64))
}

/// `(string-fit s cells side)`: `s` cut to `cells` terminal cells at its
/// `side` end (`'head` or `'tail`) behind a `…`, or `s` itself when it fits.
fn string_fit(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let s = decode::string(heap, arguments[0], "s")?;
    let cells = decode::non_negative(arguments[1], "cells")?;
    let side = decode::symbol_of(heap, arguments[2], "side", &TruncateEnd::NAMED)?;
    let fitted = hume_rope::width::truncate_marked(&s, cells, side).into_owned();
    Ok(Value::String(heap.alloc_string(fitted)))
}

/// `(diff-lines old-text new-text)`: a hashmap `hunks` of the changed
/// hunks of the two texts read as buffer content.
fn diff_lines(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let old = decode::string(heap, arguments[0], "old-text")?;
    let new = decode::string(heap, arguments[1], "new-text")?;
    let hunks = text_hunks(&BufferContent::from(&*old), &BufferContent::from(&*new));
    Ok(convert::script_value(
        heap,
        ScriptValue::Hash(vec![(HUNKS_KEY, ScriptValue::Hunks(hunks))]),
    ))
}

/// A word change as a hashmap.
fn word_change(change: WordChange) -> ScriptValue {
    let offset = |n: usize| ScriptValue::Int(n as i64);
    ScriptValue::Hash(vec![
        (OLD_START_CHAR_KEY, offset(change.old.start)),
        (OLD_END_CHAR_KEY, offset(change.old.end)),
        (NEW_START_CHAR_KEY, offset(change.new.start)),
        (NEW_END_CHAR_KEY, offset(change.new.end)),
        (OLD_TEXT_KEY, ScriptValue::String(change.old_text)),
        (NEW_TEXT_KEY, ScriptValue::String(change.new_text)),
    ])
}

/// `(diff-words old-text new-text)`: a hashmap `hunks` of the word changes
/// from `old-text` to `new-text`.
fn diff_words(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let old = decode::string(heap, arguments[0], "old-text")?;
    let new = decode::string(heap, arguments[1], "new-text")?;
    let hunks = changed_words(&old, &new).into_iter().map(word_change);
    Ok(convert::script_value(
        heap,
        ScriptValue::Hash(vec![(HUNKS_KEY, ScriptValue::List(hunks.collect()))]),
    ))
}

/// `(json-parse text)`: the JSON in `text`, a container as a handle.
fn json_parse(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let text = decode::string(heap, arguments[0], "s")?;
    let json = Arc::new(serde_json::from_str(&text).map_err(|e| raise(e.to_string()))?);
    Ok(convert::crossing(
        heap,
        cross_root(&json, WireOrigin::Local),
    ))
}

/// The handle `value` is and the path `segments` spell.
fn handle_and_path(
    heap: &Heap,
    handle: Value,
    segments: &[Value],
) -> Result<(JsonHandle, Vec<crate::json::Seg>), Error> {
    let handle = decode::opaque::<JsonHandle>(heap, handle, "j")?;
    let path = segments
        .iter()
        .map(|&segment| decode::json_segment(heap, segment, "path segment"))
        .collect::<Result<_, _>>()?;
    Ok((handle, path))
}

/// `(json-ref j seg ...)`: see [`JsonHandle::resolve`].
fn json_ref(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let (handle, path) = handle_and_path(heap, arguments[0], &arguments[1..])?;
    let found = handle.resolve(&path).map_err(raise)?;
    Ok(convert::crossing(heap, found))
}

/// `(json-contains? j seg ...)`: whether the path resolves, a `null` at its
/// end included.
fn json_contains(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (handle, path) = handle_and_path(heap, arguments[0], &arguments[1..])?;
    Ok(Value::Bool(handle.contains(&path)))
}

/// `(json-ref-or j default seg ...)`: `json-ref`, but `default` for a path
/// that does not resolve or holds `null`.
fn json_ref_or(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let (handle, path) = handle_and_path(heap, arguments[0], &arguments[2..])?;
    Ok(match handle.lookup(&path) {
        Some(found) => convert::crossing(heap, found),
        None => arguments[1],
    })
}

/// `(json-list j)`: the elements of the JSON array `j`.
fn json_list(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let handle = decode::opaque::<JsonHandle>(heap, arguments[0], "j")?;
    let items = handle.list_items().map_err(raise)?;
    let items: Vec<Value> = items
        .into_iter()
        .map(|item| convert::crossing(heap, item))
        .collect();
    Ok(heap.alloc_list(&items))
}

/// `(json-array? v)`: `#f` for any value that is no handle.
fn is_json_array(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(
        heap.opaque::<JsonHandle>(arguments[0])
            .is_some_and(|handle| handle.value().is_array()),
    ))
}

/// `(json-object? v)`: `#f` for any value that is no handle.
fn is_json_object(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(
        heap.opaque::<JsonHandle>(arguments[0])
            .is_some_and(|handle| handle.value().is_object()),
    ))
}
