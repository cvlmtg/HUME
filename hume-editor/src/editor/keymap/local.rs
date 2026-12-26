//! Named keymaps attached to buffers, looked up before the global keymap.

use std::rc::Rc;

use hume_core::{BindMode, BufferId, ConfigOrigin};
use hume_engine::types::EditorMode;
use rustc_hash::{FxHashMap, FxHashSet};
use termina::event::KeyEvent;

use hume_scripting::CanonicalKey;

use super::{Keymap, KeymapCommand, WalkResult, bind_mode, follow_up_mode};

/// Every named keymap, and which buffers each is attached to.
#[derive(Default)]
pub(in crate::editor) struct LocalKeymaps {
    maps: FxHashMap<Box<str>, Keymap>,
    /// Per buffer, the attached names, oldest first. Every name is a key of
    /// `maps`, and no buffer maps to an empty list.
    attached: FxHashMap<BufferId, Vec<Box<str>>>,
}

/// An attach or detach named a keymap nothing has bound or unbound a key in.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::editor) struct UnknownKeymap;

/// A key sequence that runs a command in a buffer, and its binding.
pub(in crate::editor) struct BoundSequence {
    pub(in crate::editor) keys: Vec<KeyEvent>,
    pub(in crate::editor) binding: KeymapCommand,
}

#[cfg(test)]
thread_local! {
    /// Every sequence [`LocalKeymaps::resolve`] resolved on this thread, with
    /// the mode it was looked up in, for the tests that count them.
    pub(in crate::editor) static RESOLVED: std::cell::RefCell<Vec<(BindMode, Vec<CanonicalKey>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

impl LocalKeymaps {
    /// Bind `keys` in the keymap `name` from `by`, creating the keymap if
    /// needed. Returns whether a higher origin hides the binding there
    /// ([`Keymap::bind`]).
    pub(in crate::editor) fn bind(
        &mut self,
        name: String,
        mode: BindMode,
        keys: &[KeyEvent],
        command: Rc<str>,
        by: ConfigOrigin,
    ) -> bool {
        self.keymap_mut(name).bind(mode, keys, command, by)
    }

    /// Unbind `keys` in the keymap `name` from `by`, creating the keymap if
    /// needed. Where the keymap is attached, the unbinding also hides the
    /// bindings of the keymaps looked up after it, the global one included.
    /// Returns whether a higher origin decides the sequence there anyway.
    pub(in crate::editor) fn unbind(
        &mut self,
        name: String,
        mode: BindMode,
        keys: &[KeyEvent],
        by: ConfigOrigin,
    ) -> bool {
        self.keymap_mut(name).unbind(mode, keys, by)
    }

    /// The keymap `name`, created with nothing bound if needed.
    fn keymap_mut(&mut self, name: String) -> &mut Keymap {
        self.maps
            .entry(name.into_boxed_str())
            .or_insert_with(Keymap::empty)
    }

    /// Attach the keymap `name` to `buffer` as its newest keymap. Attaching
    /// one that is already attached keeps its place.
    pub(in crate::editor) fn attach(
        &mut self,
        buffer: BufferId,
        name: &str,
    ) -> Result<(), UnknownKeymap> {
        let (name, _) = self.maps.get_key_value(name).ok_or(UnknownKeymap)?;
        let names = self.attached.entry(buffer).or_default();
        if !names.contains(name) {
            names.push(name.clone());
        }
        Ok(())
    }

    /// Detach the keymap `name` from `buffer`, if it is attached.
    pub(in crate::editor) fn detach(
        &mut self,
        buffer: BufferId,
        name: &str,
    ) -> Result<(), UnknownKeymap> {
        if !self.maps.contains_key(name) {
            return Err(UnknownKeymap);
        }
        if let Some(names) = self.attached.get_mut(&buffer) {
            names.retain(|n| n.as_ref() != name);
            if names.is_empty() {
                self.attached.remove(&buffer);
            }
        }
        Ok(())
    }

    pub(in crate::editor) fn forget_buffer(&mut self, buffer: BufferId) {
        self.attached.remove(&buffer);
    }

    /// The names attached to `buffer`, oldest first.
    #[cfg(test)]
    pub(in crate::editor) fn attached(&self, buffer: BufferId) -> Vec<&str> {
        self.attached
            .get(&buffer)
            .into_iter()
            .flatten()
            .map(AsRef::as_ref)
            .collect()
    }

    /// Resolve `keys` in `buffer`: its attached keymaps, newest first, then
    /// `global`. The first keymap that knows the keys, as a binding, as the
    /// start of one or as unbound, decides. `BindMode::Extend` looks keys up
    /// as Extend mode does: each keymap's extend overrides, then its normal
    /// bindings. Keys unbound among the overrides skip the overrides of later
    /// keymaps, and still run a normal binding.
    pub(in crate::editor) fn resolve(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: BindMode,
        keys: &[KeyEvent],
    ) -> WalkResult {
        #[cfg(test)]
        RESOLVED.with_borrow_mut(|resolved| {
            resolved.push((mode, keys.iter().copied().map(CanonicalKey::from).collect()));
        });
        let mut overrides_hidden = false;
        for (bindings, extend_override) in self
            .lookup_order(global, buffer)
            .flat_map(|keymap| keymap.lookup_order(mode))
        {
            if extend_override && overrides_hidden {
                continue;
            }
            match bindings.walk(keys) {
                Some(WalkResult::NoMatch) if extend_override => overrides_hidden = true,
                Some(decided) => return decided,
                None => {}
            }
        }
        WalkResult::NoMatch
    }

    /// The keys that follow `keys` in `buffer` in any keymap [`Self::resolve`]
    /// walks. A key here may still resolve to nothing, where a higher keymap
    /// or layer hides it; resolve each to learn what it does.
    fn child_keys(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: BindMode,
        keys: &[KeyEvent],
    ) -> FxHashSet<CanonicalKey> {
        let mut out = FxHashSet::default();
        for keymap in self.lookup_order(global, buffer) {
            keymap.child_keys(mode, keys, &mut out);
        }
        out
    }

    /// Each key that can follow `prefix` in `buffer` with the editor in
    /// `mode`, and what it resolves to there, as the next key press resolves
    /// it ([`follow_up_mode`]). A key an unbinding, a shorter binding or a
    /// higher keymap hides resolves to [`WalkResult::NoMatch`].
    pub(in crate::editor) fn following_keys(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: EditorMode,
        prefix: &[KeyEvent],
    ) -> Vec<(KeyEvent, WalkResult)> {
        let mut sequence = prefix.to_vec();
        self.child_keys(global, buffer, bind_mode(mode), prefix)
            .into_iter()
            .map(|child| {
                let key = child.key();
                sequence.push(key);
                let resolved = self.resolve(global, buffer, follow_up_mode(mode, &key), &sequence);
                sequence.pop();
                (key, resolved)
            })
            .collect()
    }

    /// Every key sequence that runs a command in `buffer` with the editor in
    /// `mode`, with its binding: [`Self::following_keys`] from the first key
    /// down, so each sequence resolves once, as a key press would resolve
    /// it.
    pub(in crate::editor) fn bound_sequences(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: EditorMode,
    ) -> Vec<BoundSequence> {
        let mut bound = Vec::new();
        self.collect_bound(global, buffer, mode, &mut Vec::new(), &mut bound);
        bound
    }

    fn collect_bound(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: EditorMode,
        prefix: &mut Vec<KeyEvent>,
        bound: &mut Vec<BoundSequence>,
    ) {
        for (key, resolved) in self.following_keys(global, buffer, mode, prefix) {
            prefix.push(key);
            match resolved {
                WalkResult::Leaf(binding) => bound.push(BoundSequence {
                    keys: prefix.clone(),
                    binding,
                }),
                WalkResult::Interior => self.collect_bound(global, buffer, mode, prefix, bound),
                WalkResult::NoMatch => {}
            }
            prefix.pop();
        }
    }

    /// The keymaps a key in `buffer` is looked up in, first to last: its
    /// attached keymaps, newest first, then `global`.
    fn lookup_order<'a>(
        &'a self,
        global: &'a Keymap,
        buffer: BufferId,
    ) -> impl Iterator<Item = &'a Keymap> {
        let attached = self.attached.get(&buffer).into_iter().flatten().rev();
        attached
            .map(|name| &self.maps[name])
            .chain(std::iter::once(global))
    }
}

impl crate::editor::Editor {
    /// Resolve `keys` in the focused buffer. Every key handler looks keys up
    /// here.
    pub(in crate::editor) fn resolve_keys(&self, mode: BindMode, keys: &[KeyEvent]) -> WalkResult {
        let config = &self.state.config;
        config
            .local_keymaps
            .resolve(&config.keymap, self.focused_buffer_id(), mode, keys)
    }
}

#[cfg(test)]
mod tests;
