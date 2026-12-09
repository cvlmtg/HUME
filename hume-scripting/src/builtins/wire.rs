//! Arguments that carry a server's wire values: a JSON handle tagged with
//! its server's position encoding, and the positions, ranges and text edits
//! read from one.

use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use super::errors::generic_err;
use crate::procedures::edits::EDITS;

/// A JSON handle argument, a value read off a server response or built by a
/// script.
pub(crate) fn json_handle_arg(
    val: &SteelVal,
    ctx_name: &str,
) -> Result<crate::json::JsonHandle, SteelErr> {
    let Some(handle) = crate::json::downcast_json_handle(val) else {
        steel::stop!(TypeMismatch => "{}: expected a JSON handle from a server response", ctx_name);
    };
    Ok(handle)
}

/// A wire-position argument: a [`JsonHandle`](crate::json::JsonHandle) onto
/// a server response, paired with the encoding that server negotiated. A
/// value a plugin built by hand has no producing server to have negotiated
/// one with, so it raises rather than being decoded under a guessed encoding.
pub(crate) fn tagged_json_arg(
    val: &SteelVal,
    ctx_name: &str,
) -> Result<
    (
        crate::json::JsonHandle,
        hume_rope::position_encoding::PositionEncoding,
    ),
    SteelErr,
> {
    let handle = json_handle_arg(val, ctx_name)?;
    let encoding = handle.position_encoding(ctx_name).map_err(generic_err)?;
    Ok((handle, encoding))
}

/// Decodes one `apply-text-edits!` entry into a
/// [`WireTextEdit`](crate::host::WireTextEdit): a `JsonHandle` onto a wire
/// `TextEdit` (an unconverted element straight from a
/// `textDocument/formatting`-shaped response), never a hand-built shape: a
/// hand-built tuple would have no producing server to read an encoding off,
/// and `JsonHandle::position_encoding` refuses to guess one.
pub(crate) fn wire_text_edit_arg(val: SteelVal) -> Result<crate::host::WireTextEdit, SteelErr> {
    let (handle, encoding) = tagged_json_arg(&val, EDITS)?;
    crate::procedures::edits::wire_text_edit(handle.value(), encoding).map_err(generic_err)
}

#[cfg(test)]
mod tests;
