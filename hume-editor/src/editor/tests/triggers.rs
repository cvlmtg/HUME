// Trigger characters: language and attachment scopes, hook and completion
// kinds, and the completion sources a typed character invokes.

use super::*;
use crate::editor::completion::BufferSourceEntry;
use hume_core::MatchKind;
use hume_core::TriggerListener::{Completion, Hook};
use hume_scripting::TriggerScope;

fn source(name: &str) -> BufferSourceEntry {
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

fn language(name: &str) -> TriggerScope {
    TriggerScope::Language(name.to_string())
}

/// A buffer whose language is `rust`.
fn rust_buffer() -> (crate::editor::Editor, BufferId) {
    let mut ed = editor_from("-[a]>b\n");
    let bid = ed.focused_buffer_id();
    super::language::attach_host(&mut ed, "");
    let rust = ed.state.config.languages.intern("rust");
    ed.set_buffer_language(bid, Some(rust)).expect_open();
    (ed, bid)
}

#[test]
fn a_completion_set_for_an_unknown_source_errors() {
    let (mut ed, _) = rust_buffer();
    let err = ed
        .state
        .set_triggers(Completion("nope".into()), language("rust"), vec!['.'])
        .expect_err("no buffer source named \"nope\"");
    assert!(
        err.contains("no buffer completion source named"),
        "got: {err}"
    );
}

#[test]
fn a_language_set_joins_the_registered_source() {
    let (mut ed, bid) = rust_buffer();
    ed.state
        .config
        .completion_sources
        .register_buffer(source("dot"));
    assert!(ed.state.triggered_by('.', bid).completions.is_empty());

    ed.state
        .set_triggers(Completion("dot".into()), language("rust"), vec!['.'])
        .unwrap();
    let id = ed.state.config.completion_sources.buffer_id_of("dot");
    assert_eq!(
        ed.state.triggered_by('.', bid).completions,
        id.into_iter().collect::<Vec<_>>()
    );
    assert!(ed.state.triggered_by(':', bid).completions.is_empty());

    ed.state
        .set_triggers(Completion("dot".into()), language("python"), vec![':'])
        .unwrap();
    assert!(
        ed.state.triggered_by(':', bid).completions.is_empty(),
        "another language's set does not apply to a rust buffer"
    );
}

#[test]
fn an_empty_set_clears_the_entry() {
    let (mut ed, bid) = rust_buffer();
    ed.state
        .config
        .completion_sources
        .register_buffer(source("dot"));
    ed.state
        .set_triggers(Completion("dot".into()), language("rust"), vec!['.'])
        .unwrap();
    ed.state
        .set_triggers(Completion("dot".into()), language("rust"), Vec::new())
        .unwrap();
    assert!(ed.state.triggered_by('.', bid).completions.is_empty());
}

#[test]
fn re_registering_a_source_keeps_its_triggers() {
    let (mut ed, bid) = rust_buffer();
    let sources = &mut ed.state.config.completion_sources;
    sources.register_buffer(source("dot"));
    ed.state
        .set_triggers(Completion("dot".into()), language("rust"), vec!['.'])
        .unwrap();
    ed.state
        .config
        .completion_sources
        .register_buffer(source("dot"));
    assert_eq!(ed.state.triggered_by('.', bid).completions.len(), 1);
}

#[test]
fn sources_come_back_in_registration_order() {
    let (mut ed, bid) = rust_buffer();
    for name in ["first", "second"] {
        ed.state
            .config
            .completion_sources
            .register_buffer(source(name));
    }
    ed.state
        .set_triggers(Completion("second".into()), language("rust"), vec!['.'])
        .unwrap();
    ed.state
        .set_triggers(Completion("first".into()), language("rust"), vec!['.'])
        .unwrap();
    let names: Vec<String> = ed
        .state
        .triggered_by('.', bid)
        .completions
        .into_iter()
        .map(|id| {
            ed.state
                .config
                .completion_sources
                .buffer_get(id)
                .name
                .to_string()
        })
        .collect();
    assert_eq!(names, ["first", "second"]);
}

#[test]
fn hook_and_completion_sets_of_one_source_are_independent() {
    let (mut ed, bid) = rust_buffer();
    ed.state
        .config
        .completion_sources
        .register_buffer(source("both"));
    ed.state
        .set_triggers(Hook("both".into()), language("rust"), vec!['('])
        .unwrap();
    ed.state
        .set_triggers(Completion("both".into()), language("rust"), vec!['.'])
        .unwrap();

    let fires = |kind_hooks: bool, ch| {
        let triggered = ed.state.triggered_by(ch, bid);
        if kind_hooks {
            triggered
                .hooks
                .iter()
                .map(|h| h.to_string())
                .collect::<Vec<_>>()
        } else {
            triggered
                .completions
                .iter()
                .map(|id| {
                    ed.state
                        .config
                        .completion_sources
                        .buffer_get(*id)
                        .name
                        .to_string()
                })
                .collect()
        }
    };
    assert_eq!(fires(true, '('), ["both"]);
    assert!(fires(true, '.').is_empty());
    assert_eq!(fires(false, '.'), ["both"]);
    assert!(fires(false, '(').is_empty());
}

#[test]
fn a_hook_set_needs_no_registered_source() {
    let (mut ed, bid) = rust_buffer();
    ed.state
        .set_triggers(Hook("listener".into()), language("rust"), vec!['('])
        .unwrap();
    assert_eq!(*ed.state.triggered_by('(', bid).hooks[0], *"listener");
}

#[test]
fn hooks_fire_in_name_order() {
    let (mut ed, bid) = rust_buffer();
    for name in ["zeta", "alpha", "mid"] {
        ed.state
            .set_triggers(Hook(name.into()), language("rust"), vec!['('])
            .unwrap();
    }
    let names: Vec<String> = ed
        .state
        .triggered_by('(', bid)
        .hooks
        .iter()
        .map(|h| h.to_string())
        .collect();
    assert_eq!(names, ["alpha", "mid", "zeta"]);
}

#[test]
fn a_buffer_with_no_language_fires_nothing() {
    let mut ed = editor_from("-[a]>b\n");
    let bid = ed.focused_buffer_id();
    ed.state
        .set_triggers(Hook("listener".into()), language("rust"), vec!['('])
        .unwrap();
    assert!(ed.state.triggered_by('(', bid).hooks.is_empty());
}

/// The hooks and the completion source names `ch` fires in `bid`.
fn fired(ed: &crate::editor::Editor, ch: char, bid: BufferId) -> (Vec<String>, Vec<String>) {
    let triggered = ed.state.triggered_by(ch, bid);
    let sources = &ed.state.config.completion_sources;
    (
        triggered.hooks.iter().map(|h| h.to_string()).collect(),
        triggered
            .completions
            .iter()
            .map(|id| sources.buffer_get(*id).name.to_string())
            .collect(),
    )
}

#[test]
fn an_every_buffer_set_fires_with_a_language_and_with_none() {
    let plain = editor_from("-[a]>b\n");
    let bid = plain.focused_buffer_id();
    for (mut ed, bid) in [(plain, bid), rust_buffer()] {
        ed.state
            .config
            .completion_sources
            .register_buffer(source("paths"));
        for listener in [Hook("help".into()), Completion("paths".into())] {
            ed.state
                .set_triggers(listener, TriggerScope::EveryBuffer, vec!['/'])
                .unwrap();
        }
        assert_eq!(
            fired(&ed, '/', bid),
            (vec!["help".to_owned()], vec!["paths".to_owned()])
        );
        assert_eq!(fired(&ed, 'x', bid), (vec![], vec![]));
    }
}

#[test]
fn an_every_buffer_set_joins_the_languages_own_and_fires_each_listener_once() {
    let (mut ed, bid) = rust_buffer();
    for name in ["paths", "words"] {
        ed.state
            .config
            .completion_sources
            .register_buffer(source(name));
    }
    for (listener, scope, chars) in [
        (Completion("paths".into()), TriggerScope::EveryBuffer, "/"),
        (Completion("paths".into()), language("rust"), "/("),
        (Completion("words".into()), language("rust"), "/"),
    ] {
        ed.state
            .set_triggers(listener, scope, chars.chars().collect())
            .unwrap();
    }
    assert_eq!(fired(&ed, '/', bid).1, ["paths", "words"]);
    assert_eq!(fired(&ed, '(', bid).1, ["paths"]);
}

#[test]
fn clearing_an_every_buffer_set_keeps_the_languages_own() {
    let (mut ed, bid) = rust_buffer();
    for (scope, chars) in [
        (TriggerScope::EveryBuffer, vec!['/']),
        (language("rust"), vec!['(']),
        (TriggerScope::EveryBuffer, vec![]),
    ] {
        ed.state
            .set_triggers(Hook("help".into()), scope, chars)
            .unwrap();
    }
    assert_eq!(fired(&ed, '/', bid).0, Vec::<String>::new());
    assert_eq!(fired(&ed, '(', bid).0, ["help"]);
}
