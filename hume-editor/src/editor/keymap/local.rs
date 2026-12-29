//! Named keymaps attached to buffers, looked up before the global keymap.

use std::rc::Rc;

use hume_core::{BindMode, BufferId, ConfigOrigin};
use rustc_hash::{FxHashMap, FxHashSet};

use hume_scripting::CanonicalKey;

use super::{Keymap, WalkResult};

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
        keys: &[CanonicalKey],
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
        keys: &[CanonicalKey],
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
    pub(super) fn resolve(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: BindMode,
        keys: &[CanonicalKey],
    ) -> WalkResult {
        #[cfg(test)]
        RESOLVED.with_borrow_mut(|resolved| {
            resolved.push((mode, keys.to_vec()));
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
    pub(super) fn child_keys(
        &self,
        global: &Keymap,
        buffer: BufferId,
        mode: BindMode,
        keys: &[CanonicalKey],
    ) -> FxHashSet<CanonicalKey> {
        let mut out = FxHashSet::default();
        for keymap in self.lookup_order(global, buffer) {
            keymap.child_keys(mode, keys, &mut out);
        }
        out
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
    /// The command `key` is bound to in the focused buffer's Insert keymap.
    pub(in crate::editor) fn bound_insert_key(&self, key: CanonicalKey) -> Option<Rc<str>> {
        self.single_key(BindMode::Insert, key)
    }

    /// The command `key` is bound to in the focused buffer's command-line
    /// keymap.
    pub(in crate::editor) fn bound_command_line_key(&self, key: CanonicalKey) -> Option<Rc<str>> {
        self.single_key(BindMode::Command, key)
    }

    /// The command `key` is bound to in the focused buffer in `mode`, a mode
    /// whose bindings are single keys.
    fn single_key(&self, mode: BindMode, key: CanonicalKey) -> Option<Rc<str>> {
        let config = &self.state.config;
        let resolved =
            config
                .local_keymaps
                .resolve(&config.keymap, self.focused_buffer_id(), mode, &[key]);
        match resolved {
            WalkResult::Leaf(binding) => Some(binding.name),
            WalkResult::Interior | WalkResult::NoMatch => None,
        }
    }
}

#[cfg(test)]
mod tests;
