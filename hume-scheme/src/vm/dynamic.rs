//! The run-time state that links frames: the dynamic environment, how a
//! control frame keeps it in stack slots, and the continuation an escape
//! procedure carries. Each link is a frame index into the VM's frames.

use crate::value::Value;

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

impl DynamicEnv {
    /// How many stack slots a saved environment takes.
    pub(super) const SLOTS: usize = 3;

    /// The environment as stack values, each link as [`save_link`] makes it.
    pub(super) fn save(self) -> [Value; Self::SLOTS] {
        [
            save_link(self.winds),
            save_link(self.handlers),
            save_link(self.parameters),
        ]
    }

    /// The environment [`DynamicEnv::save`] made `values` for.
    pub(super) fn restore([winds, handlers, parameters]: [Value; Self::SLOTS]) -> Self {
        Self {
            winds: restore_link(winds),
            handlers: restore_link(handlers),
            parameters: restore_link(parameters),
        }
    }
}

/// A link to a frame as a stack value: its frame index as a fixnum, or `#f`
/// for no frame.
pub(super) fn save_link(link: Option<usize>) -> Value {
    link.map_or(Value::Bool(false), Value::count)
}

/// The link [`save_link`] made `value` for.
pub(super) fn restore_link(value: Value) -> Option<usize> {
    match value {
        Value::Bool(false) => None,
        index => Some(index.as_count()),
    }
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
