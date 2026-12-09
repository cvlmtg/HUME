//! The pane values a procedure acts through, and what each needs of one. A
//! host method that acts through a pane takes a [`ShownHandle`] or a
//! [`FocusedHandle`]; outside `cfg(test)` and the `test-util` feature only
//! [`shown_pane`] and [`focused_pane`] make one, so a procedure reaches such
//! a method only by resolving its pane value first. `clippy.toml` bans
//! reading a handle's raw pane anywhere but the host's check that the pane
//! still shows its buffer (and is focused). Both script hosts resolve their
//! pane values here.

use hume_core::{BufferId, PaneHandle};

use crate::host::EditorHost;

/// What a procedure needs from a pane value, in increasing order of demand:
/// its buffer open, a pane hint beside an open buffer, a pane that still
/// shows that buffer, or the focused pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaneNeed {
    Buffer,
    Requester,
    Shown,
    Focused,
}

/// The shared "this bid names no open buffer" error: one wording for every
/// liveness check that raises on a stale `PaneHandle`'s buffer: each pane
/// resolver here, `LspTargetArg::Buffer`'s, and every buffer procedure whose
/// host call already does the liveness lookup (so a second `buffer_exists`
/// check would be redundant) but still needs this message. `arg` names the
/// argument that carried the pane.
pub(crate) fn not_live(arg: &str, bid: BufferId) -> String {
    format!("{arg}: invalid buffer id {bid:?}")
}

/// `handle`, if its buffer is open: what a requester pane resolves to.
/// Every need checks this first, so a closed buffer reads the same whatever
/// the procedure needs.
pub(crate) fn live(
    handle: PaneHandle,
    editor: &mut dyn EditorHost,
    arg: &str,
) -> Result<PaneHandle, String> {
    if editor.buffers().buffer_exists(handle.buffer()) {
        Ok(handle)
    } else {
        Err(not_live(arg, handle.buffer()))
    }
}

/// The buffer of `handle`, for a procedure that acts on the buffer alone.
pub(crate) fn live_buffer(
    handle: PaneHandle,
    editor: &mut dyn EditorHost,
    arg: &str,
) -> Result<BufferId, String> {
    live(handle, editor, arg).map(PaneHandle::buffer)
}

/// A handle type for a pane a host method acts through, and the resolver
/// that makes one.
macro_rules! acting_handle {
    ($($(#[$handle_doc:meta])* $handle:ident via $resolve:ident),+ $(,)?) => {
        $(
            #[doc = concat!(
                "The [`", stringify!($handle), "`] of `handle`: ",
                "`Err` when its buffer is not open. `arg` names the argument in the error."
            )]
            pub(crate) fn $resolve(
                handle: PaneHandle,
                editor: &mut dyn EditorHost,
                arg: &str,
            ) -> Result<$handle, String> {
                live(handle, editor, arg).map($handle)
            }

            $(#[$handle_doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct $handle(PaneHandle);

            impl $handle {
                /// `handle` as a resolve would make it, for a test that
                /// calls a host method directly.
                #[cfg(any(test, feature = "test-util"))]
                pub fn for_test(handle: PaneHandle) -> Self {
                    Self(handle)
                }

                pub fn handle(self) -> PaneHandle {
                    self.0
                }
            }
        )+
    };
}

acting_handle! {
    /// A pane value from a shown-pane argument, whose buffer was open when
    /// it resolved. The host checks that its pane still shows that buffer
    /// before acting through it.
    ShownHandle via shown_pane,
    /// A pane value from a focused-pane argument, whose buffer was open when
    /// it resolved. The host checks that its pane still shows that buffer
    /// and is focused before acting through it.
    FocusedHandle via focused_pane,
}

impl ShownHandle {
    /// The buffer the pane value names. Reading it checks nothing of the
    /// pane, so a procedure may check its arguments against that buffer's
    /// text before the host checks the pane.
    pub(crate) fn buffer(self) -> BufferId {
        self.0.buffer()
    }
}
