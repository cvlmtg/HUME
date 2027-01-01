//! The buffers-and-panes group of `(hume editor)`: the natives that name
//! panes and buffers, read what each is, its text, views and undo history
//! and a selection, search a buffer, open, close and switch buffers, and
//! diff a buffer's text.

use hume_core::PaneRef;
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::host::{PaneSplit, SelectionInfo, TabScope};
use crate::ids::{BufferGeneration, ScriptBuffer, ScriptPane};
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

const ACTIVE_TAB: NamedParameter = keyword("active-tab");

const VERTICAL: NamedParameter = keyword("vertical");

const FOCUSED_PANE: Keyed<0, 1> = Keyed {
    named: &[IN_SCOPE],
    function: focused_pane,
};

const BUFFER_DISPLAY_PATH: Keyed<1, 1> = Keyed {
    named: &[RELATIVE],
    function: buffer_display_path,
};

const BUFFER_TEXT: Keyed<1, 1> = Keyed {
    named: &[RANGE],
    function: buffer_text,
};

const BUFFER_LINES: Keyed<1, 1> = Keyed {
    named: &[RANGE],
    function: buffer_lines,
};

const BUFFER_PANES: Keyed<1, 1> = Keyed {
    named: &[ACTIVE_TAB],
    function: buffer_panes,
};

const CLOSE_BUFFER: Keyed<1, 1> = Keyed {
    named: &[DISCARD_UNSAVED],
    function: close_buffer,
};

const SPLIT_PANE: Keyed<2, 1> = Keyed {
    named: &[VERTICAL],
    function: split_pane,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("pane?", Arity::Exactly(1), is_pane),
    HostNative::new("buffer?", Arity::Exactly(1), is_buffer),
    HostNative::new("selection-anchor", Arity::Exactly(1), selection_anchor),
    HostNative::new("selection-head", Arity::Exactly(1), selection_head),
    HostNative::new(
        "selection-start-char",
        Arity::Exactly(1),
        selection_start_char,
    ),
    HostNative::new("selection-end-char", Arity::Exactly(1), selection_end_char),
    HostNative::new("selection-primary?", Arity::Exactly(1), selection_primary),
    HostNative::new("pane-selections", Arity::Exactly(1), pane_selections),
    HostNative::new(
        "pane-selections-linewise?",
        Arity::Exactly(1),
        pane_selections_linewise,
    ),
    HostNative::new(
        "pane-selections-charwise?",
        Arity::Exactly(1),
        pane_selections_charwise,
    ),
    HostNative::with_parameters("focused-pane", &FOCUSED_PANE),
    HostNative::new("buffers", Arity::Exactly(0), open_buffers),
    HostNative::new("panes", Arity::Exactly(0), open_panes),
    HostNative::with_parameters("buffer-panes", &BUFFER_PANES),
    HostNative::new("focus-pane!", Arity::Exactly(1), focus_pane),
    HostNative::new("pane-buffer", Arity::Exactly(1), pane_buffer),
    HostNative::new("buffer-path", Arity::Exactly(1), buffer_path),
    HostNative::with_parameters("buffer-display-path", &BUFFER_DISPLAY_PATH),
    HostNative::new("buffer-name", Arity::Exactly(1), buffer_name),
    HostNative::new("buffer-dirty?", Arity::Exactly(1), buffer_dirty),
    HostNative::new("buffer-read-only?", Arity::Exactly(1), buffer_read_only),
    HostNative::new("buffer-live?", Arity::Exactly(1), buffer_live),
    HostNative::new("pane-live?", Arity::Exactly(1), pane_live),
    HostNative::new("trust-ask!", Arity::Exactly(1), trust_ask),
    HostNative::with_parameters("buffer-text", &BUFFER_TEXT),
    HostNative::new("buffer-line-count", Arity::Exactly(1), buffer_line_count),
    HostNative::new("buffer-char-count", Arity::Exactly(1), buffer_char_count),
    HostNative::with_parameters("buffer-lines", &BUFFER_LINES),
    HostNative::new("pane-cursor-line", Arity::Exactly(1), pane_cursor_line),
    HostNative::new("char-offset->line", Arity::Exactly(2), char_offset_to_line),
    HostNative::new("line->char-offset", Arity::Exactly(2), line_to_char_offset),
    HostNative::new(
        "pane-viewport-range",
        Arity::Exactly(1),
        pane_viewport_range,
    ),
    HostNative::new(
        "buffer-viewport-ranges",
        Arity::Exactly(1),
        buffer_viewport_ranges,
    ),
    HostNative::new("buffer-generation", Arity::Exactly(1), buffer_generation),
    HostNative::new("buffer-search", Arity::Exactly(2), buffer_search),
    HostNative::new(
        "word-search-pattern",
        Arity::Exactly(2),
        word_search_pattern,
    ),
    HostNative::new(
        "symbol-under-cursor",
        Arity::Exactly(1),
        symbol_under_cursor,
    ),
    HostNative::new("buffer-undo-tree", Arity::Exactly(1), buffer_undo_tree),
    HostNative::new("find-buffer", Arity::Exactly(1), find_buffer),
    HostNative::new("open-buffer!", Arity::Exactly(1), open_buffer),
    HostNative::with_parameters("close-buffer!", &CLOSE_BUFFER),
    HostNative::new("switch-to-buffer!", Arity::Exactly(2), switch_to_buffer),
    HostNative::new("read-only-buffer!", Arity::Exactly(2), read_only_buffer),
    HostNative::with_parameters("split-pane!", &SPLIT_PANE),
    HostNative::new("open-tab!", Arity::Exactly(1), open_tab),
    HostNative::new("diff-buffer-lines", Arity::Exactly(2), diff_buffer_lines),
    HostNative::new(
        "buffer-revision-diff",
        Arity::Exactly(2),
        buffer_revision_diff,
    ),
    HostNative::new(
        "buffer-changes-since",
        Arity::Exactly(2),
        buffer_changes_since,
    ),
];

/// `panes` as a list of pane values.
fn pane_list(heap: &mut Heap, panes: Vec<PaneRef>) -> Value {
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

/// `(buffer? value)`: whether `value` is a buffer value.
fn is_buffer(_: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Bool(
        heap.opaque::<ScriptBuffer>(arguments[0]).is_some(),
    ))
}

/// The entry `arguments[0]` of a `pane-selections` list, which the five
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

/// `(pane-selections pane)`: one `(anchor head start end primary?)` list
/// per selection of the pane, sorted by start. See
/// [`buffers::pane_selections`].
fn pane_selections(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let selections =
        buffers::pane_selections(ctx.host.live().map_err(raise)?.cursor(), pane).map_err(raise)?;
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

/// `(pane-selections-linewise? pane)`: see [`buffers::pane_selections_linewise`].
fn pane_selections_linewise(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let linewise =
        buffers::pane_selections_linewise(ctx.host.live().map_err(raise)?.cursor(), pane)
            .map_err(raise)?;
    Ok(Value::Bool(linewise))
}

/// `(pane-selections-charwise? pane)`: see [`buffers::pane_selections_charwise`].
fn pane_selections_charwise(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let charwise =
        buffers::pane_selections_charwise(ctx.host.live().map_err(raise)?.cursor(), pane)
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
    let values: Vec<Value> = buffers::buffers(ctx)
        .map_err(raise)?
        .into_iter()
        .map(|buffer| heap.alloc_opaque(ScriptBuffer(buffer)))
        .collect();
    Ok(heap.alloc_list(&values))
}

/// `(panes)`: see [`buffers::panes`].
fn open_panes(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(pane_list(heap, buffers::panes(ctx).map_err(raise)?))
}

/// `(buffer-panes buffer #:active-tab bool)`: see [`buffers::buffer_panes`].
fn buffer_panes(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer],
        named: [active_tab],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let tabs = if decode::boolean(or_false(active_tab), "#:active-tab")? {
        TabScope::Active
    } else {
        TabScope::All
    };
    Ok(pane_list(
        heap,
        buffers::buffer_panes(ctx.host.live().map_err(raise)?.buffers(), buffer, tabs),
    ))
}

/// `(focus-pane! pane)`: see [`buffers::focus_pane`].
fn focus_pane(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    buffers::focus_pane(ctx.host.live_write().map_err(raise)?.buffers(), pane).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(pane-buffer pane)`: the buffer value of the buffer `pane` was made
/// with, which two panes of one buffer share. A buffer value answers
/// itself, so a script's own procedure can take either as a buffer
/// parameter does. It answers for a closed pane or buffer too.
fn pane_buffer(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "pane")?;
    Ok(heap.alloc_opaque(ScriptBuffer(buffer)))
}

/// `(buffer-path buffer)`: see [`buffers::buffer_path`].
fn buffer_path(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    Ok(string_or_absent(
        heap,
        buffers::buffer_path(ctx.host.live().map_err(raise)?.buffers(), buffer),
    ))
}

/// `(buffer-display-path buffer #:relative base)`: the buffer's path ready to
/// print, `#f` for an unsaved buffer. With `base`, resolved against the
/// editor's working directory, the path relative to it when the file is
/// inside it.
fn buffer_display_path(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer],
        named: [relative],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let relative = ctx.optional_path_arg(heap, or_false(relative), "#:relative")?;
    let shown = ctx
        .host
        .live()
        .map_err(raise)?
        .buffers()
        .buffer_display_path(buffer, relative.as_ref());
    Ok(string_or_absent(heap, shown))
}

/// `(buffer-name buffer)`: see [`buffers::buffer_name`].
fn buffer_name(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let name =
        buffers::buffer_name(ctx.host.live().map_err(raise)?.buffers(), buffer).map_err(raise)?;
    Ok(convert::string(heap, name))
}

/// `(buffer-dirty? buffer)`: see [`buffers::buffer_dirty`].
fn buffer_dirty(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    Ok(Value::Bool(
        buffers::buffer_dirty(ctx.host.live().map_err(raise)?.buffers(), buffer).map_err(raise)?,
    ))
}

/// `(buffer-read-only? buffer)`: see [`buffers::buffer_read_only`].
fn buffer_read_only(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    Ok(Value::Bool(
        buffers::buffer_read_only(ctx.host.live().map_err(raise)?.buffers(), buffer)
            .map_err(raise)?,
    ))
}

/// `(buffer-live? buffer)`: whether the buffer is open. It never raises
/// for a closed buffer.
fn buffer_live(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    Ok(Value::Bool(buffers::buffer_live(
        ctx.host.live().map_err(raise)?.buffers(),
        buffer,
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

/// `(buffer-text buffer #:range range)`: see [`buffers::buffer_text`].
fn buffer_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer],
        named: [range],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let range = decode::optional(or_false(range), |range| {
        decode::char_range(heap, range, &"#:range")
    })?;
    let text = buffers::buffer_text(ctx.host.live().map_err(raise)?.buffers(), buffer, range)
        .map_err(raise)?;
    Ok(convert::string(heap, text))
}

/// `(buffer-line-count buffer)`: see [`buffers::buffer_line_count`].
fn buffer_line_count(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let count = buffers::buffer_line_count(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(convert::integer(count))
}

/// `(buffer-char-count buffer)`: see [`buffers::buffer_char_count`].
fn buffer_char_count(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let count = buffers::buffer_char_count(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(convert::integer(count))
}

/// `(buffer-lines buffer #:range range)`: see [`buffers::buffer_lines`].
fn buffer_lines(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer],
        named: [range],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let range = decode::optional(or_false(range), |range| {
        decode::line_range(heap, range, &"#:range")
    })?;
    let lines = buffers::buffer_lines(ctx.host.live().map_err(raise)?.buffers(), buffer, range)
        .map_err(raise)?;
    Ok(string_list(heap, lines))
}

/// `(pane-cursor-line pane)`: see [`buffers::pane_cursor_line`].
fn pane_cursor_line(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let line =
        buffers::pane_cursor_line(ctx.host.live().map_err(raise)?.cursor(), pane).map_err(raise)?;
    Ok(convert::integer(line))
}

/// `(char-offset->line buffer idx)`: see [`buffers::char_offset_to_line`].
fn char_offset_to_line(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let idx = decode::non_negative(arguments[1], "idx")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
    let line = buffers::char_offset_to_line(ctx.host.live().map_err(raise)?.buffers(), buffer, idx)
        .map_err(raise)?;
    Ok(convert::integer(line))
}

/// `(line->char-offset buffer line)`: see [`buffers::line_to_char_offset`].
fn line_to_char_offset(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let line = decode::non_negative(arguments[1], "line")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
    let offset =
        buffers::line_to_char_offset(ctx.host.live().map_err(raise)?.buffers(), buffer, line)
            .map_err(raise)?;
    Ok(convert::integer(offset))
}

/// `(pane-viewport-range pane)`: see [`buffers::pane_viewport_range`].
fn pane_viewport_range(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let range = buffers::pane_viewport_range(ctx.host.live().map_err(raise)?.buffers(), pane)
        .map_err(raise)?;
    Ok(convert::script_value(heap, range))
}

/// `(buffer-viewport-ranges buffer)`: see [`buffers::buffer_viewport_ranges`].
fn buffer_viewport_ranges(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let ranges = buffers::buffer_viewport_ranges(ctx.host.live().map_err(raise)?.buffers(), buffer);
    Ok(convert::script_value(heap, ranges))
}

/// `(buffer-generation buffer)`: see [`buffers::buffer_generation`].
fn buffer_generation(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let generation = buffers::buffer_generation(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(heap.alloc_opaque(generation))
}

/// `(buffer-search buffer re)`: see [`buffers::buffer_search`].
fn buffer_search(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let re = decode::opaque::<ScriptRegex>(heap, arguments[1], "re")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
    let found = buffers::buffer_search(
        ctx.host.live().map_err(raise)?.buffers(),
        buffer,
        re.regex(),
    )
    .map_err(raise)?;
    Ok(convert::script_value(heap, found))
}

/// `(word-search-pattern buffer word)`: see [`buffers::word_search_pattern`].
fn word_search_pattern(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let word = decode::string(heap, arguments[1], "word")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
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
    Ok(string_or_absent(heap, symbol))
}

/// `(buffer-undo-tree buffer)`: see [`buffers::buffer_undo_tree`].
fn buffer_undo_tree(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let tree = buffers::buffer_undo_tree(ctx.host.live().map_err(raise)?.buffers(), buffer)
        .map_err(raise)?;
    Ok(convert::script_value(heap, tree))
}

/// `(find-buffer path)`: see [`BufferReads::find_buffer`], `#f` for no buffer.
///
/// [`BufferReads::find_buffer`]: crate::host::BufferReads::find_buffer
fn find_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let path = ctx.queried_path_arg(heap, arguments[0], "path")?;
    let buffers = ctx.host.live().map_err(raise)?.buffers();
    let found = path.and_then(|path| buffers.find_buffer(&path));
    Ok(found.map_or(convert::ABSENT, |buffer| {
        heap.alloc_opaque(ScriptBuffer(buffer))
    }))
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
    Ok(heap.alloc_opaque(ScriptBuffer(opened)))
}

/// `(close-buffer! buffer #:discard-unsaved discard-unsaved)`: see
/// [`buffers::close_buffer`].
fn close_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer],
        named: [discard_unsaved],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let discard_unsaved = decode::boolean(or_false(discard_unsaved), "#:discard-unsaved")?;
    buffers::close_buffer(
        ctx.host.live_write().map_err(raise)?.buffers(),
        buffer,
        discard_unsaved,
    )
    .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(trust-ask! buffer)`: see
/// [`BufferWrites::ask_trust`](crate::host::BufferWrites::ask_trust).
fn trust_ask(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    ctx.host
        .live_write()
        .map_err(raise)?
        .buffers()
        .ask_trust(buffer);
    Ok(Value::Unspecified)
}

/// `(switch-to-buffer! pane target)`: see [`buffers::switch_to_buffer`].
fn switch_to_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let target = decode::buffer(heap, arguments[1], "target")?;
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

/// `(read-only-buffer! name text)`: see [`buffers::read_only_buffer`].
fn read_only_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let text = decode::string(heap, arguments[1], "text")?;
    let buffer = buffers::read_only_buffer(
        ctx.host.live_write().map_err(raise)?.buffers(),
        &name,
        &text,
    )
    .map_err(raise)?;
    Ok(heap.alloc_opaque(ScriptBuffer(buffer)))
}

/// `(split-pane! pane target #:vertical vertical)`: see
/// [`buffers::split_pane`]. `#f` when the pane is too small to split.
fn split_pane(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane, target],
        named: [vertical],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let target = decode::buffer(heap, target, "target")?;
    let split = if decode::boolean(or_false(vertical), "#:vertical")? {
        PaneSplit::SideBySide
    } else {
        PaneSplit::Stacked
    };
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    let target = decode::live_buffer_of(ctx, target, "target")?;
    let shown = buffers::split_pane(
        ctx.host.live_write().map_err(raise)?.buffers(),
        pane,
        target,
        split,
    )
    .map_err(raise)?;
    Ok(shown.map_or(convert::ABSENT, |shown| {
        heap.alloc_opaque(ScriptPane(shown))
    }))
}

/// `(open-tab! target)`: see [`buffers::open_tab`].
fn open_tab(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let target = decode::live_buffer(heap, ctx, arguments[0], "target")?;
    let shown = buffers::open_tab(ctx.host.live_write().map_err(raise)?.buffers(), target)
        .map_err(raise)?;
    Ok(heap.alloc_opaque(ScriptPane(shown)))
}

/// `(diff-buffer-lines buffer ref-text)`: see [`diff::diff_buffer_lines`].
fn diff_buffer_lines(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let ref_text = decode::string(heap, arguments[1], "ref-text")?;
    let hunks =
        diff::diff_buffer_lines(ctx.host.live().map_err(raise)?.buffers(), buffer, &ref_text)
            .map_err(raise)?;
    Ok(convert::script_value(heap, hunks))
}

/// `(buffer-revision-diff buffer revision)`: see [`diff::buffer_revision_diff`].
fn buffer_revision_diff(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::buffer(heap, arguments[0], "buffer")?;
    let revision = decode::non_negative(arguments[1], "revision")?;
    let buffer = decode::live_buffer_of(ctx, buffer, "buffer")?;
    let hunks = diff::buffer_revision_diff(ctx, buffer, revision).map_err(raise)?;
    Ok(convert::script_value(heap, hunks))
}

/// `(buffer-changes-since buffer generation)`: see
/// [`diff::buffer_changes_since`].
fn buffer_changes_since(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let generation = decode::opaque::<BufferGeneration>(heap, arguments[1], "generation")?;
    let hunks = diff::buffer_changes_since(ctx, buffer, generation).map_err(raise)?;
    Ok(convert::script_value(heap, hunks))
}
