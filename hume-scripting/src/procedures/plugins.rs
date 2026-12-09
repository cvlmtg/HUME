//! The plugin procedures both script hosts share: declaring and loading a
//! plugin, activating its entries, and rolling a failed body back.
//!
//! ## Activation state machine
//!
//! ```text
//! Declared ──── begin_lazy_activation ────► Loading ──┬──► Loaded
//!                                                     └──► Failed
//!
//! Loaded / Failed / Loading / absent  ──► no activation (begin_lazy_activation answers `None`)
//! ```
//!
//! All plugin activation is synchronous. A host brackets every plugin body
//! with `begin_lazy_activation` and `finish_lazy_activation`, and every
//! manifest with `load_plugin` and `finish_manifest_load`. A body that fails
//! does not fail the run: its failure joins the context's list of failed
//! activations, which `end_session` logs when the run ends.
//! The failure's type `F` is the host's, since the text of a raised value
//! needs the host that raised it.

mod paths;

use std::path::{Path, PathBuf};

use hume_core::Severity;

use crate::attribution::{EntryFile, EntryId, Owner, PluginId};
use crate::host::{EventShape, EventSubject, check_lazy_claim};
use crate::lazy::PluginState;
use crate::plugin_record::{GitRef, LoadCall, Resolution};
use crate::procedures::hooks;
use crate::run_state::{RunState, SessionEnd};
use crate::{BufferVisibility, Rooted};

pub(crate) use paths::path_exists;
use paths::{entry_path, installed_plugin_dir, plugin_dir_for_id};

/// Maximum nesting depth for concurrent inline plugin activations.
///
/// A depth of 16 is unreachable in practice (plugins rarely chain more than
/// 2–3 levels deep) but stops a misconfigured cycle that slipped past the
/// `Loading` guard from recursing until the stack overflows.
pub(crate) const MAX_ACTIVATION_DEPTH: usize = 16;

/// The failure of a body a session's end left open, when the session gave no
/// reason of its own.
const SESSION_ENDED_OPEN: &str = "the session ended with a plugin activation still open";

/// The failures of the activations a run contained, in emission order.
pub(crate) type Failures<F> = Vec<(EntryId, F)>;

/// What a run's end does with the plugin activations and the manifest load
/// the run left open.
pub(crate) enum OpenActivations<F> {
    /// They fail, with the run's own failure when it has one.
    Fail(Option<F>),
    /// They finish as ones whose code returned: the run ended itself and
    /// reported success.
    Load,
}

/// What `load_plugin` leaves the host to do.
pub(crate) enum LoadStep {
    /// Nothing: the plugin is declared, absent, or already resolved.
    Done,
    /// Evaluate this program, which loads the plugin's manifest, and hand
    /// its outcome to [`finish_manifest_load`].
    Manifest(String),
    /// Activate the plugin's main entry now.
    Activate,
}

// ── Declaring ─────────────────────────────────────────────────────────────────

/// The name `declare-plugin!`'s keyword `keyword` decodes under.
///
/// Inside manifest resolution the offending code is the *plugin's*
/// `manifest.scm`, not the user's `init.scm` that the init-eval error prefix
/// will otherwise imply, so name it, and the plugin, explicitly.
pub(crate) fn declare_arg_label(run: &RunState<'_>, keyword: &str) -> String {
    match &run.manifest_resolving {
        Some(id) => format!("{keyword} in manifest.scm for '{id}'"),
        None => keyword.to_owned(),
    }
}

/// Log an `Error` for a `core:` plugin that is absent from the runtime dir.
///
/// For `core:` plugins, absent = typo or broken `HUME_RUNTIME`; PLUM never
/// installs them (they are bundled), so there is no "install and reload" path.
fn log_absent_core(run: &mut RunState<'_>, name: &str, verb: &str) {
    run.log(
        Severity::Error,
        format!(
            "{verb}: unknown core plugin '{name}': not found in runtime dir \
             (typo, or HUME_RUNTIME misconfigured)"
        ),
    );
}

/// Reports the "plugin file absent on disk" outcome, per plugin kind: `core:`
/// plugins go through [`log_absent_core`] (typo or broken `HUME_RUNTIME`,
/// never installed by PLUM); `user/repo` plugins log a softer Info (not yet
/// installed; PLUM will fetch it on `:plum-install-plugins`); a local file
/// has no install step, so its absence is an error.
fn absent_plugin(
    run: &mut RunState<'_>,
    plugin_id: &PluginId,
    name: &str,
    verb: &str,
) -> Result<(), String> {
    match plugin_id {
        PluginId::Core(_) => log_absent_core(run, name, verb),
        PluginId::User { .. } => run.log(
            Severity::Info,
            format!("{verb}: '{name}' not found on disk; install and reload to activate."),
        ),
        PluginId::Local(_) => {
            return Err(format!("local file '{name}' not found beside init.scm"));
        }
    }
    Ok(())
}

/// Records that `plugin_id` is not installed and reports it, unless it was
/// already recorded as absent: both verbs and repeated calls share the one
/// report.
fn mark_absent(
    run: &mut RunState<'_>,
    plugin_id: &PluginId,
    name: &str,
    verb: &str,
) -> Result<(), String> {
    let before = run
        .registries
        .plugin_records
        .resolve(plugin_id, Resolution::Absent)?;
    if before != Some(Resolution::Absent) {
        absent_plugin(run, plugin_id, name, verb)?;
    }
    Ok(())
}

/// `Err` when `entry` was already declared, installed or not, whatever its
/// state since: each entry is declared once.
fn check_not_declared(run: &RunState<'_>, entry: &EntryId, name: &str) -> Result<(), String> {
    if !run.registries.plugin_records.declared(entry) {
        return Ok(());
    }
    Err(if entry.file == EntryFile::main() {
        format!("'{name}' is declared twice; declare each entry once")
    } else {
        format!(
            "'{name}' declares entry '{}' twice; declare each entry once",
            entry.file.as_str()
        )
    })
}

/// `Err` for a command name already taken ([`check_lazy_claim`]), and for a
/// name the declaration lists twice. Typed names fold their case, so both
/// lists are compared folded.
fn check_names_free(
    run: &mut RunState<'_>,
    commands: &[String],
    typed_commands: &[String],
) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for cmd in commands.iter().chain(typed_commands) {
        if !seen.insert(crate::command_name::fold(cmd)) {
            return Err(format!("command '{cmd}' is listed twice"));
        }
        let holder = run.host.commands().command_holder(cmd);
        check_lazy_claim(cmd, holder)?;
    }
    Ok(())
}

/// Declares one lazy entry of the plugin `name`: `entry` names its file
/// (`plugin.scm` by default), and the entry's body is deferred until one of
/// its activation triggers fires. A local plugin (`./file.scm`) is that one
/// file and takes no `entry`. At least one trigger is required, otherwise
/// the entry could never activate. Every list is validated before any state
/// is recorded. Top-level only, so a plugin can never declare another
/// plugin.
///
/// Errors for a second declaration of the entry, a command name that is
/// already taken or listed twice, an event the editor does not know, and an
/// event about a buffer beside a `languages` that limits the entry.
pub(crate) fn declare_plugin(
    run: &mut RunState<'_>,
    name: &str,
    entry: Option<String>,
    commands: Vec<String>,
    typed_commands: Vec<String>,
    events: Vec<String>,
    languages: Vec<String>,
) -> Result<(), String> {
    run.require_top_level()?;
    let plugin_id = PluginId::parse(name)?;
    let entry_file = entry.as_deref().map(EntryFile::parse).transpose()?;
    if plugin_id.is_local() && entry_file.is_some() {
        return Err(format!(
            "'{name}' is a single file; #:entry applies to installed plugins"
        ));
    }
    let entry_id = EntryId::new(
        plugin_id.clone(),
        entry_file.unwrap_or_else(EntryFile::main),
    );

    // A manifest.scm being evaluated by load-plugin! may only declare the
    // plugin it belongs to. Otherwise a manifest for "foo/bar" could declare
    // an unrelated "baz/qux".
    if let Some(expected) = &run.manifest_resolving
        && *expected != plugin_id
    {
        return Err(format!(
            "manifest.scm for '{expected}' must declare '{expected}', not '{name}'"
        ));
    }

    // A plugin that `load-plugin!` already ran for has had its manifest or
    // `plugin.scm` decide its entries. The manifest's own declare is the one
    // exception.
    if run.manifest_resolving.is_none() && run.registries.plugin_records.was_loaded(&plugin_id) {
        return Err(format!(
            "'{name}' comes after its load-plugin!; put declare-plugin! first"
        ));
    }

    check_not_declared(run, &entry_id, name)?;

    let evt_label = declare_arg_label(run, "#:events");
    let evt_shapes: Vec<(&String, EventShape)> = events
        .iter()
        .map(|event| {
            hooks::known_event(run, event)
                .map(|shape| (event, shape))
                .map_err(|e| format!("{evt_label}: {e}"))
        })
        .collect::<Result<_, _>>()?;
    // Setting a buffer to one of the languages loads the entry, before any
    // event about that buffer can reach it.
    if BufferVisibility::limits(&languages) {
        let buffer_events: Vec<&str> = evt_shapes
            .iter()
            .filter(|(_, shape)| shape.subject == EventSubject::Buffer)
            .map(|(event, _)| event.as_str())
            .collect();
        if !buffer_events.is_empty() {
            return Err(format!(
                "'{name}' lists {} in #:events with #:languages: setting one of its \
                 languages loads it before any event about that buffer; drop it from #:events",
                buffer_events.join(", ")
            ));
        }
    }

    // Malformed name (not a collision) → hard error, same rules as
    // define-command!/define-typed-command!.  A name that can't survive
    // quoting is a typo, an editor command's name is lowercase, and a typed
    // name the `:` line can't read back whole could never run. This check is
    // independent of the plugin's on-disk path, so it runs regardless of
    // whether the plugin turns out to be absent.
    commands
        .iter()
        .map(|cmd| crate::command_name::check_mappable(cmd))
        .chain(
            typed_commands
                .iter()
                .map(|cmd| crate::command_name::check_typed(cmd)),
        )
        .collect::<Result<(), _>>()?;
    check_names_free(run, &commands, &typed_commands)?;

    // Hard error: nothing declared at all.
    if commands.is_empty() && typed_commands.is_empty() && events.is_empty() && languages.is_empty()
    {
        return Err(format!(
            "'{name}' declares no activation entries; it could never be activated. \
             Add #:commands/#:typed-commands/#:events/#:languages."
        ));
    }

    let path = entry_path(run.dirs, &entry_id)?;

    // An entry naming a file that is missing from a plugin that is installed
    // is a misconfigured plugin, not a "not installed yet" state. A local file
    // has no entries; its absence is reported by `absent_plugin`.
    // Raised before anything is recorded so a failed declare leaves no trace.
    if path.is_none()
        && !plugin_id.is_local()
        && installed_plugin_dir(&plugin_id, run.dirs)?.is_some()
    {
        return Err(format!(
            "'{name}' has no entry file '{}'",
            entry_id.file.as_str()
        ));
    }

    // When the plugin file is absent on disk, it can never be activated:
    // claiming its names in the editor's registry would leave them claimed
    // with no path to clean them up via unregister_lazy_stubs_of's usual
    // load/fail transition. For user/ plugins, log Info, since absent is
    // expected before :plum-install-plugins. For core: plugins, absent means
    // a typo or broken HUME_RUNTIME; PLUM never installs core: plugins, so
    // it can't catch the error. The plugin is recorded here so PLUM lists it.
    let Some(path) = path else {
        run.registries.plugin_records.note_declared(&entry_id);
        return mark_absent(run, &plugin_id, name, "declare-plugin!");
    };

    // Claimed in the editor's registry only once the plugin is on disk, in
    // the same registry `define-command!`/`define-typed-command!` and native
    // commands live in, so a name `check_names_free` passed is free.
    run.host
        .commands()
        .register_lazy_commands(&entry_id, &commands, &typed_commands)?;

    run.registries.plugin_records.note_declared(&entry_id);
    run.registries
        .lazy_registry
        .declare(entry_id, path, events, languages);

    Ok(())
}

/// The path of the plugin `name`'s main entry if it exists on disk, `None`
/// if absent. Errors for a malformed name.
pub(crate) fn resolve_plugin_path(
    run: &RunState<'_>,
    name: &str,
) -> Result<Option<PathBuf>, String> {
    let plugin_id = PluginId::parse_installed(name)?;
    entry_path(run.dirs, &EntryId::main(plugin_id))
}

// ── Loading ───────────────────────────────────────────────────────────────────

/// `load-plugin!`'s `#:ref`: `None`, or the tag, branch or commit PLUM
/// checks out.
fn git_ref_of(plugin_id: &PluginId, git_ref: Option<String>) -> Result<Option<GitRef>, String> {
    let Some(name) = git_ref else {
        return Ok(None);
    };
    let Some(git_ref) = GitRef::parse(name.clone()) else {
        return Err(format!("#:ref \"{name}\" is not a tag, branch or commit"));
    };
    if matches!(plugin_id, PluginId::Core(_)) {
        return Err(format!(
            "#:ref is for an installed plugin; '{plugin_id}' is bundled with HUME"
        ));
    }
    Ok(Some(git_ref))
}

/// Loads the plugin `name`, storing `config` and `git_ref` unconditionally,
/// replacing any earlier ones, and recording the plugin for PLUM. A plugin
/// that already has a declared entry (declared by the user, loaded before,
/// or evaluated through its manifest) is left as it is. Otherwise the
/// plugin's directory decides: a `manifest.scm` makes it lazy and the step
/// is [`LoadStep::Manifest`] with the program `prepare` makes of its path;
/// with only a `plugin.scm` the main entry is declared and the step is
/// [`LoadStep::Activate`]. A directory with neither file is an error.
///
/// Top-level only: a plugin can never load another plugin, and a manifest
/// being evaluated cannot call it. `prepare` runs before any state changes.
pub(crate) fn load_plugin(
    run: &mut RunState<'_>,
    name: &str,
    config: Rooted,
    git_ref: Option<String>,
    prepare: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<LoadStep, String> {
    run.require_top_level()?;
    if run.manifest_resolving.is_some() {
        return Err(
            "cannot be called from a manifest.scm; a manifest declares its own \
                    plugin with declare-plugin!"
                .to_owned(),
        );
    }
    let plugin_id = PluginId::parse_installed(name)?;
    let git_ref = git_ref_of(&plugin_id, git_ref)?;

    run.registries
        .plugin_records
        .note(&plugin_id, Some(LoadCall { config, git_ref }));

    if run
        .registries
        .plugin_records
        .resolution(&plugin_id)
        .is_some()
        || run.registries.lazy_registry.declares_plugin(&plugin_id)
    {
        return Ok(LoadStep::Done);
    }
    let Some(dir) = installed_plugin_dir(&plugin_id, run.dirs)? else {
        mark_absent(run, &plugin_id, name, "load-plugin!")?;
        return Ok(LoadStep::Done);
    };

    let manifest_path = dir.join("manifest.scm");
    if path_exists(&manifest_path)? {
        let program = prepare(&manifest_path)?;
        run.manifest_resolving = Some(plugin_id);
        // Mirrors `begin_lazy_activation`'s own mark: anything manifest.scm
        // queues (`register-lsp-server!`, a nested activation, …) rolls back
        // with the rest of a failed evaluation (see `finish_manifest_load`).
        run.mark_effects();
        return Ok(LoadStep::Manifest(program));
    }

    let main = EntryId::main(plugin_id);
    if let Some(path) = entry_path(run.dirs, &main)? {
        run.registries
            .lazy_registry
            .declare(main, path, Vec::new(), Vec::new());
        return Ok(LoadStep::Activate);
    }
    Err(format!(
        "'{name}' has neither manifest.scm nor plugin.scm in {}",
        dir.display()
    ))
}

// ── Activating ────────────────────────────────────────────────────────────────

/// Marks `id` `Failed`, which keeps its events and languages from
/// activating it again, and runs the same cleanup `finish_lazy_activation`
/// would on failure: `unregister_lazy_stubs_of` (dead `Lazy` command stub).
///
/// Shared by `begin_lazy_activation`'s two pre-body failure paths (depth
/// limit, a failed `prepare`) and `finish_lazy_activation`'s failure branch.
/// Both leave a `Failed` plugin with no live activation footprint. Command/
/// hook rollback stays out of this helper: `begin_lazy_activation` fails
/// before the body ever runs, so no commands or hooks are registered under
/// this id yet.
fn fail_plugin_activation(run: &mut RunState<'_>, id: &EntryId) {
    run.registries
        .lazy_registry
        .plugins
        .insert(id.clone(), PluginState::Failed);
    run.host.commands().unregister_lazy_stubs_of(id);
}

/// Parses the `(plugin entry-file)` pair `begin_lazy_activation` and
/// `entry_loaded` take into the entry it names.
fn entry_id_of(plugin: &str, entry: Option<String>) -> Result<EntryId, String> {
    let plugin = PluginId::parse(plugin)?;
    let file = entry.as_deref().map(EntryFile::parse).transpose()?;
    Ok(EntryId::new(plugin, file.unwrap_or_else(EntryFile::main)))
}

/// Begins the inline activation of the entry `plugin`/`entry`. If it is
/// `Declared`, transitions it to `Loading`, pushes its body onto the
/// attribution stack, and answers the program `prepare` makes of its path.
/// Answers `None` for the cycle/idempotency guard (Loading/Loaded/Failed/
/// absent), which makes the activation a no-op without error.
///
/// A `prepare` error fails the plugin before the body runs.
pub(crate) fn begin_lazy_activation(
    run: &mut RunState<'_>,
    plugin: &str,
    entry: Option<String>,
    prepare: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<Option<String>, String> {
    let id = entry_id_of(plugin, entry)?;

    let path = match run.registries.lazy_registry.plugins.get(&id) {
        Some(PluginState::Declared { path }) => path.clone(),
        Some(PluginState::Loading | PluginState::Loaded | PluginState::Failed) | None => {
            return Ok(None);
        }
    };

    run.host.permit_plugin_activation(&id)?;

    if run.host.attribution().body_depth() >= MAX_ACTIVATION_DEPTH {
        fail_plugin_activation(run, &id);
        return Err(format!(
            "activation depth limit ({MAX_ACTIVATION_DEPTH}) exceeded \
             (check for circular load-plugin! chains); '{id}' marked Failed"
        ));
    }

    let program = match prepare(&path) {
        Ok(program) => program,
        Err(e) => {
            fail_plugin_activation(run, &id);
            return Err(e);
        }
    };

    run.registries
        .lazy_registry
        .plugins
        .insert(id.clone(), PluginState::Loading);
    run.host.push_body(id);
    run.mark_effects();

    Ok(Some(program))
}

/// Rolls a failed body's footprint back and records `failure`: the entry
/// turns `Failed`, and the commands and hooks it registered are removed.
fn fail_activation_body<F>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    id: EntryId,
    failure: F,
) {
    fail_plugin_activation(run, &id);
    run.host.commands().unregister_commands_registered_in(&id);
    run.registries.hooks.remove_registered_in(&id);
    failures.push((id, failure));
}

/// Ends the body `begin_lazy_activation` pushed: pops it and moves its entry
/// to `Loaded`, or to `Failed` when `failure` is given. Errors when no
/// activation is in progress.
///
/// A failure is recorded in `failures` rather than returned, so a failing
/// plugin never aborts the enclosing run; `end_session`
/// reports it when the run ends.
///
/// On failure the body's footprint is rolled back: the commands and hooks
/// registered while it ran (whoever wrote the code registering them) leave
/// their registries; and `pop_effect_marks` drops its queued effects (key
/// binds, LSP servers, languages), except those already committed by a
/// nested activation. Hooks are removed by the body they were registered in
/// instead of queued as effects because `register-hook!` must mutate the
/// registry immediately: during startup `Editor::init_scripting` still holds
/// the host in a local, so a queued hook effect would be dropped.
pub(crate) fn finish_lazy_activation<F>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    failure: Option<F>,
) -> Result<(), String> {
    // `begin_lazy_activation` pushes the entry and an effect mark together,
    // and this is their only pairing site. An empty stack means no mark of
    // this activation exists either, so it fails before touching the marks.
    // Past that point nothing may short-circuit: an unpopped mark would hide
    // queued effects and leave the entry `Loading`.
    let Some(id) = run.host.pop_body() else {
        return Err("no plugin activation in progress".to_owned());
    };
    run.pop_effect_marks(failure.is_none());

    if let Some(failure) = failure {
        fail_activation_body(run, failures, id, failure);
    } else {
        load_activation_body(run, id);
    }

    Ok(())
}

/// Moves the entry `id`, whose body ended without a failure, to `Loaded`.
fn load_activation_body(run: &mut RunState<'_>, id: EntryId) {
    // Drop any `Lazy` stub the plugin didn't replace via `define-command!`:
    // dead weight once the plugin is Loaded, since its body never runs again.
    run.host.commands().unregister_lazy_stubs_of(&id);
    run.registries
        .lazy_registry
        .plugins
        .insert(id, PluginState::Loaded);
}

/// Fails `bodies`, innermost first, with `reason`: the state a caught error
/// in each leaves through [`finish_lazy_activation`].
pub(crate) fn fail_open_bodies<F: Clone>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    bodies: Vec<EntryId>,
    reason: &F,
) {
    for id in bodies {
        run.pop_effect_marks(false);
        fail_activation_body(run, failures, id, reason.clone());
    }
}

/// Ends the manifest load of the plugin `name`: clears the manifest being
/// resolved and pops the effect mark `load_plugin` pushed, unconditionally,
/// before anything can fail. `failure` is the error the manifest raised. A
/// `manifest.scm` that evaluates without error but never declares its plugin
/// fails with a failure `own` makes of the text, so the mark's effects are
/// committed only for a manifest that evaluated cleanly and declared the
/// plugin.
///
/// On failure, marks the plugin's manifest failed and rolls its entries back
/// to `Failed`, then records the failure as a body's is.
pub(crate) fn finish_manifest_load<F>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    name: &str,
    failure: Option<F>,
    own: impl FnOnce(String) -> F,
) -> Result<(), String> {
    let resolving = run.manifest_resolving.take();
    let declared = resolving
        .as_ref()
        .is_some_and(|id| run.registries.lazy_registry.declares_plugin(id));
    let failure = failure.or_else(|| {
        (!declared).then(|| {
            own(format!(
                "manifest.scm for '{name}' did not declare '{name}': a \
                 manifest.scm must call (declare-plugin! \"{name}\" …) with at least one \
                 activation entry"
            ))
        })
    });
    run.pop_effect_marks(failure.is_none());
    let id = resolving.ok_or_else(|| format!("no manifest is being resolved for '{name}'"))?;

    if let Some(failure) = failure {
        fail_manifest_load(run, failures, id, failure)?;
    }

    Ok(())
}

/// Marks `id`'s manifest failed and rolls its entries back to `Failed`, then
/// records `failure`.
///
/// A manifest declares its entries with `declare-plugin!` calls, some of
/// which may commit before a *later* top-level form in the same file fails.
/// The manifest runs as one program, so rolling its entries back to `Failed`
/// undoes them: a half-evaluated manifest.scm never leaves a live command
/// stub behind for a plugin the user was just told failed to load. The
/// plugin stays in the PLUM list, so PLUM still offers to install/update it.
fn fail_manifest_load<F>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    id: PluginId,
    failure: F,
) -> Result<(), String> {
    run.registries
        .plugin_records
        .resolve(&id, Resolution::ManifestFailed)?;
    for entry in run.registries.lazy_registry.entries_of(&id) {
        fail_plugin_activation(run, &entry);
    }
    failures.push((EntryId::main(id), failure));
    Ok(())
}

/// Ends the session `depth` was taken for, the one order every host's run
/// ends in: the host-neutral state closes, the activations the run left open
/// are settled as `open` says, then the failed ones are reported. Returns the
/// first write the session's read-only scope refused, which the caller makes
/// the run's error when the run returned.
///
/// Open activations that fail do so with `open`'s failure, else the refusal
/// when there is one, else the text of a session that ended with an
/// activation open; `own` makes a failure of a text. `render` is the text of
/// a host's failure.
pub(crate) fn end_session<F: Clone>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    depth: usize,
    open: OpenActivations<F>,
    own: impl Fn(String) -> F,
    render: impl Fn(F) -> String,
) -> Option<String> {
    let SessionEnd {
        open_bodies,
        refusal,
    } = run.close_session(depth);
    match open {
        OpenActivations::Fail(reason) => {
            let reason = reason.or_else(|| refusal.clone().map(&own));
            abandon_open_activations(run, failures, open_bodies, reason, &own);
        }
        OpenActivations::Load => load_open_activations(run, failures, open_bodies, &own),
    }
    report_failed_activations(run, failures, render);
    refusal
}

/// Fails what a run's end left open: `bodies`, the activations still open,
/// innermost first, and the manifest load still open. Their handlers are
/// script code, which a run stopped by its budget never runs. Does nothing
/// when neither holds. The failure is `reason`, else one `own` makes of the
/// text of a session that ended with an activation open.
fn abandon_open_activations<F: Clone>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    bodies: Vec<EntryId>,
    reason: Option<F>,
    own: impl FnOnce(String) -> F,
) {
    if bodies.is_empty() && run.manifest_resolving.is_none() {
        return;
    }
    let reason = reason.unwrap_or_else(|| own(SESSION_ENDED_OPEN.to_owned()));
    fail_open_bodies(run, failures, bodies, &reason);
    if let Some(id) = run.manifest_resolving.take() {
        run.pop_effect_marks(false);
        if let Err(e) = fail_manifest_load(run, failures, id, reason) {
            run.log(Severity::Error, e);
        }
    }
}

/// Finishes what a run that ended itself left open, as code that returned
/// would: `bodies`, innermost first, load with their effects committed, and
/// the manifest load still open ends as [`finish_manifest_load`] ends one
/// that raised nothing.
fn load_open_activations<F>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    bodies: Vec<EntryId>,
    own: impl FnOnce(String) -> F,
) {
    for id in bodies {
        run.pop_effect_marks(true);
        load_activation_body(run, id);
    }
    if let Some(name) = run.manifest_resolving.as_ref().map(ToString::to_string)
        && let Err(e) = finish_manifest_load(run, failures, &name, None, own)
    {
        run.log(Severity::Error, e);
    }
}

/// Logs one Error per failed activation, in the order they failed: a plugin
/// activation contained mid-run never surfaces as the run's own error, so
/// this reports it through the run's messages, whatever entry point the run
/// came from. `render` is the text of a host's failure.
fn report_failed_activations<F>(
    run: &mut RunState<'_>,
    failures: &mut Failures<F>,
    render: impl Fn(F) -> String,
) {
    for (id, failure) in std::mem::take(failures) {
        run.log(
            Severity::Error,
            format!("plugin '{id}' failed to load: {}", render(failure)),
        );
    }
}

/// The owning entry of the *mappable* activation command `name`, as its
/// plugin, its entry file and its id, or `None` if there is none. Used by
/// `call!` to decide whether a mappable-proc miss should trigger inline
/// activation.
///
/// Mappable-only: `call!` resolves a name inside the script VM, where only
/// mappable commands are reachable. Reporting a typed-only stub as
/// activatable here would load the plugin for a lookup that misses again
/// right after and errors: a permanent side effect for a call that could
/// never succeed.
pub(crate) fn lazy_command_owner(
    run: &mut RunState<'_>,
    name: &str,
) -> Option<(String, String, String)> {
    let id = run.host.commands().lazy_mappable_command_owner(name)?;
    Some((
        id.plugin.to_string(),
        id.file.as_str().to_owned(),
        id.to_string(),
    ))
}

/// Whether the body of the entry `plugin`/`entry` has been evaluated
/// successfully.
pub(crate) fn entry_loaded(
    run: &RunState<'_>,
    plugin: &str,
    entry: Option<String>,
) -> Result<bool, String> {
    let id = entry_id_of(plugin, entry)?;
    Ok(matches!(
        run.registries.lazy_registry.plugins.get(&id),
        Some(PluginState::Loaded)
    ))
}

// ── Queries ───────────────────────────────────────────────────────────────────

/// The names of the plugins whose `plugin.scm` entry is in `Loaded` state.
///
/// Derived from `LazyRegistry` so lazy plugins correctly read as not-yet-loaded
/// until their body has been evaluated.
pub(crate) fn loaded_plugins(run: &RunState<'_>) -> Vec<String> {
    run.registries
        .lazy_registry
        .plugins
        .iter()
        .filter(|(id, state)| id.file.is_main() && matches!(state, PluginState::Loaded))
        .map(|(id, _)| id.plugin.to_string())
        .collect()
}

/// Every declared plugin name, `core:*` included. PLUM filters out `core:*`
/// itself where install policy requires it (core plugins are bundled, never
/// installed by PLUM).
pub(crate) fn declared_plugins(run: &RunState<'_>) -> Vec<String> {
    run.registries.plugin_records.plum_names().collect()
}

/// The `#:ref` the last `load-plugin!` of `name` passed. Errors for a
/// malformed name.
pub(crate) fn declared_plugin_ref(
    run: &RunState<'_>,
    name: &str,
) -> Result<Option<String>, String> {
    let plugin_id = PluginId::parse_installed(name)?;
    Ok(run
        .registries
        .plugin_records
        .git_ref(&plugin_id)
        .map(str::to_owned))
}

/// The plugin whose code is running: its body, or a command, hook handler
/// or callback it defined (`RunState::owner`). Errors when no plugin's code
/// is running, since an empty answer would read as "no config passed".
fn calling_plugin<'r>(run: &'r RunState<'_>) -> Result<&'r PluginId, String> {
    match run.owner().as_ref() {
        Owner::Plugin(id) => Ok(&id.plugin),
        Owner::Core | Owner::User => Err("called outside a plugin's code".to_owned()),
    }
}

/// The calling plugin's `#:config` value, `None` if none was passed.
///
/// Its body, eager (`load-plugin!`) or lazy, and every proc it defined read
/// the same config.
pub(crate) fn plugin_config(run: &RunState<'_>) -> Result<Option<Rooted>, String> {
    let plugin = calling_plugin(run)?;
    Ok(run.registries.plugin_records.config(plugin).cloned())
}

/// The directory holding the calling plugin's own files, `None` when the
/// root for that plugin's kind is unset. The calling plugin is
/// [`plugin_config`]'s.
pub(crate) fn plugin_dir(run: &RunState<'_>) -> Result<Option<PathBuf>, String> {
    Ok(plugin_dir_for_id(calling_plugin(run)?, run.dirs))
}
