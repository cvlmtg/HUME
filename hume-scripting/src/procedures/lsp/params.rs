//! The request params built from a pane's document, position or ranges, and
//! the tracked positions a later request can be built from.

use hume_core::{BufferId, HostToken};

use crate::host::{PositionParams, RangeParams, RangesParams, ShownHandle};
use crate::run_state::RunState;
use crate::types::DocSpan;
use crate::{DocUri, ScriptValue};

/// The `{"uri" <doc>}` a params hashmap names its document by, `<doc>` an
/// opaque value filled in when the request is sent.
fn text_document(doc: DocUri) -> ScriptValue {
    ScriptValue::StringKeyed(vec![("uri", ScriptValue::Doc(DocSpan::Uri(doc)))])
}

/// `{"textDocument" {"uri"} "position" <position>}`: a position stays an
/// opaque value until the request is sent.
pub(crate) fn position_params_value(params: PositionParams) -> ScriptValue {
    ScriptValue::StringKeyed(vec![
        ("textDocument", text_document(params.doc)),
        ("position", ScriptValue::Doc(DocSpan::Pos(params.pos))),
    ])
}

fn range_params_value(params: RangeParams) -> ScriptValue {
    ScriptValue::StringKeyed(vec![
        ("textDocument", text_document(params.doc)),
        ("range", ScriptValue::Doc(DocSpan::Range(params.range))),
    ])
}

fn ranges_params_value(params: RangesParams) -> ScriptValue {
    ScriptValue::StringKeyed(vec![
        ("textDocument", text_document(params.doc)),
        (
            "ranges",
            ScriptValue::List(
                params
                    .ranges
                    .into_iter()
                    .map(|range| ScriptValue::Doc(DocSpan::Range(range)))
                    .collect(),
            ),
        ),
    ])
}

/// `{"textDocument" {"uri"}}` for `bid`'s buffer. Reads only the buffer, so a
/// value with no pane works.
pub(crate) fn lsp_document_params(bid: BufferId) -> ScriptValue {
    ScriptValue::StringKeyed(vec![("textDocument", text_document(DocUri::new(bid)))])
}

/// `{"textDocument" {"uri"} "position" p}` for the primary cursor head in
/// `pane`'s pane, `p` an opaque position each server receives in its own
/// encoding.
pub(crate) fn lsp_position_params(
    run: &mut RunState<'_>,
    pane: ShownHandle,
) -> Result<ScriptValue, String> {
    run.host
        .require_text(|h| h.lsp())?
        .lsp_position_params(pane)
        .map(position_params_value)
}

/// A token naming the primary cursor head in `pane`'s pane, carried through
/// every edit.
pub(crate) fn track_position(
    run: &mut RunState<'_>,
    pane: ShownHandle,
) -> Result<HostToken, String> {
    run.host.require_text(|h| h.lsp())?.track_position(pane)
}

/// The [`lsp_position_params`] shape for where the tracked position is now,
/// `#f` for a released or unknown token or a closed or replaced buffer.
pub(crate) fn tracked_position_params(
    run: &mut RunState<'_>,
    token: HostToken,
) -> Result<ScriptValue, String> {
    Ok(run
        .host
        .require_text(|h| h.lsp())?
        .tracked_position_params(token)
        .map_or(ScriptValue::ABSENT, position_params_value))
}

/// Keeps a position an `lsp-request!` holds through `#:tracked` past its
/// callback; the caller releases it with [`untrack_position`]. A released
/// or unknown token is a no-op.
pub(crate) fn keep_tracked_position(
    run: &mut RunState<'_>,
    token: HostToken,
) -> Result<(), String> {
    run.host
        .require_text(|h| h.lsp())?
        .keep_tracked_position(token);
    Ok(())
}

/// Releases the position. A released or unknown token is a no-op.
pub(crate) fn untrack_position(run: &mut RunState<'_>, token: HostToken) -> Result<(), String> {
    run.host.require_text(|h| h.lsp())?.untrack_position(token);
    Ok(())
}

/// The [`lsp_position_params`] shape with a `"range"` from the primary
/// selection alone, an opaque range value.
pub(crate) fn lsp_primary_range_params(
    run: &mut RunState<'_>,
    pane: ShownHandle,
) -> Result<ScriptValue, String> {
    run.host
        .require_text(|h| h.lsp())?
        .lsp_primary_range_params(pane)
        .map(range_params_value)
}

/// `{"textDocument" {"uri"} "ranges" [...]}`, one opaque range per linewise
/// selection in `pane`'s pane (touching selections coalesced into one range
/// apiece). Carries no all/none/mixed verdict: `:format-source` gets that
/// from `selections-linewise?`/`selections-charwise?`, since every
/// `lsp-*-params` result is a wire-ready params hashmap forwarded to
/// `lsp-request!` unchanged or with a protocol key inserted, and a
/// non-protocol key here would break that (see
/// `CursorHost::selections_linewise`'s doc comment).
pub(crate) fn lsp_linewise_ranges_params(
    run: &mut RunState<'_>,
    pane: ShownHandle,
) -> Result<ScriptValue, String> {
    run.host
        .require_text(|h| h.lsp())?
        .lsp_linewise_ranges_params(pane)
        .map(ranges_params_value)
}
