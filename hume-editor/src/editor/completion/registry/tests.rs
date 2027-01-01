use super::*;

fn script_buffer_entry(name: &str) -> BufferSourceEntry {
    BufferSourceEntry {
        name: name.into(),
        match_kind: MatchKind::Fuzzy,
        priority: 0,
        proc: hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
        resolve: false,
        cancel: None,
        token_chars: crate::editor::completion::TokenChars::new(""),
        visibility: Default::default(),
    }
}

fn script_minibuf_entry(name: &str) -> MinibufSourceEntry {
    MinibufSourceEntry {
        name: name.into(),
        match_kind: MatchKind::Fuzzy,
        body: MinibufBody::Script {
            proc: hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
            cancel: None,
        },
    }
}

#[test]
fn register_buffer_under_a_fresh_name_adds() {
    let mut reg = SourceRegistry::with_defaults();
    let outcome = reg.register_buffer(script_buffer_entry("my-source"));
    assert!(matches!(outcome, RegisterOutcome::Added));
    assert_eq!(reg.buffer.len(), 1);
}

#[test]
fn register_minibuf_under_a_same_name_replaces_in_place() {
    let mut reg = SourceRegistry::with_defaults();
    let id_before = reg
        .minibuf_id_of("path")
        .expect("native path source registered");
    let outcome = reg.register_minibuf(script_minibuf_entry("path"));
    assert!(matches!(outcome, RegisterOutcome::Replaced));
    let id_after = reg.minibuf_id_of("path").expect("still registered");
    assert_eq!(
        id_before, id_after,
        "MinibufSourceId must stay stable across a replace"
    );
    assert!(matches!(
        reg.minibuf_get(id_after).body,
        MinibufBody::Script { .. }
    ));
}

/// A name taken in one namespace is simply unrelated to the same name in
/// the other: `register_buffer`/`register_minibuf` each only ever search
/// their own `Vec`, so there is no cross-namespace collision to refuse.
#[test]
fn the_same_name_in_both_namespaces_registers_two_independent_sources() {
    let mut reg = SourceRegistry::with_defaults();
    let native_path_id = reg
        .minibuf_id_of("path")
        .expect("native path source registered");
    let outcome = reg.register_buffer(script_buffer_entry("path"));
    assert!(matches!(outcome, RegisterOutcome::Added));
    let buffer_path_id = reg.buffer_id_of("path").expect("just registered");

    // The native minibuf "path" source is untouched.
    assert_eq!(reg.minibuf_id_of("path"), Some(native_path_id));
    assert!(matches!(
        reg.minibuf_get(native_path_id).body,
        MinibufBody::NativeDelegated(_)
    ));
    // The new buffer "path" source is its own, separate entry.
    assert_eq!(reg.buffer_get(buffer_path_id).name.as_ref(), "path");
}
