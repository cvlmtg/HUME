//! The plugin procedures: declaring and loading a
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

mod paths;

use std::path::{Path, PathBuf};

use hume_core::Severity;

use crate::attribution::{EntryFile, EntryId, Opened, Owner, PluginId};
use crate::host::{CommandWrites, EventShape, EventSubject, check_lazy_claim};
use crate::lazy::PluginState;
use crate::plugin_record::{GitRef, LoadCall, Resolution};
use crate::procedures::hooks;
use crate::run_state::{EffectMark, RunState, SessionEnd};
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
pub(crate) type Failures = Vec<(EntryId, String)>;

/// What a run's end does with the plugin activations and the manifest load
/// the run left open.
pub(crate) enum OpenActivations {
    /// They fail, with the run's own failure when it has one.
    Fail(Option<String>),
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
    match run.resolving_manifest() {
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
        let holder = run.host.read().commands().command_holder(cmd);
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
    if let Some(expected) = run.resolving_manifest()
        && *expected != plugin_id
    {
        return Err(format!(
            "manifest.scm for '{expected}' must declare '{expected}', not '{name}'"
        ));
    }

    // A plugin that `load-plugin!` already ran for has had its manifest or
    // `plugin.scm` decide its entries. The manifest's own declare is the one
    // exception.
    if run.resolving_manifest().is_none() && run.registries.plugin_records.was_loaded(&plugin_id) {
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
        .write()?
        .commands()
        .register_lazy_commands(&entry_id, &commands, &typed_commands)?;

    run.registries.plugin_records.note_declared(&entry_id);
    run.registries
        .lazy_registry
        .declare(entry_id, path, events, languages);

    Ok(())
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
/// is [`LoadStep::Manifest`] with its path as text; with only a `plugin.scm`
/// the main entry is declared and the step is [`LoadStep::Activate`]. A
/// directory with neither file is an error.
///
/// Top-level only: a plugin can never load another plugin, and a manifest
/// being evaluated cannot call it. A manifest path that is not UTF-8 is
/// refused before any state changes.
pub(crate) fn load_plugin(
    run: &mut RunState<'_>,
    name: &str,
    config: Rooted,
    git_ref: Option<String>,
) -> Result<LoadStep, String> {
    run.require_top_level()?;
    if run.resolving_manifest().is_some() {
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
        let program = path_text(&manifest_path)?;
        // Anything manifest.scm queues (`register-lsp-server!`, a nested
        // activation, …) rolls back with the rest of a failed evaluation
        // (see `finish_manifest_load`).
        run.begin_manifest(plugin_id);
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
    activation_commands(run).unregister_lazy_stubs_of(id);
}

/// The editor's commands, for an activation to drop its stubs and roll
/// back its commands. The write gate admits them: an activation begins
/// only while the session may change the editor (`begin_lazy_activation`
/// asks first), and no read-only scope opens around a body.
fn activation_commands<'r>(run: &'r mut RunState<'_>) -> &'r mut dyn CommandWrites {
    run.host
        .write()
        .expect("an activation runs only while the session may change the editor")
        .commands()
}

/// Parses the `(plugin entry-file)` pair `begin_lazy_activation` and
/// `entry_loaded` take into the entry it names.
fn entry_id_of(plugin: &str, entry: Option<String>) -> Result<EntryId, String> {
    let plugin = PluginId::parse(plugin)?;
    let file = entry.as_deref().map(EntryFile::parse).transpose()?;
    Ok(EntryId::new(plugin, file.unwrap_or_else(EntryFile::main)))
}

/// `path` as the text the Scheme of `editor.scm` loads it by.
fn path_text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("plugin path is not UTF-8 text: {}", path.display()))
}

/// Begins the inline activation of the entry `plugin`/`entry`. If it is
/// `Declared`, transitions it to `Loading`, pushes its body onto the
/// attribution stack, and answers its path as text.
/// Answers `None` for the cycle/idempotency guard (Loading/Loaded/Failed/
/// absent), which makes the activation a no-op without error.
///
/// A path that is not UTF-8 fails the plugin before the body runs.
pub(crate) fn begin_lazy_activation(
    run: &mut RunState<'_>,
    plugin: &str,
    entry: Option<String>,
) -> Result<Option<String>, String> {
    let id = entry_id_of(plugin, entry)?;

    let path = match run.registries.lazy_registry.plugins.get(&id) {
        Some(PluginState::Declared { path }) => path.clone(),
        Some(PluginState::Loading | PluginState::Loaded | PluginState::Failed) | None => {
            return Ok(None);
        }
    };

    run.host.permit_plugin_activation()?;

    if run.host.attribution().body_depth() >= MAX_ACTIVATION_DEPTH {
        fail_plugin_activation(run, &id);
        return Err(format!(
            "activation depth limit ({MAX_ACTIVATION_DEPTH}) exceeded \
             (check for circular load-plugin! chains); '{id}' marked Failed"
        ));
    }

    let program = match path_text(&path) {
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
    run.begin_body(id);

    Ok(Some(program))
}

/// Rolls a failed body's footprint back and records `failure`: the entry
/// turns `Failed`, and the commands and hooks it registered are removed.
fn fail_activation_body(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    id: EntryId,
    failure: String,
) {
    fail_plugin_activation(run, &id);
    activation_commands(run).unregister_commands_registered_in(&id);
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
/// their registries; and `RunState::settle` drops its queued effects (key
/// binds, LSP servers, languages), except those already committed by a
/// nested activation. Hooks are removed by the body they were registered in
/// instead of queued as effects because `register-hook!` must mutate the
/// registry immediately: during startup `Editor::init_scripting` still holds
/// the host in a local, so a queued hook effect would be dropped.
pub(crate) fn finish_lazy_activation(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    failure: Option<String>,
) -> Result<(), String> {
    let Some(id) = run.end_body(failure.is_none()) else {
        return Err("no plugin activation in progress".to_owned());
    };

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
    activation_commands(run).unregister_lazy_stubs_of(&id);
    run.registries
        .lazy_registry
        .plugins
        .insert(id, PluginState::Loaded);
}

/// Fails `opened`, innermost first, with `reason`: the state a caught error
/// in each leaves through [`finish_lazy_activation`] or
/// [`finish_manifest_load`].
pub(crate) fn fail_opened(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    opened: Vec<Opened>,
    reason: &str,
) {
    for opened in opened {
        match opened {
            Opened::Body(id, mark) => {
                run.settle(mark, false);
                fail_activation_body(run, failures, id, reason.to_owned());
            }
            Opened::Manifest(plugin, mark) => {
                run.settle(mark, false);
                if let Err(e) = fail_manifest_load(run, failures, plugin, reason.to_owned()) {
                    run.log(Severity::Error, e);
                }
            }
        }
    }
}

/// Ends the manifest load of the plugin `name` that [`load_plugin`] began.
/// `failure` is the error the manifest raised. Errors, changing nothing,
/// when no manifest is open.
pub(crate) fn finish_manifest_load(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    name: &str,
    failure: Option<String>,
) -> Result<(), String> {
    let Some((plugin, mark)) = run.host.pop_manifest() else {
        return Err(format!("no manifest is being resolved for '{name}'"));
    };
    end_manifest(run, failures, plugin, mark, name, failure)
}

/// Settles the manifest load of `plugin`, named `name` by the script, whose
/// effects start at `mark`. A `manifest.scm` that evaluates without error
/// but never declares its plugin fails too, so its effects are committed
/// only for a manifest that evaluated cleanly and declared the plugin.
///
/// On failure, marks the plugin's manifest failed and rolls its entries back
/// to `Failed`, then records the failure as a body's is.
fn end_manifest(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    plugin: PluginId,
    mark: EffectMark,
    name: &str,
    failure: Option<String>,
) -> Result<(), String> {
    let declared = run.registries.lazy_registry.declares_plugin(&plugin);
    let failure = failure.or_else(|| {
        (!declared).then(|| {
            format!(
                "manifest.scm for '{name}' did not declare '{name}': a \
                 manifest.scm must call (declare-plugin! \"{name}\" …) with at least one \
                 activation entry"
            )
        })
    });
    run.settle(mark, failure.is_none());
    match failure {
        Some(failure) => fail_manifest_load(run, failures, plugin, failure),
        None => Ok(()),
    }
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
fn fail_manifest_load(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    id: PluginId,
    failure: String,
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

/// Ends the run's session, in the one order a run ends in:
/// the session's own state closes, the activations the run left open
/// are settled as `open` says, then the failed ones are reported. Returns the
/// first write the session's read-only scope refused, which the caller makes
/// the run's error when the run returned.
///
/// Open activations that fail do so with `open`'s failure, else the refusal
/// when there is one, else the text of a session that ended with an
/// activation open.
pub(crate) fn end_session(
    run: &mut RunState<'_>,
    failures: &mut Failures,
    open: OpenActivations,
) -> Option<String> {
    let SessionEnd { opened, refusal } = run.close_session();
    match open {
        OpenActivations::Fail(reason) => {
            if !opened.is_empty() {
                let reason = reason
                    .or_else(|| refusal.clone())
                    .unwrap_or_else(|| SESSION_ENDED_OPEN.to_owned());
                fail_opened(run, failures, opened, &reason);
            }
        }
        OpenActivations::Load => load_open_activations(run, failures, opened),
    }
    report_failed_activations(run, failures);
    refusal
}

/// Finishes what a run that ended itself left open, innermost first, as
/// code that returned would: a body loads with its effects committed, and a
/// manifest load ends as [`finish_manifest_load`] ends one that raised
/// nothing.
fn load_open_activations(run: &mut RunState<'_>, failures: &mut Failures, opened: Vec<Opened>) {
    for opened in opened {
        match opened {
            Opened::Body(id, mark) => {
                run.settle(mark, true);
                load_activation_body(run, id);
            }
            Opened::Manifest(plugin, mark) => {
                let name = plugin.to_string();
                if let Err(e) = end_manifest(run, failures, plugin, mark, &name, None) {
                    run.log(Severity::Error, e);
                }
            }
        }
    }
}

/// Logs one Error per failed activation, in the order they failed: a plugin
/// activation contained mid-run never surfaces as the run's own error, so
/// this reports it through the run's messages, whatever entry point the run
/// came from.
fn report_failed_activations(run: &mut RunState<'_>, failures: &mut Failures) {
    for (id, failure) in std::mem::take(failures) {
        run.log(
            Severity::Error,
            format!("plugin '{id}' failed to load: {failure}"),
        );
    }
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

#[cfg(test)]
mod tests;
