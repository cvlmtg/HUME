//! `(hume text)`: regexes, words, widths, diffs and JSON.

use hume_core::TruncateEnd;
use hume_editing::hunk::text_hunks;
use hume_editing::text::BufferContent;
use hume_scheme::{Arity, Error, Heap, Value};

use super::{raise, string_list};
use crate::json::JsonHandle;
use crate::procedures::text::{
    self as procedures, ScriptRegex, common_prefix, hunks_value, split_words, word_diff,
};
use crate::scheme_host::HostNative;
use crate::scheme_host::{ScriptCtx, convert, decode};

pub(super) const NAME: &[&str] = &["hume", "text"];

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("regex", Arity::Exactly(1), regex),
    HostNative::new("string-matches", Arity::Exactly(2), string_matches),
    HostNative::new("split-words", Arity::Exactly(2), split_words_native),
    HostNative::new(
        "string-common-prefix",
        Arity::Exactly(1),
        string_common_prefix,
    ),
    HostNative::new("string-fit", Arity::Exactly(3), string_fit),
    HostNative::new("string-width", Arity::Exactly(1), string_width),
    HostNative::new("diff-lines", Arity::Exactly(2), diff_lines),
    HostNative::new("diff-words", Arity::Exactly(2), diff_words),
    HostNative::new("json-parse", Arity::Exactly(1), json_parse),
    HostNative::new("json-ref", Arity::AtLeast(2), json_ref),
    HostNative::new("json-contains?", Arity::AtLeast(1), json_contains),
    HostNative::new("json-ref-or", Arity::AtLeast(3), json_ref_or),
    HostNative::new("json-list", Arity::Exactly(1), json_list),
    HostNative::new("json-array?", Arity::Exactly(1), is_json_array),
    HostNative::new("json-object?", Arity::Exactly(1), is_json_object),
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
    let pairs: Vec<Value> = procedures::string_matches(&text, &re)
        .into_iter()
        .map(|chars| {
            let start = convert::integer(chars.start.index());
            let end = convert::integer(chars.end.index());
            Value::Pair(heap.alloc_pair(start, end))
        })
        .collect();
    Ok(heap.alloc_list(&pairs))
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
    Ok(string_list(heap, words))
}

/// `(string-common-prefix strings)`: see [`common_prefix`].
fn string_common_prefix(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let strings = decode::strings(heap, arguments[0], "strings")?;
    let prefix = common_prefix(&strings).to_owned();
    Ok(convert::string(heap, prefix))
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
    Ok(convert::string(heap, fitted))
}

/// `(diff-lines old-text new-text)`: a hashmap `hunks` of the changed
/// hunks of the two texts read as buffer content.
fn diff_lines(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let old = decode::string(heap, arguments[0], "old-text")?;
    let new = decode::string(heap, arguments[1], "new-text")?;
    let hunks = text_hunks(&BufferContent::from(&*old), &BufferContent::from(&*new));
    Ok(convert::script_value(heap, hunks_value(hunks)))
}

/// `(diff-words old-text new-text)`: a hashmap `hunks` of the word changes
/// from `old-text` to `new-text`.
fn diff_words(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let old = decode::string(heap, arguments[0], "old-text")?;
    let new = decode::string(heap, arguments[1], "new-text")?;
    Ok(convert::script_value(heap, word_diff(&old, &new)))
}

/// `(json-parse text)`: the JSON in `text`, a container as a handle.
fn json_parse(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let text = decode::string(heap, arguments[0], "s")?;
    let json = procedures::json_parse(&text).map_err(raise)?;
    Ok(convert::script_value(heap, json))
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
