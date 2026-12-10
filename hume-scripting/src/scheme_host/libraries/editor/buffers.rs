//! The buffers-and-panes group of `(hume editor)`: the natives that name
//! panes and buffers, read what each is, its text, views and undo history
//! and a selection, search a buffer, open, close and switch buffers, and
//! diff a buffer's text.

use hume_core::PaneHandle;
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::host::SelectionInfo;
use crate::ids::{BufferGeneration, ScriptBufferKey, ScriptPane};
use crate::procedures::text::ScriptRegex;
use crate::procedures::{buffers, diff};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise, string_list, string_or_absent};
use crate::scheme_host::{ScriptCtx, convert, decode};

const IN_SCOPE: NamedParameter = keyword("in-scope");

const RELATIVE: NamedParameter = keyword("relative");

const RANGE: NamedParameter = keyword("range");

const DISCARD_UNSAVED: NamedParameter = keyword("discard-unsaved");

const FOCUSED_PANE: Keyed<0, 1> = Keyed {
    named: &[IN_SCOPE],
    function: cmd!(focused_pane),
};

const BUFFER_DISPLAY_PATH: Keyed<1, 1> = Keyed {
    named: &[RELATIVE],
    function: cmd!(buffer_display_path),
};

const BUFFER_TEXT: Keyed<1, 1> = Keyed {
    named: &[RANGE],
    function: cmd!(buffer_text),
};

const BUFFER_LINES: Keyed<1, 1> = Keyed {
    named: &[RANGE],
    function: cmd!(buffer_lines),
};

const CLOSE_BUFFER: Keyed<1, 1> = Keyed {
    named: &[DISCARD_UNSAVED],
    function: cmd!(close_buffer),
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("pane?", Arity::Exactly(1), is_pane),
    HostNative::new("selection-anchor", Arity::Exactly(1), selection_anchor),
    HostNative::new("selection-head", Arity::Exactly(1), selection_head),
    HostNative::new(
        "selection-start-char",
        Arity::Exactly(1),
        selection_start_char,
    ),
    HostNative::new("selection-end-char", Arity::Exactly(1), selection_end_char),
    HostNative::new("selection-primary?", Arity::Exactly(1), selection_primary),
    HostNative::new(
        "buffer-selections",
        Arity::Exactly(1),
        cmd!(buffer_selections),
    ),
    HostNative::new(
        "selections-linewise?",
        Arity::Exactly(1),
        cmd!(selections_linewise),
    ),
    HostNative::new(
        "selections-charwise?",
        Arity::Exactly(1),
        cmd!(selections_charwise),
    ),
    HostNative::with_parameters("focused-pane", &FOCUSED_PANE),
    HostNative::new("buffers", Arity::Exactly(0), cmd!(open_buffers)),
    HostNative::new("panes", Arity::Exactly(0), cmd!(open_panes)),
    HostNative::new("buffer-panes", Arity::Exactly(1), cmd!(buffer_panes)),
    HostNative::new("buffer-key", Arity::Exactly(1), buffer_key),
    HostNative::new("buffer-path", Arity::Exactly(1), cmd!(buffer_path)),
    HostNative::with_parameters("buffer-display-path", &BUFFER_DISPLAY_PATH),
    HostNative::new("buffer-name", Arity::Exactly(1), cmd!(buffer_name)),
    HostNative::new("buffer-dirty?", Arity::Exactly(1), cmd!(buffer_dirty)),
    HostNative::new(
        "buffer-read-only?",
        Arity::Exactly(1),
        cmd!(buffer_read_only),
    ),
    HostNative::new("buffer-live?", Arity::Exactly(1), cmd!(buffer_live)),
    HostNative::new("pane-live?", Arity::Exactly(1), cmd!(pane_live)),
    HostNative::with_parameters("buffer-text", &BUFFER_TEXT),
    HostNative::new(
        "buffer-line-count",
        Arity::Exactly(1),
        cmd!(buffer_line_count),
    ),
    HostNative::new(
        "buffer-char-count",
        Arity::Exactly(1),
        cmd!(buffer_char_count),
    ),
    HostNative::with_parameters("buffer-lines", &BUFFER_LINES),
    HostNative::new(
        "buffer-cursor-line",
        Arity::Exactly(1),
        cmd!(buffer_cursor_line),
    ),
    HostNative::new(
        "char-offset->line",
        Arity::Exactly(2),
        cmd!(char_offset_to_line),
    ),
    HostNative::new(
        "line->char-offset",
        Arity::Exactly(2),
        cmd!(line_to_char_offset),
    ),
    HostNative::new("viewport-range", Arity::Exactly(1), cmd!(viewport_range)),
    HostNative::new(
        "buffer-viewport-ranges",
        Arity::Exactly(1),
        cmd!(buffer_viewport_ranges),
    ),
    HostNative::new(
        "buffer-generation",
        Arity::Exactly(1),
        cmd!(buffer_generation),
    ),
    HostNative::new("buffer-search", Arity::Exactly(2), cmd!(buffer_search)),
    HostNative::new(
        "word-search-pattern",
        Arity::Exactly(2),
        cmd!(word_search_pattern),
    ),
    HostNative::new(
        "symbol-under-cursor",
        Arity::Exactly(1),
        cmd!(symbol_under_cursor),
    ),
    HostNative::new(
        "buffer-undo-tree",
        Arity::Exactly(1),
        cmd!(buffer_undo_tree),
    ),
    HostNative::new("open-buffer!", Arity::Exactly(1), cmd!(open_buffer)),
    HostNative::with_parameters("close-buffer!", &CLOSE_BUFFER),
    HostNative::new(
        "switch-to-buffer!",
        Arity::Exactly(2),
        cmd!(switch_to_buffer),
    ),
    HostNative::new(
        "show-read-only-buffer!",
        Arity::Exactly(3),
        cmd!(show_read_only_buffer),
    ),
    HostNative::new(
        "diff-buffer-lines",
        Arity::Exactly(2),
        cmd!(diff_buffer_lines),
    ),
    HostNative::new(
        "buffer-revision-diff",
        Arity::Exactly(2),
        cmd!(buffer_revision_diff),
    ),
    HostNative::new(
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
    Ok(convert::integer(selection(heap, arguments)?.anchor))
}

/// `(selection-head sel)`: the char offset of `sel`'s head, its cursor.
fn selection_head(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(convert::integer(selection(heap, arguments)?.head))
}

/// `(selection-start-char sel)`: the first char offset `sel` covers.
fn selection_start_char(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(convert::integer(selection(heap, arguments)?.start))
}

/// `(selection-end-char sel)`: the char offset one past the last one `sel`
/// covers.
fn selection_end_char(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    Ok(convert::integer(selection(heap, arguments)?.end))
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
    let selections = buffers::buffer_selections(ctx.host.live().map_err(raise)?.cursor(), pane)
        .map_err(raise)?;
    let entries: Vec<Value> = selections
        .into_iter()
        .map(|sel| {
            heap.alloc_list(&[
                convert::integer(sel.anchor),
                convert::integer(sel.head),
                convert::integer(sel.start),
                convert::integer(sel.end),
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
    let linewise = buffers::selections_linewise(ctx.host.live().map_err(raise)?.cursor(), pane)
        .map_err(raise)?;
    Ok(Value::Bool(linewise))
}

/// `(selections-charwise? pane)`: see [`buffers::selections_charwise`].
fn selections_charwise(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let charwise = buffers::selections_charwise(ctx.host.live().map_err(raise)?.cursor(), pane)
        .map_err(raise)?;
    Ok(Value::Bool(charwise))
}

/// `(focused-pane #:in-scope in-scope)`: see [`buffers::focused_pane`].
fn focused_pane(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        named: [in_scope], ..
    }: Arguments<0, 0, 1>,
) -> Result<Value, Error> {
    let in_scope = decode::boolean(or_false(in_scope), "#:in-scope")?;
    Ok(match buffers::focused_pane(ctx, in_scope).map_err(raise)? {
        Some(pane) => heap.alloc_opaque(ScriptPane(pane)),
        None => convert::ABSENT,
    })
}

/// `(buffers)`: see [`buffers::buffers`].
fn open_buffers(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(pane_list(heap, buffers::buffers(ctx).map_err(raise)?))
}

/// `(panes)`: see [`buffers::panes`].
fn open_panes(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(pane_list(heap, buffers::panes(ctx).map_err(raise)?))
}

/// `(buffer-panes pane)`: see [`buffers::buffer_panes`].
fn buffer_panes(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(pane_list(
        heap,
        buffers::buffer_panes(ctx.host.live().map_err(raise)?.buffers(), buffer),
    ))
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
        buffers::buffer_path(ctx.host.live().map_err(raise)?.buffers(), buffer),
    ))
}

/// `(buffer-display-path pane #:relative base)`: the buffer's path ready to
/// print, `#f` for an unsaved buffer. With `base`, resolved against the
/// editor's working directory, the path relative to it when the file is
/// inside it.
fn buffer_display_path(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane],
        named: [relative],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, pane, "pane")?;
    let relative = ctx.optional_path_arg(heap, or_false(relative), "#:relative")?;
    let shown = ctx
        .host
        .live()
        .map_err(raise)?
        .buffers()
        .buffer_display_path(buffer, relative.as_ref());
    Ok(string_or_absent(heap, shown))
}

/// `(buffer-name pane)`: see [`buffers::buffer_name`].
fn buffer_name(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let name =
        buffers::buffer_name(ctx.host.live().map_err(raise)?.buffers(), buffer).map_err(raise)?;
    Ok(convert::string(heap, name))
}

/// `(buffer-dirty? pane)`: see [`buffers::buffer_dirty`].
fn buffer_dirty(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(Value::Bool(
        buffers::buffer_dirty(ctx.host.live().map_err(raise)?.buffers(), buffer).map_err(raise)?,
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
        buffers::buffer_read_only(ctx.host.live().map_err(raise)?.buffers(), buffer)
            .map_err(raise)?,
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
        ctx.host.live().map_err(raise)?.buffers(),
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
    Ok(Value::Bool(buffers::pane_live(
        ctx.host.live().map_err(raise)?.buffers(),
        pane,
    )))
}

/// `(buffer-text pane #:range range)`: see [`buffers::buffer_text`].
fn buffer_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane],
        named: [range],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, pane, "pane")?;
    let range = decode::optional(or_false(range), |range| {
        decode::char_range(heap, range, "#:range")
    })?;
    let text = buffers::buffer_text(ctx.host.live().map_err(raise)?.buffers(), buffer, range)
        .map_err(raise)?;
    Ok(convert::string(heap, text))
}

/// `(buffer-line-count pane)`: see [`buffers::buffer_line_count`].
fn buffer_line_count(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let count = buffers::buffer_line_count(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(convert::integer(count))
}

/// `(buffer-char-count pane)`: see [`buffers::buffer_char_count`].
fn buffer_char_count(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let count = buffers::buffer_char_count(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(convert::integer(count))
}

/// `(buffer-lines pane #:range range)`: see [`buffers::buffer_lines`].
fn buffer_lines(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane],
        named: [range],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, pane, "pane")?;
    let range = decode::optional(or_false(range), |range| {
        decode::line_range(heap, range, "#:range")
    })?;
    let lines = buffers::buffer_lines(ctx.host.live().map_err(raise)?.buffers(), buffer, range)
        .map_err(raise)?;
    Ok(string_list(heap, lines))
}

/// `(buffer-cursor-line pane)`: see [`buffers::buffer_cursor_line`].
fn buffer_cursor_line(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let line = buffers::buffer_cursor_line(ctx.host.live().map_err(raise)?.cursor(), pane)
        .map_err(raise)?;
    Ok(convert::integer(line))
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
    let line = buffers::char_offset_to_line(ctx.host.live().map_err(raise)?.buffers(), buffer, idx)
        .map_err(raise)?;
    Ok(convert::integer(line))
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
    let offset =
        buffers::line_to_char_offset(ctx.host.live().map_err(raise)?.buffers(), buffer, line)
            .map_err(raise)?;
    Ok(convert::integer(offset))
}

/// `(viewport-range pane)`: see [`buffers::viewport_range`].
fn viewport_range(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let range =
        buffers::viewport_range(ctx.host.live().map_err(raise)?.buffers(), pane).map_err(raise)?;
    Ok(convert::script_value(heap, range))
}

/// `(buffer-viewport-ranges pane)`: see [`buffers::buffer_viewport_ranges`].
fn buffer_viewport_ranges(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let ranges = buffers::buffer_viewport_ranges(ctx.host.live().map_err(raise)?.buffers(), buffer);
    Ok(convert::script_value(heap, ranges))
}

/// `(buffer-generation pane)`: see [`buffers::buffer_generation`].
fn buffer_generation(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let generation = buffers::buffer_generation(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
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
    let found = buffers::buffer_search(
        ctx.host.live().map_err(raise)?.buffers(),
        buffer,
        re.regex(),
    )
    .map_err(raise)?;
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
    let pattern =
        buffers::word_search_pattern(ctx.host.live().map_err(raise)?.buffers(), buffer, &word)
            .map_err(raise)?;
    Ok(convert::string(heap, pattern))
}

/// `(symbol-under-cursor pane)`: see [`buffers::symbol_under_cursor`].
fn symbol_under_cursor(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let symbol = buffers::symbol_under_cursor(ctx.host.live().map_err(raise)?.cursor(), pane)
        .map_err(raise)?;
    Ok(convert::string(heap, symbol))
}

/// `(buffer-undo-tree pane)`: see [`buffers::buffer_undo_tree`].
fn buffer_undo_tree(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let tree = buffers::buffer_undo_tree(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(convert::script_value(heap, tree))
}

/// `(open-buffer! path)`: see [`buffers::open_buffer`].
fn open_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.path_arg(heap, arguments[0], "path")?;
    let opened = buffers::open_buffer(ctx.host.live_write().map_err(raise)?.buffers(), &path)
        .map_err(raise)?;
    Ok(heap.alloc_opaque(ScriptPane(opened)))
}

/// `(close-buffer! pane #:discard-unsaved discard-unsaved)`: see
/// [`buffers::close_buffer`].
fn close_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane],
        named: [discard_unsaved],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_pane_buffer(heap, ctx, pane, "pane")?;
    let discard_unsaved = decode::boolean(or_false(discard_unsaved), "#:discard-unsaved")?;
    buffers::close_buffer(
        ctx.host.live_write().map_err(raise)?.buffers(),
        buffer,
        discard_unsaved,
    )
    .map_err(raise)?;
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
    let shown = buffers::switch_to_buffer(
        ctx.host.live_write().map_err(raise)?.buffers(),
        pane,
        target,
    )
    .map_err(raise)?;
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
    let shown = buffers::show_read_only_buffer(
        ctx.host.live_write().map_err(raise)?.buffers(),
        pane,
        &name,
        &text,
    )
    .map_err(raise)?;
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
    let hunks =
        diff::diff_buffer_lines(ctx.host.live().map_err(raise)?.buffers(), buffer, &ref_text)
            .map_err(raise)?;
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
