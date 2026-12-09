//! The buffers-and-panes group of `(hume editor)`: the natives that name
//! panes and buffers, read what each is, its text, views and undo history
//! and a selection, search a buffer, open, close and switch buffers, and
//! diff a buffer's text.

use hume_core::PaneHandle;
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::builtins::ids::{BufferGeneration, ScriptBufferKey, ScriptPane};
use crate::host::SelectionInfo;
use crate::procedures::text::ScriptRegex;
use crate::procedures::{buffers, diff};
use crate::scheme_host::libraries::{raise, string_list, string_or_absent};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

const IN_SCOPE: NamedParameter = NamedParameter {
    name: "in-scope",
    required: false,
};

const RELATIVE: NamedParameter = NamedParameter {
    name: "relative",
    required: false,
};

const RANGE: NamedParameter = NamedParameter {
    name: "range",
    required: false,
};

const DISCARD_UNSAVED: NamedParameter = NamedParameter {
    name: "discard-unsaved",
    required: false,
};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("pane?", Arity::Exactly(1), is_pane),
    Native::<ScriptEmbedding>::new("selection-anchor", Arity::Exactly(1), selection_anchor),
    Native::<ScriptEmbedding>::new("selection-head", Arity::Exactly(1), selection_head),
    Native::<ScriptEmbedding>::new(
        "selection-start-char",
        Arity::Exactly(1),
        selection_start_char,
    ),
    Native::<ScriptEmbedding>::new("selection-end-char", Arity::Exactly(1), selection_end_char),
    Native::<ScriptEmbedding>::new("selection-primary?", Arity::Exactly(1), selection_primary),
    Native::<ScriptEmbedding>::new(
        "buffer-selections",
        Arity::Exactly(1),
        cmd!(buffer_selections),
    ),
    Native::<ScriptEmbedding>::new(
        "selections-linewise?",
        Arity::Exactly(1),
        cmd!(selections_linewise),
    ),
    Native::<ScriptEmbedding>::new(
        "selections-charwise?",
        Arity::Exactly(1),
        cmd!(selections_charwise),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "focused-pane",
        Parameters {
            required: 0,
            optional: 0,
            named: &[IN_SCOPE],
            rest: false,
        },
        cmd!(focused_pane),
    ),
    Native::<ScriptEmbedding>::new("buffers", Arity::Exactly(0), cmd!(open_buffers)),
    Native::<ScriptEmbedding>::new("panes", Arity::Exactly(0), cmd!(open_panes)),
    Native::<ScriptEmbedding>::new("buffer-panes", Arity::Exactly(1), cmd!(buffer_panes)),
    Native::<ScriptEmbedding>::new("buffer-key", Arity::Exactly(1), buffer_key),
    Native::<ScriptEmbedding>::new("buffer-path", Arity::Exactly(1), cmd!(buffer_path)),
    Native::<ScriptEmbedding>::with_parameters(
        "buffer-display-path",
        Parameters {
            required: 1,
            optional: 0,
            named: &[RELATIVE],
            rest: false,
        },
        cmd!(buffer_display_path),
    ),
    Native::<ScriptEmbedding>::new("buffer-name", Arity::Exactly(1), cmd!(buffer_name)),
    Native::<ScriptEmbedding>::new("buffer-dirty?", Arity::Exactly(1), cmd!(buffer_dirty)),
    Native::<ScriptEmbedding>::new(
        "buffer-read-only?",
        Arity::Exactly(1),
        cmd!(buffer_read_only),
    ),
    Native::<ScriptEmbedding>::new("buffer-live?", Arity::Exactly(1), cmd!(buffer_live)),
    Native::<ScriptEmbedding>::new("pane-live?", Arity::Exactly(1), cmd!(pane_live)),
    Native::<ScriptEmbedding>::with_parameters(
        "buffer-text",
        Parameters {
            required: 1,
            optional: 0,
            named: &[RANGE],
            rest: false,
        },
        cmd!(buffer_text),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-line-count",
        Arity::Exactly(1),
        cmd!(buffer_line_count),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-char-count",
        Arity::Exactly(1),
        cmd!(buffer_char_count),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "buffer-lines",
        Parameters {
            required: 1,
            optional: 0,
            named: &[RANGE],
            rest: false,
        },
        cmd!(buffer_lines),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-cursor-line",
        Arity::Exactly(1),
        cmd!(buffer_cursor_line),
    ),
    Native::<ScriptEmbedding>::new(
        "char-offset->line",
        Arity::Exactly(2),
        cmd!(char_offset_to_line),
    ),
    Native::<ScriptEmbedding>::new(
        "line->char-offset",
        Arity::Exactly(2),
        cmd!(line_to_char_offset),
    ),
    Native::<ScriptEmbedding>::new("viewport-range", Arity::Exactly(1), cmd!(viewport_range)),
    Native::<ScriptEmbedding>::new(
        "buffer-viewport-ranges",
        Arity::Exactly(1),
        cmd!(buffer_viewport_ranges),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-generation",
        Arity::Exactly(1),
        cmd!(buffer_generation),
    ),
    Native::<ScriptEmbedding>::new("buffer-search", Arity::Exactly(2), cmd!(buffer_search)),
    Native::<ScriptEmbedding>::new(
        "word-search-pattern",
        Arity::Exactly(2),
        cmd!(word_search_pattern),
    ),
    Native::<ScriptEmbedding>::new(
        "symbol-under-cursor",
        Arity::Exactly(1),
        cmd!(symbol_under_cursor),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-undo-tree",
        Arity::Exactly(1),
        cmd!(buffer_undo_tree),
    ),
    Native::<ScriptEmbedding>::new("open-buffer!", Arity::Exactly(1), cmd!(open_buffer)),
    Native::<ScriptEmbedding>::with_parameters(
        "close-buffer!",
        Parameters {
            required: 1,
            optional: 0,
            named: &[DISCARD_UNSAVED],
            rest: false,
        },
        cmd!(close_buffer),
    ),
    Native::<ScriptEmbedding>::new(
        "switch-to-buffer!",
        Arity::Exactly(2),
        cmd!(switch_to_buffer),
    ),
    Native::<ScriptEmbedding>::new(
        "show-read-only-buffer!",
        Arity::Exactly(3),
        cmd!(show_read_only_buffer),
    ),
    Native::<ScriptEmbedding>::new(
        "diff-buffer-lines",
        Arity::Exactly(2),
        cmd!(diff_buffer_lines),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-revision-diff",
        Arity::Exactly(2),
        cmd!(buffer_revision_diff),
    ),
    Native::<ScriptEmbedding>::new(
        "buffer-changes-since",
        Arity::Exactly(2),
        cmd!(buffer_changes_since),
    ),
];

/// `panes` as a list of pane values.
fn pane_list(heap: &mut Heap, panes: Vec<PaneHandle>) -> Value {
    let values: Vec<Value> = panes
        .into_iter()
        .map(|pane| heap.alloc_opaque(ScriptPane(pane)))
        .collect();
    heap.alloc_list(&values)
}

/// `(pane? value)`: whether `value` is a pane value.
fn is_pane(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(
        heap.opaque::<ScriptPane>(arguments[0]).is_some(),
    ))
}

/// The entry `arguments[0]` of a `buffer-selections` list, which the five
/// `selection-` readers take.
fn selection(heap: &Heap, arguments: &[Value]) -> Result<SelectionInfo, Error> {
    decode::selection(heap, arguments[0], "sel")
}

/// `(selection-anchor sel)`: the char offset `sel` is anchored at.
fn selection_anchor(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Fixnum(selection(heap, arguments)?.anchor as i64))
}

/// `(selection-head sel)`: the char offset of `sel`'s head, its cursor.
fn selection_head(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Fixnum(selection(heap, arguments)?.head as i64))
}

/// `(selection-start-char sel)`: the first char offset `sel` covers.
fn selection_start_char(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Fixnum(selection(heap, arguments)?.start as i64))
}

/// `(selection-end-char sel)`: the char offset one past the last one `sel`
/// covers.
fn selection_end_char(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Fixnum(selection(heap, arguments)?.end as i64))
}

/// `(selection-primary? sel)`: whether `sel` is the primary selection.
fn selection_primary(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(Value::Bool(selection(heap, arguments)?.primary))
}

/// `(buffer-selections pane)`: one `(anchor head start end primary?)` list
/// per selection of the pane, sorted by start. See
/// [`buffers::buffer_selections`].
fn buffer_selections(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let selections = buffers::buffer_selections(ctx.editor(), pane).map_err(raise)?;
    let entries: Vec<Value> = selections
        .into_iter()
        .map(|sel| {
            heap.alloc_list(&[
                Value::Fixnum(sel.anchor as i64),
                Value::Fixnum(sel.head as i64),
                Value::Fixnum(sel.start as i64),
                Value::Fixnum(sel.end as i64),
                Value::Bool(sel.primary),
            ])
        })
        .collect();
    Ok(heap.alloc_list(&entries))
}

/// `(selections-linewise? pane)`: see [`buffers::selections_linewise`].
fn selections_linewise(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let linewise = buffers::selections_linewise(ctx.editor(), pane).map_err(raise)?;
    Ok(Value::Bool(linewise))
}

/// `(selections-charwise? pane)`: see [`buffers::selections_charwise`].
fn selections_charwise(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let charwise = buffers::selections_charwise(ctx.editor(), pane).map_err(raise)?;
    Ok(Value::Bool(charwise))
}

/// `(focused-pane #:in-scope in-scope)`: see [`buffers::focused_pane`].
fn focused_pane(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let in_scope = decode::boolean(arguments[0], "#:in-scope")?;
    Ok(match buffers::focused_pane(ctx, in_scope) {
        Some(pane) => heap.alloc_opaque(ScriptPane(pane)),
        None => Value::Bool(false),
    })
}

/// `(buffers)`: see [`buffers::buffers`].
fn open_buffers(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(pane_list(heap, buffers::buffers(ctx)))
}

/// `(panes)`: see [`buffers::panes`].
fn open_panes(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(pane_list(heap, buffers::panes(ctx)))
}

/// `(buffer-panes pane)`: see [`buffers::buffer_panes`].
fn buffer_panes(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(pane_list(heap, buffers::buffer_panes(ctx.editor(), buffer)))
}

/// `(buffer-key pane)`: a value naming the pane's buffer alone, which two
/// panes of one buffer share.
fn buffer_key(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    Ok(heap.alloc_opaque(ScriptBufferKey(pane.buffer())))
}

/// `(buffer-path pane)`: see [`buffers::buffer_path`].
fn buffer_path(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(string_or_absent(
        heap,
        buffers::buffer_path(ctx.editor(), buffer),
    ))
}

/// `(buffer-display-path pane #:relative base)`: see
/// [`buffers::buffer_display_path`].
fn buffer_display_path(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let relative = decode::optional(arguments[1], |base| decode::path(heap, base, "#:relative"))?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let shown =
        buffers::buffer_display_path(ctx.editor(), buffer, relative.as_deref()).map_err(raise)?;
    Ok(string_or_absent(heap, shown))
}

/// `(buffer-name pane)`: see [`buffers::buffer_name`].
fn buffer_name(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let name = buffers::buffer_name(ctx.editor(), buffer).map_err(raise)?;
    Ok(Value::String(heap.alloc_string(name)))
}

/// `(buffer-dirty? pane)`: see [`buffers::buffer_dirty`].
fn buffer_dirty(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(Value::Bool(
        buffers::buffer_dirty(ctx.editor(), buffer).map_err(raise)?,
    ))
}

/// `(buffer-read-only? pane)`: see [`buffers::buffer_read_only`].
fn buffer_read_only(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(Value::Bool(
        buffers::buffer_read_only(ctx.editor(), buffer).map_err(raise)?,
    ))
}

/// `(buffer-live? pane)`: whether the pane's buffer is open. It never
/// raises for a closed buffer.
fn buffer_live(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    Ok(Value::Bool(buffers::buffer_live(
        ctx.editor(),
        pane.buffer(),
    )))
}

/// `(pane-live? pane)`: see [`buffers::pane_live`].
fn pane_live(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    Ok(Value::Bool(buffers::pane_live(ctx.editor(), pane)))
}

/// `(buffer-text pane #:range range)`: see [`buffers::buffer_text`].
fn buffer_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let range = decode::optional(arguments[1], |range| {
        decode::char_range(heap, range, "#:range")
    })?;
    let text = buffers::buffer_text(ctx.editor(), buffer, range).map_err(raise)?;
    Ok(Value::String(heap.alloc_string(text)))
}

/// `(buffer-line-count pane)`: see [`buffers::buffer_line_count`].
fn buffer_line_count(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let count = buffers::buffer_line_count(ctx.editor(), buffer).map_err(raise)?;
    Ok(Value::Fixnum(count as i64))
}

/// `(buffer-char-count pane)`: see [`buffers::buffer_char_count`].
fn buffer_char_count(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let count = buffers::buffer_char_count(ctx.editor(), buffer).map_err(raise)?;
    Ok(Value::Fixnum(count as i64))
}

/// `(buffer-lines pane #:range range)`: see [`buffers::buffer_lines`].
fn buffer_lines(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let range = decode::optional(arguments[1], |range| {
        decode::line_range(heap, range, "#:range")
    })?;
    let lines = buffers::buffer_lines(ctx.editor(), buffer, range).map_err(raise)?;
    Ok(string_list(heap, lines))
}

/// `(buffer-cursor-line pane)`: see [`buffers::buffer_cursor_line`].
fn buffer_cursor_line(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let line = buffers::buffer_cursor_line(ctx.editor(), pane).map_err(raise)?;
    Ok(Value::Fixnum(line as i64))
}

/// `(char-offset->line pane idx)`: see [`buffers::char_offset_to_line`].
fn char_offset_to_line(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let idx = decode::non_negative(arguments[1], "idx")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let line = buffers::char_offset_to_line(ctx.editor(), buffer, idx).map_err(raise)?;
    Ok(Value::Fixnum(line as i64))
}

/// `(line->char-offset pane line)`: see [`buffers::line_to_char_offset`].
fn line_to_char_offset(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let line = decode::non_negative(arguments[1], "line")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let offset = buffers::line_to_char_offset(ctx.editor(), buffer, line).map_err(raise)?;
    Ok(Value::Fixnum(offset as i64))
}

/// `(viewport-range pane)`: see [`buffers::viewport_range`].
fn viewport_range(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let range = buffers::viewport_range(ctx.editor(), pane).map_err(raise)?;
    Ok(convert::script_value(heap, range))
}

/// `(buffer-viewport-ranges pane)`: see [`buffers::buffer_viewport_ranges`].
fn buffer_viewport_ranges(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let ranges = buffers::buffer_viewport_ranges(ctx.editor(), buffer);
    Ok(convert::script_value(heap, ranges))
}

/// `(buffer-generation pane)`: see [`buffers::buffer_generation`].
fn buffer_generation(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let generation = buffers::buffer_generation(ctx.editor(), buffer).map_err(raise)?;
    Ok(heap.alloc_opaque(generation))
}

/// `(buffer-search pane re)`: see [`buffers::buffer_search`].
fn buffer_search(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let re = decode::opaque::<ScriptRegex>(heap, arguments[1], "re")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let found = buffers::buffer_search(ctx.editor(), buffer, re.regex()).map_err(raise)?;
    Ok(convert::script_value(heap, found))
}

/// `(word-search-pattern pane word)`: see [`buffers::word_search_pattern`].
fn word_search_pattern(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let word = decode::string(heap, arguments[1], "word")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let pattern = buffers::word_search_pattern(ctx.editor(), buffer, &word).map_err(raise)?;
    Ok(Value::String(heap.alloc_string(pattern)))
}

/// `(symbol-under-cursor pane)`: see [`buffers::symbol_under_cursor`].
fn symbol_under_cursor(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let symbol = buffers::symbol_under_cursor(ctx.editor(), pane).map_err(raise)?;
    Ok(Value::String(heap.alloc_string(symbol)))
}

/// `(buffer-undo-tree pane)`: see [`buffers::buffer_undo_tree`].
fn buffer_undo_tree(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let tree = buffers::buffer_undo_tree(ctx.editor(), buffer).map_err(raise)?;
    Ok(convert::script_value(heap, tree))
}

/// `(open-buffer! path)`: see [`buffers::open_buffer`].
fn open_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let opened = buffers::open_buffer(ctx.editor(), &path).map_err(raise)?;
    Ok(heap.alloc_opaque(ScriptPane(opened)))
}

/// `(close-buffer! pane #:discard-unsaved discard-unsaved)`: see
/// [`buffers::close_buffer`].
fn close_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let discard_unsaved = decode::boolean(arguments[1], "#:discard-unsaved")?;
    buffers::close_buffer(ctx.editor(), buffer, discard_unsaved).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(switch-to-buffer! pane target)`: see [`buffers::switch_to_buffer`].
fn switch_to_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let target = decode::pane(heap, arguments[1], "target")?;
    let pane = decode::shown_handle(ctx, pane, "pane")?;
    let target = decode::live_buffer_of(ctx, target, "target")?;
    let shown = buffers::switch_to_buffer(ctx.editor(), pane, target).map_err(raise)?;
    Ok(heap.alloc_opaque(ScriptPane(shown)))
}

/// `(show-read-only-buffer! pane name text)`: see
/// [`buffers::show_read_only_buffer`].
fn show_read_only_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let name = decode::string(heap, arguments[1], "name")?;
    let text = decode::string(heap, arguments[2], "text")?;
    let pane = decode::shown_handle(ctx, pane, "pane")?;
    let shown = buffers::show_read_only_buffer(ctx.editor(), pane, &name, &text).map_err(raise)?;
    Ok(heap.alloc_opaque(ScriptPane(shown)))
}

/// `(diff-buffer-lines pane ref-text)`: see [`diff::diff_buffer_lines`].
fn diff_buffer_lines(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let ref_text = decode::string(heap, arguments[1], "ref-text")?;
    let hunks = diff::diff_buffer_lines(ctx.editor(), buffer, &ref_text).map_err(raise)?;
    Ok(convert::script_value(heap, hunks))
}

/// `(buffer-revision-diff pane revision)`: see [`diff::buffer_revision_diff`].
fn buffer_revision_diff(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let revision = decode::non_negative(arguments[1], "revision")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let hunks = diff::buffer_revision_diff(ctx, buffer, revision).map_err(raise)?;
    Ok(convert::script_value(heap, hunks))
}

/// `(buffer-changes-since pane generation)`: see
/// [`diff::buffer_changes_since`].
fn buffer_changes_since(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let generation = decode::opaque::<BufferGeneration>(heap, arguments[1], "generation")?;
    let hunks = diff::buffer_changes_since(ctx, buffer, generation).map_err(raise)?;
    Ok(convert::script_value(heap, hunks))
}
