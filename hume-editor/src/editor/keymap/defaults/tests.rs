use super::super::{Keymap, WalkResult};
use super::{default_insert_keymap, default_normal_keymap};
use hume_scripting::CanonicalKey;
use termina::event::{KeyCode, Modifiers};

#[test]
fn no_match() {
    let trie = default_normal_keymap();
    // `~` is not bound.
    assert!(trie.walk(&[key!('~')]).is_none());
    // `m` + `z` is not a valid text object sequence.
    assert!(trie.walk(&[key!('m'), key!('z')]).is_none());
    // A leaf binding hides every longer sequence under it.
    assert!(matches!(
        trie.walk(&[key!('h'), key!('j')]),
        Some(WalkResult::NoMatch)
    ));
}

#[test]
fn m_u_and_m_shift_u_walk_the_selection_history() {
    let trie = default_normal_keymap();
    assert!(
        matches!(trie.walk(&[key!('m'), key!('u')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "undo-selection-change")
    );
    assert!(
        matches!(trie.walk(&[key!('m'), key!('U')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "redo-selection-change")
    );
}

// ── Insert keymap ─────────────────────────────────────────────────────────

#[test]
fn insert_char_is_no_match() {
    // Regular characters are NOT in the insert trie; they fall through
    // to the char-insertion handler in the dispatcher.
    let trie = default_insert_keymap();
    assert!(trie.walk(&[key!('a')]).is_none());
    assert!(trie.walk(&[key!('z')]).is_none());
}

#[test]
fn ctrl_bindings_in_normal_keymap() {
    let trie = default_normal_keymap();
    assert!(
        matches!(trie.walk(&[key!(Ctrl + 'c')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "cancel-pipe"),
        "Ctrl-c should map to cancel-pipe"
    );
    assert!(
        matches!(trie.walk(&[key!(Ctrl + 'r')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "redo"),
        "Ctrl-r should map to redo"
    );
    assert!(
        matches!(trie.walk(&[key!(Ctrl + 'x')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "select-line"),
        "Ctrl-x should map to select-line"
    );
    // Ctrl-e flips anchor↔head and works on legacy terminals (0x05 control byte).
    assert!(
        matches!(trie.walk(&[key!(Ctrl + 'e')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "flip-selections"),
        "Ctrl-e should map to flip-selections"
    );
    // Ctrl-w is unbound (kitty one-shot extend via strip-CONTROL).
    assert!(
        trie.walk(&[key!(Ctrl + 'w')]).is_none(),
        "Ctrl-w must be unbound: pane prefix is Ctrl-p"
    );
    // Ctrl-p is the pane prefix (Interior node).
    assert!(
        matches!(trie.walk(&[key!(Ctrl + 'p')]), Some(WalkResult::Interior)),
        "Ctrl-p must be the pane prefix Interior node"
    );
    // Ctrl-/ → search-selection (kitty-only).
    assert!(
        matches!(trie.walk(&[key!(Ctrl + '/')]), Some(WalkResult::Leaf(ref cmd)) if &*cmd.name == "search-selection"),
        "Ctrl-/ should map to search-selection"
    );
    // Legacy terminals encode Ctrl-/ as Ctrl-'7' (control byte 0x1F), which must
    // stay unbound rather than accidentally aliasing to search-selection.
    assert!(
        trie.walk(&[key!(Ctrl + '7')]).is_none(),
        "Ctrl-7 must be unbound: Ctrl-/ is kitty-only, no legacy alias"
    );
}

/// Explicit Ctrl-x/X must carry force_extend=true; scroll and jump bindings must not.
#[test]
fn force_extend_flags_are_correct() {
    let trie = default_normal_keymap();

    let Some(WalkResult::Leaf(cx)) = trie.walk(&[key!(Ctrl + 'x')]) else {
        panic!()
    };
    assert!(
        cx.force_extend,
        "Ctrl-x (call! \"select-line\") must have force_extend=true"
    );

    let Some(WalkResult::Leaf(cx_upper)) = trie.walk(&[key!(Ctrl + 'X')]) else {
        panic!()
    };
    assert!(
        cx_upper.force_extend,
        "Ctrl-X (call! \"select-line-backward\") must have force_extend=true"
    );

    let Some(WalkResult::Leaf(cd)) = trie.walk(&[key!(Ctrl + 'd')]) else {
        panic!()
    };
    assert!(
        !cd.force_extend,
        "Ctrl-d (call! \"half-page-down\") must have force_extend=false"
    );

    let Some(WalkResult::Leaf(cu)) = trie.walk(&[key!(Ctrl + 'u')]) else {
        panic!()
    };
    assert!(
        !cu.force_extend,
        "Ctrl-u (call! \"half-page-up\") must have force_extend=false"
    );

    let Some(WalkResult::Leaf(co)) = trie.walk(&[key!(Ctrl + 'o')]) else {
        panic!()
    };
    assert!(
        !co.force_extend,
        "Ctrl-o (call! \"jump-backward\") must have force_extend=false"
    );
}

#[test]
fn essential_keys_are_bound() {
    let trie = default_normal_keymap();
    // Spot-check a set of keys that would be ambiguous if duplicated.
    let must_be_bound = [
        key!('h'),
        key!('j'),
        key!('k'),
        key!('l'),
        key!('w'),
        key!('W'),
        key!('b'),
        key!('B'),
        key!('d'),
        key!('c'),
        key!('y'),
        key!('u'),
        key!('i'),
        key!('a'),
        key!('o'),
        key!('O'),
        key!('x'),
        key!('X'),
        key!('p'),
        key!('P'),
        key!('f'),
        key!('t'),
        key!('F'),
        key!('T'),
        key!('r'),
        key!('e'),
        key!(';'),
        key!(','),
        key!(Ctrl + 'r'),
        key!(Ctrl + 'x'),
        key!(Ctrl + 'o'),
        key!(Ctrl + 'i'),
        key!(Tab),
        key!(Ctrl + 'p'), // pane prefix (Interior)
        key!(Ctrl + 'e'), // flip-selections
    ];
    for k in must_be_bound {
        assert!(
            !trie.walk(&[k]).is_none(),
            "key {:?} unexpectedly unbound in normal keymap",
            k
        );
    }
}

// ── Kitty-only default binds ──────────────────────────────────────────────

#[test]
fn default_keymap_omits_kitty_only_binds() {
    let km = Keymap::default();
    // Ctrl-; and Ctrl-, must NOT be present in the legacy-accurate default
    // trie. They are installed by apply_kitty_defaults only when the kitty
    // probe succeeds.
    assert!(
        km.normal.walk(&[key!(Ctrl + ';')]).is_none(),
        "Ctrl-; must be unbound in default keymap (legacy mode)"
    );
    assert!(
        km.normal.walk(&[key!(Ctrl + ',')]).is_none(),
        "Ctrl-, must be unbound in default keymap (legacy mode)"
    );
    // The plain-key counterparts remain bound regardless of kitty mode.
    assert!(
        matches!(km.normal.walk(&[key!(';')]), Some(WalkResult::Leaf(ref c)) if &*c.name == "collapse-and-exit-extend")
    );
    assert!(
        matches!(km.normal.walk(&[key!(',')]), Some(WalkResult::Leaf(ref c)) if &*c.name == "keep-primary-selection")
    );
}

// ── `g`/`z` trie contents ───────────────────────────────────────────────────

/// `g` holds only goto motions: the line gotos plus every structural kind,
/// reachable as `g <key>`/`g <KEY>` (next/prev). It holds no picker or rename
/// keys; those live under `z`/`G` (`core:pickers`/`core:lsp`, not native).
#[test]
fn goto_trie_holds_real_gotos_and_structural_navigation() {
    let trie = default_normal_keymap();
    let must_resolve: &[(CanonicalKey, &str)] = &[
        (key!('g'), "goto-buffer-start"),
        (key!('e'), "goto-buffer-end"),
        (key!('h'), "goto-line-start"),
        (key!('l'), "goto-line-end"),
        (key!('s'), "goto-first-nonblank"),
        (key!('w'), "goto-word"),
        (key!('W'), "add-selection-at-word"),
        (key!('f'), "goto-next-function"),
        (key!('F'), "goto-prev-function"),
        (key!('t'), "goto-next-class"),
        (key!('T'), "goto-prev-class"),
        (key!('a'), "goto-next-argument"),
        (key!('A'), "goto-prev-argument"),
        (key!('c'), "goto-next-comment"),
        (key!('C'), "goto-prev-comment"),
        (key!('u'), "goto-next-test"),
        (key!('U'), "goto-prev-test"),
        (key!('v'), "goto-next-value"),
        (key!('V'), "goto-prev-value"),
        (key!('x'), "goto-next-tag"),
        (key!('X'), "goto-prev-tag"),
    ];
    for (k, name) in must_resolve {
        match trie.walk(&[key!('g'), *k]) {
            Some(WalkResult::Leaf(ref cmd)) => {
                assert_eq!(&*cmd.name, *name, "g + {:?} should map to {:?}", k, name)
            }
            _ => panic!("g + {:?} should be a leaf bound to {:?}", k, name),
        }
    }
    // Reserved for core:pickers (`z f`/`z b`/`z m`) and core:lsp (`G R`).
    for reserved in [key!('b'), key!('m'), key!('r')] {
        assert!(
            trie.walk(&[key!('g'), reserved]).is_none(),
            "g + {:?} must be unbound in the native trie: it's a plugin key",
            reserved
        );
    }
}

/// `H` is `core:pickers`' command palette key.
#[test]
fn h_is_unbound_in_the_native_trie() {
    assert!(default_normal_keymap().walk(&[key!('H')]).is_none());
}

/// The native `z` trie: directional viewport keys and the fold keys, `zb`
/// freed for `core:pickers` (not asserted here: that's a plugin bind, not
/// native).
#[test]
fn view_trie_is_directional_and_frees_vims_initials() {
    let trie = default_normal_keymap();
    let bound = [
        (key!('z'), "view-cursor-center"),
        (key!('k'), "view-cursor-top"),
        (key!('j'), "view-cursor-bottom"),
        (key!('t'), "fold-toggle"),
        (key!('o'), "fold-open"),
        (key!('c'), "fold-close"),
        (key!('O'), "fold-open-all"),
        (key!('C'), "fold-close-all"),
    ];
    for (key, name) in bound {
        assert!(
            matches!(trie.walk(&[key!('z'), key]), Some(WalkResult::Leaf(ref c)) if &*c.name == name),
            "z {key:?} runs {name}"
        );
    }
    assert!(
        trie.walk(&[key!('z'), key!('b')]).is_none(),
        "z b must be unbound in the native trie"
    );
}

#[test]
fn apply_kitty_defaults_binds_kitty_only_keys() {
    let mut km = Keymap::default();
    km.apply_kitty_defaults();
    let Some(WalkResult::Leaf(c)) = km.normal.walk(&[key!(Ctrl + ';')]) else {
        panic!("Ctrl-; should bind to collapse-to-anchor-and-exit-extend");
    };
    assert_eq!(&*c.name, "collapse-to-anchor-and-exit-extend");
    let Some(WalkResult::Leaf(c)) = km.normal.walk(&[key!(Ctrl + ',')]) else {
        panic!("Ctrl-, should bind to remove-primary-selection");
    };
    assert_eq!(&*c.name, "remove-primary-selection");
    let Some(WalkResult::Leaf(c)) = km.normal.walk(&[key!(Tab)]) else {
        panic!("Tab should bind to pane-focus-next under kitty defaults");
    };
    assert_eq!(&*c.name, "pane-focus-next");
    let Some(WalkResult::Leaf(c)) = km.normal.walk(&[key!(BackTab)]) else {
        panic!("Shift-Tab should bind to pane-focus-prev under kitty defaults");
    };
    assert_eq!(&*c.name, "pane-focus-prev");
}

#[test]
fn pane_focus_prev_is_ctrl_p_shift_p_and_shift_tab_needs_kitty() {
    let trie = default_normal_keymap();
    let Some(WalkResult::Leaf(c)) = trie.walk(&[key!(Ctrl + 'p'), key!('P')]) else {
        panic!("Ctrl-p P should bind to pane-focus-prev");
    };
    assert_eq!(&*c.name, "pane-focus-prev");
    assert!(trie.walk(&[key!(BackTab)]).is_none());
}

#[test]
fn ctrl_p_layout_keys_bind_the_pane_layout_commands() {
    let trie = default_normal_keymap();
    for (second, name) in [
        (key!('>'), "pane-grow-width"),
        (key!('<'), "pane-shrink-width"),
        (key!('+'), "pane-grow-height"),
        (key!('-'), "pane-shrink-height"),
        (key!('='), "pane-equalize"),
        (key!('z'), "pane-zoom"),
    ] {
        let Some(WalkResult::Leaf(c)) = trie.walk(&[key!(Ctrl + 'p'), second]) else {
            panic!("Ctrl-p {second:?} should bind to {name}");
        };
        assert_eq!(&*c.name, name);
    }
}
