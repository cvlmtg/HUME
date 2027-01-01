//! Trigger characters plugins register: the typed characters that fire a
//! [`TriggerListener`], an `on-trigger-char` hook name or a `'buffer` completion
//! source (`set-hook-triggers!`, `set-completion-triggers!` and their
//! attachment forms).
//!
//! A [`TriggerTable`] holds one scope's sets. There are three kinds of scope:
//! every buffer and the buffers of a language ([`ConfigTriggers`]), and one
//! buffer's attachment to one server, whose table goes when the buffer
//! detaches or the attachment's filter changes (`lsp/document.rs`).
//!
//! Every write goes through [`EditorState::set_triggers`]. Every read goes
//! through [`EditorState::triggered_by`]: the union of the every-buffer
//! table, the buffer's language table and its attachments' tables, each
//! listener once.

use std::sync::Arc;

use hume_core::{BufferId, TriggerListener};
use hume_scripting::TriggerScope;
use rustc_hash::FxHashMap;

mod table;

pub(in crate::editor) use table::TriggerTable;

use super::EditorState;
use super::completion::BufferSourceId;

/// The sets the config gives: those of every buffer, one with no language
/// included, and those of a language.
#[derive(Debug, Default)]
pub(in crate::editor) struct ConfigTriggers {
    every_buffer: TriggerTable,
    /// By language name, so a set may precede the language's definition. A
    /// language with no set has no entry.
    by_language: FxHashMap<Box<str>, TriggerTable>,
}

impl ConfigTriggers {
    /// The tables a buffer whose language is `language` reads.
    fn tables(&self, language: Option<&str>) -> impl Iterator<Item = &TriggerTable> {
        std::iter::once(&self.every_buffer)
            .chain(language.and_then(|language| self.by_language.get(language)))
    }
}

/// What a typed character fires in one buffer.
#[derive(Debug, Default)]
pub(in crate::editor) struct Triggered {
    /// Hook names, in name order.
    pub(in crate::editor) hooks: Vec<Arc<str>>,
    /// Registered `'buffer` completion sources, in registration order.
    pub(in crate::editor) completions: Vec<BufferSourceId>,
}

impl EditorState {
    /// Sets `listener`'s trigger characters in `scope`, replacing its
    /// previous set; no characters removes it. A `Completion` listener must
    /// name a registered `Buffer` source: a plugin's own typo or stale
    /// rename, not something to ignore the way a `Hook` listener has to (a
    /// hook's listener need not be a completion source). An attachment scope
    /// sets nothing unless the server handles its feature for the buffer.
    pub(in crate::editor) fn set_triggers(
        &mut self,
        listener: TriggerListener,
        scope: TriggerScope,
        chars: Vec<char>,
    ) -> Result<(), String> {
        if let TriggerListener::Completion(source) = &listener {
            self.config
                .completion_sources
                .require_trigger_source(source)?;
        }
        match scope {
            TriggerScope::EveryBuffer => self.config.triggers.every_buffer.set(listener, chars),
            TriggerScope::Language(language) => {
                let language: Box<str> = language.into();
                let by_language = &mut self.config.triggers.by_language;
                let table = by_language.entry(language.clone()).or_default();
                table.set(listener, chars);
                if table.is_empty() {
                    by_language.remove(&language);
                }
            }
            TriggerScope::Attachment {
                buffer,
                server,
                feature,
            } => {
                if self.lsp_handles(buffer, server, feature) {
                    self.buffer_positions
                        .lsp
                        .set_triggers(buffer, server, listener, chars);
                }
            }
        }
        Ok(())
    }

    /// What `ch` fires in `bid`: the listeners of the every-buffer table, of
    /// its language's table and of its attachments' tables, each once. A
    /// completion listener whose source is not registered fires nothing.
    pub(in crate::editor) fn triggered_by(&self, ch: char, bid: BufferId) -> Triggered {
        let language = self
            .buffers
            .try_get(bid)
            .and_then(|buffer| buffer.language_name(&self.config.languages));
        let mut listeners: Vec<&TriggerListener> = self
            .config
            .triggers
            .tables(language)
            .chain(self.buffer_positions.lsp.trigger_tables(bid))
            .flat_map(|table| table.fires_on(ch))
            .collect();
        listeners.sort_unstable();
        listeners.dedup();

        let mut triggered = Triggered::default();
        for listener in listeners {
            match listener {
                TriggerListener::Hook(name) => triggered.hooks.push(Arc::clone(name)),
                TriggerListener::Completion(name) => triggered
                    .completions
                    .extend(self.config.completion_sources.buffer_id_of(name)),
            }
        }
        triggered.completions.sort_unstable();
        triggered
    }
}
