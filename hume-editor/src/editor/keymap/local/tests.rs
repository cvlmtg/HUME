use super::*;
use hume_core::ConfigOrigin;
use termina::event::{KeyCode, KeyEvent, Modifiers};

fn global_with(mode: BindMode, keys: &[CanonicalKey], command: &'static str) -> Keymap {
    let mut global = Keymap::empty();
    global.bind(mode, keys, command.into(), ConfigOrigin::User);
    global
}

fn bind(
    local: &mut LocalKeymaps,
    name: &str,
    mode: BindMode,
    keys: &[CanonicalKey],
    command: &'static str,
) {
    local.bind(name.into(), mode, keys, command.into(), ConfigOrigin::User);
}

fn unbind(local: &mut LocalKeymaps, name: &str, mode: BindMode, keys: &[CanonicalKey]) {
    local.unbind(name.into(), mode, keys, ConfigOrigin::User);
}

/// `LocalKeymaps` with one binding in the keymap "k", attached to `buffer`.
fn attached_with(
    buffer: BufferId,
    mode: BindMode,
    keys: &[CanonicalKey],
    command: &'static str,
) -> LocalKeymaps {
    let mut local = LocalKeymaps::default();
    bind(&mut local, "k", mode, keys, command);
    local.attach(buffer, "k").expect("k exists");
    local
}

/// The command `keys` run in `buffer`, `"<prefix>"` when more keys are
/// needed, or `"<none>"`.
fn resolved(
    local: &LocalKeymaps,
    global: &Keymap,
    buffer: BufferId,
    mode: BindMode,
    keys: &[CanonicalKey],
) -> String {
    match local.resolve(global, buffer, mode, keys) {
        WalkResult::Leaf(binding) => binding.name.to_string(),
        WalkResult::Interior => "<prefix>".to_owned(),
        WalkResult::NoMatch => "<none>".to_owned(),
    }
}

#[test]
fn a_new_keymap_has_no_bindings_of_its_own() {
    let [buf, _] = hume_core::fresh_ids();
    let local = attached_with(buf, BindMode::Normal, &[key!('z')], "zed");
    let global = Keymap::empty();
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('h')]),
        "<none>"
    );
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Insert, &[key!(Tab)]),
        "<none>"
    );
}

#[test]
fn an_attached_binding_hides_the_global_one() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('h')], "move-left");
    let local = attached_with(buf, BindMode::Normal, &[key!('h')], "local-h");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('h')]),
        "local-h"
    );
}

#[test]
fn an_attached_binding_hides_a_global_prefix() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('g'), key!('g')], "goto-file-start");
    let local = attached_with(buf, BindMode::Normal, &[key!('g')], "local-g");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('g')]),
        "local-g"
    );
}

#[test]
fn an_attached_prefix_hides_a_global_binding() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('Z')], "global-z");
    let local = attached_with(buf, BindMode::Normal, &[key!('Z'), key!('a')], "local-za");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('Z')]),
        "<prefix>"
    );
    assert_eq!(
        resolved(
            &local,
            &global,
            buf,
            BindMode::Normal,
            &[key!('Z'), key!('b')]
        ),
        "<none>"
    );
}

#[test]
fn local_and_global_prefixes_combine() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('G'), key!('G')], "toggle-comment");
    let local = attached_with(buf, BindMode::Normal, &[key!('G'), key!('H')], "heading");
    assert_eq!(
        resolved(
            &local,
            &global,
            buf,
            BindMode::Normal,
            &[key!('G'), key!('H')]
        ),
        "heading"
    );
    assert_eq!(
        resolved(
            &local,
            &global,
            buf,
            BindMode::Normal,
            &[key!('G'), key!('G')]
        ),
        "toggle-comment"
    );
}

#[test]
fn the_newest_attached_keymap_wins() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = LocalKeymaps::default();
    bind(&mut local, "old", BindMode::Normal, &[key!('z')], "old-z");
    bind(&mut local, "new", BindMode::Normal, &[key!('z')], "new-z");
    local.attach(buf, "old").expect("old exists");
    local.attach(buf, "new").expect("new exists");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "new-z"
    );
}

#[test]
fn attaching_again_keeps_the_keymap_in_place() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = LocalKeymaps::default();
    bind(&mut local, "old", BindMode::Normal, &[key!('z')], "old-z");
    bind(&mut local, "new", BindMode::Normal, &[key!('z')], "new-z");
    local.attach(buf, "old").expect("old exists");
    local.attach(buf, "new").expect("new exists");
    local.attach(buf, "old").expect("old exists");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "new-z"
    );
}

#[test]
fn attaching_an_unknown_name_changes_nothing_even_after_it_is_bound() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = LocalKeymaps::default();
    assert_eq!(local.attach(buf, "later"), Err(UnknownKeymap));
    bind(
        &mut local,
        "later",
        BindMode::Normal,
        &[key!('z')],
        "later-z",
    );
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "<none>"
    );
}

#[test]
fn detaching_an_unknown_name_is_reported() {
    let [buf, _] = hume_core::fresh_ids();
    let mut local = LocalKeymaps::default();
    assert_eq!(local.detach(buf, "nothing"), Err(UnknownKeymap));
}

#[test]
fn detaching_a_keymap_that_is_not_attached_is_fine() {
    let [buf, _] = hume_core::fresh_ids();
    let mut local = LocalKeymaps::default();
    bind(&mut local, "k", BindMode::Normal, &[key!('z')], "zed");
    assert_eq!(local.detach(buf, "k"), Ok(()));
}

#[test]
fn a_keymap_of_only_unbindings_can_be_attached() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('z')], "global-z");
    let mut local = LocalKeymaps::default();
    unbind(&mut local, "k", BindMode::Normal, &[key!('z')]);
    assert_eq!(local.attach(buf, "k"), Ok(()));
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "<none>"
    );
}

#[test]
fn a_plugins_bind_into_a_named_keymap_stays_below_the_users() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = attached_with(buf, BindMode::Normal, &[key!('z')], "user-z");
    local.bind(
        "k".into(),
        BindMode::Normal,
        &[key!('z')],
        "plugin-z".into(),
        ConfigOrigin::Plugin,
    );
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "user-z"
    );
}

#[test]
fn unbinding_hides_the_global_binding_where_the_keymap_is_attached() {
    let [buf, other] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('z')], "global-z");
    let mut local = attached_with(buf, BindMode::Normal, &[key!('z')], "local-z");
    unbind(&mut local, "k", BindMode::Normal, &[key!('z')]);
    let z = |local: &LocalKeymaps, buffer| {
        resolved(local, &global, buffer, BindMode::Normal, &[key!('z')])
    };
    assert_eq!(z(&local, buf), "<none>");
    assert_eq!(z(&local, other), "global-z");
    local.detach(buf, "k").expect("k exists");
    assert_eq!(z(&local, buf), "global-z");
}

#[test]
fn unbinding_hides_keymaps_attached_earlier_but_not_later() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = attached_with(buf, BindMode::Normal, &[key!('z')], "earlier-z");
    unbind(&mut local, "off", BindMode::Normal, &[key!('z')]);
    bind(
        &mut local,
        "later",
        BindMode::Normal,
        &[key!('z')],
        "later-z",
    );
    local.attach(buf, "off").expect("off exists");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "<none>"
    );
    local.attach(buf, "later").expect("later exists");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "later-z"
    );
}

#[test]
fn unbinding_a_prefix_hides_all_but_the_keymaps_own_sequences() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('g'), key!('g')], "global-gg");
    let mut local = LocalKeymaps::default();
    unbind(&mut local, "k", BindMode::Normal, &[key!('g')]);
    bind(
        &mut local,
        "k",
        BindMode::Normal,
        &[key!('g'), key!('d')],
        "local-gd",
    );
    local.attach(buf, "k").expect("k exists");
    assert_eq!(
        resolved(
            &local,
            &global,
            buf,
            BindMode::Normal,
            &[key!('g'), key!('g')]
        ),
        "<none>"
    );
    assert_eq!(
        resolved(
            &local,
            &global,
            buf,
            BindMode::Normal,
            &[key!('g'), key!('d')]
        ),
        "local-gd"
    );
}

#[test]
fn unbinding_a_sequence_leaves_the_global_binding_of_its_prefix() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('g')], "global-g");
    for unbound_in in [BindMode::Normal, BindMode::Extend] {
        let mut local = LocalKeymaps::default();
        unbind(&mut local, "k", unbound_in, &[key!('g'), key!('g')]);
        local.attach(buf, "k").expect("k exists");
        for mode in [BindMode::Normal, BindMode::Extend] {
            assert_eq!(
                resolved(&local, &global, buf, mode, &[key!('g')]),
                "global-g",
                "unbound in {unbound_in:?}, pressed in {mode:?}"
            );
        }
    }
}

#[test]
fn a_bare_key_hides_global_sequences_under_a_later_keymaps_prefix() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('g'), key!('g')], "global-gg");
    let mut local = attached_with(buf, BindMode::Normal, &[key!('g')], "earlier-g");
    bind(
        &mut local,
        "later",
        BindMode::Normal,
        &[key!('g'), key!('d')],
        "later-gd",
    );
    local.attach(buf, "later").expect("later exists");
    assert_eq!(
        resolved(
            &local,
            &global,
            buf,
            BindMode::Normal,
            &[key!('g'), key!('g')]
        ),
        "<none>"
    );
}

/// A global keymap where `o` runs `global-o`, and `global-extend-o` in Extend
/// mode.
fn global_with_extend_override() -> Keymap {
    let mut global = global_with(BindMode::Normal, &[key!('o')], "global-o");
    global.bind(
        BindMode::Extend,
        &[key!('o')],
        "global-extend-o".into(),
        ConfigOrigin::User,
    );
    global
}

#[test]
fn unbinding_an_extend_override_leaves_the_global_normal_binding() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with_extend_override();
    let mut local = LocalKeymaps::default();
    unbind(&mut local, "k", BindMode::Extend, &[key!('o')]);
    local.attach(buf, "k").expect("k exists");
    let found = local.resolve(&global, buf, BindMode::Extend, &[key!('o')]);
    assert!(matches!(found, WalkResult::Leaf(ref b) if &*b.name == "global-o"));
}

#[test]
fn unbinding_a_normal_key_turns_it_off_in_extend_mode_too() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with_extend_override();
    let mut local = LocalKeymaps::default();
    unbind(&mut local, "k", BindMode::Normal, &[key!('o')]);
    local.attach(buf, "k").expect("k exists");
    for mode in [BindMode::Normal, BindMode::Extend] {
        assert_eq!(
            resolved(&local, &global, buf, mode, &[key!('o')]),
            "<none>",
            "{mode:?}"
        );
    }
}

#[test]
fn an_extend_override_survives_unbinding_the_normal_key_beside_it() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with_extend_override();
    let mut local = attached_with(buf, BindMode::Extend, &[key!('o')], "local-extend-o");
    unbind(&mut local, "k", BindMode::Normal, &[key!('o')]);
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Extend, &[key!('o')]),
        "local-extend-o"
    );
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('o')]),
        "<none>"
    );
}

#[test]
fn detaching_one_keymap_keeps_the_others() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('z')], "global-z");
    let mut local = LocalKeymaps::default();
    bind(&mut local, "a", BindMode::Normal, &[key!('a')], "local-a");
    bind(&mut local, "z", BindMode::Normal, &[key!('z')], "local-z");
    local.attach(buf, "a").expect("a exists");
    local.attach(buf, "z").expect("z exists");
    local.detach(buf, "z").expect("z exists");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "global-z"
    );
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('a')]),
        "local-a"
    );
}

#[test]
fn a_forgotten_buffer_has_only_the_global_keys() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('z')], "global-z");
    let mut local = attached_with(buf, BindMode::Normal, &[key!('z')], "local-z");
    local.forget_buffer(buf);
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "global-z"
    );
}

#[test]
fn another_buffer_has_only_the_global_keys() {
    let [buf, other] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('z')], "global-z");
    let local = attached_with(buf, BindMode::Normal, &[key!('z')], "local-z");
    assert_eq!(
        resolved(&local, &global, other, BindMode::Normal, &[key!('z')]),
        "global-z"
    );
}

#[test]
fn a_binding_added_after_attaching_applies() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = attached_with(buf, BindMode::Normal, &[key!('a')], "local-a");
    bind(&mut local, "k", BindMode::Normal, &[key!('z')], "local-z");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('z')]),
        "local-z"
    );
}

#[test]
fn extend_mode_tries_each_keymap_whole_before_the_next() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Extend, &[key!('o')], "global-extend-o");
    let local = attached_with(buf, BindMode::Normal, &[key!('o')], "local-o");
    let found = local.resolve(&global, buf, BindMode::Extend, &[key!('o')]);
    assert!(matches!(found, WalkResult::Leaf(ref b) if &*b.name == "local-o"));
}

#[test]
fn an_extend_override_wins_over_normal_in_its_own_keymap() {
    let [buf, _] = hume_core::fresh_ids();
    let global = Keymap::empty();
    let mut local = LocalKeymaps::default();
    bind(&mut local, "k", BindMode::Normal, &[key!('o')], "local-o");
    bind(
        &mut local,
        "k",
        BindMode::Extend,
        &[key!('o')],
        "local-extend-o",
    );
    local.attach(buf, "k").expect("k exists");
    let found = local.resolve(&global, buf, BindMode::Extend, &[key!('o')]);
    assert!(matches!(found, WalkResult::Leaf(ref b) if &*b.name == "local-extend-o"));
}

#[test]
fn normal_mode_ignores_extend_overrides() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('o')], "global-o");
    let local = attached_with(buf, BindMode::Extend, &[key!('o')], "local-extend-o");
    assert_eq!(
        resolved(&local, &global, buf, BindMode::Normal, &[key!('o')]),
        "global-o"
    );
}

fn keys_of(keys: &[CanonicalKey]) -> rustc_hash::FxHashSet<CanonicalKey> {
    keys.iter().copied().collect()
}

#[test]
fn child_keys_combine_local_and_global_prefixes() {
    let [buf, _] = hume_core::fresh_ids();
    let global = global_with(BindMode::Normal, &[key!('G'), key!('G')], "toggle-comment");
    let local = attached_with(buf, BindMode::Normal, &[key!('G'), key!('H')], "heading");
    assert_eq!(
        local.child_keys(&global, buf, BindMode::Normal, &[key!('G')]),
        keys_of(&[key!('G'), key!('H')])
    );
}

#[test]
fn child_keys_list_every_origin_layer() {
    let [buf, _] = hume_core::fresh_ids();
    let mut global = Keymap::empty();
    let g = key!('g');
    for (key, origin) in [
        (key!('a'), ConfigOrigin::Bundled),
        (key!('b'), ConfigOrigin::Plugin),
        (key!('c'), ConfigOrigin::User),
    ] {
        global.bind(BindMode::Normal, &[g, key], "cmd".into(), origin);
    }
    let local = LocalKeymaps::default();
    assert_eq!(
        local.child_keys(&global, buf, BindMode::Normal, &[g]),
        keys_of(&[key!('a'), key!('b'), key!('c')])
    );
}

#[test]
fn child_keys_in_extend_mode_list_overrides_and_normal_keys() {
    let [buf, _] = hume_core::fresh_ids();
    let mut global = global_with(BindMode::Normal, &[key!('g'), key!('y')], "normal-y");
    global.bind(
        BindMode::Extend,
        &[key!('g'), key!('x')],
        "extend-x".into(),
        ConfigOrigin::User,
    );
    let local = LocalKeymaps::default();
    assert_eq!(
        local.child_keys(&global, buf, BindMode::Extend, &[key!('g')]),
        keys_of(&[key!('x'), key!('y')])
    );
    assert_eq!(
        local.child_keys(&global, buf, BindMode::Normal, &[key!('g')]),
        keys_of(&[key!('y')])
    );
}
