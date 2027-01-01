//! The two completion session types: [`buffer::BufferSession`] (Insert mode)
//! and [`minibuf::MinibufSession`] (the `:` and `|` lines). Each stores what
//! every participating source answered and ranks it per keystroke against
//! that source's own token. `orchestrate.rs` opens sessions, invokes sources, and
//! reconciles the buffer session with its text; this module knows only what
//! a source said and where.
//!
//! Menu bookkeeping is shared in [`slots::SlotSet`], generic over each
//! target's id and span types. What differs (ranking, accepting as a buffer
//! edit vs. a splice into the minibuffer, further-typing behavior,
//! cross-source dedup) belongs to each session type, so the type itself says
//! which target a caller holds.
//!
//! Every fact about a source's answer (document snapshot, token span, items,
//! `isIncomplete`) is per-[`slots::Invocation`], not session-wide, so
//! contributors need not have seen the same buffer.

mod accept;
mod buffer;
mod minibuf;
mod slots;

use hume_scripting::ScriptCall;

pub(in crate::editor) use buffer::{BufferSession, LiveDoc, Reconciled};
pub(in crate::editor) use minibuf::MinibufSession;
pub(in crate::editor) use slots::{Invocation, ItemKey};

use super::prefix_matches;
use super::registry::SourceRegistry;

/// A completion session as it ends, of either target.
pub(in crate::editor) trait EndingSession {
    /// The `#:cancel` calls for every request ended since the last
    /// `take_cancels`, and for every request the session still owes an
    /// answer to, which ends here.
    fn end_requests(&mut self, sources: &SourceRegistry) -> Vec<ScriptCall>;
}

#[cfg(test)]
mod tests;
