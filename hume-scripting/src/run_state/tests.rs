use super::*;
use crate::testing::test_support::RunHarness;
use crate::types::Effect;
use hume_core::Severity;

// ── Mode discriminant ─────────────────────────────────────────────────────

/// `mode()` derives the correct `EvalMode` for all four `(session,
/// attribution)` states. The expected variants come from the truth table in
/// `EvalMode`'s doc.
#[test]
fn mode_derives_from_session_and_attribution() {
    use crate::attribution::PluginId;

    let plugin = || EntryId::main(PluginId::parse("core:test-plugin").unwrap());
    let mut h = RunHarness::new();
    assert_eq!(h.init_run().mode(), EvalMode::Init);
    assert_eq!(h.run().mode(), EvalMode::Command);

    let mut run = h.init_run();
    run.begin_body(plugin());
    assert_eq!(run.mode(), EvalMode::PluginLoad);
    let mut run = h.activation_run();
    run.begin_body(plugin());
    assert_eq!(run.mode(), EvalMode::PluginActivation);
}

/// A registration ranks as the plugin's inside a plugin body, whoever made
/// the body run, and otherwise as made on the session's behalf, inside a
/// `call!`ed command too.
#[test]
fn registration_origin_follows_the_body_or_the_sessions_behalf() {
    use crate::attribution::{Owner, PluginId, Provenance};
    use hume_core::ConfigOrigin;

    let plugin = EntryId::main(PluginId::parse("core:test-plugin").unwrap());
    let plugin_owner = || Rc::new(Owner::Plugin(plugin.clone()));
    let mut h = RunHarness::new();

    assert_eq!(h.init_run().registration_origin(), ConfigOrigin::User);
    assert_eq!(
        h.run_as(Provenance::own(Owner::Core)).registration_origin(),
        ConfigOrigin::Bundled
    );
    assert_eq!(
        h.run_as(Provenance::own(Owner::Plugin(plugin.clone())))
            .registration_origin(),
        ConfigOrigin::Plugin
    );
    assert_eq!(
        h.run_as(Provenance::invoked_by_user(plugin_owner()))
            .registration_origin(),
        ConfigOrigin::User
    );

    let mut run = h.run_as(Provenance::invoked_by_user(plugin_owner()));
    run.host.enter_call(plugin_owner());
    assert_eq!(run.registration_origin(), ConfigOrigin::User);

    run.begin_body(plugin.clone());
    run.host.enter_call(Rc::new(Owner::User));
    assert_eq!(run.registration_origin(), ConfigOrigin::Plugin);
}

// ── log helper ────────────────────────────────────────────────────────────

/// A run's `log` appends to the messages its host holds.
#[test]
fn log_pushes_to_pending_messages() {
    let mut h = RunHarness::new();
    {
        let mut ctx = h.init_run();
        ctx.log(Severity::Info, "hello".into());
        ctx.log(Severity::Warning, "world".into());
    }
    assert_eq!(h.messages.len(), 2);
    assert_eq!(h.messages[0].0, Severity::Info);
    assert_eq!(h.messages[1].0, Severity::Warning);
}

// ── Effect commit/rollback ────────────────────────────────────────────────

fn test_entry(plugin: &str) -> EntryId {
    EntryId::main(crate::attribution::PluginId::parse(plugin).unwrap())
}

/// A body that succeeds commits every entry pushed since it began, and leaves
/// anything pushed before it untouched.
#[test]
fn a_body_that_succeeds_commits_what_it_queued() {
    let mut h = RunHarness::new();
    {
        let mut ctx = h.run();
        ctx.queue(Effect::GrammarSweep("before".into()));
        ctx.begin_body(test_entry("core:b"));
        ctx.queue(Effect::GrammarSweep("after".into()));
        ctx.end_body(true).expect("the body is open");
    }
    assert!(
        !h.effects[0].committed,
        "entry pushed before the mark must stay uncommitted"
    );
    assert!(
        h.effects[1].committed,
        "entry pushed after the mark must be committed on success"
    );
}

/// Nested bodies: A1 outside any body, B begins, B1, C begins inside B,
/// C1/C2, C succeeds, B2, B fails. B's own entries (B1, B2) are dropped but
/// C1/C2, committed by the body that finished inside B, survive B's
/// failure in their original order, alongside untouched A1.
#[test]
fn a_body_that_fails_keeps_what_a_nested_body_committed_in_order() {
    let mut h = RunHarness::new();
    {
        let mut ctx = h.run();
        ctx.queue(Effect::GrammarSweep("a1".into()));
        ctx.begin_body(test_entry("core:b"));
        ctx.queue(Effect::GrammarSweep("b1".into()));
        ctx.begin_body(test_entry("core:c"));
        ctx.queue(Effect::GrammarSweep("c1".into()));
        ctx.queue(Effect::GrammarSweep("c2".into()));
        ctx.end_body(true).expect("C is open");
        ctx.queue(Effect::GrammarSweep("b2".into()));
        ctx.end_body(false).expect("B is open");
    }
    let names: Vec<&str> = h
        .effects
        .iter()
        .map(|e| match &e.effect {
            Effect::GrammarSweep(name) => name.as_str(),
            other => panic!("expected GrammarSweep, got {other:?}"),
        })
        .collect();
    assert_eq!(
        names,
        vec!["a1", "c1", "c2"],
        "b1/b2 must be dropped, c1/c2 kept in original order, a1 untouched"
    );
    assert!(!h.effects[0].committed, "a1 was never inside a mark");
    assert!(
        h.effects[1].committed && h.effects[2].committed,
        "c1/c2 stay committed"
    );
}
