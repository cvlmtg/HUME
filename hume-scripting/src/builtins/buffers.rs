//! Multi-buffer Steel builtins: buffer/pane query and lifecycle ops.
//!
//! All builtins guard against init-eval context (`EvalMode::Init` or
//! `PluginLoad`) via the `cmd`-gated `builtins!` registration table entry,
//! where editor refs are not available.  Calling any of these from
//! `init.scm` raises a Steel error instead of returning a meaningless
//! default.

use steel::rerrs::SteelErr;
use steel::rvals::{IntoSteelVal, SteelVal};

use super::SteelResult;
use super::args::{
    ArgPane, CHAR_RANGE_KEYS, HashEntry, LINE_RANGE_KEYS, bool_arg, char_range_value,
    line_range_list_value, line_range_value, list_of, not_live_err, optional_hash_entry,
    optional_hash_list, relative_base_arg, string_list, symbol_hash,
};
use super::errors::generic_err;
use super::ids::{BufferGeneration, SteelBufferKey, SteelPane};
use super::regex::ArgRegex;
use crate::SteelCtx;
use crate::host::{SelectionInfo, ShownHandle};
use hume_core::{BufferId, OnUnsaved, PaneHandle};
use hume_editing::text::BufferText;
use hume_ops::search::{SearchDirection, find_next_match};
use hume_platform::path::AbsolutePath;
use hume_rope::line::RopeyLine;
use hume_rope::lines::line_token_content;

// ── Focus builtins ─────────────────────────────────────────────────────────────

/// `(focused-pane)` → the pane focused *right now*, paired with the buffer
/// it shows: a live host read, freshly resolved on every call. See
/// [`crate::host::BufferHost::focused_pane`]'s doc for when this is (and
/// isn't) the right one to reach for: a command declaring a leading `pane`
/// parameter receives the pane it was invoked through that way (dispatch
/// injects it, same mechanism as `count`/`extend`/`arg`/`force`) instead of
/// reading this. It exists for code with no pane of its own to act on.
/// With `#:in-scope #t` it is `#f` when the calling code does not act on
/// the focused buffer (`crate::visibility`), for a hook about no buffer
/// that would otherwise act on a buffer its plugin never hears of.
pub(crate) fn focused_pane(ctx: &mut SteelCtx, in_scope: SteelVal) -> SteelResult {
    let in_scope = bool_arg(in_scope, "#:in-scope")?;
    let pane = ctx.host.buffers().focused_pane();
    if in_scope && !caller_sees(ctx)(pane.buffer()) {
        return Ok(SteelVal::BoolV(false));
    }
    Ok(SteelPane(pane).into_steel_val())
}

// ── Enumeration builtins ───────────────────────────────────────────────────────

/// `(buffers)` → list of every open buffer the calling code acts on
/// (`crate::visibility`), as `(bid . #f)`-paned handles (no pane of its
/// own) in open-order.
pub(crate) fn buffers(ctx: &mut SteelCtx) -> SteelResult {
    let ids = ctx.host.buffers().buffer_ids();
    let sees = caller_sees(ctx);
    let list = ids
        .into_iter()
        .filter(|&id| sees(id))
        .map(|id| SteelPane(PaneHandle::buffer_only(id)).into_steel_val());
    Ok(list_of(list))
}

/// Whether the calling code acts on a buffer (`crate::visibility`), judged
/// by the language the buffer has now.
fn caller_sees<'a>(ctx: &'a mut SteelCtx) -> impl Fn(BufferId) -> bool + 'a {
    let visibility = ctx.registries.lazy_registry.visibility_of(ctx.owner());
    let host = ctx.host.buffers();
    move |id| host.buffer_visible_to(id, &visibility)
}

/// `(panes)` → list of every open pane on a buffer the calling code acts
/// on (`crate::visibility`), across every tab, including panes in inactive
/// tabs, not just the ones currently on screen.
pub(crate) fn panes(ctx: &mut SteelCtx) -> SteelResult {
    let panes = ctx.host.buffers().panes();
    let sees = caller_sees(ctx);
    let list = panes
        .into_iter()
        .filter(|h| sees(h.buffer()))
        .map(|h| SteelPane(h).into_steel_val());
    Ok(list_of(list))
}

/// `(buffer-panes pane)` → list of every pane showing `pane`'s buffer,
/// focused pane first, then the rest of the active tab, then the other tabs
/// in tab order, each tab's focused pane first.
/// `(car (buffer-panes pane))` is the caller's own choice of a pane on the
/// buffer.
pub(crate) fn buffer_panes(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    let list = ctx
        .host
        .buffers()
        .buffer_panes(bid)
        .into_iter()
        .map(|h| SteelPane(h).into_steel_val());
    Ok(list_of(list))
}

/// `(buffer-key pane)` → an opaque, hashable, `equal?`-comparable key naming
/// `pane`'s buffer alone. Two panes on the same buffer produce equal keys,
/// unlike a `SteelPane` value itself (see `builtins::ids`'s module doc for
/// why this is a distinct type rather than a pane with its pane field
/// cleared). The idiom for per-buffer plugin state (a hash keyed by buffer,
/// a `debounce-by` key) that must coalesce regardless of which pane a
/// command or hook happened to carry.
pub(crate) fn buffer_key(pane: ArgPane) -> SteelResult {
    SteelBufferKey(pane.0.buffer())
        .into_steelval()
        .map_err(generic_err)
}

// ── Buffer property builtins ───────────────────────────────────────────────────

/// `(buffer-path pane)` → absolute path string, or `#f` for unsaved buffers.
pub(crate) fn buffer_path(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    match ctx.host.buffers().buffer_path(bid) {
        Some(p) => p
            .to_string_lossy()
            .into_owned()
            .into_steelval()
            .map_err(generic_err),
        None => Ok(SteelVal::BoolV(false)),
    }
}

/// `(buffer-display-path pane #:relative base)` → fully display-ready path
/// string (absolutized, `..`-free, UNC-stripped, `~`-collapsed) to print
/// verbatim, or `#f` for unsaved buffers. With `base`, the path relative to
/// it when the file is inside it. Unlike `buffer-path`, never suitable for
/// filesystem ops.
pub(crate) fn buffer_display_path(
    ctx: &mut SteelCtx,
    bid: BufferId,
    relative: SteelVal,
) -> SteelResult {
    let buffers = ctx.host.buffers();
    let base = relative_base_arg(relative, || buffers.cwd())?;
    match buffers.buffer_display_path(bid, base.as_ref()) {
        Some(p) => p.into_steelval().map_err(generic_err),
        None => Ok(SteelVal::BoolV(false)),
    }
}

/// `(buffer-name pane)` → display name (filename, or a scratch buffer's
/// `"*scratch*"`/`"*scratch-N*"`). `pane`'s
/// buffer liveness is already checked at resolve time (`LiveBuffer`), so a
/// `None` here would mean the host answered inconsistently with
/// `buffer_exists`. Never observed, but the trait still returns `Option`,
/// so it's handled rather than assumed.
pub(crate) fn buffer_name(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    ctx.host
        .buffers()
        .buffer_display_name(bid)
        .ok_or_else(|| not_live_err("pane", bid))?
        .into_steelval()
        .map_err(generic_err)
}

/// `(buffer-live? pane)` → `#t` if `pane`'s buffer still names an open
/// buffer, `#f` otherwise. Never raises, unlike every builtin with a checked
/// pane argument. The idiom for a timer, debounce, or async continuation whose
/// captured `pane` may have closed by the time it fires: check this first,
/// rather than discovering the fact via a raise from whatever builtin the
/// callback was actually going to call.
pub(crate) fn buffer_live(ctx: &mut SteelCtx, pane: ArgPane) -> SteelResult {
    Ok(SteelVal::BoolV(
        ctx.host.buffers().buffer_exists(pane.0.buffer()),
    ))
}

/// `(pane-live? pane)` → `#t` if `pane` names a pane that still exists and
/// still shows its own buffer, `#f` otherwise. Never raises: the pane-aware
/// sibling of `buffer-live?` above, for a debounced or async continuation
/// whose captured `pane` may have closed, or been repointed at another
/// buffer, by the time it fires.
pub(crate) fn pane_live(ctx: &mut SteelCtx, pane: ArgPane) -> SteelResult {
    Ok(SteelVal::BoolV(ctx.host.buffers().pane_live(pane.0)))
}

/// `(buffer-dirty? pane)` → `#t` if the buffer has unsaved edits.
pub(crate) fn buffer_dirty(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    let dirty = ctx
        .host
        .buffers()
        .buffer_is_dirty(bid)
        .ok_or_else(|| not_live_err("pane", bid))?;
    Ok(SteelVal::BoolV(dirty))
}

/// `(buffer-read-only? pane)` → `#t` for a read-only view buffer.
pub(crate) fn buffer_read_only(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    let read_only = ctx
        .host
        .buffers()
        .buffer_is_read_only(bid)
        .ok_or_else(|| not_live_err("pane", bid))?;
    Ok(SteelVal::BoolV(read_only))
}

/// `(buffer-generation pane)` → an opaque [`BufferGeneration`], a new one
/// after every mutation to `pane`'s buffer and `equal?` to every value read
/// before the next. The staleness token `#:expect-generation` and
/// `buffer-changes-since` take.
pub(crate) fn buffer_generation(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(BufferGeneration {
        buffer: bid,
        generation: live_text(ctx, bid)?.generation(),
    }
    .into_steel_val())
}

/// `(buffer-search pane re)` → `(hash 'start-char s 'end-char e)` for the
/// first match of the `regex` value `re` in `pane`'s buffer, `#f` when
/// nothing matches. Moves no selection and leaves the current search alone.
pub(crate) fn buffer_search(ctx: &mut SteelCtx, bid: BufferId, re: ArgRegex) -> SteelResult {
    let text = live_text(ctx, bid)?;
    let start = text.clusters().first().into();
    let found = find_next_match(&text, re.regex(), start, SearchDirection::Forward);
    Ok(found.map_or(SteelVal::BoolV(false), |(span, _)| {
        char_range_value(span.chars())
    }))
}

/// `(word-search-pattern pane word)` → the search input `*` sets for `word`
/// in `pane`'s buffer: `word` matched literally, anchored as a whole word
/// where that buffer's `word-chars` and the regex engine agree on its edge
/// characters. Compile it with `regex` to pass it to `buffer-search`.
/// Raises for an empty word.
pub(crate) fn word_search_pattern(ctx: &mut SteelCtx, bid: BufferId, word: String) -> SteelResult {
    if word.is_empty() {
        return Err(generic_err("word is empty"));
    }
    let pattern = ctx
        .host
        .buffers()
        .word_search_pattern(bid, &word)
        .ok_or_else(|| not_live_err("pane", bid))?;
    Ok(SteelVal::StringV(pattern.into()))
}

/// `(buffer-undo-tree pane)` → a list with one `(hash 'id 'parent 'age-secs
/// 'current? 'saved?)` per revision of `pane`'s buffer's undo history, in id
/// order (every parent precedes its children). `'parent` is `#f` for the
/// root; `'age-secs` is whole seconds since the revision was recorded.
pub(crate) fn buffer_undo_tree(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    let nodes = ctx
        .host
        .buffers()
        .buffer_undo_tree(bid)
        .ok_or_else(|| not_live_err("pane", bid))?;
    Ok(list_of(nodes.into_iter().map(|node| {
        symbol_hash([
            ("id", SteelVal::IntV(node.id as isize)),
            (
                "parent",
                node.parent
                    .map_or(SteelVal::BoolV(false), |p| SteelVal::IntV(p as isize)),
            ),
            ("age-secs", SteelVal::IntV(node.age_secs as isize)),
            ("current?", SteelVal::BoolV(node.current)),
            ("saved?", SteelVal::BoolV(node.saved)),
        ])
    })))
}

/// `(%buffer-text pane range)`: Rust half of the bootstrap-wrapped
/// `(buffer-text pane #:range ..)`. The buffer's full live (dirty) content,
/// trailing `\n` included, or with `range` (a char range value, see
/// [`char_range_value`]) its chars in `[start-char, end-char)`, 0-based,
/// end-exclusive. Raises rather than clamping on a missing end, an end past
/// the buffer's length, or `end-char` before `start-char`.
pub(crate) fn buffer_text(ctx: &mut SteelCtx, bid: BufferId, range: SteelVal) -> SteelResult {
    let range = optional_hash_entry(range, "#:range", CHAR_RANGE_KEYS)?
        .map(|range| range.char_range())
        .transpose()?;
    let text = live_text(ctx, bid)?;
    let content = match range {
        None => text.to_string(),
        Some((start, end)) => {
            let range = text
                .checked_range(start, end)
                .map_err(|e| generic_err(format!("#:range {e}")))?;
            text.slice(range).to_string()
        }
    };
    Ok(SteelVal::StringV(content.into()))
}

/// `(buffer-line-count pane)` → int: `pane`'s buffer's content line count,
/// excluding the phantom line past its structural trailing `\n` (matches
/// the statusline and `:w`). O(1): reads the text's line count rather than
/// counting a materialized `(buffer-lines pane)` list.
pub(crate) fn buffer_line_count(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(SteelVal::IntV(
        live_text(ctx, bid)?.content_line_count().get() as isize,
    ))
}

/// `bid`'s live text. `bid` was checked live when the pane argument
/// resolved, so the not-live error is for a host that answers inconsistently
/// with `buffer_exists`.
pub(super) fn live_text(ctx: &mut SteelCtx, bid: BufferId) -> Result<BufferText, SteelErr> {
    ctx.host
        .buffers()
        .live_text(bid)
        .ok_or_else(|| not_live_err("pane", bid))
}

/// `(buffer-char-count pane)` → int: `pane`'s buffer's length in chars,
/// structural trailing `\n` included. O(1), with no `buffer-text` copy.
pub(crate) fn buffer_char_count(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(SteelVal::IntV(live_text(ctx, bid)?.len_chars() as isize))
}

/// `(%buffer-lines pane range)`: Rust half of the bootstrap-wrapped
/// `(buffer-lines pane #:range ..)`. `range` is a line range value (see
/// [`line_range_value`]) or `#f` for every content line. Content lines in
/// `[start-line, end-line)`, 0-based, end-exclusive, each with its trailing
/// line break stripped. The phantom line past the buffer's structural
/// trailing `\n` is never included (matches the statusline's and `:w`'s line
/// count). Raises rather than clamping on a missing end, `start-line >
/// end-line`, or `end-line` past the line count.
pub(crate) fn buffer_lines(ctx: &mut SteelCtx, bid: BufferId, range: SteelVal) -> SteelResult {
    const LABEL: &str = "#:range";
    let text = live_text(ctx, bid)?;
    let line_count = text.content_line_count();
    let range = match optional_line_range_arg(range, LABEL, line_count)? {
        Some(range) => range,
        None => every_line(line_count),
    };
    let lines = text
        .line_tokens_at(RopeyLine::from(range.start))
        .take(range.end.lines_since(range.start))
        .map(line_token_content);
    Ok(string_list(lines))
}

/// A `#:ranges` argument, a list of line range values (see
/// [`line_range_value`]) or `#f` for every line, as content lines of a buffer
/// with `line_count` of them. Raises on a value that is not a list, and on
/// an item [`line_range_entry`] refuses.
pub(super) fn line_ranges_arg(
    ranges: SteelVal,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<Vec<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>>, SteelErr> {
    const LABEL: &str = "#:ranges";
    match optional_hash_list(ranges, LABEL, LINE_RANGE_KEYS, |entry| {
        line_range_entry(entry, LABEL, line_count)
    })? {
        Some(ranges) => Ok(ranges),
        None => Ok(vec![every_line(line_count)]),
    }
}

/// A line range value as content lines of a buffer with `line_count` of them,
/// or `None` for `#f`, as [`line_range_entry`] reads it.
pub(super) fn optional_line_range_arg(
    val: SteelVal,
    label: &str,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<Option<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>>, SteelErr> {
    optional_hash_entry(val, label, LINE_RANGE_KEYS)?
        .map(|entry| line_range_entry(&entry, label, line_count))
        .transpose()
}

/// A line range value's `entry` as content lines of a buffer with
/// `line_count` of them. Errors name `label`, and refuse `start > end`, `end`
/// past `line_count`, and a missing key.
fn line_range_entry(
    entry: &HashEntry,
    label: &str,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>, SteelErr> {
    let (start, end) = entry.line_range()?;
    line_range_bounds(start, end, label, line_count)
}

/// Every content line of a buffer with `line_count` of them.
fn every_line(
    line_count: hume_rope::line::ContentLineCount,
) -> hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine> {
    hume_rope::offset::ExclusiveRange::new(
        hume_rope::line::ContentLine::default(),
        line_count.end_exclusive(),
    )
}

fn line_range_bounds(
    start: usize,
    end: usize,
    label: &str,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<hume_rope::offset::ExclusiveRange<hume_rope::line::ContentLine>, SteelErr> {
    match (
        content_line_bound(start, line_count),
        content_line_bound(end, line_count),
    ) {
        (Some(start), Some(end)) if start <= end => {
            Ok(hume_rope::offset::ExclusiveRange::new(start, end))
        }
        _ => Err(generic_err(format!(
            "{label}: range {start}..{end} out of bounds for a {}-line buffer",
            line_count.get()
        ))),
    }
}

// ── Mutating builtins ─────────────────────────────────────────────────────────

/// `(open-buffer! path)` → a pane-less handle for the opened buffer.
///
/// Opens `path` as a new buffer and returns its handle. If the path is
/// already open, returns the existing buffer's handle without opening a new
/// one. Does not switch the focused pane; call `(switch-to-buffer! pane
/// target)` separately if desired.
///
/// Language detection can't run inline here (it needs Steel-eval capability
/// this builtin's host doesn't hold), so the editor-side open chokepoint
/// (`buffer::lifecycle::open_and_notify`) queues it onto
/// `EditorState.pending_language_detection` instead; `Editor::
/// apply_script_effects` drains it once this eval returns.
pub(crate) fn open_buffer(ctx: &mut SteelCtx, path: AbsolutePath) -> SteelResult {
    let bid = ctx.host.buffers().open_buffer(&path).map_err(generic_err)?;
    SteelPane(PaneHandle::buffer_only(bid))
        .into_steelval()
        .map_err(generic_err)
}

/// `(%close-buffer! pane discard-unsaved)` → void, behind `close-buffer!`'s
/// `#:discard-unsaved` keyword wrapper.
///
/// Closes `pane`'s buffer. Raises a Steel error for an invalid or unknown
/// buffer, one with unsaved changes unless `discard-unsaved` is `#t`, or
/// one a pipe is running in.
pub(crate) fn close_buffer(
    ctx: &mut SteelCtx,
    bid: BufferId,
    discard_unsaved: SteelVal,
) -> SteelResult {
    let on_unsaved = OnUnsaved::from_force(bool_arg(discard_unsaved, "#:discard-unsaved")?);
    // The host applies the close (and its focus fallout) synchronously, not
    // as a deferred effect: `focused-pane`/`switch-to-buffer!`'s own
    // `focused_pane()` read already sees it on their very next call.
    ctx.host
        .buffers()
        .close_buffer(bid, on_unsaved)
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(switch-to-buffer! pane target)` → the pane, now showing `target`'s
/// buffer.
///
/// Redirects `pane`'s own pane to `target`'s buffer, recording the current
/// position in the jump list. `pane` itself still names the buffer the pane
/// left. Raises a Steel error for an invalid or
/// unknown `target`, or when `pane` carries no pane, a closed one, or one
/// that no longer shows `pane`'s own buffer.
pub(crate) fn switch_to_buffer(
    ctx: &mut SteelCtx,
    pane: ShownHandle,
    target: BufferId,
) -> SteelResult {
    ctx.host
        .buffers()
        .switch_to_buffer(pane, target)
        .map(|shown| SteelPane::new(shown).into_steel_val())
        .map_err(generic_err)
}

/// `(show-read-only-buffer! pane name text)` → the pane, now showing the
/// view.
///
/// Shows `text` on `pane`'s own pane in a read-only buffer labelled
/// `[name]`, cursor on the first line, recording no jump. A later call with
/// the same `name` replaces the text in that same buffer. Raises for an
/// empty `name`, one the editor's own views use (`messages`,
/// `plugin-status`, `lsp-status`), or a `pane` that `switch-to-buffer!`
/// would also refuse.
pub(crate) fn show_read_only_buffer(
    ctx: &mut SteelCtx,
    pane: ShownHandle,
    name: String,
    text: String,
) -> SteelResult {
    ctx.host
        .buffers()
        .show_read_only_buffer(pane, &name, &text)
        .map(|shown| SteelPane::new(shown).into_steel_val())
        .map_err(generic_err)
}

// ── Live cursor/selection reads ───────────────────────────────────────────────

/// `(buffer-cursor-line pane)` → 0-indexed content line of the primary
/// cursor in `pane`'s own pane.
///
/// Reads live state: reflects any synchronous edits or motions that ran
/// earlier in the same Steel eval (e.g. after `(move-left)`).
pub(crate) fn buffer_cursor_line(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::IntV(
        ctx.host
            .cursor()
            .buffer_cursor_line(pane)
            .map_err(generic_err)?
            .index() as isize,
    ))
}

/// `(buffer-selections pane)` → list of `(anchor head start end primary?)`
/// per selection in `pane`'s own pane, each built by [`selection_entry`].
/// Sorted by selection start, with one `primary?` = `#t`.
pub(crate) fn buffer_selections(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    let sels = ctx
        .host
        .cursor()
        .buffer_selections(pane)
        .map_err(generic_err)?;
    Ok(list_of(sels.into_iter().map(selection_entry)))
}

/// One `buffer-selections` entry, `(anchor head start end primary?)`: a
/// positional list rather than a hash, since a hash costs a hasher and a trie
/// node per selection. The `selection-*` builtins are its readers, through
/// [`decode_selection`], its inverse. Offsets are 0-indexed chars, direction
/// preserved (anchor > head when backward); `start`..`end` is what the
/// selection covers, `end` exclusive.
fn selection_entry(sel: SelectionInfo) -> SteelVal {
    list_of([
        SteelVal::IntV(sel.anchor as isize),
        SteelVal::IntV(sel.head as isize),
        SteelVal::IntV(sel.start as isize),
        SteelVal::IntV(sel.end as isize),
        SteelVal::BoolV(sel.primary),
    ])
}

/// Reads back a [`selection_entry`]; raises for any other value.
fn decode_selection(entry: &SteelVal) -> Result<SelectionInfo, SteelErr> {
    let offset = |val: Option<&SteelVal>| match val {
        Some(SteelVal::IntV(n)) => usize::try_from(*n).ok(),
        _ => None,
    };
    if let SteelVal::ListV(list) = entry
        && let mut fields = list.iter()
        && let (
            Some(anchor),
            Some(head),
            Some(start),
            Some(end),
            Some(SteelVal::BoolV(primary)),
            None,
        ) = (
            offset(fields.next()),
            offset(fields.next()),
            offset(fields.next()),
            offset(fields.next()),
            fields.next(),
            fields.next(),
        )
    {
        return Ok(SelectionInfo {
            anchor,
            head,
            start,
            end,
            primary: *primary,
        });
    }
    steel::stop!(TypeMismatch =>
        "expected a buffer-selections entry (anchor head start end primary?), got {}", entry)
}

/// `(selection-anchor sel)`: the char offset `sel` is anchored at.
pub(crate) fn selection_anchor(sel: SteelVal) -> SteelResult {
    Ok(SteelVal::IntV(decode_selection(&sel)?.anchor as isize))
}

/// `(selection-head sel)`: the char offset of `sel`'s head, its cursor.
pub(crate) fn selection_head(sel: SteelVal) -> SteelResult {
    Ok(SteelVal::IntV(decode_selection(&sel)?.head as isize))
}

/// `(selection-start-char sel)`: the first char offset `sel` covers.
pub(crate) fn selection_start_char(sel: SteelVal) -> SteelResult {
    Ok(SteelVal::IntV(decode_selection(&sel)?.start as isize))
}

/// `(selection-end-char sel)`: the char offset one past the last one `sel`
/// covers.
pub(crate) fn selection_end_char(sel: SteelVal) -> SteelResult {
    Ok(SteelVal::IntV(decode_selection(&sel)?.end as isize))
}

/// `(selection-primary? sel)`: whether `sel` is the primary selection.
pub(crate) fn selection_primary(sel: SteelVal) -> SteelResult {
    Ok(SteelVal::BoolV(decode_selection(&sel)?.primary))
}

/// `(char-offset->line pane idx)` → 0-indexed content line containing 0-indexed
/// char offset `idx` in `pane`'s buffer's live text; `idx` equal to the
/// buffer length in chars is on the last content line. Raises when `idx` is
/// past the buffer length, and on a stale buffer, same
/// liveness contract as every other explicit-pane builtin, checked at
/// resolve time (`LiveBuffer`) after `idx` is decoded, so a malformed
/// `idx` still raises its own error on a stale buffer rather than being
/// masked behind the liveness one (steel-core decodes `idx`'s own `Usize`
/// argument type first regardless, left to right, but the ordering holds
/// either way).
pub(crate) fn char_offset_to_line(ctx: &mut SteelCtx, bid: BufferId, idx: usize) -> SteelResult {
    let text = live_text(ctx, bid)?;
    let offset = text.checked_offset(idx).map_err(generic_err)?;
    Ok(SteelVal::IntV(text.char_to_line(offset).index() as isize))
}

/// `line` as a content line of a buffer with `line_count` content lines
/// ([`BufferText::content_line_count`]), or `Err` past the last one. The buffer's trailing
/// phantom line is past it: it has no `\n` of its own and nothing to address.
pub(super) fn content_line_arg(
    line: usize,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<hume_rope::line::ContentLine, String> {
    if line >= line_count.get() {
        return Err(format!(
            "line {line} is out of range (buffer has {} content lines)",
            line_count.get()
        ));
    }
    // Trusted mint: the check above is what licenses ContentLine::new here.
    Ok(hume_rope::line::ContentLine::new(line))
}

/// `bound` as a bound of a content-line range in a buffer with `line_count`
/// content lines, or `None` past the line count. `line_count` itself is a
/// bound: the exclusive end one past the last line, which
/// `ContentLine::checked` would reject.
pub(super) fn content_line_bound(
    bound: usize,
    line_count: hume_rope::line::ContentLineCount,
) -> Option<hume_rope::line::ContentLine> {
    // Trusted mint: the check is what licenses ContentLine::new here.
    (bound <= line_count.get()).then(|| hume_rope::line::ContentLine::new(bound))
}

/// `(line->char-offset pane line)` → 0-based char offset where 0-based content
/// `line` starts in `pane`'s buffer's live text. Raises on a stale buffer or
/// a `line` past the content line count, same bounds contract as
/// `buffer-lines` (raises rather than clamping).
///
/// Named for the conversion family (`char-offset->line`, `lsp-position->char-offset`,
/// `lsp-range->char-range`, `path->display`), not the `buffer-text`/
/// `buffer-lines` accessor family.
pub(crate) fn line_to_char_offset(ctx: &mut SteelCtx, bid: BufferId, line: usize) -> SteelResult {
    let text = live_text(ctx, bid)?;
    let line = content_line_arg(line, text.content_line_count()).map_err(generic_err)?;
    Ok(SteelVal::IntV(
        text.line_to_char(line.into()).index() as isize
    ))
}

/// `(viewport-range pane)` → `(hash 'start-line first-line 'end-line end-line)` of the
/// lines `pane`'s own pane shows below its scope header rows: 0-based,
/// end-exclusive, matching `buffer-lines`' range convention. Raises when `pane` carries no pane, a closed one, or
/// one that no longer shows `pane`'s buffer. Answers for a background-tab
/// pane too, with the lines it shows once that tab is focused. Reads live
/// view state, which only exists at command dispatch, hook fire, or a
/// queued-call drain.
pub(crate) fn viewport_range(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    let range = ctx
        .host
        .buffers()
        .viewport_range(pane)
        .map_err(generic_err)?;
    Ok(line_range_value(range))
}

/// `(buffer-viewport-ranges pane)` → `(hash 'ranges ranges 'headers
/// headers)`: the lines every pane showing `pane`'s buffer shows.
/// `ranges` lists `viewport-range` values sorted by start, the ranges that
/// overlap or touch joined; `headers` lists, as ranges joined the same
/// way, the lines the panes' scope header rows show that no range covers.
/// Both are `'()` when no pane shows the buffer.
pub(crate) fn buffer_viewport_ranges(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    let shown = ctx.host.buffers().buffer_viewport_ranges(bid);
    Ok(symbol_hash([
        ("ranges", line_range_list_value(shown.ranges)),
        ("headers", line_range_list_value(shown.headers)),
    ]))
}

/// `(selections-linewise? pane)`.
pub(crate) fn selections_linewise(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::BoolV(
        ctx.host
            .cursor()
            .selections_linewise(pane)
            .map_err(generic_err)?,
    ))
}

/// `(selections-charwise? pane)`.
pub(crate) fn selections_charwise(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::BoolV(
        ctx.host
            .cursor()
            .selections_charwise(pane)
            .map_err(generic_err)?,
    ))
}

/// `(symbol-under-cursor pane)`.
pub(crate) fn symbol_under_cursor(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::StringV(
        ctx.host
            .cursor()
            .symbol_under_cursor(pane)
            .map_err(generic_err)?
            .into(),
    ))
}

#[cfg(test)]
mod tests;
