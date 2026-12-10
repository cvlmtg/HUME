//! Event-name introspection, and the holds a raiser keeps on its handlers.

use hume_core::HostToken;

/// What an event hands its handlers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventShape {
    /// The number of args each handler is called with.
    pub args: usize,
    /// Whether the raiser waits for its handlers. A handler of such an
    /// event takes `args` and counts as finished when it returns, or takes
    /// one more, `done`, and holds the raiser until it calls `(done)`.
    pub held: bool,
    pub subject: EventSubject,
}

/// What an event is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventSubject {
    /// One buffer: a plugin declared with `#:languages` hears of it only
    /// for buffers of those languages (`crate::visibility`).
    Buffer,
    /// The editor as a whole: every handler hears of it.
    Editor,
}

/// Which events the host raises and what each hands its handlers.
pub trait EventReads {
    /// Every script-visible event name this host can raise.
    fn known_event_names(&self) -> &'static [&'static str];

    /// What event `name` hands its handlers; `None` for a name this host
    /// does not raise.
    fn event_shape(&self, name: &str) -> Option<EventShape>;
}

/// The release of the holds a held event's handlers took.
pub trait EventWrites {
    /// Releases `hold`, one a handler of a held event took: its `done` was
    /// called, or the handler raised. A hold already released, or one that
    /// names nothing, is ignored.
    fn finish_hold(&mut self, hold: HostToken);
}

/// Event-name introspection, accessed through [`EditorHost::events`](super::EditorHost::events).
///
/// The name-based boundary this crate is built on: `hume-scripting` has no
/// compiled-in knowledge of which event names exist (that's the editor's
/// `EditorEvent`), so `register-hook!` and `declare-plugin!`'s `#:events`
/// validate against this instead of a static match.
pub trait EventHost: EventReads + EventWrites {}

impl<T: EventReads + EventWrites + ?Sized> EventHost for T {}
