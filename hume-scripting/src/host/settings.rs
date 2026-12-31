//! Global settings and the script eval budget.

use hume_core::{BufferId, BufferOptionWrite, OptionInput, OptionValue};

use crate::run_state::OutsidePermit;

/// The global settings and the script eval budget.
pub trait SettingsReads {
    /// `(get-option key)`: `key`'s global value, ignoring any buffer
    /// override even if one exists. Callable from `init.scm` too, as
    /// `set_global_option` is.
    fn get_global_option(&self, key: &str) -> Result<OptionValue, String>;

    /// Script eval budget in milliseconds for command / hook execution.
    fn script_command_budget_ms(&self) -> u64;
}

/// The changes to the global settings and the scope styles.
pub trait SettingsWrites {
    /// `(set-option! key value)`: only `Global` scope from scripts.
    /// Callable from `init.scm`, plugin load, plugin activation, or a plain
    /// command/hook body. The write goes through the editor's validating
    /// chokepoint regardless of caller.
    /// It ranks as `origin`: a value a higher origin set stays, and the
    /// write is reported at Trace instead.
    /// A global setting decides what later runs do outside the editor, such
    /// as the shell the user's next `|` starts: `permit` is the proof that
    /// the run may reach there itself.
    fn set_global_option(
        &mut self,
        permit: &OutsidePermit,
        key: &str,
        value: OptionInput,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String>;

    /// `(set-scope-styles! styles)`: sets each entry's scope style as
    /// `origin`, the user's above every theme's own entry and any other
    /// origin's beneath it. Callable at any time, so a hook can add styles.
    /// `Err` for a malformed color, modifier or underline name, before
    /// any entry is stored.
    fn set_scope_styles(
        &mut self,
        styles: Vec<hume_core::ScopeStyleInput>,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String>;
}

/// A buffer's option values. Live: a config's top level has no buffer.
pub trait BufferOptionReads {
    /// `(get-buffer-option buffer key)`: the effective value of `key` for
    /// `buffer`: its buffer override if one is set, else the global
    /// default, or the value the buffer stores itself for `line-ending`.
    /// `Err` for a stale buffer, same guard as `set_buffer_option`: a closed
    /// buffer has no override to read, and falling back to the global value
    /// would hide a caller acting on a buffer that went away. The idiomatic
    /// caller is a hook handler that received the buffer as an explicit
    /// argument (e.g. `on-language-set`, whose buffer may differ from the
    /// focused one).
    fn get_buffer_option(&self, key: &str, bid: BufferId) -> Result<OptionValue, String>;
}

/// The changes to a buffer's options.
pub trait BufferOptionWrites {
    /// `(set-buffer-option! buffer key value)`: writes `key` on `buffer`:
    /// its per-buffer override, or for `line-ending` the line ending
    /// a save writes. A `language` value is returned as the change it names,
    /// for the builtin to queue. `Err` for a stale buffer, a bad value, or a
    /// read-only buffer's line ending. The builtin resolves its `buffer` to
    /// the `bid` of a live buffer.
    /// It ranks as `behalf` against the buffer's own value: a write made
    /// by hand outranks one any code made on its own.
    fn set_buffer_option(
        &mut self,
        key: &str,
        value: OptionInput,
        bid: BufferId,
        behalf: hume_core::Behalf,
    ) -> Result<BufferOptionWrite, String>;
}

/// Global settings and the script eval budget,
/// accessed through [`EditorHost::settings`](super::EditorHost::settings).
///
/// A key is the name a script passed. The host knows which options there
/// are, which scopes each takes and what value each takes, and refuses a
/// key or a value with an error naming the builtin to use instead.
pub trait SettingsHost:
    SettingsReads + SettingsWrites + BufferOptionReads + BufferOptionWrites
{
}

impl<T: SettingsReads + SettingsWrites + BufferOptionReads + BufferOptionWrites + ?Sized>
    SettingsHost for T
{
}
