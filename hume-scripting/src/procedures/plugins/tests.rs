use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::*;
use crate::attribution::Owner;
use crate::procedures::commands::leave_command;
use crate::read_only_host::ReadOnlySession;
use crate::testing::test_support::RunHarness;

fn main_entry(plugin: &str) -> EntryId {
    EntryId::main(PluginId::parse(plugin).unwrap())
}

fn path_text(path: &Path) -> Result<String, String> {
    Ok(path.to_string_lossy().into_owned())
}

/// A harness whose registry holds the main entry of `plugin` in `state`.
fn harness_with(plugin: &str, state: PluginState) -> RunHarness {
    let mut harness = RunHarness::new();
    harness
        .registries
        .lazy_registry
        .plugins
        .insert(main_entry(plugin), state);
    harness
}

fn state_of<'a>(harness: &'a RunHarness, plugin: &str) -> Option<&'a PluginState> {
    harness
        .registries
        .lazy_registry
        .plugins
        .get(&main_entry(plugin))
}

#[test]
fn beginning_a_declared_entry_gives_its_path_and_opens_its_body() {
    let path = PathBuf::from("plugins/p/plugin.scm");
    let mut harness = harness_with("core:p", PluginState::Declared { path: path.clone() });

    let begun = begin_lazy_activation(
        &mut harness.run(),
        "core:p",
        Some("plugin.scm".to_owned()),
        path_text,
    );

    assert_eq!(begun, Ok(Some(path.to_string_lossy().into_owned())));
    assert!(matches!(
        state_of(&harness, "core:p"),
        Some(PluginState::Loading)
    ));
    assert_eq!(harness.attribution.len(), 1);
}

/// The depth cap is exclusive: one body below it still opens.
#[test]
fn an_entry_begins_one_body_below_the_depth_cap() {
    let path = PathBuf::from("plugins/ok/plugin.scm");
    let mut harness = harness_with("core:ok", PluginState::Declared { path });
    for _ in 0..MAX_ACTIVATION_DEPTH - 1 {
        harness.push_body(main_entry("core:dummy"));
    }

    let begun = begin_lazy_activation(&mut harness.run(), "core:ok", None, path_text);

    assert!(matches!(begun, Ok(Some(_))), "{begun:?}");
    assert!(matches!(
        state_of(&harness, "core:ok"),
        Some(PluginState::Loading)
    ));
}

/// A plugin body still open when the `call!` frame below it ends has lost
/// its handler, and fails.
#[test]
fn leaving_a_call_with_a_body_open_above_it_fails_that_body() {
    let id = main_entry("core:open");
    let mut harness = harness_with("core:open", PluginState::Loading);
    let mut failures = Vec::new();
    {
        let mut run = harness.run();
        let depth = run.host.enter_call(Rc::new(Owner::User));
        run.host.push_body(id.clone());
        run.mark_effects();

        leave_command(&mut run, &mut failures, depth, |text| text);

        assert_eq!(run.host.attribution().len(), depth);
    }
    let failed: Vec<&EntryId> = failures.iter().map(|(id, _)| id).collect();
    assert_eq!(failed, [&id]);
    assert!(matches!(
        state_of(&harness, "core:open"),
        Some(PluginState::Failed)
    ));
}

#[test]
fn end_session_returns_the_first_write_the_read_only_scope_refused() {
    let mut harness = RunHarness::new();
    let mut run = harness.read_only_run(ReadOnlySession::Rendering);
    let depth = run.open_session();
    assert!(run.check_write().is_err());

    let mut failures: Vec<(EntryId, String)> = Vec::new();
    let refusal = end_session(
        &mut run,
        &mut failures,
        depth,
        OpenActivations::Fail(None),
        |text| text,
        |failure| failure,
    );

    assert_eq!(
        refusal.as_deref(),
        Some("the editor cannot be changed while rendering")
    );
}
