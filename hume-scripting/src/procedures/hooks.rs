//! The hook procedures.

use hume_core::HostToken;

use crate::host::EventShape;
use crate::run_state::RunState;
use crate::{Callback, Rooted};

/// What the event `name` hands its handlers; `Err` unless the host knows the
/// event. This crate has no event list of its own: the editor is the sole
/// authority on which events exist and what each passes.
pub(crate) fn known_event(run: &mut RunState<'_>, name: &str) -> Result<EventShape, String> {
    let events = run.host.read().events();
    events.event_shape(name).ok_or_else(|| {
        format!(
            "unknown event '{name}'; known events: {}",
            events.known_event_names().join(", ")
        )
    })
}

/// Registers `proc` as a handler of the event `name`, whose `shape` the
/// caller checked it against. The handler runs as the code that registered
/// it, reaches only the buffers that code acts on, and leaves with the plugin
/// body running then if that body fails. `keys`, when given, are the
/// payload keys a notification must match for it to fire. `takes_done` is
/// whether a held event's handler takes `done`.
pub(crate) fn register_entry(
    run: &mut RunState<'_>,
    name: &str,
    proc: Rooted,
    keys: Option<Box<[String]>>,
    takes_done: bool,
) -> Result<(), String> {
    run.check_write()?;
    let handler = Callback::capture(run, proc);
    let activation = run.activation();
    let visibility = run
        .registries
        .lazy_registry
        .visibility_of(&handler.provenance().owner);
    run.registries
        .hooks
        .register(name, handler, activation, visibility, keys, takes_done);
    Ok(())
}

/// Releases the hold a held handler's `done` stands for.
pub(crate) fn finish_hold(run: &mut RunState<'_>, hold: HostToken) -> Result<(), String> {
    run.host.write()?.events().finish_hold(hold);
    Ok(())
}
