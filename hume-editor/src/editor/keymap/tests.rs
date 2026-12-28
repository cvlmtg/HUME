use super::*;
use hume_core::ConfigOrigin;
use termina::event::{KeyCode, KeyEvent, KeyEventKind, Modifiers};

// ── bind_sequence / unbind_sequence / Keymap::bind / Keymap::unbind ──────

#[test]
fn bind_sequence_single_key() {
    let mut trie = KeyTrie::default();
    trie.bind_sequence(
        &[key!('z')],
        KeymapCommand {
            name: "my-cmd".into(),
            force_extend: false,
        },
    );
    assert!(
        matches!(trie.walk(&[key!('z')]), Some(WalkResult::Leaf(ref c)) if &*c.name == "my-cmd")
    );
}

#[test]
fn bind_sequence_multi_key() {
    let mut trie = KeyTrie::default();
    trie.bind_sequence(
        &[key!('g'), key!('g')],
        KeymapCommand {
            name: "goto-buffer-start".into(),
            force_extend: false,
        },
    );
    assert!(matches!(
        trie.walk(&[key!('g')]),
        Some(WalkResult::Interior)
    ));
    assert!(matches!(
        trie.walk(&[key!('g'), key!('g')]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "goto-buffer-start"
    ));
}

#[test]
fn bind_sequence_shadows_existing_leaf() {
    let mut trie = KeyTrie::default();
    // Bind `g` as a leaf first.
    trie.bind_sequence(
        &[key!('g')],
        KeymapCommand {
            name: "old-cmd".into(),
            force_extend: false,
        },
    );
    // Now bind `gg`; should convert `g` from Leaf to Node.
    trie.bind_sequence(
        &[key!('g'), key!('g')],
        KeymapCommand {
            name: "new-cmd".into(),
            force_extend: false,
        },
    );
    assert!(matches!(
        trie.walk(&[key!('g')]),
        Some(WalkResult::Interior)
    ));
    assert!(matches!(
        trie.walk(&[key!('g'), key!('g')]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "new-cmd"
    ));
}

#[test]
fn unbind_sequence_single_key_hides_it() {
    let mut trie = KeyTrie::default();
    trie.bind_sequence(
        &[key!('z')],
        KeymapCommand {
            name: "my-cmd".into(),
            force_extend: false,
        },
    );
    trie.unbind_sequence(&[key!('z')]);
    assert!(matches!(trie.walk(&[key!('z')]), Some(WalkResult::NoMatch)));
}

#[test]
fn unbind_sequence_keeps_a_prefix_of_other_bindings() {
    let mut trie = KeyTrie::default();
    trie.bind_sequence(
        &[key!('g'), key!('d')],
        KeymapCommand {
            name: "goto-definition".into(),
            force_extend: false,
        },
    );
    trie.bind_sequence(
        &[key!('g'), key!('g')],
        KeymapCommand {
            name: "goto-buffer-start".into(),
            force_extend: false,
        },
    );
    trie.unbind_sequence(&[key!('g'), key!('g')]);
    assert!(matches!(
        trie.walk(&[key!('g')]),
        Some(WalkResult::Interior)
    ));
    assert!(matches!(
        trie.walk(&[key!('g'), key!('g')]),
        Some(WalkResult::NoMatch)
    ));
}

#[test]
fn unbind_sequence_leaves_other_bindings() {
    let mut trie = KeyTrie::default();
    trie.bind_sequence(
        &[key!('z')],
        KeymapCommand {
            name: "my-cmd".into(),
            force_extend: false,
        },
    );
    trie.unbind_sequence(&[key!('q')]);
    assert!(
        matches!(trie.walk(&[key!('z')]), Some(WalkResult::Leaf(ref c)) if &*c.name == "my-cmd")
    );
}

#[test]
fn bind_in_normal_mode() {
    let mut km = Keymap::default();
    km.bind(
        BindMode::Normal,
        &[key!('z')],
        "my-cmd".into(),
        ConfigOrigin::User,
    );
    assert!(matches!(
        km.normal.walk(&[key!('z')]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "my-cmd"
    ));
    // Insert mode unchanged.
    assert!(km.insert.walk(&[key!('z')]).is_none());
}

#[test]
fn bind_in_command_mode() {
    let mut km = Keymap::default();
    km.bind(
        BindMode::Command,
        &[key!('z')],
        "my-cmd".into(),
        ConfigOrigin::User,
    );
    assert!(matches!(
        km.command.walk(&[key!('z')]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "my-cmd"
    ));
    assert!(!matches!(
        km.normal.walk(&[key!('z')]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "my-cmd"
    ));
}

#[test]
fn unbind_in_normal_mode() {
    let mut km = Keymap::default();
    km.bind(
        BindMode::Normal,
        &[key!('z')],
        "my-cmd".into(),
        ConfigOrigin::User,
    );
    km.unbind(BindMode::Normal, &[key!('z')], ConfigOrigin::User);
    assert!(matches!(
        km.normal.walk(&[key!('z')]),
        Some(WalkResult::NoMatch)
    ));
}

// ── Origin layers ─────────────────────────────────────────────────────────

/// Bind `keys` to `name` in Normal mode from `by`, returning whether a
/// higher origin's binding hides it.
fn bind_from(km: &mut Keymap, keys: &[CanonicalKey], name: &'static str, by: ConfigOrigin) -> bool {
    km.bind(BindMode::Normal, keys, name.into(), by)
}

/// The command `keys` resolve to in Normal mode.
fn resolved(km: &Keymap, keys: &[CanonicalKey]) -> Option<String> {
    km.lookup_command(BindMode::Normal, keys)
}

#[test]
fn a_higher_origins_binding_wins_in_either_order() {
    for (higher, lower) in [
        (ConfigOrigin::User, ConfigOrigin::Plugin),
        (ConfigOrigin::Plugin, ConfigOrigin::Bundled),
    ] {
        for higher_first in [true, false] {
            let mut km = Keymap::empty();
            if higher_first {
                bind_from(&mut km, &[key!('K')], "higher", higher);
                bind_from(&mut km, &[key!('K')], "lower", lower);
            } else {
                bind_from(&mut km, &[key!('K')], "lower", lower);
                bind_from(&mut km, &[key!('K')], "higher", higher);
            }
            assert_eq!(
                resolved(&km, &[key!('K')]).as_deref(),
                Some("higher"),
                "{higher:?} over {lower:?}, higher_first={higher_first}"
            );
        }
    }
}

#[test]
fn a_binding_reports_whether_a_higher_origin_hides_it() {
    let mut km = Keymap::empty();
    assert!(!bind_from(
        &mut km,
        &[key!('K')],
        "user",
        ConfigOrigin::User
    ));
    assert!(bind_from(
        &mut km,
        &[key!('K')],
        "plugin",
        ConfigOrigin::Plugin
    ));
    assert!(!bind_from(
        &mut km,
        &[key!('J')],
        "plugin",
        ConfigOrigin::Plugin
    ));
}

#[test]
fn a_later_binding_from_one_origin_replaces_the_earlier() {
    let mut km = Keymap::empty();
    bind_from(&mut km, &[key!('K')], "first", ConfigOrigin::Plugin);
    bind_from(&mut km, &[key!('K')], "second", ConfigOrigin::Plugin);
    assert_eq!(resolved(&km, &[key!('K')]).as_deref(), Some("second"));
}

#[test]
fn a_users_unbind_hides_lower_bindings_made_before_and_after_it() {
    let mut km = Keymap::empty();
    bind_from(&mut km, &[key!('K')], "bundled", ConfigOrigin::Bundled);
    km.unbind(BindMode::Normal, &[key!('K')], ConfigOrigin::User);
    bind_from(&mut km, &[key!('K')], "plugin", ConfigOrigin::Plugin);
    assert_eq!(resolved(&km, &[key!('K')]), None);
}

#[test]
fn a_plugins_unbind_hides_a_bundled_binding_but_not_the_users() {
    let mut km = Keymap::empty();
    bind_from(
        &mut km,
        &[key!('m'), key!('w')],
        "bundled",
        ConfigOrigin::Bundled,
    );
    bind_from(&mut km, &[key!('K')], "user", ConfigOrigin::User);
    km.unbind(
        BindMode::Normal,
        &[key!('m'), key!('w')],
        ConfigOrigin::Plugin,
    );
    km.unbind(BindMode::Normal, &[key!('K')], ConfigOrigin::Plugin);
    assert_eq!(resolved(&km, &[key!('m'), key!('w')]), None);
    assert_eq!(resolved(&km, &[key!('K')]).as_deref(), Some("user"));
}

#[test]
fn bindings_under_one_prefix_from_two_origins_both_resolve() {
    let mut km = Keymap::empty();
    bind_from(
        &mut km,
        &[key!('g'), key!('d')],
        "bundled",
        ConfigOrigin::Bundled,
    );
    bind_from(&mut km, &[key!('g'), key!('x')], "user", ConfigOrigin::User);
    assert!(matches!(
        km.normal.walk(&[key!('g')]),
        Some(WalkResult::Interior)
    ));
    assert_eq!(
        resolved(&km, &[key!('g'), key!('d')]).as_deref(),
        Some("bundled")
    );
    assert_eq!(
        resolved(&km, &[key!('g'), key!('x')]).as_deref(),
        Some("user")
    );
}

#[test]
fn binding_under_an_unbound_prefix_leaves_its_other_keys_unbound() {
    let mut km = Keymap::empty();
    bind_from(
        &mut km,
        &[key!('g'), key!('g')],
        "bundled",
        ConfigOrigin::Bundled,
    );
    km.unbind(BindMode::Normal, &[key!('g')], ConfigOrigin::User);
    bind_from(&mut km, &[key!('g'), key!('d')], "user", ConfigOrigin::User);
    assert_eq!(
        resolved(&km, &[key!('g'), key!('d')]).as_deref(),
        Some("user")
    );
    assert_eq!(resolved(&km, &[key!('g'), key!('g')]), None);
}

#[test]
fn a_higher_bare_key_hides_a_lower_subtree() {
    let mut km = Keymap::empty();
    bind_from(
        &mut km,
        &[key!('g'), key!('d')],
        "bundled",
        ConfigOrigin::Bundled,
    );
    bind_from(&mut km, &[key!('g')], "plugin", ConfigOrigin::Plugin);
    assert_eq!(resolved(&km, &[key!('g')]).as_deref(), Some("plugin"));
    assert_eq!(resolved(&km, &[key!('g'), key!('d')]), None);
}

#[test]
fn unbinding_a_sequence_leaves_a_lower_binding_of_its_prefix() {
    let mut km = Keymap::empty();
    bind_from(&mut km, &[key!('g')], "plugin", ConfigOrigin::Plugin);
    km.unbind(
        BindMode::Normal,
        &[key!('g'), key!('g')],
        ConfigOrigin::User,
    );
    assert_eq!(resolved(&km, &[key!('g')]).as_deref(), Some("plugin"));
}

#[test]
fn unbinding_the_last_sequence_under_an_unbound_prefix_keeps_it_unbound() {
    let mut km = Keymap::empty();
    bind_from(&mut km, &[key!('g')], "plugin", ConfigOrigin::Plugin);
    km.unbind(BindMode::Normal, &[key!('g')], ConfigOrigin::User);
    bind_from(&mut km, &[key!('g'), key!('d')], "user", ConfigOrigin::User);
    km.unbind(
        BindMode::Normal,
        &[key!('g'), key!('d')],
        ConfigOrigin::User,
    );
    assert!(matches!(
        km.normal.walk(&[key!('g')]),
        Some(WalkResult::NoMatch)
    ));
}

#[test]
fn unbinding_a_sequence_leaves_the_same_origins_binding_of_its_prefix() {
    let mut km = Keymap::empty();
    bind_from(&mut km, &[key!('g')], "user", ConfigOrigin::User);
    km.unbind(
        BindMode::Normal,
        &[key!('g'), key!('g')],
        ConfigOrigin::User,
    );
    assert_eq!(resolved(&km, &[key!('g')]).as_deref(), Some("user"));
}

// ── collect_command_names ─────────────────────────────────────────────────

#[test]
fn collect_command_names_includes_nested_leaves() {
    let mut trie = KeyTrie::default();
    trie.bind_sequence(
        &[key!('x')],
        KeymapCommand {
            name: "delete-char-forward".into(),
            force_extend: false,
        },
    );
    trie.bind_sequence(
        &[key!('g'), key!('g')],
        KeymapCommand {
            name: "goto-buffer-start".into(),
            force_extend: false,
        },
    );

    let mut names = Vec::new();
    trie.collect_command_names(&mut names);
    names.sort();

    assert_eq!(names, vec!["delete-char-forward", "goto-buffer-start"]);
}

#[test]
fn all_command_names_covers_every_mode() {
    let mut km = Keymap::default();
    // Bind sentinel names in each mode to verify the sweep is complete.
    km.bind(
        BindMode::Normal,
        &[key!('Q')],
        "normal-sentinel".into(),
        ConfigOrigin::User,
    );
    km.bind(
        BindMode::Insert,
        &[key!('Q')],
        "insert-sentinel".into(),
        ConfigOrigin::User,
    );
    km.bind(
        BindMode::Command,
        &[key!('Q')],
        "command-sentinel".into(),
        ConfigOrigin::User,
    );
    let names = km.all_command_names();
    assert!(
        names.contains(&"normal-sentinel".to_string()),
        "normal mode must be swept"
    );
    assert!(
        names.contains(&"insert-sentinel".to_string()),
        "insert mode must be swept"
    );
    assert!(
        names.contains(&"command-sentinel".to_string()),
        "command mode must be swept"
    );
}

// ── Trie resolution equivalence ───────────────────────────────────────────

#[test]
fn walk_resolves_uppercase_leaf_regardless_of_incoming_shift_bit() {
    let mut trie = KeyTrie::default();
    trie.bind_leaf(
        key!('I'),
        KeymapCommand {
            name: "insert-at-line-start".into(),
            force_extend: false,
        },
    );
    // A non-conformant kitty terminal delivers the uppercase codepoint
    // with SHIFT still set; a clean delivery omits it. Both must resolve to the
    // same leaf.
    let non_conformant = CanonicalKey::new(KeyCode::Char('I'), Modifiers::SHIFT);
    let clean = CanonicalKey::from(KeyCode::Char('I'));
    assert!(matches!(
        trie.walk(&[non_conformant]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "insert-at-line-start"
    ));
    assert!(matches!(
        trie.walk(&[clean]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "insert-at-line-start"
    ));
}

#[test]
fn walk_resolves_repeat_kind_key_like_press() {
    // A kitty terminal with REPORT_EVENT_TYPES sends autorepeat as
    // `KeyEventKind::Repeat`, not `Press`. A held key must keep matching
    // its binding.
    let mut trie = KeyTrie::default();
    trie.bind_leaf(
        key!('j'),
        KeymapCommand {
            name: "move-down".into(),
            force_extend: false,
        },
    );
    let mut repeated = KeyEvent::new(KeyCode::Char('j'), Modifiers::NONE);
    repeated.kind = KeyEventKind::Repeat;
    assert!(matches!(
        trie.walk(&[CanonicalKey::pressed(repeated).expect("a repeat is a press")]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "move-down"
    ));
}

#[test]
fn bind_shift_lowercase_and_uppercase_are_the_same_binding() {
    // A terminal may report the key either way; both are the one trie entry.
    let mut km = Keymap::default();
    km.bind(
        BindMode::Normal,
        &[CanonicalKey::new(KeyCode::Char('a'), Modifiers::SHIFT)],
        "my-cmd".into(),
        ConfigOrigin::User,
    );
    assert!(matches!(
        km.normal.walk(&[key!('A')]),
        Some(WalkResult::Leaf(ref c)) if &*c.name == "my-cmd"
    ));
}

// ── key_order ────────────────────────────────────────────────────────────

/// Two sequences that differ only in which key is shifted still have an
/// order: the one whose first differing key is lowercase comes first.
#[test]
fn key_order_orders_sequences_that_differ_only_in_case() {
    assert!(key_order("x") < key_order("X"));
    assert!(key_order("X") < key_order("x a"));
    assert!(key_order("g s") < key_order("g S"));
    assert!(key_order("g S") < key_order("G s"));
    assert!(key_order("G s") < key_order("G S"));
}
