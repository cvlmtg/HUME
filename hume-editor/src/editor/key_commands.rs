//! The editor commands a key can run in a buffer, each with the key
//! sequences that run it: what `key-commands` lists, and how
//! `run-command-as-key!` runs one.

use std::rc::Rc;

use hume_core::BufferId;
use hume_engine::types::EditorMode;
use hume_scripting::host::KeyCommand;
use rustc_hash::FxHashMap;

use super::ConfigState;
use super::keymap::{BoundSequence, KeymapCommand, key_order};
use super::registry::MappableCommand;

impl ConfigState {
    /// [`KeyCommandReads::key_commands`](hume_scripting::host::KeyCommandReads::key_commands)
    /// with the editor in `mode`. Bound rows come first, sorted by their
    /// first sequence, each with its sequences in key order; then the
    /// unbound editor commands, sorted by name.
    pub(in crate::editor) fn key_commands(
        &self,
        buffer: BufferId,
        mode: EditorMode,
    ) -> Vec<KeyCommand> {
        let mut bound: FxHashMap<Rc<str>, KeyCommand> = FxHashMap::default();
        for (cmd, sequence) in self.bound_commands(buffer, mode) {
            bound
                .entry(cmd.name().clone())
                .or_insert_with(|| row(cmd))
                .keys
                .push(hume_scripting::key_sequence_name(
                    sequence.keys.iter().copied(),
                ));
        }
        let mut unbound: Vec<KeyCommand> = self
            .registry
            .mappable_commands()
            .filter(|cmd| !bound.contains_key(cmd.name()) && !cmd.insert_only())
            .map(row)
            .collect();
        let mut rows: Vec<KeyCommand> = bound.into_values().collect();
        for row in &mut rows {
            row.keys.sort_by_cached_key(|keys| key_order(keys));
        }
        // Every bound row holds the sequence that made it.
        rows.sort_by_cached_key(|row| key_order(&row.keys[0]));
        unbound.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        rows.extend(unbound);
        rows
    }

    /// Whether running the command `name` in `buffer` with the editor in
    /// `mode` extends, as pressing its keys there would: as they do when
    /// they agree, and otherwise, or with no key, as a key bound to it with
    /// no extend of its own would. `false` for a name that is no editor
    /// command.
    pub(in crate::editor) fn extends_as_key(
        &self,
        buffer: BufferId,
        mode: EditorMode,
        name: &str,
    ) -> bool {
        let Some(cmd) = self.registry.get_mappable(name) else {
            return false;
        };
        let mut keys = self
            .bound_commands(buffer, mode)
            .filter(|(bound, _)| bound.name() == cmd.name())
            .map(|(_, bound)| bound.extend);
        match keys.next() {
            Some(first) if keys.all(|extends| extends == first) => first,
            _ => KeymapCommand {
                name: cmd.name().clone(),
                force_extend: false,
            }
            .extends(&self.registry, mode, false),
        }
    }

    /// Each key sequence that runs an editor command in `buffer` with the
    /// editor in `mode`, with that command. A binding that names no editor
    /// command is left out.
    fn bound_commands(
        &self,
        buffer: BufferId,
        mode: EditorMode,
    ) -> impl Iterator<Item = (&MappableCommand, BoundSequence)> {
        self.bound_sequences(buffer, mode)
            .into_iter()
            .filter_map(|bound| Some((self.registry.get_mappable(&bound.binding.name)?, bound)))
    }
}

/// `cmd`'s row, with no keys yet.
fn row(cmd: &MappableCommand) -> KeyCommand {
    KeyCommand {
        name: cmd.name().to_string(),
        keys: Vec::new(),
        doc: cmd.summary(),
    }
}
