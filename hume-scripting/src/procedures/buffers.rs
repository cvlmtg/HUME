//! The buffer, pane, selection and view procedures both script hosts share.

use std::path::Path;

use hume_core::{BufferId, OnUnsaved, PaneHandle};
use hume_editing::text::BufferText;
use hume_ops::search::{SearchDirection, find_next_match};
use hume_platform::path::AbsolutePath;
use hume_rope::line::{ContentLine, ContentLineCount, RopeyLine};
use hume_rope::lines::line_token_content;
use hume_rope::offset::ExclusiveRange;
use regex_cursor::engines::meta::Regex;

use crate::ScriptValue;
use crate::builtins::ids::BufferGeneration;
use crate::host::{EditorHost, SelectionInfo, ShownHandle};
use crate::procedures::fs::under_cwd;
use crate::procedures::panes::not_live;
use crate::run_state::RunState;

/// Whether the calling code acts on a buffer (`crate::visibility`), judged
/// by the language the buffer has now.
fn caller_sees<'a>(run: &'a mut RunState<'_>) -> impl Fn(BufferId) -> bool + 'a {
    let visibility = run.registries.lazy_registry.visibility_of(run.owner());
    let host = run.host.buffers();
    move |id| host.buffer_visible_to(id, &visibility)
}

/// The pane focused right now. With `in_scope`, `None` when the calling code
/// does not act on its buffer.
pub(crate) fn focused_pane(run: &mut RunState<'_>, in_scope: bool) -> Option<PaneHandle> {
    let pane = run.host.buffers().focused_pane();
    if in_scope && !caller_sees(run)(pane.buffer()) {
        return None;
    }
    Some(pane)
}

/// Every open buffer the calling code acts on, as a handle with no pane, in
/// open order.
pub(crate) fn buffers(run: &mut RunState<'_>) -> Vec<PaneHandle> {
    let ids = run.host.buffers().buffer_ids();
    let sees = caller_sees(run);
    ids.into_iter()
        .filter(|&id| sees(id))
        .map(PaneHandle::buffer_only)
        .collect()
}

/// Every open pane on a buffer the calling code acts on, across every tab.
pub(crate) fn panes(run: &mut RunState<'_>) -> Vec<PaneHandle> {
    let panes = run.host.buffers().panes();
    let sees = caller_sees(run);
    panes
        .into_iter()
        .filter(|handle| sees(handle.buffer()))
        .collect()
}

/// Every pane showing `bid`: the focused one first, then the rest of the
/// active tab, then the other tabs in order, each tab's focused pane first.
pub(crate) fn buffer_panes(editor: &mut dyn EditorHost, bid: BufferId) -> Vec<PaneHandle> {
    editor.buffers().buffer_panes(bid)
}

/// `bid`'s absolute path, `None` for an unsaved buffer.
pub(crate) fn buffer_path(editor: &mut dyn EditorHost, bid: BufferId) -> Option<String> {
    editor
        .buffers()
        .buffer_path(bid)
        .map(|path| path.to_string_lossy().into_owned())
}

/// `bid`'s path ready to print, `None` for an unsaved buffer. With `relative`,
/// resolved against the editor's working directory when it is relative, the
/// path relative to it when the file is inside it.
pub(crate) fn buffer_display_path(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    relative: Option<&Path>,
) -> Result<Option<String>, String> {
    let buffers = editor.buffers();
    let base = relative
        .map(|base| under_cwd(base, &buffers.cwd(), "#:relative"))
        .transpose()?;
    Ok(buffers.buffer_display_path(bid, base.as_ref()))
}

/// `bid`'s display name. The buffer was checked live when its pane argument
/// resolved, so the not-live error is for a host that answers inconsistently
/// with `buffer_exists`.
pub(crate) fn buffer_name(editor: &mut dyn EditorHost, bid: BufferId) -> Result<String, String> {
    editor
        .buffers()
        .buffer_display_name(bid)
        .ok_or_else(|| not_live("pane", bid))
}

/// Whether `bid` names an open buffer.
pub(crate) fn buffer_live(editor: &mut dyn EditorHost, bid: BufferId) -> bool {
    editor.buffers().buffer_exists(bid)
}

/// Whether `pane` names a pane that still exists and still shows its own
/// buffer.
pub(crate) fn pane_live(editor: &mut dyn EditorHost, pane: PaneHandle) -> bool {
    editor.buffers().pane_live(pane)
}

/// Whether `bid` has unsaved edits.
pub(crate) fn buffer_dirty(editor: &mut dyn EditorHost, bid: BufferId) -> Result<bool, String> {
    editor
        .buffers()
        .buffer_is_dirty(bid)
        .ok_or_else(|| not_live("pane", bid))
}

/// Whether `bid` is a read-only view buffer.
pub(crate) fn buffer_read_only(editor: &mut dyn EditorHost, bid: BufferId) -> Result<bool, String> {
    editor
        .buffers()
        .buffer_is_read_only(bid)
        .ok_or_else(|| not_live("pane", bid))
}

/// `bid`'s live text. `bid` was checked live when the pane argument
/// resolved, so the not-live error is for a host that answers inconsistently
/// with `buffer_exists`.
pub(crate) fn live_text(editor: &mut dyn EditorHost, bid: BufferId) -> Result<BufferText, String> {
    editor
        .buffers()
        .live_text(bid)
        .ok_or_else(|| not_live("pane", bid))
}

/// The generation of `bid`'s text now.
pub(crate) fn buffer_generation(
    editor: &mut dyn EditorHost,
    bid: BufferId,
) -> Result<BufferGeneration, String> {
    Ok(BufferGeneration {
        buffer: bid,
        generation: live_text(editor, bid)?.generation(),
    })
}

/// The first match of `re` in `bid`'s text as a `start-char`/`end-char`
/// hashmap, `#f` for none. Moves no selection and leaves the current search
/// alone.
pub(crate) fn buffer_search(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    re: &Regex,
) -> Result<ScriptValue, String> {
    let text = live_text(editor, bid)?;
    let start = text.clusters().first().into();
    let found = find_next_match(&text, re, start, SearchDirection::Forward);
    Ok(found.map_or(ScriptValue::ABSENT, |(span, _)| {
        ScriptValue::CharRange(span.chars())
    }))
}

/// The search input `*` sets for `word` in `bid`'s text. `Err` for an empty
/// word.
pub(crate) fn word_search_pattern(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    word: &str,
) -> Result<String, String> {
    if word.is_empty() {
        return Err("word is empty".to_owned());
    }
    editor
        .buffers()
        .word_search_pattern(bid, word)
        .ok_or_else(|| not_live("pane", bid))
}

/// One hashmap per revision of `bid`'s undo history, in id order: `id`,
/// `parent` (`#f` for the root), `age-secs`, `current?` and `saved?`.
pub(crate) fn buffer_undo_tree(
    editor: &mut dyn EditorHost,
    bid: BufferId,
) -> Result<ScriptValue, String> {
    let nodes = editor
        .buffers()
        .buffer_undo_tree(bid)
        .ok_or_else(|| not_live("pane", bid))?;
    Ok(ScriptValue::List(
        nodes
            .into_iter()
            .map(|node| {
                ScriptValue::Hash(vec![
                    ("id", ScriptValue::Int(node.id as i64)),
                    (
                        "parent",
                        node.parent
                            .map_or(ScriptValue::ABSENT, |p| ScriptValue::Int(p as i64)),
                    ),
                    ("age-secs", ScriptValue::Int(node.age_secs as i64)),
                    ("current?", ScriptValue::Bool(node.current)),
                    ("saved?", ScriptValue::Bool(node.saved)),
                ])
            })
            .collect(),
    ))
}

/// `bid`'s live text, or the chars in `range`, `(start, end)` end-exclusive.
/// `Err` for a range past the text or ending before it starts.
pub(crate) fn buffer_text(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    range: Option<(usize, usize)>,
) -> Result<String, String> {
    let text = live_text(editor, bid)?;
    let Some((start, end)) = range else {
        return Ok(text.to_string());
    };
    let range = text
        .checked_range(start, end)
        .map_err(|e| format!("#:range {e}"))?;
    Ok(text.slice(range).to_string())
}

/// The content line count of `bid`'s text, without the phantom line past the
/// structural trailing `\n`.
pub(crate) fn buffer_line_count(
    editor: &mut dyn EditorHost,
    bid: BufferId,
) -> Result<usize, String> {
    Ok(live_text(editor, bid)?.content_line_count().get())
}

/// The length of `bid`'s text in chars, structural trailing `\n` included.
pub(crate) fn buffer_char_count(
    editor: &mut dyn EditorHost,
    bid: BufferId,
) -> Result<usize, String> {
    Ok(live_text(editor, bid)?.len_chars())
}

/// The content lines of `bid`'s text in `range`, `(start, end)` end-exclusive,
/// or all of them, each with its line break stripped. `Err` for a range past
/// the line count or ending before it starts.
pub(crate) fn buffer_lines(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    range: Option<(usize, usize)>,
) -> Result<Vec<String>, String> {
    let text = live_text(editor, bid)?;
    let line_count = text.content_line_count();
    let range = match range {
        Some((start, end)) => line_range_bounds(start, end, "#:range", line_count)?,
        None => every_line(line_count),
    };
    Ok(text
        .line_tokens_at(RopeyLine::from(range.start))
        .take(range.end.lines_since(range.start))
        .map(line_token_content)
        .collect())
}

/// Every content line of a buffer with `line_count` of them.
pub(crate) fn every_line(line_count: ContentLineCount) -> ExclusiveRange<ContentLine> {
    ExclusiveRange::new(ContentLine::default(), line_count.end_exclusive())
}

/// Lines `start..end` as a range of content lines of a buffer with
/// `line_count` of them. `Err` names `label` for a range past the line count
/// or ending before it starts.
pub(crate) fn line_range_bounds(
    start: usize,
    end: usize,
    label: &str,
    line_count: ContentLineCount,
) -> Result<ExclusiveRange<ContentLine>, String> {
    match (
        content_line_bound(start, line_count),
        content_line_bound(end, line_count),
    ) {
        (Some(start), Some(end)) if start <= end => Ok(ExclusiveRange::new(start, end)),
        _ => Err(format!(
            "{label}: range {start}..{end} out of bounds for a {}-line buffer",
            line_count.get()
        )),
    }
}

/// `line` as a content line of a buffer with `line_count` content lines
/// ([`BufferText::content_line_count`]), or `Err` past the last one. The
/// buffer's trailing phantom line is past it: it has no `\n` of its own and
/// nothing to address.
pub(crate) fn content_line_arg(
    line: usize,
    line_count: ContentLineCount,
) -> Result<ContentLine, String> {
    if line >= line_count.get() {
        return Err(format!(
            "line {line} is out of range (buffer has {} content lines)",
            line_count.get()
        ));
    }
    // Trusted mint: the check above is what licenses ContentLine::new here.
    Ok(ContentLine::new(line))
}

/// `bound` as a bound of a content-line range in a buffer with `line_count`
/// content lines, or `None` past the line count. `line_count` itself is a
/// bound: the exclusive end one past the last line, which
/// `ContentLine::checked` would reject.
pub(crate) fn content_line_bound(
    bound: usize,
    line_count: ContentLineCount,
) -> Option<ContentLine> {
    // Trusted mint: the check is what licenses ContentLine::new here.
    (bound <= line_count.get()).then(|| ContentLine::new(bound))
}

/// The 0-indexed content line containing char offset `idx` of `bid`'s text;
/// an `idx` equal to the length in chars is on the last content line. `Err`
/// for an `idx` past the length.
pub(crate) fn char_offset_to_line(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    idx: usize,
) -> Result<usize, String> {
    let text = live_text(editor, bid)?;
    let offset = text.checked_offset(idx)?;
    Ok(text.char_to_line(offset).index())
}

/// The char offset content `line` starts at in `bid`'s text. `Err` for a
/// `line` past the content line count.
pub(crate) fn line_to_char_offset(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    line: usize,
) -> Result<usize, String> {
    let text = live_text(editor, bid)?;
    let line = content_line_arg(line, text.content_line_count())?;
    Ok(text.line_to_char(line.into()).index())
}

/// Opens `path` as a buffer, or finds it when it is open already; the handle
/// has no pane and the focused pane stays where it is.
///
/// Language detection can't run inline (it needs a script engine this host
/// does not hold), so the editor-side open chokepoint
/// (`buffer::lifecycle::open_and_notify`) queues it onto
/// `EditorState.pending_language_detection` instead; `Editor::
/// apply_script_effects` drains it once this eval returns.
pub(crate) fn open_buffer(
    editor: &mut dyn EditorHost,
    path: &AbsolutePath,
) -> Result<PaneHandle, String> {
    editor
        .buffers()
        .open_buffer(path)
        .map(PaneHandle::buffer_only)
}

/// Closes `bid`. `Err` for one with unsaved changes unless `discard_unsaved`,
/// and for one a pipe is running in. The host applies the close and its focus
/// fallout at once, not as a deferred effect, so the next `focused_pane` read
/// already sees it.
pub(crate) fn close_buffer(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    discard_unsaved: bool,
) -> Result<(), String> {
    editor
        .buffers()
        .close_buffer(bid, OnUnsaved::from_force(discard_unsaved))
}

/// Points `pane`'s pane at `target`'s buffer, recording the position it
/// leaves in the jump list.
pub(crate) fn switch_to_buffer(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
    target: BufferId,
) -> Result<PaneHandle, String> {
    editor.buffers().switch_to_buffer(pane, target)
}

/// Shows `text` on `pane`'s pane in the read-only buffer labelled `[name]`,
/// replacing the text a buffer of that name already holds. `Err` for an
/// empty `name` and for a name the editor's own views use.
pub(crate) fn show_read_only_buffer(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
    name: &str,
    text: &str,
) -> Result<PaneHandle, String> {
    editor.buffers().show_read_only_buffer(pane, name, text)
}

/// The 0-indexed content line of the primary cursor of `pane`'s pane, read
/// live: it reflects the edits and motions that ran earlier in the same eval.
pub(crate) fn buffer_cursor_line(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
) -> Result<usize, String> {
    editor
        .cursor()
        .buffer_cursor_line(pane)
        .map(ContentLine::index)
}

/// The selections of `pane`'s pane, sorted by start, one of them primary.
pub(crate) fn buffer_selections(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
) -> Result<Vec<SelectionInfo>, String> {
    editor.cursor().buffer_selections(pane)
}

/// Whether every selection of `pane`'s pane covers whole lines.
pub(crate) fn selections_linewise(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
) -> Result<bool, String> {
    editor.cursor().selections_linewise(pane)
}

/// Whether the selections of `pane`'s pane are charwise.
pub(crate) fn selections_charwise(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
) -> Result<bool, String> {
    editor.cursor().selections_charwise(pane)
}

/// The symbol under the primary cursor of `pane`'s pane.
pub(crate) fn symbol_under_cursor(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
) -> Result<String, String> {
    editor.cursor().symbol_under_cursor(pane)
}

/// The lines `pane`'s pane shows below its scope header rows, as a
/// `start-line`/`end-line` range, background tabs included.
pub(crate) fn viewport_range(
    editor: &mut dyn EditorHost,
    pane: ShownHandle,
) -> Result<ScriptValue, String> {
    editor
        .buffers()
        .viewport_range(pane)
        .map(ScriptValue::LineRange)
}

/// The lines every pane showing `bid` shows: `ranges` lists the viewport
/// ranges sorted by start with overlapping or touching ones joined, `headers`
/// the lines the panes' scope header rows show that no range covers, joined
/// the same way. Both are empty when no pane shows the buffer.
pub(crate) fn buffer_viewport_ranges(editor: &mut dyn EditorHost, bid: BufferId) -> ScriptValue {
    let shown = editor.buffers().buffer_viewport_ranges(bid);
    let list = |ranges: Vec<ExclusiveRange<ContentLine>>| {
        ScriptValue::List(ranges.into_iter().map(ScriptValue::LineRange).collect())
    };
    ScriptValue::Hash(vec![
        ("ranges", list(shown.ranges)),
        ("headers", list(shown.headers)),
    ])
}

#[cfg(test)]
mod tests;
