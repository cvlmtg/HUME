//! The pane-value argument types of the `builtins!` table. Each names what a
//! builtin needs from a pane value:
//!
//! | Type | Needs ([`PaneNeed`]) | Resolves to |
//! |---|---|---|
//! | [`LiveBuffer`] | the value's buffer open | its [`BufferId`] |
//! | [`RequesterPane`] | the buffer open; the pane half is a hint | the [`PaneHandle`] |
//! | [`ShownPane`] | a pane that still shows the buffer | a [`ShownHandle`] |
//! | [`FocusedPane`] | that pane focused too | a [`FocusedHandle`] |
//!
//! Every [`BuiltinArg::resolve`] checks that the buffer is open. The host
//! checks a [`ShownHandle`] or [`FocusedHandle`] when a host method acts
//! through it, so a body reports the arguments it parses before the pane is
//! checked. [`ArgPane`] checks nothing, for a builtin that answers for a
//! closed buffer.

use hume_core::{BufferId, PaneHandle};
use steel::rerrs::{ErrorKind, SteelErr};
use steel::rvals::{FromSteelVal, SteelVal};

use super::BuiltinArg;
use crate::builtins::errors::generic_err;
use crate::procedures::panes::{
    FocusedHandle, PaneNeed, ShownHandle, focused_pane, live, live_buffer, shown_pane,
};

fn decode(val: &SteelVal) -> Result<PaneHandle, SteelErr> {
    crate::builtins::ids::downcast_pane(val)
        .ok_or_else(|| SteelErr::new(ErrorKind::TypeMismatch, "expected pane".to_string()))
}

macro_rules! pane_arg {
    ($($(#[$doc:meta])* $name:ident($vis:vis PaneHandle)),+ $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy)]
            pub(crate) struct $name($vis PaneHandle);

            impl FromSteelVal for $name {
                fn from_steelval(val: &SteelVal) -> Result<Self, SteelErr> {
                    decode(val).map($name)
                }
            }
        )+
    };
}

pane_arg! {
    /// A pane value whose buffer the builtin acts on alone.
    LiveBuffer(PaneHandle),
    /// A pane value whose buffer the builtin acts on, through its pane
    /// while that pane shows the buffer and through no pane otherwise.
    RequesterPane(PaneHandle),
    /// A pane value the builtin checks nothing of, for one that answers for a
    /// closed buffer the way it answers for a buffer with nothing to report
    /// (`diagnostic-counts`, `buffer-live?`, …).
    ArgPane(pub(crate) PaneHandle),
}

impl BuiltinArg for LiveBuffer {
    const PANE_NEED: Option<PaneNeed> = Some(PaneNeed::Buffer);
    type Out = BufferId;
    fn resolve(self, ctx: &mut crate::SteelCtx, arg: &'static str) -> Result<BufferId, SteelErr> {
        live_buffer(self.0, ctx.editor(), arg).map_err(generic_err)
    }
}

impl BuiltinArg for RequesterPane {
    const PANE_NEED: Option<PaneNeed> = Some(PaneNeed::Requester);
    type Out = PaneHandle;
    fn resolve(self, ctx: &mut crate::SteelCtx, arg: &'static str) -> Result<PaneHandle, SteelErr> {
        live(self.0, ctx.editor(), arg).map_err(generic_err)
    }
}

/// An argument type whose resolve makes the handle a host method acting
/// through the pane takes.
macro_rules! acting_pane_arg {
    ($($(#[$arg_doc:meta])* $arg:ident($need:ident) => $handle:ident via $resolve:ident),+ $(,)?) => {
        pane_arg! { $($(#[$arg_doc])* $arg(PaneHandle)),+ }

        $(
            impl BuiltinArg for $arg {
                const PANE_NEED: Option<PaneNeed> = Some(PaneNeed::$need);
                type Out = $handle;
                fn resolve(
                    self,
                    ctx: &mut crate::SteelCtx,
                    arg: &'static str,
                ) -> Result<$handle, SteelErr> {
                    $resolve(self.0, ctx.editor(), arg).map_err(generic_err)
                }
            }
        )+
    };
}

acting_pane_arg! {
    /// A pane value the builtin acts through, which must still show its
    /// buffer.
    ShownPane(Shown) => ShownHandle via shown_pane,
    /// A pane value the builtin acts through, which must still show its
    /// buffer and be the focused pane.
    FocusedPane(Focused) => FocusedHandle via focused_pane,
}

#[cfg(test)]
mod tests;
