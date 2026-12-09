//! Conversions between a server's wire positions and locations and the
//! editor's char offsets and drawer places.

use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::procedures::lsp as procedure;
use hume_core::BufferId;

use crate::builtins::SteelResult;
use crate::builtins::args::{list_items, string_arg};
use crate::builtins::errors::generic_err;
use crate::builtins::wire::json_handle_arg;
use crate::json::JsonHandle;

/// `(lsp-position->char-offset pane position)` → `pane`'s buffer's char offset
/// for the wire `{"line" "character"}` hashmap `position`, decoded in
/// `position`'s own tagged producing-server encoding (`Err` if `position`
/// isn't a value from an LSP server response; see
/// `JsonHandle::position_encoding`), or `#f` if `position` would land on
/// the buffer's trailing phantom line or past it (a stale response racing an
/// edit, or a server's past-end convention). Every point-anchored decoration
/// setter (`set-inlay-hints!`) rejects that offset outright, so refusing here
/// lets a caller filter one bad entry instead of the whole setter call
/// failing on it.
pub(crate) fn lsp_position_to_char_offset(
    ctx: &mut SteelCtx,
    bid: BufferId,
    position: SteelVal,
) -> SteelResult {
    let position = json_handle_arg(&position, "position")?;
    Ok(procedure::lsp_position_to_char_offset(ctx, bid, &position)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(lsp-range->char-range pane range)` → `(hash 'start-char s 'end-char e)` half-open char
/// offsets for the wire `{"start" {"line" "character"} "end" {"line"
/// "character"}}` hashmap `range`, same encoding rule as
/// `lsp-position->char-offset`, decoded in `range`'s own tagged producing-server
/// encoding. A `character` past its line's end clamps, and an end may sit at
/// the document end `(line count, 0)`. `#f` when an end is on a line past it.
pub(crate) fn lsp_range_to_char_range(
    ctx: &mut SteelCtx,
    bid: BufferId,
    range: SteelVal,
) -> SteelResult {
    let range = json_handle_arg(&range, "range")?;
    Ok(procedure::lsp_range_to_char_range(ctx, bid, &range)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(lsp-label-offsets->text label offsets)` → the slice of `label` that a
/// `ParameterInformation.label` `[start, end)` wire offset pair names.
///
/// `offsets` is the raw two-element `[start, end)` array straight off the
/// wire, handed over undecoded the way `goto-location!` takes a raw
/// `Location`: a JSON array handle. See [`procedure::lsp_label_offsets_to_text`]
/// for why the conversion is a procedure and not Scheme.
pub(crate) fn lsp_label_offsets_to_text(label: SteelVal, offsets: SteelVal) -> SteelResult {
    let label = string_arg(label, "label")?;
    let offsets = json_handle_arg(&offsets, "offsets")?;
    let text = procedure::lsp_label_offsets_to_text(&label, &offsets).map_err(generic_err)?;
    Ok(SteelVal::StringV(text.into()))
}

/// Decodes `locs` (a Steel list of raw `Location`/`LocationLink` handles).
fn location_handles(locs: SteelVal) -> Result<Vec<JsonHandle>, steel::rerrs::SteelErr> {
    list_items(locs, "locs")?
        .iter()
        .map(|entry| json_handle_arg(entry, "locs"))
        .collect()
}

/// `(lsp-locations->places locs)` → one entry per element of `locs`
/// (a list of handles onto raw `Location`/`LocationLink` values from a
/// server response), in order:
/// `(hash 'path p 'line l 'grapheme-col-or-wire c 'buffer b 'location loc)`,
/// or `#f` for a location with no place `goto-location!` can jump to. See
/// [`procedure::lsp_locations_to_places`].
pub(crate) fn lsp_locations_to_places(ctx: &mut SteelCtx, locs: SteelVal) -> SteelResult {
    let locs = location_handles(locs)?;
    Ok(procedure::lsp_locations_to_places(ctx, locs)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(lsp-locations->merged-places locs)` → `(hash 'places l 'skipped n)`; see
/// [`procedure::lsp_locations_to_merged_places`].
pub(crate) fn lsp_locations_to_merged_places(ctx: &mut SteelCtx, locs: SteelVal) -> SteelResult {
    let locs = location_handles(locs)?;
    Ok(procedure::lsp_locations_to_merged_places(ctx, locs)
        .map_err(generic_err)?
        .into_steel_return())
}
