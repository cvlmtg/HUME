//! The diffs of a buffer's text both script hosts share.

use hume_core::BufferId;
use hume_editing::hunk::text_hunks;
use hume_editing::text::BufferContent;

use crate::ScriptValue;
use crate::builtins::ids::BufferGeneration;
use crate::host::EditorHost;
use crate::procedures::buffers::live_text;
use crate::procedures::text::hunks_value;
use crate::run_state::RunState;

/// The hunks that turn `ref_text` into `bid`'s live text, as every
/// whole-text diff returns them.
pub(crate) fn diff_buffer_lines(
    editor: &mut dyn EditorHost,
    bid: BufferId,
    ref_text: &str,
) -> Result<ScriptValue, String> {
    let live = live_text(editor, bid)?;
    Ok(hunks_value(text_hunks(
        &BufferContent::from(ref_text),
        &live.content(),
    )))
}

/// The hunks that turn revision `revision` of `bid`'s undo history into its
/// live text. `Err` when the buffer has no such revision.
pub(crate) fn buffer_revision_diff(
    run: &mut RunState<'_>,
    bid: BufferId,
    revision: usize,
) -> Result<ScriptValue, String> {
    let hunks = run
        .host
        .require_text(|h| h.diff())?
        .revision_diff(bid, revision)?;
    Ok(hunks_value(hunks))
}

/// The hunks that turn the text of `generation` into `bid`'s live text, `#f`
/// when the buffer cannot say. `Err` for a generation of another buffer.
pub(crate) fn buffer_changes_since(
    run: &mut RunState<'_>,
    bid: BufferId,
    generation: BufferGeneration,
) -> Result<ScriptValue, String> {
    let generation = generation.for_buffer(bid, "generation")?;
    let hunks = run
        .host
        .require_text(|h| h.diff())?
        .changes_since(bid, generation)?;
    Ok(hunks.map_or(ScriptValue::ABSENT, ScriptValue::Hunks))
}
