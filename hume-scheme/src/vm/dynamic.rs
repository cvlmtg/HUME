//! The run-time state that links frames: the dynamic environment and the
//! continuation an escape procedure carries. Each link is a frame index
//! into the VM's frames.

/// The dynamic environment: the `dynamic-wind`s whose thunk is running, the
/// exception handlers and the parameter bindings, each as a link to the
/// innermost control frame that extends that list. Such a frame keeps the
/// environment of its own call, whose link is the next one, so each list is
/// persistent and copying the environment copies the links.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct DynamicEnv {
    /// The frame index of the innermost wind frame running its thunk,
    /// `None` when there is none.
    pub(super) winds: Option<usize>,
    /// The frame index of the innermost frame that installed a handler,
    /// `None` when no handler is installed.
    pub(super) handlers: Option<usize>,
    /// The frame index of the innermost frame that bound parameters, `None`
    /// when none is bound.
    pub(super) parameters: Option<usize>,
}

/// Where an escape procedure returns to: the continuation of the
/// `call-with-current-continuation` that made it. The heap keeps it in the
/// escape procedure, and only the VM reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Continuation {
    /// The frame index of the call's continuation frame.
    pub(super) frame: usize,
    /// The number of that frame among every continuation frame that made an
    /// escape procedure, which tells it from a later frame at its index.
    pub(super) id: u64,
    /// The dynamic environment of the call.
    pub(super) environment: DynamicEnv,
}
