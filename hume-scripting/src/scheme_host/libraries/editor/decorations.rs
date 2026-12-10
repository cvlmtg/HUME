//! The decorations-and-diagnostics group of `(hume editor)`: the stores a
//! plugin fills for a buffer (inlay hints, signs, virtual lines, EOL text,
//! extra highlights, conceals, line backgrounds, statusline text) and the
//! diagnostics pull calls.

use hume_core::{DiagSeverity, Side};
use hume_rope::line::ContentLineCount;
use hume_scheme::{Arity, Error, Heap, Value};

use crate::DocRange;
use crate::host::DiagnosticRange;
use crate::procedures::decorations::{
    self, CONCEAL_KEYS, CONCEALS, ConcealEntry, EOL_KEYS, EOL_LINES, HIGHLIGHT_KEYS, HIGHLIGHTS,
    HINT_KEYS, HINTS, LINE_BACKGROUND_KEYS, LINE_BACKGROUNDS, LineBackgroundEntry, LineMark,
    SEGMENT_KEYS, SIGN_KEYS, SIGNS, ScopedSpansBuilder, VIRTUAL_LINE_KEYS, VIRTUAL_LINES,
    VirtualLineEntry,
};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, convert, decode};
use crate::types::{ConcealOverlaps, ScopedSpans, TextFormatSpec};

const SET_EOL_TEXT: Keyed<3, 1> = Keyed {
    named: &[keyword("hide-on-insert-line")],
    function: cmd!(set_eol_text),
};

const SET_CONCEALS: Keyed<3, 1> = Keyed {
    named: &[keyword("overlaps")],
    function: cmd!(set_conceals),
};

const DIAGNOSTICS_FOR_BUFFER: Keyed<1, 2> = Keyed {
    named: &[keyword("severity"), keyword("range")],
    function: cmd!(diagnostics_for_buffer),
};

const DIAGNOSTIC_COUNTS: Keyed<1, 1> = Keyed {
    named: &[keyword("severity")],
    function: cmd!(diagnostic_counts),
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::new("set-inlay-hints!", Arity::Exactly(3), cmd!(set_inlay_hints)),
    HostNative::new(
        "register-sign-source!",
        Arity::Exactly(3),
        cmd!(register_sign_source),
    ),
    HostNative::new(
        "unregister-sign-source!",
        Arity::Exactly(2),
        cmd!(unregister_sign_source),
    ),
    HostNative::new("set-signs!", Arity::Exactly(3), cmd!(set_signs)),
    HostNative::new(
        "set-virtual-lines!",
        Arity::Exactly(3),
        cmd!(set_virtual_lines),
    ),
    HostNative::with_parameters("set-eol-text!", &SET_EOL_TEXT),
    HostNative::new(
        "set-extra-highlights!",
        Arity::Exactly(3),
        cmd!(set_extra_highlights),
    ),
    HostNative::with_parameters("set-conceals!", &SET_CONCEALS),
    HostNative::new(
        "set-line-backgrounds!",
        Arity::Exactly(3),
        cmd!(set_line_backgrounds),
    ),
    HostNative::new(
        "set-statusline-text!",
        Arity::Exactly(3),
        cmd!(set_statusline_text),
    ),
    HostNative::with_parameters("diagnostics-for-buffer", &DIAGNOSTICS_FOR_BUFFER),
    HostNative::with_parameters("diagnostic-counts", &DIAGNOSTIC_COUNTS),
    HostNative::new("diagnostic-glyph", Arity::Exactly(1), diagnostic_glyph),
];

/// `(set-inlay-hints! pane source hints)`: `hints` is a list of hashmaps with
/// the keys `char-offset`, `text` and `side`. See
/// [`decorations::set_inlay_hints`].
fn set_inlay_hints(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let hints = decode::entries(
        heap,
        arguments[2],
        HINTS,
        HINT_KEYS,
        |[offset, text, side]| {
            let offset = offset.non_negative()?;
            let text = text.string(heap)?;
            let side = decode::symbol_of(heap, side.required()?, &side.label(), &Side::NAMED)?;
            Ok((offset, text, side))
        },
    )?;
    decorations::set_inlay_hints(ctx, buffer, source, hints).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(register-sign-source! pane source priority)`: see
/// [`decorations::register_sign_source`].
fn register_sign_source(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let priority = decode::integer(arguments[2], "priority")?;
    decorations::register_sign_source(ctx, buffer, source, priority).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(unregister-sign-source! pane source)`: see
/// [`decorations::unregister_sign_source`].
fn unregister_sign_source(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    decorations::unregister_sign_source(ctx, buffer, source).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The `line` of an entry and its `end-line` when given, as a script wrote
/// them.
fn line_mark(line: decode::Slot<'_>, end_line: decode::Slot<'_>) -> Result<LineMark, Error> {
    let line = line.non_negative()?;
    let end = end_line
        .optional()
        .map(|end| decode::non_negative(end, &end_line.label()))
        .transpose()?;
    Ok((line, end))
}

/// `(set-signs! pane source signs)`: `signs` is a list of hashmaps with the
/// keys `line`, `text` and `scope`, and `end-line` when given. See
/// [`decorations::set_signs`].
fn set_signs(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let signs = decode::entries(
        heap,
        arguments[2],
        SIGNS,
        SIGN_KEYS,
        |[line, end_line, text, scope]| {
            Ok((
                line_mark(line, end_line)?,
                text.string(heap)?,
                scope.string(heap)?,
            ))
        },
    )?;
    decorations::set_signs(ctx, buffer, source, signs).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-virtual-lines! pane source lines)`: `lines` is a list of hashmaps
/// with the keys `line` and `text`, and `side`, `scope` and `segments` when
/// given. See [`decorations::set_virtual_lines`].
fn set_virtual_lines(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let entries = decode::entries(
        heap,
        arguments[2],
        VIRTUAL_LINES,
        VIRTUAL_LINE_KEYS,
        |[line, text, side, scope, segments]| {
            let side = match side.optional() {
                Some(value) => decode::symbol_of(heap, value, &side.label(), &Side::NAMED)?,
                None => Side::After,
            };
            let line = line.non_negative()?;
            let text = text.string(heap)?;
            let scope = scope.optional_string(heap)?;
            let segments = match segments.optional() {
                Some(list) => decode::entries(
                    heap,
                    list,
                    &segments.label().to_string(),
                    SEGMENT_KEYS,
                    |[start, end, scope]| {
                        Ok((
                            start.non_negative()?,
                            end.non_negative()?,
                            scope.string(heap)?,
                        ))
                    },
                )?,
                None => Vec::new(),
            };
            Ok(VirtualLineEntry {
                line,
                text,
                side,
                scope,
                segments,
            })
        },
    )?;
    decorations::set_virtual_lines(ctx, buffer, source, entries).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-eol-text! pane source lines #:hide-on-insert-line #f)`: `lines` is a
/// list of hashmaps with the keys `line`, `text` and `scope`. See
/// [`decorations::set_eol_text`].
fn set_eol_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane, source, lines],
        named: [hide_on_insert_line],
        ..
    }: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let source = decode::source_name(heap, source, "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let lines = decode::entries(heap, lines, EOL_LINES, EOL_KEYS, |[line, text, scope]| {
        Ok((
            line.non_negative()?,
            text.string(heap)?,
            scope.string(heap)?,
        ))
    })?;
    let hide_on_insert_line =
        decode::boolean(or_false(hide_on_insert_line), "#:hide-on-insert-line")?;
    decorations::set_eol_text(ctx, buffer, source, lines, hide_on_insert_line).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The spans of the list `value`, which an error names `label`: hashmaps
/// with the keys of [`HIGHLIGHT_KEYS`].
fn highlight_spans(heap: &Heap, value: Value, label: &str) -> Result<ScopedSpans, Error> {
    let mut spans = ScopedSpansBuilder::default();
    decode::entries(heap, value, label, HIGHLIGHT_KEYS, |[start, end, scope]| {
        let start = start.non_negative()?;
        let end = end.non_negative()?;
        let scope = scope.string(heap)?;
        spans.push(start, end, &scope);
        Ok(())
    })?;
    Ok(spans.finish())
}

/// The conceal entries of the list `value`, which an error names `label`:
/// hashmaps with the keys of [`CONCEAL_KEYS`].
fn conceal_entries(heap: &Heap, value: Value, label: &str) -> Result<Vec<ConcealEntry>, Error> {
    decode::entries(
        heap,
        value,
        label,
        CONCEAL_KEYS,
        |[start, end, text, scope, reveal]| {
            let start = start.non_negative()?;
            let end = end.non_negative()?;
            let scope = scope.optional_string(heap)?;
            let text = text.optional_string(heap)?;
            let reveal = reveal
                .optional()
                .map(|value| {
                    decode::optional(value, |lines| {
                        decode::line_range(heap, lines, &reveal.label().to_string())
                    })
                })
                .transpose()?
                .flatten();
            Ok(ConcealEntry {
                start,
                end,
                text,
                scope,
                reveal,
            })
        },
    )
}

/// The line background entries of the list `value`, which an error names
/// `label`: hashmaps with the keys of [`LINE_BACKGROUND_KEYS`].
fn line_background_entries(
    heap: &Heap,
    value: Value,
    label: &str,
) -> Result<Vec<LineBackgroundEntry>, Error> {
    decode::entries(
        heap,
        value,
        label,
        LINE_BACKGROUND_KEYS,
        |[line, end_line, scope]| Ok((line_mark(line, end_line)?, scope.string(heap)?)),
    )
}

/// The keys of what a `format-text/<lang>` command returns.
const TEXT_FORMAT_KEYS: &[&str; 4] = &["conceals", "overlaps", "line-backgrounds", "highlights"];

/// What a `format-text/<lang>` command returned for a text of `line_count`
/// content lines: a hashmap whose `conceals`, `line-backgrounds` and
/// `highlights` are the lists `set-conceals!`, `set-line-backgrounds!` and
/// `set-extra-highlights!` take, and whose `overlaps` is `set-conceals!`'s
/// `#:overlaps`. A missing list is empty and a missing `overlaps` is
/// `error`. A conceal's `reveal` is decoded and has no use in a text.
pub(in crate::scheme_host) fn text_format(
    heap: &Heap,
    value: Value,
    line_count: ContentLineCount,
) -> Result<TextFormatSpec, Error> {
    let [conceals, overlaps, line_backgrounds, highlights] =
        decode::entry(heap, value, "result", TEXT_FORMAT_KEYS)?;
    let list = |slot: decode::Slot<'_>| {
        (
            slot.optional().unwrap_or(Value::EmptyList),
            slot.label().to_string(),
        )
    };
    let (conceals, conceals_label) = list(conceals);
    let (line_backgrounds, line_backgrounds_label) = list(line_backgrounds);
    let (highlights, highlights_label) = list(highlights);
    let conceals = conceal_entries(heap, conceals, &conceals_label)?;
    let line_backgrounds =
        line_background_entries(heap, line_backgrounds, &line_backgrounds_label)?;
    Ok(TextFormatSpec {
        conceals: decorations::conceal_specs(conceals, &conceals_label, line_count)
            .map_err(raise)?,
        overlaps: overlaps
            .optional()
            .map(|value| {
                decode::symbol_of(
                    heap,
                    value,
                    &overlaps.label().to_string(),
                    &ConcealOverlaps::NAMED,
                )
            })
            .transpose()?
            .unwrap_or(ConcealOverlaps::Refuse),
        line_backgrounds: decorations::line_backgrounds_within(
            line_backgrounds,
            &line_backgrounds_label,
            line_count,
        )
        .map_err(raise)?,
        highlights: highlight_spans(heap, highlights, &highlights_label)?,
    })
}

/// `(set-extra-highlights! pane source spans)`: `spans` is a list of
/// hashmaps with the keys `start-char`, `end-char` and `scope`. See
/// [`decorations::set_extra_highlights`].
fn set_extra_highlights(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let spans = highlight_spans(heap, arguments[2], HIGHLIGHTS)?;
    decorations::set_extra_highlights(ctx, buffer, source, spans).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-conceals! pane source entries #:overlaps 'error)`: `entries` is a
/// list of hashmaps with the keys `start-char` and `end-char`, and `text`,
/// `scope` and `reveal` when given. See [`decorations::set_conceals`].
fn set_conceals(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane, source, entries],
        named: [overlaps],
        ..
    }: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let source = decode::source_name(heap, source, "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let overlaps = overlaps.map_or(Ok(ConcealOverlaps::Refuse), |overlaps| {
        decode::symbol_of(heap, overlaps, "#:overlaps", &ConcealOverlaps::NAMED)
    })?;
    let entries = conceal_entries(heap, entries, CONCEALS)?;
    decorations::set_conceals(ctx, buffer, source, entries, overlaps).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-line-backgrounds! pane source entries)`: `entries` is a list of
/// hashmaps with the keys `line` and `scope`, and `end-line` when given. See
/// [`decorations::set_line_backgrounds`].
fn set_line_backgrounds(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let entries = line_background_entries(heap, arguments[2], LINE_BACKGROUNDS)?;
    decorations::set_line_backgrounds(ctx, buffer, source, entries).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-statusline-text! pane source text)`: see
/// [`decorations::set_statusline_text`].
fn set_statusline_text(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let source = decode::source_name(heap, arguments[1], "source")?;
    let buffer = decode::live_buffer_of(ctx, pane, "pane")?;
    let text = decode::string(heap, arguments[2], "text")?.into_owned();
    decorations::set_statusline_text(ctx, buffer, source, text).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The severity `#:severity` names, `None` for `#f`.
fn severity_floor(heap: &Heap, value: Value) -> Result<Option<DiagSeverity>, Error> {
    decode::optional(value, |severity| {
        decode::symbol_of(heap, severity, "#:severity", &DiagSeverity::NAMED)
    })
}

/// `(diagnostics-for-buffer pane #:severity #f #:range #f)`: `#:range` is a
/// request's range or a hashmap with the keys `start-char` and `end-char`. See
/// [`decorations::diagnostics_for_buffer`].
fn diagnostics_for_buffer(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane],
        named: [severity, range],
        ..
    }: Arguments<1, 0, 2>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let floor = severity_floor(heap, or_false(severity))?;
    let range = decode::optional(or_false(range), |range| {
        match heap.opaque::<DocRange>(range) {
            Some(&request) => Ok(DiagnosticRange::Request(request)),
            None => decode::char_range(heap, range, "#:range")
                .map(|(start, end)| DiagnosticRange::Chars { start, end }),
        }
    })?;
    let diagnostics =
        decorations::diagnostics_for_buffer(ctx, pane.buffer(), floor, range).map_err(raise)?;
    Ok(convert::script_value(heap, diagnostics))
}

/// `(diagnostic-counts pane #:severity #f)`: see
/// [`decorations::diagnostic_counts`].
fn diagnostic_counts(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [pane],
        named: [severity],
        ..
    }: Arguments<1, 0, 1>,
) -> Result<Value, Error> {
    let pane = decode::pane(heap, pane, "pane")?;
    let floor = severity_floor(heap, or_false(severity))?;
    let counts = decorations::diagnostic_counts(ctx, pane.buffer(), floor).map_err(raise)?;
    Ok(convert::script_value(heap, counts))
}

/// `(diagnostic-glyph severity)`: the one-cell mark for a severity.
fn diagnostic_glyph(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let severity = decode::symbol_of(heap, arguments[0], "severity", &DiagSeverity::NAMED)?;
    Ok(Value::String(
        heap.alloc_string(severity.glyph().to_owned()),
    ))
}
