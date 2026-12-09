//! Conversions between a server's wire positions and locations and the
//! editor's char offsets and drawer places.

use hume_core::{BufferId, PaneHandle};
use hume_rope::position_encoding::{checked_wire_range_to_char_range, checked_wire_to_char};

use crate::ScriptValue;
use crate::host::{LocationPlace, Place, PlaceCol};
use crate::json::JsonHandle;
use crate::procedures::buffers::live_text;
use crate::run_state::RunState;

/// `bid`'s char offset for the wire `{"line" "character"}` hashmap
/// `position`, decoded in `position`'s own tagged producing-server encoding
/// (`Err` if `position` isn't a value from an LSP server response), or `#f`
/// if `position` would land on the buffer's trailing phantom line or past it
/// (a stale response racing an edit, or a server's past-end convention).
/// Every point-anchored decoration setter (`set-inlay-hints!`) rejects that
/// offset outright, so refusing here lets a caller filter one bad entry
/// instead of the whole setter call failing on it.
pub(crate) fn lsp_position_to_char_offset(
    run: &mut RunState<'_>,
    bid: BufferId,
    position: &JsonHandle,
) -> Result<ScriptValue, String> {
    let encoding = position.position_encoding("position")?;
    let pos = hume_lsp::position::decode_wire_pos(position.value())?;
    let text = live_text(run.editor(), bid)?;
    Ok(
        checked_wire_to_char(text.rope(), pos, encoding).map_or(ScriptValue::ABSENT, |offset| {
            ScriptValue::Int(offset.index() as i64)
        }),
    )
}

/// A hashmap `'start-char s 'end-char e`: half-open char offsets for the wire
/// `{"start" {"line" "character"} "end" {"line" "character"}}` hashmap
/// `range`, decoded in `range`'s own tagged producing-server encoding. A
/// `character` past its line's end clamps, and an end may sit at the
/// document end `(line count, 0)`. `#f` when an end is on a line past it.
pub(crate) fn lsp_range_to_char_range(
    run: &mut RunState<'_>,
    bid: BufferId,
    range: &JsonHandle,
) -> Result<ScriptValue, String> {
    let encoding = range.position_encoding("range")?;
    let range = hume_lsp::position::decode_wire_range(range.value())?;
    let text = live_text(run.editor(), bid)?;
    Ok(
        checked_wire_range_to_char_range(text.rope(), range, encoding)
            .map_or(ScriptValue::ABSENT, ScriptValue::CharRange),
    )
}

/// The slice of `label` that a `ParameterInformation.label` `[start, end)`
/// wire offset pair names.
///
/// `offsets` is the raw two-element array straight off the wire, a JSON
/// array handle. Its encoding is read from its own tag: it is drawn from the
/// same response `label` came from, so it carries the producing server's
/// negotiated encoding, and a hand-built value errors, since there is then no
/// server to have negotiated one with. The offsets count code units in that
/// encoding, so a script can neither convert them nor index by them.
pub(crate) fn lsp_label_offsets_to_text(
    label: &str,
    offsets: &JsonHandle,
) -> Result<String, String> {
    let encoding = offsets.position_encoding("offsets")?;
    let arr = offsets
        .value()
        .as_array()
        .ok_or("offsets must be a two-element (start end) array")?;
    let [start, end] = arr.as_slice() else {
        return Err(format!(
            "offsets must be a two-element (start end) array, got {} element(s)",
            arr.len()
        ));
    };
    let start = json_usize(start, "offsets")?;
    let end = json_usize(end, "offsets")?;
    let range =
        hume_rope::position_encoding::wire_offsets_to_byte_range(label, start, end, encoding);
    Ok(label[range].to_owned())
}

/// A non-negative JSON integer read directly off a `serde_json::Value`.
fn json_usize(v: &serde_json::Value, ctx_name: &str) -> Result<usize, String> {
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("{ctx_name}: expected a non-negative integer, got {v}"))
}

/// A `Location` handle pairing `uri` with `range`, a range taken from a
/// server response. The result carries the range's tag, so `goto-location!`
/// and [`lsp_locations_to_places`] decode it with the encoding of the server
/// that sent the range. A hand-built range has no encoding to carry and
/// errors.
pub(crate) fn lsp_location(uri: String, range: &JsonHandle) -> Result<ScriptValue, String> {
    range.position_encoding("range")?;
    let location = serde_json::json!({"uri": uri, "range": range.value()});
    Ok(ScriptValue::Json {
        value: std::sync::Arc::new(location),
        origin: range.origin(),
    })
}

/// Decodes `locs` (raw `Location`/`LocationLink` handles) through the host,
/// one row per location, each in its own producing-server encoding.
fn decode_places(
    run: &mut RunState<'_>,
    locs: Vec<JsonHandle>,
) -> Result<Vec<LocationPlace>, String> {
    let mut tagged = Vec::with_capacity(locs.len());
    for handle in locs {
        let encoding = handle.position_encoding("locs")?;
        tagged.push((handle, encoding));
    }
    run.host
        .require_text(|h| h.lsp())?
        .lsp_location_places(&tagged)
}

fn place_value(place: Place) -> ScriptValue {
    let (col, buffer) = match place.col {
        PlaceCol::Grapheme { buffer, col } => (col.index(), Some(PaneHandle::buffer_only(buffer))),
        PlaceCol::Wire { character } => (character, None),
    };
    ScriptValue::Hash(vec![
        ("path", ScriptValue::String(place.path)),
        ("line", ScriptValue::Int(place.line as i64)),
        ("grapheme-col-or-wire", ScriptValue::Int(col as i64)),
        (
            "buffer",
            buffer.map_or(ScriptValue::ABSENT, ScriptValue::Pane),
        ),
        ("location", ScriptValue::JsonHandle(place.location)),
    ])
}

/// One entry per element of `locs` (raw `Location`/`LocationLink` handles
/// from a server response), in order:
/// a hashmap `'path p 'line l 'grapheme-col-or-wire c 'buffer b 'location loc`,
/// or `#f` for a location with no place `goto-location!` can jump to: a URI
/// that is not a `file://` one, or a line past the content of the file's open
/// buffer. Entries are not merged, so a caller can pair them back with the
/// values the locations came from. This is the display-side counterpart to
/// `goto-location!`'s wire conversion, decoded through the same shared
/// decoder. Each entry reads its own tagged producing-server encoding (see
/// `LspHost::lsp_location_places`'s doc). The column is an exact grapheme
/// column when the target has an open buffer, and otherwise the location's
/// own wire `character` verbatim; a target file is never read to refine that
/// last case. `path`/`line` are always present, since they come from the
/// location itself. `buffer` is a buffer-only pane handle for the open
/// buffer the target is, `#f` when the file is not open. See
/// `LspHost::lsp_location_places`'s doc for the full column-unit rule and
/// why a location that can't be decoded (or isn't tagged) at all aborts the
/// whole call rather than producing a degraded entry.
pub(crate) fn lsp_locations_to_places(
    run: &mut RunState<'_>,
    locs: Vec<JsonHandle>,
) -> Result<ScriptValue, String> {
    let rows = decode_places(run, locs)?;
    Ok(ScriptValue::List(
        rows.into_iter()
            .map(|row| match row {
                LocationPlace::Found(place) => place_value(place),
                LocationPlace::Skipped => ScriptValue::ABSENT,
            })
            .collect(),
    ))
}

/// A hashmap `'places l 'skipped n`: `l` is the entries of
/// [`lsp_locations_to_places`] without the `#f` ones and with the first kept
/// for each path, line and column, a list of places to show or jump to,
/// since several servers answering one request often name the same place.
/// `n` counts the `#f` entries left out, so a caller reports them without
/// decoding the answer a second time. Two servers counting one unopened
/// non-ASCII position in different encodings still show twice, since the
/// column of an unopened target is the wire one.
pub(crate) fn lsp_locations_to_merged_places(
    run: &mut RunState<'_>,
    locs: Vec<JsonHandle>,
) -> Result<ScriptValue, String> {
    let rows = decode_places(run, locs)?;
    let mut seen = rustc_hash::FxHashSet::default();
    let mut places = Vec::new();
    let mut skipped = 0;
    for row in rows {
        match row {
            LocationPlace::Found(place) => {
                if seen.insert((place.path.clone(), place.line, place.col)) {
                    places.push(place_value(place));
                }
            }
            LocationPlace::Skipped => skipped += 1,
        }
    }
    Ok(ScriptValue::Hash(vec![
        ("places", ScriptValue::List(places)),
        ("skipped", ScriptValue::Int(skipped)),
    ]))
}
