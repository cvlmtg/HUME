//! The decoration and diagnostic procedures both script hosts share: the
//! stores a plugin fills for a buffer (inlay hints, signs, virtual lines, EOL
//! text, extra highlights, conceals, line backgrounds, statusline text) and
//! the diagnostics pull API.

use std::sync::Arc;

use hume_core::{BufferId, DiagSeverity, Side};
use hume_rope::line::ContentLineCount;
use hume_rope::spanned::SpannedText;
use rustc_hash::FxHashMap;

use crate::ScriptValue;
use crate::builtins::args::{
    CHAR_OFFSET, END_CHAR, END_CHAR_COL, END_LINE, START_CHAR, START_CHAR_COL, START_LINE,
};
use crate::host::{DecorationHost, DiagnosticEntry, DiagnosticRange, MarkedLines, each_entry};
use crate::json::WireOrigin;
use crate::procedures::buffers::{
    content_line_arg, content_line_bound, line_range_bounds, live_text,
};
use crate::procedures::label::{KeyLabel, item_label};
use crate::run_state::RunState;
use crate::types::{
    ConcealOverlaps, ConcealSpec, ConcealSpecSpan, ConcealSpecText, ScopedSpans, VirtualLineSpec,
};

/// The list `set-inlay-hints!` takes, named in its errors.
pub(crate) const HINTS: &str = "hints";

/// The list `set-signs!` takes, named in its errors.
pub(crate) const SIGNS: &str = "signs";

/// The list `set-virtual-lines!` takes, named in its errors.
pub(crate) const VIRTUAL_LINES: &str = "lines";

/// The list `set-eol-text!` takes, named in its errors.
pub(crate) const EOL_LINES: &str = "lines";

/// The list `set-extra-highlights!` takes, named in its errors.
pub(crate) const HIGHLIGHTS: &str = "spans";

/// The list `set-conceals!` takes, named in its errors.
pub(crate) const CONCEALS: &str = "entries";

/// The list `set-line-backgrounds!` takes, named in its errors.
pub(crate) const LINE_BACKGROUNDS: &str = "entries";

/// The keys of an inlay hint entry.
pub(crate) const HINT_KEYS: &[&str] = &[CHAR_OFFSET, "text", "side"];

/// The keys of a sign entry.
pub(crate) const SIGN_KEYS: &[&str] = &["line", END_LINE, "text", "scope"];

/// The keys of a virtual line entry.
pub(crate) const VIRTUAL_LINE_KEYS: &[&str] = &["line", "text", "side", "scope", "segments"];

/// The keys of a virtual line's segment.
pub(crate) const SEGMENT_KEYS: &[&str] = &[START_CHAR_COL, END_CHAR_COL, "scope"];

/// The keys of an EOL text entry.
pub(crate) const EOL_KEYS: &[&str] = &["line", "text", "scope"];

/// The keys of an extra highlight entry.
pub(crate) const HIGHLIGHT_KEYS: &[&str] = &[START_CHAR, END_CHAR, "scope"];

/// The keys of a conceal entry.
pub(crate) const CONCEAL_KEYS: &[&str] = &[START_CHAR, END_CHAR, "text", "scope", "reveal"];

/// The keys of a line background entry.
pub(crate) const LINE_BACKGROUND_KEYS: &[&str] = &["line", END_LINE, "scope"];

/// The lines a line-anchored entry names as a script wrote them: its `'line`
/// and, when given, its `'end-line`.
pub(crate) type LineMark = (usize, Option<usize>);

/// A sign: its lines, its glyph and its scope.
pub(crate) type SignEntry = (LineMark, String, String);

/// A line background: its lines and its scope.
pub(crate) type LineBackgroundEntry = (LineMark, String);

/// An EOL text entry: its line, its text and its scope.
pub(crate) type EolEntry = (usize, String, String);

/// A virtual line as a script wrote it: its text not yet checked to be a
/// single line, nor its segments fitted to it.
pub(crate) struct VirtualLineEntry {
    pub(crate) line: usize,
    pub(crate) text: String,
    pub(crate) side: Side,
    pub(crate) scope: Option<String>,
    /// Each segment's `(start-char-col, end-char-col, scope)`.
    pub(crate) segments: Vec<(usize, usize, String)>,
}

/// A conceal as a script wrote it: its range, replacement and reveal not yet
/// checked against each other or the text.
pub(crate) struct ConcealEntry {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) text: Option<String>,
    pub(crate) scope: Option<String>,
    /// The `(start-line, end-line)` lines revealed with the conceal.
    pub(crate) reveal: Option<(usize, usize)>,
}

/// Collects `(start, end, scope name)` spans into [`ScopedSpans`], copying
/// each distinct scope name once.
#[derive(Default)]
pub(crate) struct ScopedSpansBuilder {
    scopes: Vec<String>,
    places: FxHashMap<String, usize>,
    spans: Vec<(usize, usize, usize)>,
}

impl ScopedSpansBuilder {
    pub(crate) fn push(&mut self, start: usize, end: usize, scope: &str) {
        let place = match self.places.get(scope) {
            Some(&place) => place,
            None => {
                self.places.insert(scope.to_owned(), self.scopes.len());
                self.scopes.push(scope.to_owned());
                self.scopes.len() - 1
            }
        };
        self.spans.push((start, end, place));
    }

    pub(crate) fn finish(self) -> ScopedSpans {
        ScopedSpans {
            scopes: self.scopes,
            spans: self.spans,
        }
    }
}

/// The decoration capability of the run's host, or why it has none.
fn decorations<'a>(run: &'a mut RunState<'_>) -> Result<&'a mut dyn DecorationHost, String> {
    run.host.require_text(|h| h.decorations())
}

/// `bid`'s content line count, read once the host is known to take
/// decorations, so a host without them says so before anything about the
/// buffer.
fn decorated_line_count(run: &mut RunState<'_>, bid: BufferId) -> Result<ContentLineCount, String> {
    decorations(run)?;
    Ok(live_text(run.editor(), bid)?.content_line_count())
}

/// Replaces `source`'s inlay hints for `bid` with `hints`, each a char offset,
/// its text and its side.
pub(crate) fn set_inlay_hints(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    hints: Vec<(usize, String, Side)>,
) -> Result<(), String> {
    decorations(run)?
        .set_inlay_hints(source, bid, hints)
        .map_err(|e| e.labeled(HINTS))
}

/// Declares `source` a sign channel for `bid` at `priority`: its gutter slot
/// is its rank among every source registered for that buffer, by `(priority
/// desc, source asc)`, a property of the source, not of any one
/// [`set_signs`] call. A slot is reserved the first time a source registers
/// for a buffer, even before it has placed any signs there, and held across a
/// reload or a replaced text until the buffer closes or
/// [`unregister_sign_source`] withdraws it. Registering `source` again for
/// the same buffer replaces its priority.
pub(crate) fn register_sign_source(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    priority: i64,
) -> Result<(), String> {
    decorations(run)?.register_sign_source(source, bid, priority)
}

/// Withdraws `source`'s sign slot for `bid` and drops its signs there, as
/// closing the buffer would: the sources ranked after it move up and the
/// gutter narrows. A no-op for a source not registered there.
pub(crate) fn unregister_sign_source(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
) -> Result<(), String> {
    decorations(run)?.unregister_sign_source(&source, bid);
    Ok(())
}

/// Replaces `source`'s signs for `bid` with `signs`. A sign is a glyph in a
/// fixed-width gutter lane, where no control character has a meaning, so its
/// text is refused one. `Err` for an unregistered `source`, and for a line
/// past the buffer's last.
pub(crate) fn set_signs(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    signs: Vec<SignEntry>,
) -> Result<(), String> {
    for (index, (_, text, _)) in signs.iter().enumerate() {
        cell_text(text, || key_label(SIGNS, index, "text"))?;
    }
    let line_count = decorated_line_count(run, bid)?;
    let signs = each_entry(signs, |(lines, text, scope)| {
        Ok((marked_lines(lines, line_count)?, text, scope))
    })
    .map_err(|e| e.labeled(SIGNS))?;
    decorations(run)?
        .set_signs(source, bid, signs)
        .map_err(|e| e.labeled(SIGNS))
}

/// Replaces `source`'s virtual lines for `bid` with `lines`, each the line it
/// is anchored to and its spec, built by [`virtual_line_specs`].
pub(crate) fn set_virtual_lines(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    lines: Vec<(usize, VirtualLineSpec)>,
) -> Result<(), String> {
    let line_count = decorated_line_count(run, bid)?;
    let lines = each_entry(lines, |(line, spec)| {
        Ok((content_line_arg(line, line_count)?, spec))
    })
    .map_err(|e| e.labeled(VIRTUAL_LINES))?;
    decorations(run)?
        .set_virtual_lines(source, bid, lines)
        .map_err(|e| e.labeled(VIRTUAL_LINES))
}

/// Each of `entries`, from the list `list` labels, as its anchor line and
/// [`VirtualLineSpec`]. A virtual line renders as a single line, so its text
/// holds no line break; a tab and any other control character stay, the
/// engine expanding the first and drawing the rest as codepoint placeholders.
/// Segments are fitted to the text, which stays untouched so their offsets
/// stay aligned with it. `Err` names the entry, and its segment, by place in
/// `list`.
pub(crate) fn virtual_line_specs(
    entries: Vec<VirtualLineEntry>,
    list: &str,
) -> Result<Vec<(usize, VirtualLineSpec)>, String> {
    entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            let VirtualLineEntry {
                line,
                text,
                side,
                scope,
                segments,
            } = entry;
            if text.contains(['\n', '\r']) {
                return Err(
                    "'text must not contain a newline (virtual lines render as a \
                            single line)"
                        .to_owned(),
                );
            }
            let content = SpannedText::new(text, segments).map_err(|e| {
                let segments = key_label(list, index, "segments");
                format!("{}: {}", item_label(&segments, e.index), e.kind)
            })?;
            Ok((
                line,
                VirtualLineSpec {
                    content,
                    side,
                    scope,
                },
            ))
        })
        .collect()
}

/// Replaces `source`'s conceals for `bid` with `entries` and the `overlaps`
/// policy, built by [`conceal_specs`].
pub(crate) fn set_conceals(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    entries: Vec<ConcealEntry>,
    overlaps: ConcealOverlaps,
) -> Result<(), String> {
    let line_count = decorated_line_count(run, bid)?;
    let entries = conceal_specs(entries, CONCEALS, line_count)?;
    decorations(run)?
        .set_conceals(source, bid, entries, overlaps)
        .map_err(|e| e.labeled(CONCEALS))
}

/// Each of `entries`, from the list `list` labels, as a [`ConcealSpec`] for a
/// text of `line_count` content lines. The one place a conceal's variant is
/// chosen: an empty range with text is `Inserted`, a non-empty one `Hidden`,
/// and every other combination of range, text and scope is refused.
pub(crate) fn conceal_specs(
    entries: Vec<ConcealEntry>,
    list: &str,
    line_count: ContentLineCount,
) -> Result<Vec<ConcealSpec>, String> {
    entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| conceal_spec(entry, list, index, line_count))
        .collect()
}

fn conceal_spec(
    entry: ConcealEntry,
    list: &str,
    index: usize,
    line_count: ContentLineCount,
) -> Result<ConcealSpec, String> {
    let ConcealEntry {
        start,
        end,
        text,
        scope,
        reveal,
    } = entry;
    if end < start {
        return Err(format!(
            "{}: {end} is before '{START_CHAR} {start}",
            key_label(list, index, END_CHAR)
        ));
    }
    let shown = match text {
        Some(text) => {
            cell_text(&text, || key_label(list, index, "text"))?;
            if text.is_empty() {
                return Err(format!(
                    "{}: must not be empty",
                    key_label(list, index, "text")
                ));
            }
            Some(ConcealSpecText { text, scope })
        }
        None if scope.is_some() => {
            return Err(format!("{}: needs 'text", key_label(list, index, "scope")));
        }
        None => None,
    };
    let reveal = reveal
        .map(|(first, last)| {
            let label = key_label(list, index, "reveal");
            let range = line_range_bounds(first, last, &label, line_count)?;
            MarkedLines::run(range.start, range.end).ok_or_else(|| {
                format!(
                    "{label}: '{END_LINE} {} is not after '{START_LINE} {}",
                    range.end.index(),
                    range.start.index()
                )
            })
        })
        .transpose()?;
    let span = match (start == end, shown) {
        (false, text) => ConcealSpecSpan::Hidden { start, end, text },
        (true, Some(text)) => ConcealSpecSpan::Inserted { at: start, text },
        (true, None) => {
            return Err(format!(
                "{}: is required for an empty range",
                key_label(list, index, "text")
            ));
        }
    };
    Ok(ConcealSpec { span, reveal })
}

/// Replaces `source`'s EOL text for `bid` with `lines`. `hide_on_insert_line`
/// hides every entry on the primary cursor's line while the pane types in
/// Insert mode. Not diagnostics-specific: the diagnostics plugin is its first
/// client, not its owner.
pub(crate) fn set_eol_text(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    lines: Vec<EolEntry>,
    hide_on_insert_line: bool,
) -> Result<(), String> {
    let line_count = decorated_line_count(run, bid)?;
    let lines = each_entry(lines, |(line, text, scope)| {
        Ok((content_line_arg(line, line_count)?, text, scope))
    })
    .map_err(|e| e.labeled(EOL_LINES))?;
    decorations(run)?
        .set_eol_text(source, bid, lines, hide_on_insert_line)
        .map_err(|e| e.labeled(EOL_LINES))
}

/// Replaces `source`'s extra highlights for `bid` with `spans`, char offsets.
pub(crate) fn set_extra_highlights(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    spans: ScopedSpans,
) -> Result<(), String> {
    decorations(run)?
        .set_extra_highlights(source, bid, spans)
        .map_err(|e| e.labeled(HIGHLIGHTS))
}

/// Replaces `source`'s full-row background tints for `bid` with `entries`.
/// There is no priority: same-line entries from different sources break ties
/// by source name.
pub(crate) fn set_line_backgrounds(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    entries: Vec<LineBackgroundEntry>,
) -> Result<(), String> {
    let line_count = decorated_line_count(run, bid)?;
    let entries = line_backgrounds_within(entries, LINE_BACKGROUNDS, line_count)?;
    decorations(run)?
        .set_line_backgrounds(source, bid, entries)
        .map_err(|e| e.labeled(LINE_BACKGROUNDS))
}

/// `entries`, from the list `list` labels, each checked against a text of
/// `line_count` content lines.
pub(crate) fn line_backgrounds_within(
    entries: Vec<LineBackgroundEntry>,
    list: &str,
    line_count: ContentLineCount,
) -> Result<Vec<(MarkedLines, String)>, String> {
    each_entry(entries, |(lines, scope)| {
        Ok((marked_lines(lines, line_count)?, scope))
    })
    .map_err(|e| e.labeled(list))
}

/// Replaces `source`'s statusline text for `bid` wholesale; the
/// `custom:<source>` statusline element renders it. Placing the element is a
/// separate step: this only pushes the value a placed one shows.
pub(crate) fn set_statusline_text(
    run: &mut RunState<'_>,
    bid: BufferId,
    source: String,
    text: String,
) -> Result<(), String> {
    decorations(run)?.set_statusline_text(source, bid, text)
}

/// The diagnostics of `bid` as a list of hashmaps, filtered by `floor` (`None`
/// for the `lsp-diagnostics-min-severity` option's) and `range` (`None` for
/// the whole buffer). `'raw` is the server's own wire diagnostic, a handle
/// sharing the entry's `Arc`, and `'server` the publishing server.
pub(crate) fn diagnostics_for_buffer(
    run: &mut RunState<'_>,
    bid: BufferId,
    floor: Option<DiagSeverity>,
    range: Option<DiagnosticRange>,
) -> Result<ScriptValue, String> {
    let entries = decorations(run)?.diagnostics_for_buffer(bid, floor, range)?;
    Ok(ScriptValue::List(
        entries.into_iter().map(diagnostic_value).collect(),
    ))
}

fn diagnostic_value(entry: DiagnosticEntry) -> ScriptValue {
    let optional_string = |text: Option<String>| {
        text.map_or_else(
            || ScriptValue::Json {
                value: Arc::new(serde_json::Value::Null),
                origin: WireOrigin::Local,
            },
            ScriptValue::String,
        )
    };
    ScriptValue::Hash(vec![
        (START_CHAR, ScriptValue::Int(entry.start_char as i64)),
        (END_CHAR, ScriptValue::Int(entry.end_char as i64)),
        (
            START_LINE,
            ScriptValue::Int(entry.start_line.index() as i64),
        ),
        (END_LINE, ScriptValue::Int(entry.end_line.index() as i64)),
        ("grapheme-col", ScriptValue::Int(entry.grapheme_col as i64)),
        ("severity", ScriptValue::Symbol(entry.severity.name())),
        (
            "severity-rank",
            ScriptValue::Int(entry.severity.rank().into()),
        ),
        ("message", ScriptValue::String(entry.message)),
        ("code", optional_string(entry.code)),
        ("source", optional_string(entry.source)),
        (
            "raw",
            ScriptValue::Json {
                value: entry.raw,
                origin: WireOrigin::Server {
                    id: entry.server.id,
                    encoding: entry.encoding,
                },
            },
        ),
        ("server", ScriptValue::Server(entry.server)),
    ])
}

/// `bid`'s diagnostics counted per severity, as `(hash 'error n 'warning n
/// 'info n 'hint n)`; those below `floor` (`None` for the
/// `lsp-diagnostics-min-severity` option's) count as none.
pub(crate) fn diagnostic_counts(
    run: &mut RunState<'_>,
    bid: BufferId,
    floor: Option<DiagSeverity>,
) -> Result<ScriptValue, String> {
    let counts = decorations(run)?.diagnostic_counts(bid, floor);
    Ok(ScriptValue::Hash(
        DiagSeverity::ALL
            .map(|severity| {
                (
                    severity.name(),
                    ScriptValue::Int(counts.get(severity) as i64),
                )
            })
            .into(),
    ))
}

/// The lines `(line, end_line)` mark in a buffer of `line_count` content
/// lines.
fn marked_lines(
    (line, end): LineMark,
    line_count: ContentLineCount,
) -> Result<MarkedLines, String> {
    let start = content_line_arg(line, line_count)?;
    let Some(end) = end else {
        return Ok(MarkedLines::one(start));
    };
    let end_line = content_line_bound(end, line_count).ok_or_else(|| {
        format!(
            "'end-line {end} is past the last line (buffer has {} content lines)",
            line_count.get()
        )
    })?;
    MarkedLines::run(start, end_line)
        .ok_or_else(|| format!("'end-line {end} is not after 'line {line}"))
}

/// `Err`, naming the entry by `label`, when `text` holds a line break or any
/// other control character: text drawn in one cell run.
fn cell_text(text: &str, label: impl FnOnce() -> String) -> Result<(), String> {
    if text.contains(char::is_control) {
        return Err(format!(
            "{}: must not contain a line break or control character, got {text:?}",
            label()
        ));
    }
    Ok(())
}

/// `"<list> <index> '<key>"`, the label an error names an entry's key by.
fn key_label(list: &str, index: usize, key: &str) -> String {
    KeyLabel {
        ctx_name: &item_label(list, index),
        key,
    }
    .to_string()
}
