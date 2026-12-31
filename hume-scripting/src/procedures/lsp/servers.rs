//! Server registration and per-language server lists, and the commands
//! that stop, restart and report a running server.

use hume_core::{FeatureFilter, ListEntry, ListTier, LspFeatureSet, LspServerConfig, ServerName};

use crate::host::FocusedHandle;
use crate::run_state::{OutsidePermit, RunState};
use crate::types::{Effect, LspServerTarget, PendingLspServerOp};
use crate::{PendingLspServerReg, ScriptValue};

/// The keys of a server list entry that is a hashmap.
pub(crate) const SERVER_ENTRY_KEYS: &[&str; 3] = &["name", "only-features", "except-features"];

/// The name of the argument a server list's entries are given as.
const ENTRIES: &str = "entries";

/// A server name as [`ServerName::parse`] accepts it, the error naming the
/// argument `ctx_name`.
pub(crate) fn server_name(text: &str, ctx_name: &str) -> Result<ServerName, String> {
    ServerName::parse(text).map_err(|e| format!("{ctx_name}: {e}"))
}

/// Queues a registration keyed by `name`: applied at the end of the current
/// eval (`Editor::apply_lsp_server_ops`), replacing an existing registration
/// of `name` from the same or a lower origin (`hume_core::Ranked::rank`) and
/// attaching already-open matching buffers. `lsp-server-registered?` reads
/// through the effect log, so it reports this registration as live at once,
/// within the same eval.
///
/// Callable from init, plugin activation, or a command or hook body. The
/// program the registration names starts later, for a buffer of a trusted
/// folder.
pub(crate) fn register_lsp_server(
    run: &mut RunState<'_>,
    permit: &OutsidePermit,
    name: ServerName,
    config: LspServerConfig,
) -> Result<(), String> {
    let origin = run.registration_origin();
    run.push_effect(Effect::LspServerOp(PendingLspServerOp::Register(
        PendingLspServerReg {
            name,
            config,
            origin,
            permit: permit.clone(),
        },
    )))
}

/// Queues removal of `name`'s registration, applied at the end of the
/// current eval. Every buffer attached to an instance of `name` detaches,
/// and an instance no buffer uses stops. The stop happens where the op falls
/// among the eval's other server ops, so a registration of the same name
/// after it, in the same eval, spawns a fresh server.
///
/// A registration a higher origin made stays (`hume_core::Ranked::rank`): a
/// plugin cannot remove the user's.
///
/// Idempotent: unregistering a name with no registration and/or no running
/// instance is not an error, so `:lsp-uninstall` of an already-removed or
/// never-installed server succeeds silently.
///
/// Applies at the end of the eval, so within the same eval the server
/// process is still alive. A caller that must touch the on-disk server files
/// after shutdown (reinstalling on Windows, where a running binary's file is
/// locked) does that work in a follow-up queued eval, which runs strictly
/// after this eval's drain reaps the process.
pub(crate) fn unregister_lsp_server(
    run: &mut RunState<'_>,
    name: ServerName,
) -> Result<(), String> {
    let origin = run.registration_origin();
    run.push_effect(Effect::LspServerOp(PendingLspServerOp::Unregister {
        name,
        origin,
    }))
}

/// One server-list entry: `name`, filtered by at most one of `only` and
/// `except`. Naming both raises, so a typo cannot widen a filter.
pub(crate) fn list_entry(
    name: ServerName,
    only: Option<LspFeatureSet>,
    except: Option<LspFeatureSet>,
) -> Result<ListEntry, String> {
    let filter = match (only, except) {
        (None, None) => FeatureFilter::All,
        (Some(only), None) => FeatureFilter::Only(only),
        (None, Some(except)) => FeatureFilter::Except(except),
        (Some(_), Some(_)) => {
            return Err(format!(
                "{ENTRIES}: '{name}' gives both 'only-features and 'except-features"
            ));
        }
    };
    Ok(ListEntry { name, filter })
}

/// Queues `language`'s ordered server list at `tier`, ranked as
/// `RunState::registration_origin`: the user's beats a plugin's whatever the
/// call order. `entries` `None` clears the list from the calling code's
/// origin. A default list applies only while no explicit list is set,
/// whichever origins wrote them. Among defaults the highest origin's applies.
pub(crate) fn set_language_servers(
    run: &mut RunState<'_>,
    permit: &OutsidePermit,
    tier: ListTier,
    language: String,
    entries: Option<Vec<ListEntry>>,
) -> Result<(), String> {
    let origin = run.registration_origin();
    if let Some(entries) = &entries {
        for (index, entry) in entries.iter().enumerate() {
            if entries[..index]
                .iter()
                .any(|listed| listed.name == entry.name)
            {
                return Err(format!("{ENTRIES}: '{}' is listed twice", entry.name));
            }
        }
    }
    run.push_effect(Effect::LspServerOp(
        PendingLspServerOp::SetLanguageServers {
            language,
            tier,
            origin,
            entries,
            permit: permit.clone(),
        },
    ))
}

/// The servers `language`'s buffers attach to, in order: one hashmap `'name n`
/// per server, with `'only-features` or `'except-features` (a list of
/// feature symbols) when its list entry filters it. Reads through this
/// eval's queued list writes and registrations, as `lsp-server-registered?`
/// does.
pub(crate) fn lsp_language_servers(
    run: &mut RunState<'_>,
    language: &str,
) -> Result<ScriptValue, String> {
    let (pending, host) = run.pending_and_host();
    let lsp = host.read().lsp()?;
    let lists = lsp.lsp_language_lists(language);
    let entries = pending.language_servers(language, lists, |name| lsp.lsp_server_claim(name));
    let features = |set: LspFeatureSet| {
        ScriptValue::List(
            set.iter()
                .map(|feature| ScriptValue::Symbol(feature.name()))
                .collect(),
        )
    };
    Ok(ScriptValue::List(
        entries
            .into_iter()
            .map(|entry| {
                let mut hash = vec![("name", ScriptValue::String(entry.name.as_str().to_owned()))];
                match entry.filter {
                    FeatureFilter::All => {}
                    FeatureFilter::Only(set) => hash.push(("only-features", features(set))),
                    FeatureFilter::Except(set) => hash.push(("except-features", features(set))),
                }
                ScriptValue::Hash(hash)
            })
            .collect(),
    ))
}

/// Queues a stop of `target`, applied at the end of the current eval
/// (`Editor::apply_lsp_server_ops`); the report of how many servers stopped
/// is emitted by that same drain.
pub(crate) fn lsp_stop(run: &mut RunState<'_>, target: LspServerTarget) -> Result<(), String> {
    run.push_effect(Effect::LspServerOp(PendingLspServerOp::Stop { target }))
}

/// Queues a stop-then-respawn of `target`, applied at the end of the current
/// eval.
pub(crate) fn lsp_restart(
    run: &mut RunState<'_>,
    permit: &OutsidePermit,
    target: LspServerTarget,
) -> Result<(), String> {
    run.push_effect(Effect::LspServerOp(PendingLspServerOp::Restart {
        target,
        permit: permit.clone(),
    }))
}

/// Queues opening the `[lsp-status]` read-only view on `pane`, applied at
/// the end of the current eval. The editor checks then that `pane` is still
/// the focused pane, and reports a refusal instead of opening the view.
pub(crate) fn lsp_show_status(run: &mut RunState<'_>, pane: FocusedHandle) -> Result<(), String> {
    run.push_effect(Effect::LspServerOp(PendingLspServerOp::ShowStatus { pane }))
}
