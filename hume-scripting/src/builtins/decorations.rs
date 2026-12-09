//! Decoration stores (inlay hints, signs, virtual lines, EOL text, extra
//! highlights, conceals, line backgrounds, statusline text) and the
//! diagnostics pull API. Not LSP-specific (any Steel plugin can populate
//! these), but LSP is the first and heaviest client.

use hume_core::{BufferId, DiagSeverity, Side};
use rustc_hash::FxHashMap;
use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::host::{DiagnosticEntry, DiagnosticRange, MarkedLines, each_entry};
use crate::json::{WireOrigin, to_steel_handle};
use crate::types::{
    ConcealOverlaps, ConcealSpec, ConcealSpecSpan, ConcealSpecText, ScopedSpans, TextFormatSpec,
    VirtualLineSpec,
};

use super::SteelResult;
use super::args::{
    ArgPane, CHAR_OFFSET, CHAR_RANGE_KEYS, END_CHAR, END_CHAR_COL, END_LINE, HashEntry, START_CHAR,
    START_CHAR_COL, START_LINE, bool_arg, hash_entry, hash_list, int_arg, list_of,
    optional_hash_entry, optional_symbol_arg, set_err, spanned_text, string_arg, symbol_arg,
    symbol_enum_arg, symbol_hash,
};
use super::buffers::{live_text, optional_line_range_arg};
use super::errors::generic_err;
use super::ids::DocRange;
use crate::procedures::buffers::{content_line_arg, content_line_bound};

/// `(set-inlay-hints! pane source hints)`: `hints`: list of `(hash 'char-offset
/// 'text 'side)`, `'char-offset` a char offset, `side` `'before` or `'after`. LSP wire `{"line"
/// "character"}` positions convert via `lsp-position->char-offset` before
/// reaching this builtin. The Steel decoration surface speaks editor-native
/// units only, so a caller never needs to know which server's encoding a
/// wire position came in.
pub(crate) fn set_inlay_hints(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    hints: SteelVal,
) -> SteelResult {
    let list = "hints";
    let parsed = hash_list(hints, list, &[CHAR_OFFSET, "text", "side"], |entry| {
        let pos = entry.usize(CHAR_OFFSET)?;
        let text = entry.string("text")?;
        let side = side_arg(entry.required("side")?, &entry.label("side"))?;
        Ok((pos, text, side))
    })?;
    ctx.host
        .require(|h| h.decorations())?
        .set_inlay_hints(source, bid, parsed)
        .map_err(set_err(list))?;
    Ok(SteelVal::Void)
}

/// `(register-sign-source! pane source priority)`: declares a sign channel
/// *for `pane`'s buffer*: its gutter slot is this call's rank among every source
/// registered for that same buffer, by `(priority desc, source asc)`, a
/// property of the *source*, not of any one `set-signs!` call, and scoped to
/// that buffer, not shared with any other. A slot is reserved the first time
/// a source registers for a buffer, even before it's placed any signs there.
/// This is what keeps the gutter width stable as signs come and go,
/// instead of tracking whichever priorities happen to be live right now.
/// A source holds its slot in a buffer across a reload or a replaced text,
/// until the buffer closes or `unregister-sign-source!` withdraws it.
/// Re-registering `source` for the same buffer
/// replaces its priority and re-sorts it, same as `register-lsp-server!`'s
/// last-wins semantics.
pub(crate) fn register_sign_source(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    priority: SteelVal,
) -> SteelResult {
    let priority = int_arg(priority, "priority")?;
    ctx.host
        .require(|h| h.decorations())?
        .register_sign_source(source, bid, priority)
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(unregister-sign-source! pane source)`: withdraws `source`'s sign slot
/// for `pane`'s buffer and drops its signs there, as closing the buffer
/// would: the sources ranked after it move up and the gutter narrows. For a
/// plugin that stops decorating a buffer that stays open. A no-op for a
/// source not registered there.
pub(crate) fn unregister_sign_source(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
) -> SteelResult {
    ctx.host
        .require(|h| h.decorations())?
        .unregister_sign_source(&source, bid);
    Ok(SteelVal::Void)
}

/// `(set-signs! pane source signs)`: `signs`: list of `(hash 'line 'text
/// 'scope)`, each with an optional `'end-line` marking `'line` up to it.
/// `source` selects the already-registered channel (see
/// `register-sign-source!`) whose slot every entry here renders in; an
/// unregistered `source` errors rather than being silently dropped.
pub(crate) fn set_signs(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    signs: SteelVal,
) -> SteelResult {
    let list = "signs";
    let parsed = hash_list(signs, list, &["line", END_LINE, "text", "scope"], |entry| {
        // A sign is a glyph in a fixed-width gutter lane, where no control
        // character has a meaning: the gutter would draw a tab as one blank
        // cell and any other control character as its codepoint
        // placeholder. `set-virtual-lines!` keeps them, because its line is
        // formatted like buffer text and a tab expands to the next tab stop.
        let text = entry.cell_text("text")?;
        Ok((entry.line_and_end_line()?, text, entry.string("scope")?))
    })?;
    let line_count = decorated_line_count(ctx, bid)?;
    let parsed = each_entry(parsed, |(lines, text, scope)| {
        Ok((marked_lines(lines, line_count)?, text, scope))
    })
    .map_err(set_err(list))?;
    ctx.host
        .require(|h| h.decorations())?
        .set_signs(source, bid, parsed)
        .map_err(set_err(list))?;
    Ok(SteelVal::Void)
}

/// `(set-virtual-lines! pane source lines)`: `lines`: list of hashmaps, each
/// with required `'line`/`'text`, plus optional `'side` (`'before` or
/// `'after`, default `'after`), `'scope` (whole-line base style, `ui.virtual`
/// fallback when absent), and `'segments` (list of `(hash 'start-char-col
/// 'end-char-col 'scope)` char-column ranges in `text`, styling only the
/// covered chars; chars outside every segment keep `'scope`'s style).
pub(crate) fn set_virtual_lines(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    lines: SteelVal,
) -> SteelResult {
    let parsed = virtual_line_specs(lines)?;
    let line_count = decorated_line_count(ctx, bid)?;
    let parsed = each_entry(parsed, |(line, spec)| {
        Ok((content_line_arg(line, line_count)?, spec))
    })
    .map_err(set_err(VIRTUAL_LINES))?;
    ctx.host
        .require(|h| h.decorations())?
        .set_virtual_lines(source, bid, parsed)
        .map_err(set_err(VIRTUAL_LINES))?;
    Ok(SteelVal::Void)
}

/// Decodes `lines` into each entry's `'line` and `VirtualLineSpec`, its
/// segments fitted to its text.
fn virtual_line_specs(lines: SteelVal) -> Result<Vec<(usize, VirtualLineSpec)>, SteelErr> {
    hash_list(
        lines,
        VIRTUAL_LINES,
        &["line", "text", "side", "scope", "segments"],
        virtual_line_spec,
    )
}

fn virtual_line_spec(entry: &HashEntry) -> Result<(usize, VirtualLineSpec), SteelErr> {
    let line = entry.usize("line")?;
    let text = entry.string("text")?;
    if text.contains(['\n', '\r']) {
        steel::stop!(Generic =>
            "'text must not contain a newline (virtual lines render as a \
             single line)");
    }
    // A tab renders like a real buffer line's tab: the engine expands it to
    // the next tab stop (`hume_engine`'s `format_virtual_lines`), so
    // callers pass it through unexpanded. Any other unrenderable character
    // (a control character, an invisible one) is left verbatim:
    // `push_virtual_cells` substitutes it with its codepoint placeholder,
    // the same chokepoint every other text source goes through. A
    // char-for-char blank here would be a second, weaker copy of that
    // policy, and one that hides what the codepoint substitution
    // exists to surface (a bidi override rendering like a space, say).
    // Leaving `text` untouched also keeps a caller's `'segments` offsets
    // (fitted to it below) aligned with it.

    let side = entry
        .optional("side")
        .map_or(Ok(Side::After), |v| side_arg(v, &entry.label("side")))?;

    let scope = entry.optional_string("scope")?;

    let segments_label = entry.label("segments");
    let segments = match entry.optional("segments") {
        None => Vec::new(),
        Some(v) => virtual_line_segments(v, &segments_label)?,
    };

    Ok((
        line,
        VirtualLineSpec {
            content: spanned_text(text, segments, &segments_label)?,
            side,
            scope,
        },
    ))
}

/// Decodes `'segments`: each a `(hash 'start-char-col 'end-char-col 'scope)`
/// char-column range in `text`, decoded for shape only: [`spanned_text`]
/// fits them to `text`.
fn virtual_line_segments(
    segments: SteelVal,
    ctx_name: &str,
) -> Result<Vec<(usize, usize, String)>, SteelErr> {
    hash_list(
        segments,
        ctx_name,
        START_END_CHAR_COL_SCOPE,
        char_col_range_scope,
    )
}

/// A list of `(hash 'start-char s 'end-char e 'scope name)` spans, each
/// distinct scope name copied once.
fn char_range_scopes(val: SteelVal, ctx_name: &str) -> Result<ScopedSpans, SteelErr> {
    let mut scopes = Vec::new();
    let mut places: FxHashMap<String, usize> = FxHashMap::default();
    let spans = hash_list(val, ctx_name, START_END_CHAR_SCOPE, |entry| {
        let (start, end) = entry.char_range()?;
        let name = entry.str("scope")?;
        let place = match places.get(name) {
            Some(&place) => place,
            None => {
                places.insert(name.to_owned(), scopes.len());
                scopes.push(name.to_owned());
                scopes.len() - 1
            }
        };
        Ok((start, end, place))
    })?;
    Ok(ScopedSpans { scopes, spans })
}

/// One `(hash 'start-char-col 'end-char-col 'scope)` entry, decoded with
/// [`START_END_CHAR_COL_SCOPE`].
fn char_col_range_scope(entry: &HashEntry) -> Result<(usize, usize, String), SteelErr> {
    let (start, end) = entry.char_col_range()?;
    Ok((start, end, entry.string("scope")?))
}

/// An inlay hint's or a virtual line's `'side`.
fn side_arg(val: SteelVal, ctx_name: &str) -> Result<Side, SteelErr> {
    let SteelVal::SymbolV(s) = val else {
        steel::stop!(Generic => "{}: must be a symbol, 'before or 'after", ctx_name);
    };
    symbol_enum_arg(&s, ctx_name, &Side::NAMED)
}

const LINE_TEXT_SCOPE: &[&str] = &["line", "text", "scope"];

/// The list `set-virtual-lines!` takes, named in its errors.
const VIRTUAL_LINES: &str = "lines";

/// The list `set-conceals!` takes, named in its errors.
const CONCEALS: &str = "entries";

const CONCEAL_KEYS: &[&str] = &[START_CHAR, END_CHAR, "text", "scope", "reveal"];

const START_END_CHAR_SCOPE: &[&str] = &[START_CHAR, END_CHAR, "scope"];
const START_END_CHAR_COL_SCOPE: &[&str] = &[START_CHAR_COL, END_CHAR_COL, "scope"];

/// `bid`'s content line count, read once the host is known to take
/// decorations, so a host without them raises that before anything about
/// the buffer.
fn decorated_line_count(
    ctx: &mut SteelCtx,
    bid: BufferId,
) -> Result<hume_rope::line::ContentLineCount, SteelErr> {
    ctx.host.require(|h| h.decorations())?;
    Ok(live_text(ctx, bid)?.content_line_count())
}

/// The lines an entry's `'line` and optional `'end-line` mark in a buffer
/// of `line_count` content lines.
fn marked_lines(
    (line, end): (usize, Option<usize>),
    line_count: hume_rope::line::ContentLineCount,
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

/// `(%set-conceals! pane source entries overlaps)`: Rust half of the
/// bootstrap-wrapped `(set-conceals! pane source entries #:overlaps ..)`.
/// `entries`: list of `(hash 'start-char 'end-char)` entries hiding that
/// char range, each with an optional `'text` drawn in its place, an optional
/// `'scope` styling it, and an optional `'reveal` `(hash 'start-line s
/// 'end-line e)` naming lines revealed with it. An empty range with `'text`
/// draws the text before that char and hides nothing. `overlaps` is
/// `'error` or `'drop`, see [`ConcealOverlaps`].
pub(crate) fn set_conceals(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    entries: SteelVal,
    overlaps: SteelVal,
) -> SteelResult {
    let overlaps = conceal_overlaps_arg(overlaps, "#:overlaps")?;
    let line_count = decorated_line_count(ctx, bid)?;
    let parsed = conceal_specs(entries, CONCEALS, line_count)?;
    ctx.host
        .require(|h| h.decorations())?
        .set_conceals(source, bid, parsed, overlaps)
        .map_err(set_err(CONCEALS))?;
    Ok(SteelVal::Void)
}

fn conceal_overlaps_arg(overlaps: SteelVal, label: &str) -> Result<ConcealOverlaps, SteelErr> {
    symbol_enum_arg(
        symbol_arg(&overlaps, label, "a symbol")?,
        label,
        &ConcealOverlaps::NAMED,
    )
}

/// Decodes `entries`, labelled `list`, for a text of `line_count` content
/// lines. The one place a conceal's variant is chosen: an empty range with
/// `'text` is `Inserted`, a non-empty one `Hidden`, and every other
/// combination of range, `'text` and `'scope` is refused here.
fn conceal_specs(
    entries: SteelVal,
    list: &str,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<Vec<ConcealSpec>, SteelErr> {
    hash_list(entries, list, CONCEAL_KEYS, |entry| {
        conceal_spec(entry, line_count)
    })
}

fn conceal_spec(
    entry: &HashEntry,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<ConcealSpec, SteelErr> {
    let (start, end) = entry.char_range()?;
    if end < start {
        steel::stop!(Generic => "{}: {} is before '{} {}", entry.label(END_CHAR), end, START_CHAR, start);
    }
    let shown = conceal_text(entry)?;
    let reveal_label = entry.label("reveal");
    let reveal = entry
        .optional("reveal")
        .map(|v| optional_line_range_arg(v, &reveal_label, line_count))
        .transpose()?
        .flatten()
        .map(|range| {
            MarkedLines::run(range.start, range.end).ok_or_else(|| {
                generic_err(format!(
                    "{reveal_label}: '{END_LINE} {} is not after '{START_LINE} {}",
                    range.end.index(),
                    range.start.index()
                ))
            })
        })
        .transpose()?;
    let span = match (start == end, shown) {
        (false, text) => ConcealSpecSpan::Hidden { start, end, text },
        (true, Some(text)) => ConcealSpecSpan::Inserted { at: start, text },
        (true, None) => {
            steel::stop!(Generic => "{}: is required for an empty range", entry.label("text"))
        }
    };
    Ok(ConcealSpec { span, reveal })
}

/// An entry's `'text` and `'scope`: `'scope` needs `'text`, and `'text` is a
/// non-empty single line free of control characters.
fn conceal_text(entry: &HashEntry) -> Result<Option<ConcealSpecText>, SteelErr> {
    let scope = entry.optional_string("scope")?;
    let Some(text) = entry.optional_cell_text("text")? else {
        if scope.is_some() {
            steel::stop!(Generic => "{}: needs 'text", entry.label("scope"));
        }
        return Ok(None);
    };
    if text.is_empty() {
        steel::stop!(Generic => "{}: must not be empty", entry.label("text"));
    }
    Ok(Some(ConcealSpecText { text, scope }))
}

/// `(set-eol-text! pane source lines #:hide-on-insert-line #f)`: `lines`: list
/// of `(hash 'line 'text 'scope)`. `#:hide-on-insert-line #t` hides every
/// entry on the primary cursor's line while the pane types in Insert mode.
/// `bootstrap.scm` defines the public keyword form over this `%` native. Not
/// diagnostics-specific: the diagnostics plugin is its first client, not its
/// owner, same as every other decoration kind is to LSP.
pub(crate) fn set_eol_text(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    lines: SteelVal,
    hide_on_insert_line: SteelVal,
) -> SteelResult {
    let list = "lines";
    let parsed = hash_list(lines, list, LINE_TEXT_SCOPE, |entry| {
        Ok((
            entry.usize("line")?,
            entry.string("text")?,
            entry.string("scope")?,
        ))
    })?;
    let hide_on_insert_line = bool_arg(hide_on_insert_line, "#:hide-on-insert-line")?;
    let line_count = decorated_line_count(ctx, bid)?;
    let parsed = each_entry(parsed, |(line, text, scope)| {
        Ok((content_line_arg(line, line_count)?, text, scope))
    })
    .map_err(set_err(list))?;
    ctx.host
        .require(|h| h.decorations())?
        .set_eol_text(source, bid, parsed, hide_on_insert_line)
        .map_err(set_err(list))?;
    Ok(SteelVal::Void)
}

/// `(set-extra-highlights! pane source spans)`: `spans`: list of `(hash
/// 'start-char 'end-char 'scope)`, char offsets.
pub(crate) fn set_extra_highlights(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    spans: SteelVal,
) -> SteelResult {
    let list = "spans";
    let parsed = char_range_scopes(spans, list)?;
    ctx.host
        .require(|h| h.decorations())?
        .set_extra_highlights(source, bid, parsed)
        .map_err(set_err(list))?;
    Ok(SteelVal::Void)
}

/// `(set-line-backgrounds! pane source entries)`: `entries`: list of `(hash
/// 'line 'scope)`, each with an optional `'end-line` marking `'line` up to it.
/// A full-row background tint on each named line. No `priority`
/// field: unlike signs, row tints have no single-slot contention; same-line
/// entries from different sources break ties by source name.
pub(crate) fn set_line_backgrounds(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    entries: SteelVal,
) -> SteelResult {
    let list = "entries";
    let parsed = hash_list(entries, list, LINE_BACKGROUND_KEYS, line_background)?;
    let line_count = decorated_line_count(ctx, bid)?;
    let parsed = line_backgrounds_within(parsed, list, line_count)?;
    ctx.host
        .require(|h| h.decorations())?
        .set_line_backgrounds(source, bid, parsed)
        .map_err(set_err(list))?;
    Ok(SteelVal::Void)
}

const LINE_BACKGROUND_KEYS: &[&str] = &["line", END_LINE, "scope"];

/// One line-background entry's lines and scope, its lines not yet checked
/// against a text.
fn line_background(entry: &HashEntry) -> Result<((usize, Option<usize>), String), SteelErr> {
    Ok((entry.line_and_end_line()?, entry.string("scope")?))
}

/// `entries`, decoded by [`line_background`] from the list `list` labels,
/// each checked against a text of `line_count` content lines.
fn line_backgrounds_within(
    entries: Vec<((usize, Option<usize>), String)>,
    list: &str,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<Vec<(MarkedLines, String)>, SteelErr> {
    each_entry(entries, |(lines, scope)| {
        Ok((marked_lines(lines, line_count)?, scope))
    })
    .map_err(set_err(list))
}

const TEXT_FORMAT_KEYS: &[&str] = &["conceals", "overlaps", "line-backgrounds", "highlights"];

/// What a `format-text/<lang>` command returned for a text of `line_count`
/// content lines: a hash whose `'conceals`, `'line-backgrounds` and
/// `'highlights` are the lists `set-conceals!`, `set-line-backgrounds!` and
/// `set-extra-highlights!` take, and whose `'overlaps` is `set-conceals!`'s
/// `#:overlaps`. A missing list is empty and a missing `'overlaps` is
/// `'error`. A conceal's `'reveal` is decoded and has no use in a text.
pub(crate) fn text_format(
    val: SteelVal,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<TextFormatSpec, SteelErr> {
    let entry = hash_entry(val, "result", TEXT_FORMAT_KEYS)?;
    let list = |key: &str| {
        let label = entry.label(key);
        (entry.optional(key).unwrap_or_else(|| list_of([])), label)
    };
    let (conceals, conceals_label) = list("conceals");
    let (line_backgrounds, line_backgrounds_label) = list("line-backgrounds");
    let (highlights, highlights_label) = list("highlights");
    let line_backgrounds = hash_list(
        line_backgrounds,
        &line_backgrounds_label,
        LINE_BACKGROUND_KEYS,
        line_background,
    )?;
    Ok(TextFormatSpec {
        conceals: conceal_specs(conceals, &conceals_label, line_count)?,
        overlaps: entry
            .optional("overlaps")
            .map(|v| conceal_overlaps_arg(v, &entry.label("overlaps")))
            .transpose()?
            .unwrap_or(ConcealOverlaps::Refuse),
        line_backgrounds: line_backgrounds_within(
            line_backgrounds,
            &line_backgrounds_label,
            line_count,
        )?,
        highlights: char_range_scopes(highlights, &highlights_label)?,
    })
}

/// `(set-statusline-text! pane source text)`: replaces `source`'s
/// statusline text for `pane`'s buffer wholesale. Rendered by the `custom:<source>`
/// statusline element (see `configure-statusline!`, defined in the prelude). Placing it is a
/// separate step, this only pushes the value a placed element will show.
pub(crate) fn set_statusline_text(
    ctx: &mut SteelCtx,
    bid: BufferId,
    source: String,
    text: SteelVal,
) -> SteelResult {
    let text = string_arg(text, "text")?;
    ctx.host
        .require(|h| h.decorations())?
        .set_statusline_text(source, bid, text)
        .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(%diagnostics-for-buffer pane severity range)`: the `diagnostics-for-buffer`
/// Scheme wrapper supplies `#:severity`/`#:range` defaults. `severity`: a
/// symbol or `#f`. `range`: a `(hash 'start-char s 'end-char e)`, a request's
/// range (the `"range"` of `lsp-primary-range-params`), or `#f`.
pub(crate) fn diagnostics_for_buffer(
    ctx: &mut SteelCtx,
    pane: ArgPane,
    severity: SteelVal,
    range: SteelVal,
) -> SteelResult {
    let id = pane.0.buffer();
    let floor = severity_floor_arg(severity)?;
    let range = match DocRange::from_steel_val(&range) {
        Some(request) => Some(DiagnosticRange::Request(request)),
        None => optional_hash_entry(range, "#:range", CHAR_RANGE_KEYS)?
            .map(|range| range.char_range())
            .transpose()?
            .map(|(start, end)| DiagnosticRange::Chars { start, end }),
    };
    let entries = ctx
        .host
        .require(|h| h.decorations())?
        .diagnostics_for_buffer(id, floor, range)
        .map_err(generic_err)?;
    Ok(list_of(entries.into_iter().map(diagnostic_entry_to_steel)))
}

/// `DiagnosticEntry` -> a symbol-keyed Steel hashmap, field-by-field native
/// except `'raw`, which crosses as a `JsonHandle` sharing the entry's own
/// `Arc` rather than a value rebuilt (and reconverted) just to carry it, and
/// `'server`, which is the publishing server's `ServerRef`. Written by hand
/// rather than `json_to_steel` on a `serde_json::Value` blob so those two
/// can take a different path from every other field.
fn diagnostic_entry_to_steel(entry: DiagnosticEntry) -> SteelVal {
    let optional_string =
        |v: Option<String>| v.map_or(SteelVal::Void, |v| SteelVal::StringV(v.into()));
    symbol_hash([
        (START_CHAR, SteelVal::IntV(entry.start_char as isize)),
        (END_CHAR, SteelVal::IntV(entry.end_char as isize)),
        (
            START_LINE,
            SteelVal::IntV(entry.start_line.index() as isize),
        ),
        (END_LINE, SteelVal::IntV(entry.end_line.index() as isize)),
        ("grapheme-col", SteelVal::IntV(entry.grapheme_col as isize)),
        ("severity", SteelVal::SymbolV(entry.severity.name().into())),
        (
            "severity-rank",
            SteelVal::IntV(entry.severity.rank().into()),
        ),
        ("message", SteelVal::StringV(entry.message.into())),
        // `None` -> Void, matching json_to_steel's null mapping.
        ("code", optional_string(entry.code)),
        ("source", optional_string(entry.source)),
        (
            "raw",
            to_steel_handle(
                entry.raw,
                WireOrigin::Server {
                    id: entry.server.id,
                    encoding: entry.encoding,
                },
            ),
        ),
        ("server", entry.server.into_steel_val()),
    ])
}

/// `(diagnostic-glyph severity)`: the one-cell mark for a diagnostic
/// severity symbol, as the statusline shows it.
pub(crate) fn diagnostic_glyph(severity: SteelVal) -> SteelResult {
    let name = symbol_arg(&severity, "severity", "a severity symbol like 'error")?;
    let severity = symbol_enum_arg(name, "severity", &DiagSeverity::NAMED)?;
    Ok(SteelVal::StringV(severity.glyph().into()))
}

/// A `#:severity` floor: a diagnostic severity symbol, or `#f` for the
/// `lsp-diagnostics-min-severity` default.
fn severity_floor_arg(severity: SteelVal) -> Result<Option<DiagSeverity>, SteelErr> {
    optional_symbol_arg(severity, "#:severity")?
        .map(|name| symbol_enum_arg(&name, "#:severity", &DiagSeverity::NAMED))
        .transpose()
}

/// `(%diagnostic-counts pane severity)` → `(hash 'error n 'warning n 'info n
/// 'hint n)`, keyed by each severity's name; `bootstrap.scm`'s
/// `diagnostic-counts` supplies the `#:severity` floor's `#f` default.
pub(crate) fn diagnostic_counts(
    ctx: &mut SteelCtx,
    pane: ArgPane,
    severity: SteelVal,
) -> SteelResult {
    let id = pane.0.buffer();
    let floor = severity_floor_arg(severity)?;
    let counts = ctx
        .host
        .require(|h| h.decorations())?
        .diagnostic_counts(id, floor);
    Ok(symbol_hash(DiagSeverity::ALL.map(|severity| {
        (
            severity.name(),
            SteelVal::IntV(counts.get(severity) as isize),
        )
    })))
}

#[cfg(test)]
mod tests;
