//! `unbind-key!` and prelude macro behavior tests.

use super::*;

// ── unbind-key! ───────────────────────────────────────────────────────────

#[test]
fn unbind_key_queues_unbind_effect() {
    let mut h = host();
    let mut mock = MockHost::new();

    let effects = h
        .eval_source(r#"(unbind-key! 'normal "h")"#, &mut mock)
        .unwrap();

    // Whether 'h' was bound is `Keymap`'s business, not the builtin's;
    // `unbind_sequence_single_key_hides_it` (editor/keymap/tests.rs) owns that.
    use hume_scripting::CanonicalKey;
    use termina::event::{KeyCode, KeyEvent};
    let h_key = CanonicalKey::from(KeyEvent::from(KeyCode::Char('h')));
    assert!(
        matches!(
            effects.as_slice(),
            [Effect::UnbindKey { mode: BindMode::Normal, keys, keymap: hume_scripting::host::KeymapTarget::Global, .. }] if keys.as_slice() == [h_key]
        ),
        "expected one Effect::UnbindKey for 'h'; got: {effects:?}"
    );
}

#[test]
fn unbind_key_invalid_mode_errors() {
    let mut h = host();
    let mut mock = MockHost::new();

    let err = h
        .eval_source(r#"(unbind-key! 'visual "h")"#, &mut mock)
        .unwrap_err();
    assert!(err.contains("mode"), "got: {err}");
}

// ── Prelude macro behavior ────────────────────────────────────────────────────
//
// The prelude defines bind-keys! and unbind-keys! as
// syntax-rules batch wrappers over the underlying single-pair builtins.
// These tests load the two macros via eval_source (as init_scripting does via
// eval_init before init.scm), then exercise each macro.
//
// The expected bindings come from the literal key/cmd pairs
// passed to the macro, not from re-reading the keymap.

#[test]
fn prelude_bind_keys_batch_binds_multiple() {
    use hume_scripting::CanonicalKey;
    use termina::event::{KeyCode, KeyEvent};

    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);
    let effects = h
        .eval_source(
            r#"(bind-keys! 'normal
             ("z z" "move-left")
             ("z l" "move-right"))"#,
            &mut mock,
        )
        .unwrap();

    let z = CanonicalKey::from(KeyEvent::from(KeyCode::Char('z')));
    let l = CanonicalKey::from(KeyEvent::from(KeyCode::Char('l')));

    assert!(
        matches!(
            effects.as_slice(),
            [
                Effect::BindKey { keys: k1, cmd: c1, .. },
                Effect::BindKey { keys: k2, cmd: c2, .. },
            ] if k1.as_slice() == [z, z] && c1 == "move-left"
                && k2.as_slice() == [z, l] && c2 == "move-right"
        ),
        "bind-keys! must expand to one bind per pair, in order; got: {effects:?}"
    );
}

#[test]
fn prelude_unbind_keys_batch_removes_bindings() {
    use hume_scripting::CanonicalKey;
    use termina::event::{KeyCode, KeyEvent};

    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);
    let effects = h
        .eval_source(r#"(unbind-keys! 'normal "h" "l")"#, &mut mock)
        .unwrap();

    let h_key = CanonicalKey::from(KeyEvent::from(KeyCode::Char('h')));
    let l_key = CanonicalKey::from(KeyEvent::from(KeyCode::Char('l')));

    assert!(
        matches!(
            effects.as_slice(),
            [
                Effect::UnbindKey { keys: k1, .. },
                Effect::UnbindKey { keys: k2, .. },
            ] if k1.as_slice() == [h_key] && k2.as_slice() == [l_key]
        ),
        "unbind-keys! must expand to one unbind per key, in order; got: {effects:?}"
    );
}

#[test]
fn prelude_batch_macros_bind_into_a_named_keymap() {
    use hume_scripting::host::KeymapTarget;

    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);
    let effects = h
        .eval_source(
            r#"(bind-keys! 'normal #:keymap "test-keys" ("z" "move-left") ("l" "move-right"))
               (unbind-keys! 'normal #:keymap "test-keys" "h")"#,
            &mut mock,
        )
        .unwrap();

    let named = |target: &KeymapTarget| *target == KeymapTarget::Named("test-keys".into());
    assert!(
        matches!(
            effects.as_slice(),
            [
                Effect::BindKey { cmd: c1, keymap: t1, .. },
                Effect::BindKey { cmd: c2, keymap: t2, .. },
                Effect::UnbindKey { keymap: t3, .. },
            ] if c1 == "move-left" && c2 == "move-right"
                && named(t1) && named(t2) && named(t3)
        ),
        "each batch macro must pass #:keymap to every bind it expands to; got: {effects:?}"
    );
}

/// The prelude loaded as at startup, then `init.scm`: the prelude's macros
/// are available to `init.scm`.
#[test]
fn the_prelude_makes_its_macros_available_to_init_scm() {
    use std::io::Write as _;

    let mut mock = MockHost::new();
    let mut h = prelude_host(&mut mock);

    let dir = tempfile::tempdir().unwrap();
    let init_path = dir.path().join("init.scm");
    let mut f = std::fs::File::create(&init_path).unwrap();
    writeln!(
        f,
        r#"(bind-keys! 'normal ("Q Q" "move-left") ("Q W" "move-right"))"#
    )
    .unwrap();

    assert_eq!(
        mock.registered_cmds
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>(),
        ["insert-register"],
        "the prelude defines insert-register and no other command"
    );

    let effects = h
        .eval_init_file(&init_path, 10_000, &mut mock)
        .expect("init.scm using bind-keys! must succeed after prelude is loaded");

    use hume_scripting::CanonicalKey;
    use termina::event::{KeyCode, KeyEvent};
    let q = CanonicalKey::from(KeyEvent::from(KeyCode::Char('Q')));
    let w = CanonicalKey::from(KeyEvent::from(KeyCode::Char('W')));

    assert!(
        matches!(
            effects.as_slice(),
            [
                Effect::BindKey { keys: k1, cmd: c1, .. },
                Effect::BindKey { keys: k2, cmd: c2, .. },
            ] if k1.as_slice() == [q, q] && c1 == "move-left"
                && k2.as_slice() == [q, w] && c2 == "move-right"
        ),
        "init.scm's bind-keys! must expand via the prelude macro; got: {effects:?}"
    );
}

/// When init.scm uses bind-keys! but the prelude was never loaded, the eval
/// fails with a clear error (macro undefined), not a panic.
#[test]
fn bind_keys_without_prelude_fails_gracefully() {
    let mut h = host();
    let mut mock = MockHost::new();

    // bind-keys! is NOT defined; init.scm uses it directly.
    let err = h
        .eval_source(r#"(bind-keys! 'normal ("z" "move-left"))"#, &mut mock)
        .unwrap_err();

    // The evaluation reports an unbound variable or a similar error; the editor survives.
    assert!(
        !err.is_empty(),
        "using bind-keys! without prelude must return an error"
    );
}
