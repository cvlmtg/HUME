//! The editor's side of the scripting host: starting it and
//! evaluating config (`init`), applying what each eval queued (`effects`),
//! running a language's scripts (`language_scripts`), and activating lazily
//! declared plugins (`lazy`).

use std::path::PathBuf;

use super::{Editor, host_impl::EditorHostImpl};
use hume_core::Severity;

mod effects;
mod init;
mod language_scripts;
mod lazy;

pub(in crate::editor) use init::{default_config_file, theme_search_paths};

/// Why there is no default config file to read or open: the message of
/// [`ConfigRead::NoConfigDir`] and of `:edit-config`.
pub(in crate::editor) const NO_CONFIG_DIR: &str =
    "no config directory: HOME/XDG_CONFIG_HOME (APPDATA on Windows) unset";

/// A session's `init.scm` as read from disk, or why there is none to
/// evaluate: `Editor::read_config`'s result. The one read is both the check
/// and what gets evaluated, so `typed_reload_config` refuses on it before it
/// resets anything.
pub(in crate::editor) enum ConfigRead {
    /// The file and its text, `None` for a default `<config_dir>/init.scm`
    /// that is not there, which is normal.
    File {
        path: PathBuf,
        source: Option<String>,
    },
    /// `--no-config` (`ConfigSource::Skip`): the user asked for no `init.scm`.
    Skipped,
    /// Default source with no resolvable config directory
    /// (`HOME`/`XDG_CONFIG_HOME`, `APPDATA` on Windows all unset).
    NoConfigDir,
    /// The message for a file that cannot be read as text, or for a
    /// `--config` file that is not there: the user asserted that one exists.
    Unreadable(String),
}

impl Editor {
    /// The scripting host with an [`EditorHostImpl`] over the rest of the editor,
    /// built together because the two borrow disjoint fields of `self`; `None`
    /// when scripting is not initialized.
    pub(in crate::editor) fn scripting_with_host(
        &mut self,
    ) -> Option<(&mut hume_scripting::SchemeHost, EditorHostImpl<'_>)> {
        let scripting = self.scripting.as_mut()?;
        let host = EditorHostImpl::full(
            &mut self.state,
            &mut self.view,
            &mut self.timers,
            self.tui.clone(),
            self.kitty_enabled,
        );
        Some((scripting, host))
    }

    /// Drain any pending `(log! …)` messages from the scripting host and
    /// report each one. No-op if scripting isn't initialized.
    pub(in crate::editor) fn flush_script_messages(&mut self) {
        let msgs = self
            .scripting
            .as_mut()
            .map(hume_scripting::SchemeHost::take_pending_messages)
            .unwrap_or_default();
        self.report_script_messages(msgs);
    }

    /// Report each drained `(log! …)` message at its own severity.
    fn report_script_messages(&mut self, msgs: Vec<(Severity, String)>) {
        for (severity, text) in msgs {
            self.report(severity, text);
        }
    }
}
