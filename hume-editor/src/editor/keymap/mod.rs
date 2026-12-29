//! Trie-based keymaps for Normal, Extend, Insert and Command modes.
//!
//! Each mode has a [`KeyTrie`] mapping [`CanonicalKey`] sequences to
//! [`KeymapCommand`]s: single keys and multi-key sequences (`m i <char>`,
//! `g <key>`). Every keymap holds one layer of bindings per `ConfigOrigin`,
//! the compiled defaults in the bundled one, and the highest layer that knows
//! a sequence decides it. The global [`Keymap`] holds the editor-wide
//! bindings, and [`LocalKeymaps`] the named keymaps attached to buffers. The
//! Insert and command-line handlers look a key up through
//! `Editor::resolve_keys`. The Normal-mode handler in `input_stack/base.rs`
//! accumulates a count prefix and asks `ConfigState::press` (`press.rs`)
//! what each key does, then runs commands through
//! [`crate::editor::registry::CommandRegistry`]. A command that takes a
//! character (f/t/F/T/r) reads it from the next key itself.
//!
//! Only base command names are stored; Extend mode is a `MotionMode` parameter
//! chosen at dispatch time. Each keymap's sparse `extend` trie holds overrides
//! checked before its own normal trie in Extend mode. The global one ships
//! empty; plugins fill it. So does the `command` trie, the keys bound in the
//! command mode prompt.

#[macro_use]
mod defaults;
mod local;
mod press;
use defaults::{default_extend_keymap, default_insert_keymap, default_normal_keymap};

use hume_scripting::CanonicalKey;
#[cfg(test)]
pub(in crate::editor) use local::RESOLVED;
pub(in crate::editor) use local::{LocalKeymaps, UnknownKeymap};
pub(in crate::editor) use press::{BoundSequence, GroupKey, KeySequence, Press};

use hume_core::{BindMode, ByOrigin, ConfigOrigin};
use hume_engine::types::EditorMode;
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

use termina::event::Modifiers;

use crate::editor::registry::{CommandRegistry, MappableCommand};

/// The keymap mode a Normal-mode key press is looked up in with the editor
/// in `mode`: Extend mode's overrides apply in Extend mode.
pub(in crate::editor) fn bind_mode(mode: EditorMode) -> BindMode {
    match mode {
        EditorMode::Extend => BindMode::Extend,
        _ => BindMode::Normal,
    }
}

/// The keymap mode `key` is looked up in with the editor in `mode`:
/// [`bind_mode`], except that a key looked up with Ctrl never takes an Extend
/// override.
pub(in crate::editor) fn follow_up_mode(mode: EditorMode, key: CanonicalKey) -> BindMode {
    if key.modifiers().contains(Modifiers::CONTROL) {
        BindMode::Normal
    } else {
        bind_mode(mode)
    }
}

/// The order keys are listed in: by their `bind-key!` spelling with case
/// ignored, then, for two spellings that differ only in case, the one with
/// the lowercase letter where they first differ.
pub(in crate::editor) fn key_order(name: &str) -> (String, Vec<bool>) {
    (
        name.to_lowercase(),
        name.chars().map(char::is_uppercase).collect(),
    )
}

/// What a key binding resolves to after trie lookup.
///
/// Every binding, including composite editor operations, is expressed as
/// a command name referencing an entry in the [`CommandRegistry`]. Extend-mode
/// pairing is stored in the registry, not here.
///
/// [`CommandRegistry`]: super::registry::CommandRegistry
#[derive(Debug, Clone)]
pub(in crate::editor) struct KeymapCommand {
    /// The command name to look up in the registry.
    pub name: Rc<str>,
    /// When `true`, the dispatcher always dispatches this command with
    /// `extend = true`, regardless of kitty mode. Set on default Ctrl
    /// bindings whose extend-line semantics are inherent (e.g. `Ctrl-x` →
    /// `select-line`).
    pub force_extend: bool,
}

/// The outcome of walking a key sequence through a keymap's layers, or
/// through one layer's [`KeyTrie`]: either answers `None` when it knows
/// nothing of the sequence, and [`WalkResult::NoMatch`] when it hides it.
pub(super) enum WalkResult {
    /// The sequence matches a leaf command: execute it.
    Leaf(KeymapCommand),
    /// At an interior trie node: more keys are needed.
    Interior,
    /// The sequence has no match. From one layer or keymap: it unbound the
    /// sequence or a prefix of it, or bound a shorter one as a leaf, so no
    /// binding looked up after it applies.
    NoMatch,
}

impl KeymapCommand {
    /// Whether pressing this binding's keys with the editor in `mode` runs
    /// its command extending: in Extend mode, whichever of that mode's
    /// keymaps holds the binding, as a one-shot Ctrl extend (`one_shot`), or
    /// where the binding always extends, for a command that can extend.
    pub(in crate::editor) fn extends(
        &self,
        registry: &CommandRegistry,
        mode: EditorMode,
        one_shot: bool,
    ) -> bool {
        (mode == EditorMode::Extend || one_shot || self.force_extend)
            && registry
                .get_mappable(&self.name)
                .is_some_and(MappableCommand::is_extendable)
    }
}

/// A single level of the keymap trie.
///
/// Maps [`CanonicalKey`] values to a sub-trie (interior node) or a leaf command.
#[derive(Clone, Default)]
pub(super) struct KeyTrie {
    map: FxHashMap<CanonicalKey, KeyTrieNode>,
    /// `unbind-key!` from this layer unbound the prefix this trie sits at: the
    /// prefix, and every sequence under it that this layer does not bind, is
    /// unbound here, in lower layers and in keymaps looked up later.
    hides_lower: bool,
}

#[derive(Clone)]
enum KeyTrieNode {
    /// Terminal node: execute this command.
    Leaf(KeymapCommand),
    /// Interior node: more keys needed, or an unbinding where the trie
    /// [hides the lower layers](KeyTrie::hides_lower).
    Node(KeyTrie),
}

impl KeyTrie {
    fn bind(&mut self, key: CanonicalKey, node: KeyTrieNode) {
        self.map.insert(key, node);
    }

    fn bind_leaf(&mut self, key: CanonicalKey, cmd: KeymapCommand) {
        self.bind(key, KeyTrieNode::Leaf(cmd));
    }

    /// Bind a multi-key sequence to a leaf command, creating interior nodes as
    /// needed. Single-key sequences insert directly as a `Leaf`.
    pub(in crate::editor::keymap) fn bind_sequence(
        &mut self,
        keys: &[CanonicalKey],
        cmd: KeymapCommand,
    ) {
        self.set_sequence(keys, KeyTrieNode::Leaf(cmd));
    }

    /// Unbind a key sequence in this trie, creating interior nodes as needed,
    /// so a lower layer's binding of it does not apply. Unbinding a
    /// prefix unbinds everything under it. A sequence this trie already
    /// hides is left as it is, which keeps a shorter binding that hides it.
    pub(in crate::editor::keymap) fn unbind_sequence(&mut self, keys: &[CanonicalKey]) {
        if !matches!(self.walk(keys), Some(WalkResult::NoMatch)) {
            self.set_sequence(
                keys,
                KeyTrieNode::Node(KeyTrie {
                    hides_lower: true,
                    ..KeyTrie::default()
                }),
            );
        }
    }

    /// Put `node` at `keys`, turning a leaf on the way into an interior node
    /// and replacing whatever `keys` held. An unbinding on the way keeps
    /// hiding the lower layers' sequences under it.
    fn set_sequence(&mut self, keys: &[CanonicalKey], node: KeyTrieNode) {
        debug_assert!(!keys.is_empty());
        let [first, rest @ ..] = keys else {
            return;
        };
        if rest.is_empty() {
            self.bind(*first, node);
            return;
        }
        let entry = self
            .map
            .entry(*first)
            .or_insert_with(|| KeyTrieNode::Node(KeyTrie::default()));
        if matches!(entry, KeyTrieNode::Leaf(_)) {
            *entry = KeyTrieNode::Node(KeyTrie::default());
        }
        if let KeyTrieNode::Node(sub) = entry {
            sub.set_sequence(rest, node);
        }
    }

    /// Walk a key sequence through the trie, returning the result after all
    /// keys. `None` when the trie knows nothing of the sequence, so a lower
    /// layer may. A prefix with only unbindings under it is not known as a
    /// prefix: those hide the longer sequences, not the prefix itself.
    fn walk(&self, keys: &[CanonicalKey]) -> Option<WalkResult> {
        let (last, prefix) = keys
            .split_last()
            .expect("walk called with empty key sequence");

        let mut current = self;
        let mut hiding = false;
        for key in prefix {
            match current.map.get(key) {
                Some(KeyTrieNode::Node(subtrie)) => {
                    current = subtrie;
                    hiding |= subtrie.hides_lower;
                }
                Some(KeyTrieNode::Leaf(_)) => return Some(WalkResult::NoMatch),
                None => return hiding.then_some(WalkResult::NoMatch),
            }
        }
        match current.map.get(last) {
            Some(KeyTrieNode::Leaf(cmd)) => Some(WalkResult::Leaf(cmd.clone())),
            Some(KeyTrieNode::Node(sub)) if sub.has_binding() => Some(WalkResult::Interior),
            Some(KeyTrieNode::Node(sub)) => {
                (hiding || sub.hides_lower).then_some(WalkResult::NoMatch)
            }
            None => hiding.then_some(WalkResult::NoMatch),
        }
    }

    /// Whether any sequence under this trie runs a command.
    fn has_binding(&self) -> bool {
        self.map.values().any(|node| match node {
            KeyTrieNode::Leaf(_) => true,
            KeyTrieNode::Node(sub) => sub.has_binding(),
        })
    }

    /// Add the key of every entry under `prefix` in this trie to `out`: its
    /// bindings, its further prefixes and its unbindings alike, which a
    /// caller resolves to learn what each key does.
    fn child_keys(&self, prefix: &[CanonicalKey], out: &mut FxHashSet<CanonicalKey>) {
        let mut current = self;
        for key in prefix {
            match current.map.get(key) {
                Some(KeyTrieNode::Node(subtrie)) => current = subtrie,
                Some(KeyTrieNode::Leaf(_)) | None => return,
            }
        }
        out.extend(current.map.keys().copied());
    }

    /// The command name of every binding under this trie.
    fn collect_command_names(&self, out: &mut Vec<String>) {
        for node in self.map.values() {
            match node {
                KeyTrieNode::Leaf(cmd) => out.push(cmd.name.to_string()),
                KeyTrieNode::Node(sub) => sub.collect_command_names(out),
            }
        }
    }
}

/// One mode's bindings: a trie per [`ConfigOrigin`]. The highest layer that
/// knows a sequence, as a binding, a prefix or an unbinding, decides it, so a
/// layer's bindings apply wherever no higher layer has its own.
#[derive(Clone, Default)]
struct Bindings(ByOrigin<KeyTrie>);

impl Bindings {
    /// `bundled` as the bundled layer, with no plugin or user bindings.
    fn bundled(bundled: KeyTrie) -> Self {
        let mut layers = ByOrigin::default();
        *layers.get_mut(ConfigOrigin::Bundled) = bundled;
        Self(layers)
    }

    fn layer_mut(&mut self, by: ConfigOrigin) -> &mut KeyTrie {
        self.0.get_mut(by)
    }

    /// What the highest layer that knows `keys` makes of them, or `None` when
    /// no layer does, so a keymap looked up after this one may.
    fn walk(&self, keys: &[CanonicalKey]) -> Option<WalkResult> {
        self.0.iter().find_map(|(_, layer)| layer.walk(keys))
    }

    /// Whether a layer above `by` knows `keys`, so a write to `by`'s layer
    /// does not apply there.
    fn hidden_above(&self, by: ConfigOrigin, keys: &[CanonicalKey]) -> bool {
        self.0.above(by).any(|layer| layer.walk(keys).is_some())
    }

    fn child_keys(&self, prefix: &[CanonicalKey], out: &mut FxHashSet<CanonicalKey>) {
        for (_, layer) in self.0.iter() {
            layer.child_keys(prefix, out);
        }
    }

    fn collect_command_names(&self, out: &mut Vec<String>) {
        for (_, layer) in self.0.iter() {
            layer.collect_command_names(out);
        }
    }
}

/// Per-mode keymap container: the editor's global keymap, and each named
/// keymap in [`LocalKeymaps`].
#[derive(Clone)]
pub(in crate::editor) struct Keymap {
    normal: Bindings,
    /// Sparse extend-mode overrides. Empty by default; plugins populate it
    /// (e.g. `core:vim-keybind`'s `o → flip-selections`).
    ///
    /// Checked before this keymap's normal trie when the editor is in Extend
    /// mode: a match runs in place of the key's normal command, and a miss
    /// falls through to the normal trie. Both run with `extend = true`.
    extend: Bindings,
    insert: Bindings,
    /// Keys bound in the command mode prompt, walked one key at a time
    /// before the prompt's own keys. Empty by default.
    command: Bindings,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            normal: Bindings::bundled(default_normal_keymap()),
            extend: Bindings::bundled(default_extend_keymap()),
            insert: Bindings::bundled(default_insert_keymap()),
            command: Bindings::default(),
        }
    }
}

impl Keymap {
    /// A keymap with nothing bound, unlike [`Keymap::default`], which holds
    /// the default bindings.
    pub(in crate::editor) fn empty() -> Self {
        Self {
            normal: Bindings::default(),
            extend: Bindings::default(),
            insert: Bindings::default(),
            command: Bindings::default(),
        }
    }

    /// Add to `out` the keys that follow `prefix` in this keymap: the ones
    /// [`LocalKeymaps::resolve`] would walk in `mode`.
    fn child_keys(
        &self,
        mode: BindMode,
        prefix: &[CanonicalKey],
        out: &mut FxHashSet<CanonicalKey>,
    ) {
        for (bindings, _) in self.lookup_order(mode) {
            bindings.child_keys(prefix, out);
        }
    }

    /// The bindings a key in `mode` is looked up in, first to last, each
    /// with whether it holds Extend mode's overrides: Extend mode looks in
    /// its overrides, then the normal bindings.
    fn lookup_order(&self, mode: BindMode) -> impl Iterator<Item = (&Bindings, bool)> {
        let overrides = (mode == BindMode::Extend).then_some((&self.extend, true));
        let base = match mode {
            BindMode::Extend => &self.normal,
            mode => self.bindings(mode),
        };
        overrides.into_iter().chain(std::iter::once((base, false)))
    }

    /// Bind a key sequence to a command name in the given mode, in `by`'s
    /// layer, replacing that layer's binding of the same sequence.
    /// Single-key sequences are inserted as a `Leaf`; multi-key sequences
    /// create interior nodes as needed.
    ///
    /// Returns whether a higher origin's binding, prefix or unbinding hides
    /// this one. `keys` must not be empty.
    pub(in crate::editor) fn bind(
        &mut self,
        mode: BindMode,
        keys: &[CanonicalKey],
        command: Rc<str>,
        by: ConfigOrigin,
    ) -> bool {
        debug_assert!(!keys.is_empty(), "bind called with empty key sequence");
        let bindings = self.bindings_mut(mode);
        bindings.layer_mut(by).bind_sequence(
            keys,
            KeymapCommand {
                name: command,
                force_extend: false,
            },
        );
        bindings.hidden_above(by, keys)
    }

    /// Unbind a key sequence in the given mode, in `by`'s layer: no lower
    /// origin's binding of it applies, nor one in a keymap looked up later.
    /// Returns whether a higher origin's layer decides the sequence anyway.
    pub(in crate::editor) fn unbind(
        &mut self,
        mode: BindMode,
        keys: &[CanonicalKey],
        by: ConfigOrigin,
    ) -> bool {
        let bindings = self.bindings_mut(mode);
        bindings.layer_mut(by).unbind_sequence(keys);
        bindings.hidden_above(by, keys)
    }

    /// The bindings for `mode`, mutably.
    fn bindings_mut(&mut self, mode: BindMode) -> &mut Bindings {
        match mode {
            BindMode::Normal => &mut self.normal,
            BindMode::Extend => &mut self.extend,
            BindMode::Insert => &mut self.insert,
            BindMode::Command => &mut self.command,
        }
    }

    /// The bindings for `mode`.
    fn bindings(&self, mode: BindMode) -> &Bindings {
        match mode {
            BindMode::Normal => &self.normal,
            BindMode::Extend => &self.extend,
            BindMode::Insert => &self.insert,
            BindMode::Command => &self.command,
        }
    }

    /// The name of the command `keys` run in `mode`, or `None` if the
    /// sequence is unbound.
    #[cfg(test)]
    pub(in crate::editor) fn lookup_command(
        &self,
        mode: BindMode,
        keys: &[CanonicalKey],
    ) -> Option<String> {
        match self.bindings(mode).walk(keys) {
            Some(WalkResult::Leaf(cmd)) => Some(cmd.name.to_string()),
            _ => None,
        }
    }

    pub(super) fn all_command_names(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.normal.collect_command_names(&mut out);
        self.extend.collect_command_names(&mut out);
        self.insert.collect_command_names(&mut out);
        self.command.collect_command_names(&mut out);
        out
    }

    /// The bound command names `registry` has no key-bindable command for,
    /// sorted and without repeats.
    pub(super) fn unknown_command_names(&self, registry: &CommandRegistry) -> Vec<String> {
        let mut names = self.all_command_names();
        names.retain(|name| registry.get_mappable(name).is_none());
        names.sort_unstable();
        names.dedup();
        names
    }
}

#[cfg(test)]
mod tests;
