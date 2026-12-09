//! The request params a builtin builds from a pane's document, position or
//! ranges, and the tracked positions a later request can be built from.

use steel::rvals::SteelVal;

use crate::SteelCtx;
use crate::host::ShownHandle;
use crate::procedures::lsp as procedure;
use hume_core::BufferId;

use crate::builtins::SteelResult;
use crate::builtins::args::token_arg;
use crate::builtins::errors::generic_err;

/// `(lsp-document-params pane)` → `{"textDocument" {"uri"}}` for the buffer
/// `pane` names. Reads only the buffer, so a value with no pane works.
pub(crate) fn lsp_document_params(_ctx: &mut SteelCtx, bid: BufferId) -> SteelResult {
    Ok(procedure::lsp_document_params(bid).into_steel_return())
}

/// `(lsp-position-params pane)` → `{"textDocument" {"uri"} "position" p}`
/// for the primary cursor head in `pane`'s pane, `p` an opaque position
/// each server receives in its own encoding.
pub(crate) fn lsp_position_params(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(procedure::lsp_position_params(ctx, pane)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(track-position! pane)` → a token naming the primary cursor head in
/// `pane`'s pane, carried through every edit.
pub(crate) fn track_position(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    let token = procedure::track_position(ctx, pane).map_err(generic_err)?;
    Ok(crate::host::token_value(token))
}

/// `(tracked-position-params token)` → the `lsp-position-params` shape for
/// where the tracked position is now, or `#f` for a released or unknown
/// token or a closed or replaced buffer. A `#f` token is that same stale
/// case; only a non-integer raises.
pub(crate) fn tracked_position_params(ctx: &mut SteelCtx, token: SteelVal) -> SteelResult {
    let token = token_arg(token, "token")?;
    Ok(procedure::tracked_position_params(ctx, token)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(keep-tracked-position! token)`: keeps a position an `lsp-request!`
/// holds through `#:tracked` past its callback; the caller releases it with
/// `untrack-position!`. A `#f`, released or unknown token is a no-op.
pub(crate) fn keep_tracked_position(ctx: &mut SteelCtx, token: SteelVal) -> SteelResult {
    let token = token_arg(token, "token")?;
    procedure::keep_tracked_position(ctx, token).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(untrack-position! token)`: releases the position. A `#f`, released or
/// unknown token is a no-op.
pub(crate) fn untrack_position(ctx: &mut SteelCtx, token: SteelVal) -> SteelResult {
    let token = token_arg(token, "token")?;
    procedure::untrack_position(ctx, token).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(lsp-primary-range-params pane)` → same shape but a `"range"` from the
/// primary selection alone, an opaque range value.
pub(crate) fn lsp_primary_range_params(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(procedure::lsp_primary_range_params(ctx, pane)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(lsp-linewise-ranges-params pane)` → `{"textDocument" {"uri"} "ranges"
/// [...]}`, one opaque range per linewise selection in `pane`'s own pane; see
/// [`procedure::lsp_linewise_ranges_params`].
pub(crate) fn lsp_linewise_ranges_params(ctx: &mut SteelCtx, pane: ShownHandle) -> SteelResult {
    Ok(procedure::lsp_linewise_ranges_params(ctx, pane)
        .map_err(generic_err)?
        .into_steel_return())
}
