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
    ABSENT, ArgPane, CHAR_RANGE_KEYS, HashEntry, LINE_RANGE_KEYS, bool_arg, list_of,
    optional_hash_entry, optional_hash_list, optional_path_arg, string_list,
};
use super::errors::generic_err;
use super::ids::{ScriptBufferKey, ScriptPane};
use super::regex::ArgRegex;
use crate::SteelCtx;
use crate::host::{SelectionInfo, ShownHandle};
use crate::procedures::buffers as procedure;
use hume_core::{BufferId, PaneHandle};
use hume_editing::text::BufferText;
use hume_platform::path::AbsolutePath;
use hume_rope::line::{ContentLine, ContentLineCount};
use hume_rope::offset::ExclusiveRange;

/// `panes` as a list of pane values.
fn pane_list(panes: Vec<PaneHandle>) -> SteelVal {
    list_of(panes.into_iter().map(|h| ScriptPane(h).into_steel_val()))
}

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
    Ok(procedure::focused_pane(ctx, in_scope)
        .map_or(ABSENT, |pane| ScriptPane(pane).into_steel_val()))
}

// ── Enumeration builtins ───────────────────────────────────────────────────────

/// `(buffers)` → list of every open buffer the calling code acts on
/// (`crate::visibility`), as `(bid . #f)`-paned handles (no pane of its
/// own) in open-order.
pub(crate) fn buffers(ctx: &mut SteelCtx) -> SteelResult {
    Ok(pane_list(procedure::buffers(ctx)))
}

/// `(panes)` → list of every open pane on a buffer the calling code acts
/// on (`crate::visibility`), across every tab, including panes in inactive
/// tabs, not just the ones currently on screen.
pub(crate) fn panes(ctx: &mut SteelCtx) -> SteelResult {
    Ok(pane_list(procedure::panes(ctx)))
}

/// `(buffer-panes pane)` → list of every pane showing `pane`'s buffer,
/// focused pane first, then the rest of the active tab, then the other tabs
/// in tab order, each tab's focused pane first.
/// `(car (buffer-panes pane))` is the caller's own choice of a pane on the
/// buffer.
pub(crate) fn buffer_panes(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(pane_list(procedure::buffer_panes(ctx.editor(), bid)))
}

/// `(buffer-key pane)` → an opaque, hashable, `equal?`-comparable key naming
/// `pane`'s buffer alone. Two panes on the same buffer produce equal keys,
/// unlike a `ScriptPane` value itself (see `builtins::ids`'s module doc for
/// why this is a distinct type rather than a pane with its pane field
/// cleared). The idiom for per-buffer plugin state (a hash keyed by buffer,
/// a `debounce-by` key) that must coalesce regardless of which pane a
/// command or hook happened to carry.
pub(crate) fn buffer_key(pane: ArgPane) -> SteelResult {
    ScriptBufferKey(pane.0.buffer())
        .into_steelval()
        .map_err(generic_err)
}

// ── Buffer property builtins ───────────────────────────────────────────────────

/// `(buffer-path pane)` → absolute path string, or `#f` for unsaved buffers.
pub(crate) fn buffer_path(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(procedure::buffer_path(ctx.editor(), bid)
        .map_or(ABSENT, |path| SteelVal::StringV(path.into())))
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
    let relative = optional_path_arg(relative, "#:relative")?;
    Ok(
        procedure::buffer_display_path(ctx.editor(), bid, relative.as_deref())
            .map_err(generic_err)?
            .map_or(ABSENT, |path| SteelVal::StringV(path.into())),
    )
}

/// `(buffer-name pane)` → display name (filename, or a scratch buffer's
/// `"*scratch*"`/`"*scratch-N*"`).
pub(crate) fn buffer_name(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    let name = procedure::buffer_name(ctx.editor(), bid).map_err(generic_err)?;
    Ok(SteelVal::StringV(name.into()))
}

/// `(buffer-live? pane)` → `#t` if `pane`'s buffer still names an open
/// buffer, `#f` otherwise. Never raises, unlike every builtin with a checked
/// pane argument. The idiom for a timer, debounce, or async continuation whose
/// captured `pane` may have closed by the time it fires: check this first,
/// rather than discovering the fact via a raise from whatever builtin the
/// callback was actually going to call.
pub(crate) fn buffer_live(ctx: &mut SteelCtx, pane: ArgPane) -> SteelResult {
    Ok(SteelVal::BoolV(procedure::buffer_live(
        ctx.editor(),
        pane.0.buffer(),
    )))
}

/// `(pane-live? pane)` → `#t` if `pane` names a pane that still exists and
/// still shows its own buffer, `#f` otherwise. Never raises: the pane-aware
/// sibling of `buffer-live?` above, for a debounced or async continuation
/// whose captured `pane` may have closed, or been repointed at another
/// buffer, by the time it fires.
pub(crate) fn pane_live(ctx: &mut SteelCtx, pane: ArgPane) -> SteelResult {
    Ok(SteelVal::BoolV(procedure::pane_live(ctx.editor(), pane.0)))
}

/// `(buffer-dirty? pane)` → `#t` if the buffer has unsaved edits.
pub(crate) fn buffer_dirty(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(SteelVal::BoolV(
        procedure::buffer_dirty(ctx.editor(), bid).map_err(generic_err)?,
    ))
}

/// `(buffer-read-only? pane)` → `#t` for a read-only view buffer.
pub(crate) fn buffer_read_only(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(SteelVal::BoolV(
        procedure::buffer_read_only(ctx.editor(), bid).map_err(generic_err)?,
    ))
}

/// `(buffer-generation pane)` → an opaque [`BufferGeneration`], a new one
/// after every mutation to `pane`'s buffer and `equal?` to every value read
/// before the next. The staleness token `#:expect-generation` and
/// `buffer-changes-since` take.
///
/// [`BufferGeneration`]: super::ids::BufferGeneration
pub(crate) fn buffer_generation(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(procedure::buffer_generation(ctx.editor(), bid)
        .map_err(generic_err)?
        .into_steel_val())
}

/// `(buffer-search pane re)` → `(hash 'start-char s 'end-char e)` for the
/// first match of the `regex` value `re` in `pane`'s buffer, `#f` when
/// nothing matches. Moves no selection and leaves the current search alone.
pub(crate) fn buffer_search(ctx: &mut SteelCtx, bid: BufferId, re: ArgRegex) -> SteelResult {
    Ok(procedure::buffer_search(ctx.editor(), bid, re.regex())
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(word-search-pattern pane word)` → the search input `*` sets for `word`
/// in `pane`'s buffer: `word` matched literally, anchored as a whole word
/// where that buffer's `word-chars` and the regex engine agree on its edge
/// characters. Compile it with `regex` to pass it to `buffer-search`.
/// Raises for an empty word.
pub(crate) fn word_search_pattern(ctx: &mut SteelCtx, bid: BufferId, word: String) -> SteelResult {
    let pattern = procedure::word_search_pattern(ctx.editor(), bid, &word).map_err(generic_err)?;
    Ok(SteelVal::StringV(pattern.into()))
}

/// `(buffer-undo-tree pane)` → a list with one `(hash 'id 'parent 'age-secs
/// 'current? 'saved?)` per revision of `pane`'s buffer's undo history, in id
/// order (every parent precedes its children). `'parent` is `#f` for the
/// root; `'age-secs` is whole seconds since the revision was recorded.
pub(crate) fn buffer_undo_tree(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(procedure::buffer_undo_tree(ctx.editor(), bid)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(%buffer-text pane range)`: Rust half of the bootstrap-wrapped
/// `(buffer-text pane #:range ..)`. The buffer's full live (dirty) content,
/// trailing `\n` included, or with `range` (a char range value, see
/// [`char_range_value`](super::args::char_range_value)) its chars in
/// `[start-char, end-char)`, 0-based, end-exclusive. Raises rather than
/// clamping on a missing end, an end past the buffer's length, or `end-char`
/// before `start-char`.
pub(crate) fn buffer_text(ctx: &mut SteelCtx, bid: BufferId, range: SteelVal) -> SteelResult {
    let range = optional_hash_entry(range, "#:range", CHAR_RANGE_KEYS)?
        .map(|range| range.char_range())
        .transpose()?;
    let content = procedure::buffer_text(ctx.editor(), bid, range).map_err(generic_err)?;
    Ok(SteelVal::StringV(content.into()))
}

/// `(buffer-line-count pane)` → int: `pane`'s buffer's content line count,
/// excluding the phantom line past its structural trailing `\n` (matches
/// the statusline and `:w`). O(1): reads the text's line count rather than
/// counting a materialized `(buffer-lines pane)` list.
pub(crate) fn buffer_line_count(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(SteelVal::IntV(
        procedure::buffer_line_count(ctx.editor(), bid).map_err(generic_err)? as isize,
    ))
}

/// `bid`'s live text, for the builtins of other groups.
pub(super) fn live_text(ctx: &mut SteelCtx, bid: BufferId) -> Result<BufferText, SteelErr> {
    procedure::live_text(ctx.editor(), bid).map_err(generic_err)
}

/// `(buffer-char-count pane)` → int: `pane`'s buffer's length in chars,
/// structural trailing `\n` included. O(1), with no `buffer-text` copy.
pub(crate) fn buffer_char_count(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(SteelVal::IntV(
        procedure::buffer_char_count(ctx.editor(), bid).map_err(generic_err)? as isize,
    ))
}

/// `(%buffer-lines pane range)`: Rust half of the bootstrap-wrapped
/// `(buffer-lines pane #:range ..)`. `range` is a line range value (see
/// [`line_range_value`](super::args::line_range_value)) or `#f` for every
/// content line. Content lines in `[start-line, end-line)`, 0-based,
/// end-exclusive, each with its trailing line break stripped. The phantom
/// line past the buffer's structural trailing `\n` is never included
/// (matches the statusline's and `:w`'s line count). Raises rather than
/// clamping on a missing end, `start-line > end-line`, or `end-line` past the
/// line count.
pub(crate) fn buffer_lines(ctx: &mut SteelCtx, bid: BufferId, range: SteelVal) -> SteelResult {
    let range = optional_line_range(range, "#:range")?;
    let lines = procedure::buffer_lines(ctx.editor(), bid, range).map_err(generic_err)?;
    Ok(string_list(lines))
}

/// A `#:ranges` argument, a list of line range values (see
/// [`line_range_value`](super::args::line_range_value)) or `#f` for every
/// line, as content lines of a buffer with `line_count` of them. Raises on a
/// value that is not a list, and on an item [`line_range_entry`] refuses.
pub(super) fn line_ranges_arg(
    ranges: SteelVal,
    line_count: ContentLineCount,
) -> Result<Vec<ExclusiveRange<ContentLine>>, SteelErr> {
    const LABEL: &str = "#:ranges";
    match optional_hash_list(ranges, LABEL, LINE_RANGE_KEYS, |entry| {
        line_range_entry(entry, LABEL, line_count)
    })? {
        Some(ranges) => Ok(ranges),
        None => Ok(vec![procedure::every_line(line_count)]),
    }
}

/// A line range value as its `(start, end)` lines, or `None` for `#f`.
fn optional_line_range(val: SteelVal, label: &str) -> Result<Option<(usize, usize)>, SteelErr> {
    optional_hash_entry(val, label, LINE_RANGE_KEYS)?
        .map(|entry| entry.line_range())
        .transpose()
}

/// A line range value as content lines of a buffer with `line_count` of them,
/// or `None` for `#f`, as [`line_range_entry`] reads it.
pub(super) fn optional_line_range_arg(
    val: SteelVal,
    label: &str,
    line_count: ContentLineCount,
) -> Result<Option<ExclusiveRange<ContentLine>>, SteelErr> {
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
    line_count: ContentLineCount,
) -> Result<ExclusiveRange<ContentLine>, SteelErr> {
    let (start, end) = entry.line_range()?;
    procedure::line_range_bounds(start, end, label, line_count).map_err(generic_err)
}

// ── Mutating builtins ─────────────────────────────────────────────────────────

/// `(open-buffer! path)` → a pane-less handle for the opened buffer.
///
/// Opens `path` as a new buffer and returns its handle. If the path is
/// already open, returns the existing buffer's handle without opening a new
/// one. Does not switch the focused pane; call `(switch-to-buffer! pane
/// target)` separately if desired.
pub(crate) fn open_buffer(ctx: &mut SteelCtx, path: AbsolutePath) -> SteelResult {
    let pane = procedure::open_buffer(ctx.editor(), &path).map_err(generic_err)?;
    Ok(ScriptPane(pane).into_steel_val())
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
    let discard_unsaved = bool_arg(discard_unsaved, "#:discard-unsaved")?;
    procedure::close_buffer(ctx.editor(), bid, discard_unsaved).map_err(generic_err)?;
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
    procedure::switch_to_buffer(ctx.editor(), pane, target)
        .map(|shown| ScriptPane(shown).into_steel_val())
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
    procedure::show_read_only_buffer(ctx.editor(), pane, &name, &text)
        .map(|shown| ScriptPane(shown).into_steel_val())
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
        procedure::buffer_cursor_line(ctx.editor(), pane).map_err(generic_err)? as isize,
    ))
}

/// `(buffer-selections pane)` → list of `(anchor head start end primary?)`
/// per selection in `pane`'s own pane, each built by [`selection_entry`].
/// Sorted by selection start, with one `primary?` = `#t`.
pub(crate) fn buffer_selections(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    let sels = procedure::buffer_selections(ctx.editor(), pane).map_err(generic_err)?;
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
    Ok(SteelVal::IntV(
        procedure::char_offset_to_line(ctx.editor(), bid, idx).map_err(generic_err)? as isize,
    ))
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
    Ok(SteelVal::IntV(
        procedure::line_to_char_offset(ctx.editor(), bid, line).map_err(generic_err)? as isize,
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
    Ok(procedure::viewport_range(ctx.editor(), pane)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(buffer-viewport-ranges pane)` → `(hash 'ranges ranges 'headers
/// headers)`: the lines every pane showing `pane`'s buffer shows.
/// `ranges` lists `viewport-range` values sorted by start, the ranges that
/// overlap or touch joined; `headers` lists, as ranges joined the same
/// way, the lines the panes' scope header rows show that no range covers.
/// Both are `'()` when no pane shows the buffer.
pub(crate) fn buffer_viewport_ranges(ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(procedure::buffer_viewport_ranges(ctx.editor(), bid).into_steel_return())
}

/// `(selections-linewise? pane)`.
pub(crate) fn selections_linewise(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::BoolV(
        procedure::selections_linewise(ctx.editor(), pane).map_err(generic_err)?,
    ))
}

/// `(selections-charwise? pane)`.
pub(crate) fn selections_charwise(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::BoolV(
        procedure::selections_charwise(ctx.editor(), pane).map_err(generic_err)?,
    ))
}

/// `(symbol-under-cursor pane)`.
pub(crate) fn symbol_under_cursor(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(SteelVal::StringV(
        procedure::symbol_under_cursor(ctx.editor(), pane)
            .map_err(generic_err)?
            .into(),
    ))
}

#[cfg(test)]
mod tests;
