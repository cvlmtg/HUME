//! The command procedures both script hosts share.

use crate::host::EditorHost;

/// Whether `(call! name …)` can reach `name`: it is in the command table
/// (native, defined by a script, or a lazy plugin's stub). Read-only: a lazy
/// stub is reported, not activated.
pub(crate) fn command_callable(host: &mut dyn EditorHost, name: &str) -> bool {
    host.commands().command_is_native(name).is_ok()
}
