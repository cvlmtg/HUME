use hume_editing::text::BufferText;
use hume_rope::cluster::ClusterStart;

// ── Character motions (inner) ─────────────────────────────────────────────────

/// Move one grapheme cluster to the right; the structural `\n` is as far as
/// it goes.
pub(super) fn move_right(text: &BufferText, head: ClusterStart) -> ClusterStart {
    text.clusters().next(head).unwrap_or(head)
}

/// Move one grapheme cluster to the left; the buffer start is as far as it
/// goes.
pub(super) fn move_left(text: &BufferText, head: ClusterStart) -> ClusterStart {
    text.clusters().prev(head.into()).unwrap_or(head)
}

// ── BufferText-level goto motions (inner) ────────────────────────────────────────

/// Jump to the first character of the buffer.
pub(super) fn goto_buffer_start(text: &BufferText, _head: ClusterStart) -> ClusterStart {
    text.clusters().first()
}

/// Jump to the last character of the buffer, its structural `\n`.
pub(super) fn goto_buffer_end(text: &BufferText, _head: ClusterStart) -> ClusterStart {
    text.clusters().last()
}
