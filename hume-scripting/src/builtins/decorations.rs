//! Decoration stores (inlay hints, signs, virtual lines, EOL text, extra
//! highlights, conceals, line backgrounds, statusline text) and the
//! diagnostics pull API. Not LSP-specific (any Steel plugin can populate
//! these), but LSP is the first and heaviest client.

use hume_core::{BufferId, DiagSeverity, Side};
use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use crate::host::DiagnosticRange;
use crate::procedures::decorations::{
    self as procedure, CONCEAL_KEYS, CONCEALS, ConcealEntry, EOL_KEYS, EOL_LINES, HIGHLIGHT_KEYS,
    HIGHLIGHTS, HINT_KEYS, HINTS, LINE_BACKGROUND_KEYS, LINE_BACKGROUNDS, LineBackgroundEntry,
    SEGMENT_KEYS, SIGN_KEYS, SIGNS, ScopedSpansBuilder, VIRTUAL_LINE_KEYS, VIRTUAL_LINES,
    VirtualLineEntry,
};
use crate::types::{ConcealOverlaps, ConcealSpec, ScopedSpans, TextFormatSpec, VirtualLineSpec};
use crate::{ScriptValue, SteelCtx};

use super::SteelResult;
use super::args::{
    ArgPane, CHAR_OFFSET, CHAR_RANGE_KEYS, HashEntry, bool_arg, hash_entry, hash_list, int_arg,
    list_of, optional_hash_entry, optional_symbol_arg, string_arg, symbol_arg, symbol_enum_arg,
};
use super::buffers::optional_line_range;
use super::errors::generic_err;
use super::ids::DocRange;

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
    let parsed = hash_list(hints, HINTS, HINT_KEYS, |entry| {
        let pos = entry.usize(CHAR_OFFSET)?;
        let text = entry.string("text")?;
        let side = side_arg(entry.required("side")?, &entry.label("side"))?;
        Ok((pos, text, side))
    })?;
    procedure::set_inlay_hints(ctx, bid, source, parsed).map_err(generic_err)?;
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
    procedure::register_sign_source(ctx, bid, source, priority).map_err(generic_err)?;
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
    procedure::unregister_sign_source(ctx, bid, source).map_err(generic_err)?;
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
    let parsed = hash_list(signs, SIGNS, SIGN_KEYS, |entry| {
        Ok((
            entry.line_and_end_line()?,
            entry.string("text")?,
            entry.string("scope")?,
        ))
    })?;
    procedure::set_signs(ctx, bid, source, parsed).map_err(generic_err)?;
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
    procedure::set_virtual_lines(ctx, bid, source, parsed).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// Decodes `lines` into each entry's `'line` and `VirtualLineSpec`, its
/// segments fitted to its text.
fn virtual_line_specs(lines: SteelVal) -> Result<Vec<(usize, VirtualLineSpec)>, SteelErr> {
    let entries = hash_list(lines, VIRTUAL_LINES, VIRTUAL_LINE_KEYS, virtual_line_entry)?;
    procedure::virtual_line_specs(entries, VIRTUAL_LINES).map_err(generic_err)
}

fn virtual_line_entry(entry: &HashEntry) -> Result<VirtualLineEntry, SteelErr> {
    let side = entry
        .optional("side")
        .map_or(Ok(Side::After), |v| side_arg(v, &entry.label("side")))?;
    let segments_label = entry.label("segments");
    Ok(VirtualLineEntry {
        line: entry.usize("line")?,
        text: entry.string("text")?,
        side,
        scope: entry.optional_string("scope")?,
        segments: match entry.optional("segments") {
            None => Vec::new(),
            Some(v) => virtual_line_segments(v, &segments_label)?,
        },
    })
}

/// Decodes `'segments`: each a `(hash 'start-char-col 'end-char-col 'scope)`
/// char-column range in `text`, decoded for shape only: [`procedure::virtual_line_specs`]
/// fits them to `text`.
fn virtual_line_segments(
    segments: SteelVal,
    ctx_name: &str,
) -> Result<Vec<(usize, usize, String)>, SteelErr> {
    hash_list(segments, ctx_name, SEGMENT_KEYS, char_col_range_scope)
}

/// A list of `(hash 'start-char s 'end-char e 'scope name)` spans, each
/// distinct scope name copied once.
fn char_range_scopes(val: SteelVal, ctx_name: &str) -> Result<ScopedSpans, SteelErr> {
    let mut spans = ScopedSpansBuilder::default();
    hash_list(val, ctx_name, HIGHLIGHT_KEYS, |entry| {
        let (start, end) = entry.char_range()?;
        spans.push(start, end, entry.str("scope")?);
        Ok(())
    })?;
    Ok(spans.finish())
}

/// One `(hash 'start-char-col 'end-char-col 'scope)` entry, decoded with
/// [`SEGMENT_KEYS`].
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
    let parsed = conceal_entries(entries, CONCEALS)?;
    procedure::set_conceals(ctx, bid, source, parsed, overlaps).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

fn conceal_overlaps_arg(overlaps: SteelVal, label: &str) -> Result<ConcealOverlaps, SteelErr> {
    symbol_enum_arg(
        symbol_arg(&overlaps, label, "a symbol")?,
        label,
        &ConcealOverlaps::NAMED,
    )
}

/// Decodes `entries`, labelled `list`, for shape only: the procedure checks
/// each against the others and the text.
fn conceal_entries(entries: SteelVal, list: &str) -> Result<Vec<ConcealEntry>, SteelErr> {
    hash_list(entries, list, CONCEAL_KEYS, |entry| {
        let (start, end) = entry.char_range()?;
        let scope = entry.optional_string("scope")?;
        let reveal_label = entry.label("reveal");
        Ok(ConcealEntry {
            start,
            end,
            text: entry.optional_string("text")?,
            scope,
            reveal: entry
                .optional("reveal")
                .map(|v| optional_line_range(v, &reveal_label))
                .transpose()?
                .flatten(),
        })
    })
}

/// [`conceal_entries`] checked for a text of `line_count` content lines.
fn conceal_specs(
    entries: SteelVal,
    list: &str,
    line_count: hume_rope::line::ContentLineCount,
) -> Result<Vec<ConcealSpec>, SteelErr> {
    procedure::conceal_specs(conceal_entries(entries, list)?, list, line_count).map_err(generic_err)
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
    let parsed = hash_list(lines, EOL_LINES, EOL_KEYS, |entry| {
        Ok((
            entry.usize("line")?,
            entry.string("text")?,
            entry.string("scope")?,
        ))
    })?;
    let hide_on_insert_line = bool_arg(hide_on_insert_line, "#:hide-on-insert-line")?;
    procedure::set_eol_text(ctx, bid, source, parsed, hide_on_insert_line).map_err(generic_err)?;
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
    let parsed = char_range_scopes(spans, HIGHLIGHTS)?;
    procedure::set_extra_highlights(ctx, bid, source, parsed).map_err(generic_err)?;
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
    let parsed = hash_list(
        entries,
        LINE_BACKGROUNDS,
        LINE_BACKGROUND_KEYS,
        line_background,
    )?;
    procedure::set_line_backgrounds(ctx, bid, source, parsed).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// One line-background entry's lines and scope, its lines not yet checked
/// against a text.
fn line_background(entry: &HashEntry) -> Result<LineBackgroundEntry, SteelErr> {
    Ok((entry.line_and_end_line()?, entry.string("scope")?))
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
        line_backgrounds: procedure::line_backgrounds_within(
            line_backgrounds,
            &line_backgrounds_label,
            line_count,
        )
        .map_err(generic_err)?,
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
    procedure::set_statusline_text(ctx, bid, source, text).map_err(generic_err)?;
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
    let floor = severity_floor_arg(severity)?;
    let range = match DocRange::from_steel_val(&range) {
        Some(request) => Some(DiagnosticRange::Request(request)),
        None => optional_hash_entry(range, "#:range", CHAR_RANGE_KEYS)?
            .map(|range| range.char_range())
            .transpose()?
            .map(|(start, end)| DiagnosticRange::Chars { start, end }),
    };
    procedure::diagnostics_for_buffer(ctx, pane.0.buffer(), floor, range)
        .map(ScriptValue::into_steel_return)
        .map_err(generic_err)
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
    let floor = severity_floor_arg(severity)?;
    procedure::diagnostic_counts(ctx, pane.0.buffer(), floor)
        .map(ScriptValue::into_steel_return)
        .map_err(generic_err)
}

#[cfg(test)]
mod tests;
