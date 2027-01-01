//! Lazy plugin loading data model.
//!
//! [`LazyRegistry`] is held on [`super::SchemeHost`] and borrowed into
//! the state of every run.  It tracks each plugin's lifecycle
//! state, the event activation map consulted by event firing, and each
//! entry's declared languages, consulted by language-set to activate lazy
//! plugins on demand and kept as the entry's language scope.  Command activation
//! routing is *not* tracked here: the editor's `CommandRegistry` is the sole
//! owner of `Lazy` command stubs (see `CommandHost::register_lazy_commands`),
//! reached through the host rather than a parallel map.

use rustc_hash::FxHashMap;
use std::path::PathBuf;

use super::attribution::{EntryId, Owner, PluginId};
use super::host::CommandKind;
use super::visibility::{BufferVisibility, EVERY_LANGUAGE};

/// The activations column of a row with nothing waiting to trigger it.
const NO_ACTIVATIONS: &str = "\u{2014}";

/// Lifecycle state of a declared plugin.
#[derive(Debug)]
pub(crate) enum PluginState {
    /// Declared and located on disk, waiting for activation.
    Declared { path: PathBuf },
    /// Body is currently being evaluated.  Prevents re-entrant activation
    /// (activation cycle A→B→A sees `Loading` and skips without looping).
    Loading,
    /// Body evaluated and commands registered successfully.
    Loaded,
    /// Body failed to evaluate; no retry until `:reload-config`.
    Failed,
}

impl PluginState {
    pub(crate) fn status(&self) -> PluginStatus {
        match self {
            Self::Declared { .. } => PluginStatus::Declared,
            Self::Loading => PluginStatus::Loading,
            Self::Loaded => PluginStatus::Loaded,
            Self::Failed => PluginStatus::Failed,
        }
    }
}

/// A plugin's lifecycle state without its `Declared` path: the public view
/// the editor reads to tell a declared lazy plugin from a loaded one,
/// without reaching into `SchemeHost` fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginStatus {
    /// Declared but not yet loaded.
    Declared,
    /// Currently being loaded (re-entrancy guard).
    Loading,
    /// Loaded successfully.
    Loaded,
    /// Load failed (will not retry until `:reload-config`).
    Failed,
}

impl PluginStatus {
    /// The status as `:plugin-status` shows it.
    fn label(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Loading => "loading",
            Self::Loaded => "loaded",
            Self::Failed => "failed",
        }
    }
}

/// Persistent plugin state, activation map and declared languages.
///
/// Borrowed into a run's state for the duration of each eval so that
/// `declare-plugin!` can write directly.
///
/// Keys are **not** stored here; they use the ordinary keymap as trie leaves
/// that point to command names.  The command name resolves through the
/// editor's `CommandRegistry` (a `Lazy` stub), so dispatch finds the owning
/// plugin without any key-specific machinery or a parallel map here.
#[derive(Debug, Default)]
pub(crate) struct LazyRegistry {
    /// Per-entry lifecycle state. An entry appears once it is declared with its
    /// file on disk, or as `Failed` when its activation fails or its plugin's
    /// manifest fails after declaring it; an entry whose file is absent has no
    /// row (see `PluginRecords` for the plugin as a whole).
    pub(crate) plugins: FxHashMap<EntryId, PluginState>,
    /// 1:many map: event name → the entries declared with it in
    /// `#:events`, for the whole session. Only a `Declared` one activates.
    pub(crate) activation_events: FxHashMap<String, Vec<EntryId>>,
    /// The buffers each entry's `#:languages` names, in declaration order,
    /// for the whole session: what activates the entry while it is
    /// `Declared`, and its language scope once its code runs. An entry
    /// declared with none has no row.
    pub(crate) languages: Vec<(EntryId, BufferVisibility)>,
    /// 1:many map: language → the entries declared with it in
    /// `#:text-formatters`, for the whole session. Only a `Declared` one
    /// activates.
    pub(crate) formatter_languages: FxHashMap<String, Vec<EntryId>>,
}

impl LazyRegistry {
    /// Record a plugin from a `declare-plugin!` call (always lazy).
    ///
    /// Command activation entries are registered separately, directly in the
    /// editor's `CommandRegistry` via `CommandHost::register_lazy_commands`
    /// (see `declare_plugin` in `procedures/plugins.rs`); this method only
    /// records plugin lifecycle state, the event and text-formatter
    /// activation maps and the entry's declared languages.
    ///
    /// - Each `id` (case-insensitive) is declared once: `declare_plugin`
    ///   raises for a second declaration before it gets here.
    /// - All plugins are inserted as `Declared`; they activate when an entry is exercised.
    pub(crate) fn declare(
        &mut self,
        id: EntryId,
        path: PathBuf,
        events: Vec<String>,
        languages: Option<BufferVisibility>,
        formatters: Vec<String>,
    ) {
        let previous = self
            .plugins
            .insert(id.clone(), PluginState::Declared { path });
        assert!(previous.is_none(), "entry '{id}' declared twice");

        for (map, keys) in [
            (&mut self.activation_events, events),
            (&mut self.formatter_languages, formatters),
        ] {
            for key in keys {
                map.entry(key).or_default().push(id.clone());
            }
        }
        self.languages.extend(languages.map(|scope| (id, scope)));
    }

    /// Whether any entry of `plugin` has been declared.
    pub(crate) fn declares_plugin(&self, plugin: &PluginId) -> bool {
        self.plugins.keys().any(|entry| entry.plugin == *plugin)
    }

    /// Every declared entry of `plugin`.
    pub(crate) fn entries_of(&self, plugin: &PluginId) -> Vec<EntryId> {
        self.plugins
            .keys()
            .filter(|entry| entry.plugin == *plugin)
            .cloned()
            .collect()
    }

    /// `Declared` entries to activate when the event named `name` fires.
    pub(crate) fn event_plugins(&self, name: &str) -> Vec<EntryId> {
        self.declared_under(&self.activation_events, name)
    }

    /// `Declared` entries to activate when a text of `language` needs its
    /// formatter.
    pub(crate) fn formatter_plugins(&self, language: &str) -> Vec<EntryId> {
        self.declared_under(&self.formatter_languages, language)
    }

    /// The `Declared` entries `map` lists under `key`.
    fn declared_under(&self, map: &FxHashMap<String, Vec<EntryId>>, key: &str) -> Vec<EntryId> {
        map.get(key)
            .into_iter()
            .flatten()
            .filter(|id| self.is_declared(id))
            .cloned()
            .collect()
    }

    /// Whether `id` is waiting to activate: once it loads or fails, its
    /// events, languages and formatters activate it no more.
    fn is_declared(&self, id: &EntryId) -> bool {
        matches!(self.plugins.get(id), Some(PluginState::Declared { .. }))
    }

    /// `Declared` entries to activate when `language` is set on a buffer:
    /// those listing `language`, then those listing every language (a
    /// manifest that can't enumerate the ones it might support), in
    /// declaration order.
    pub(crate) fn language_plugins(&self, language: &str) -> Vec<EntryId> {
        let mut seeing: Vec<_> = self
            .languages
            .iter()
            .filter(|(id, scope)| self.is_declared(id) && scope.sees(Some(language)))
            .collect();
        seeing.sort_by_key(|(_, scope)| scope.languages().is_none());
        seeing.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// The buffers the `#:languages` of `id` names, or `None` for an entry
    /// declared with none.
    pub(crate) fn declared_scope(&self, id: &EntryId) -> Option<&BufferVisibility> {
        self.languages
            .iter()
            .find(|(entry, _)| entry == id)
            .map(|(_, scope)| scope)
    }

    /// The buffers code `owner` wrote acts on: a plugin entry's declared
    /// languages, or every buffer for an entry declared with none or with
    /// `"*"`, and for `init.scm` and HUME's own code.
    pub(crate) fn visibility_of(&self, owner: &Owner) -> BufferVisibility {
        let Owner::Plugin(entry) = owner else {
            return BufferVisibility::default();
        };
        self.declared_scope(entry).cloned().unwrap_or_default()
    }

    /// Build a human-readable status table for `:plugin-status`.
    ///
    /// One row per plugin entry, sorted by id for stable output: a secondary
    /// entry reads `plugin (file)` and sorts right after its plugin's main
    /// entry.  For entries still in the `Declared` state (not yet loaded), the
    /// pending activation entries are the triggers the entry is still
    /// waiting on.  A `Loaded` row shows the languages it acts on, if it was
    /// declared with any; a `Failed` row shows nothing.
    ///
    /// `lazy_cmds` is the editor's current `Lazy`-stub list (`name`, owning
    /// entry, kind), the sole source of pending name activations; this
    /// registry does not track them itself.
    ///
    /// Returns `""` if there is nothing to list; the caller reports "No plugins
    /// declared" rather than opening an empty scratch view.
    pub(crate) fn format_status<'a>(
        &self,
        plugin_rows: impl IntoIterator<Item = (&'a PluginId, &'static str)>,
        lazy_cmds: &[(String, EntryId, CommandKind)],
    ) -> String {
        use std::fmt::Write;

        let mut rows: Vec<(String, &'static str, String)> = self
            .plugins
            .iter()
            .map(|(id, state)| {
                let id_s = id.to_string();
                let state_label = state.status().label();
                let activations = match state {
                    PluginState::Declared { .. } => self.pending_activations(id, lazy_cmds),
                    PluginState::Loaded => self.languages_column(id).unwrap_or_default(),
                    PluginState::Loading | PluginState::Failed => String::new(),
                };
                (id_s, state_label, activations)
            })
            .collect();

        // `plugin_rows` are plugins that may have no entry row (not installed,
        // or a manifest that raised before declaring anything); one that does
        // have entries is already listed above.
        rows.extend(
            plugin_rows
                .into_iter()
                .filter(|(plugin, _)| !self.declares_plugin(plugin))
                .map(|(plugin, state)| (plugin.to_string(), state, NO_ACTIVATIONS.to_string())),
        );
        if rows.is_empty() {
            return String::new();
        }

        rows.sort_by(|a, b| a.0.cmp(&b.0));

        // Padded by display width, not `str::len`/Rust's own `{:<w$}` (both
        // count chars/bytes, not terminal cells). This table becomes buffer
        // content in a read-only view, rendered through the normal
        // grapheme-width-aware pipeline, so its own padding must agree with
        // that pipeline's unit.
        let id_width = rows
            .iter()
            .map(|(id, _, _)| hume_rope::width::chrome_width(id))
            .max()
            .expect("rows non-empty")
            .max(6);

        let mut out = format!(
            "{}  {:<8}  {}\n",
            pad_to_display_width("plugin", id_width),
            "state",
            "activations",
        );
        for (id, state, activations) in &rows {
            writeln!(
                out,
                "{}  {:<8}  {}",
                pad_to_display_width(id, id_width),
                state,
                activations,
            )
            .expect("writing to a String cannot fail");
        }
        out
    }

    /// Collect the pending activation entries for `id` from the event map,
    /// its declared languages, the text-formatter map and the
    /// caller-supplied `Lazy`-stub list.
    /// Called for a `Declared` entry only: once an entry loads or fails,
    /// nothing is pending.
    fn pending_activations(
        &self,
        id: &EntryId,
        lazy_cmds: &[(String, EntryId, CommandKind)],
    ) -> String {
        let mut parts = Vec::new();

        // Split by kind: `cmd:` names are reachable once bound to a key,
        // `:cmd:` names only from `:`, `fn:` names only from `call!`; a flat
        // list couldn't tell the user which a still-`Declared` plugin's
        // pending name would turn out to be.
        for (kind, prefix) in [
            (CommandKind::Mappable, "cmd:"),
            (CommandKind::Typed, ":cmd:"),
            (CommandKind::Function, "fn:"),
        ] {
            let mut names: Vec<&str> = lazy_cmds
                .iter()
                .filter(|(_, p, stub)| p == id && *stub == kind)
                .map(|(c, ..)| c.as_str())
                .collect();
            names.sort_unstable();
            if !names.is_empty() {
                parts.push(format!("{prefix}{}", names.join(",")));
            }
        }

        parts.extend(listed_column(&self.activation_events, id, "event:"));
        parts.extend(self.languages_column(id));
        parts.extend(listed_column(&self.formatter_languages, id, "formatter:"));

        if parts.is_empty() {
            // The main entry of a plugin without a manifest: `load-plugin!`
            // declares it with nothing to wait on and activates it at once.
            NO_ACTIVATIONS.to_string()
        } else {
            parts.join("  ")
        }
    }

    /// `id`'s declared languages as `lang:a,b`, sorted, `lang:*` for every
    /// language, or `None` for an entry declared with none.
    fn languages_column(&self, id: &EntryId) -> Option<String> {
        let mut langs: Vec<&str> = match self.declared_scope(id)?.languages() {
            Some(langs) => langs.iter().map(String::as_str).collect(),
            None => vec![EVERY_LANGUAGE],
        };
        langs.sort_unstable();
        Some(format!("lang:{}", langs.join(",")))
    }
}

/// `prefix` and the keys `map` lists `id` under, sorted and comma-joined, or
/// `None` when it lists `id` under none.
fn listed_column(
    map: &FxHashMap<String, Vec<EntryId>>,
    id: &EntryId,
    prefix: &str,
) -> Option<String> {
    let mut keys: Vec<&str> = map
        .iter()
        .filter(|(_, entries)| entries.contains(id))
        .map(|(key, _)| key.as_str())
        .collect();
    keys.sort_unstable();
    (!keys.is_empty()).then(|| format!("{prefix}{}", keys.join(",")))
}

/// Right-pad `s` with spaces to `width` display columns: [`format_status`]'s
/// own padding, since Rust's `{:<w$}` measures by char count, not
/// `hume_rope::width`, the unit the buffer view this table becomes will
/// actually render it in.
///
/// [`format_status`]: LazyRegistry::format_status
fn pad_to_display_width(s: &str, width: usize) -> String {
    let w = hume_rope::width::chrome_width(s);
    format!("{s}{}", " ".repeat(width.saturating_sub(w)))
}

#[cfg(test)]
mod tests;
