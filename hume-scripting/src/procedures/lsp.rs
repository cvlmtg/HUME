//! The language-server procedures both script hosts share: the request and
//! notification bridge, server introspection, registration and lifecycle in
//! `servers`, request params and tracked positions in `params`, and wire
//! conversions in `convert`.

mod convert;
mod params;
mod servers;

use hume_core::{BufferId, HostToken, LspFeature, PaneHandle, ServerName};

use crate::host::SupersedeKey;
use crate::json::WireOrigin;
use crate::procedures::hooks;
use crate::run_state::RunState;
use crate::types::{
    CapabilityQuery, Effect, LspErrKind, LspRoute, Params, PendingLspNotify, PendingLspRequest,
    PendingLspServerOp, RequestMode, RequestParams, RouteSpec, WhenUnavailable,
};
use crate::{Callback, Rooted, ScriptValue, ServerRef};

pub(crate) use convert::{
    lsp_label_offsets_to_text, lsp_location, lsp_locations_to_merged_places,
    lsp_locations_to_places, lsp_position_to_char_offset, lsp_range_to_char_range,
};
#[cfg(test)]
pub(crate) use params::position_params_value;
pub(crate) use params::{
    keep_tracked_position, lsp_document_params, lsp_linewise_ranges_params, lsp_position_params,
    lsp_primary_range_params, track_position, tracked_position_params, untrack_position,
};
pub(crate) use servers::{
    SERVER_ENTRY_KEYS, list_entry, lsp_language_servers, lsp_restart, lsp_show_status, lsp_stop,
    register_lsp_server, server_name, set_language_servers, unregister_lsp_server,
};

/// The event `register-lsp-notification-hook!` registers on. This crate
/// compiles in no event list, so the name is checked against the host's on
/// every call and a rename in the editor fails loudly there.
pub(crate) const LSP_NOTIFICATION_EVENT: &str = "on-lsp-notification";

/// The options of a request, as a script gave them.
pub(crate) struct RequestSpec {
    pub(crate) method: String,
    pub(crate) route: RouteSpec,
    /// Called with the answer.
    pub(crate) callback: Callback,
    pub(crate) when_unavailable: WhenUnavailable,
    pub(crate) allow_stale: bool,
    pub(crate) supersede: Option<SupersedeKey>,
    /// `#:require-focus`: the pane must still be focused when the answer
    /// arrives.
    pub(crate) require_focus: bool,
    /// A `track-position!` token the request holds.
    pub(crate) tracked: Option<HostToken>,
}

/// A `#:feature` names the feature of a method the editor has none for. A
/// standard method already has one, and a second could only disagree.
fn reject_feature_on_standard_method(
    run: &mut RunState<'_>,
    feature: Option<LspFeature>,
    method: &str,
) -> Result<(), String> {
    if feature.is_none() {
        return Ok(());
    }
    match run
        .host
        .require_text(|h| h.lsp())?
        .lsp_method_feature(method)
    {
        Some(feature) => Err(format!(
            "{method} is a standard method of the '{} feature; #:feature is for other methods",
            feature.name()
        )),
        None => Ok(()),
    }
}

/// The one queueing behind both requests: `spec`'s options, checked against
/// `pane` and the host, queued with the mode and params the caller built.
fn queue_request(
    run: &mut RunState<'_>,
    pane: PaneHandle,
    params: RequestParams,
    mode: RequestMode,
    spec: RequestSpec,
) -> Result<(), String> {
    let RequestSpec {
        method,
        route,
        callback,
        when_unavailable,
        allow_stale,
        supersede,
        require_focus,
        tracked,
    } = spec;
    reject_feature_on_standard_method(run, route.feature, &method)?;
    let require_focus = require_focus
        .then(|| {
            pane.pane()
                .ok_or_else(|| "#:require-focus needs a pane, but was given none".to_owned())
        })
        .transpose()?;
    let tracked = match tracked {
        Some(token) => run
            .host
            .require_text(|h| h.lsp())?
            .hold_tracked_position(token),
        None => None,
    };
    run.push_effect(Effect::LspRequest(PendingLspRequest {
        bid: pane.buffer(),
        method,
        params,
        mode,
        route,
        when_unavailable,
        callback,
        allow_stale,
        supersede,
        require_focus,
        tracked,
    }))
}

/// Queues one request with `params`, sent after this eval to the first
/// server attached to `pane`'s buffer that the method, the feature and the
/// target admit and that is running then.
pub(crate) fn lsp_request(
    run: &mut RunState<'_>,
    pane: PaneHandle,
    params: Params,
    spec: RequestSpec,
) -> Result<(), String> {
    queue_request(
        run,
        pane,
        RequestParams::Shared(params),
        RequestMode::Single,
        spec,
    )
}

/// Queues one request sent to every server the method and the feature
/// admit, answered once with every server's result. Per-server params must
/// name each server once.
pub(crate) fn lsp_request_all(
    run: &mut RunState<'_>,
    pane: PaneHandle,
    params: RequestParams,
    spec: RequestSpec,
) -> Result<(), String> {
    if let RequestParams::PerServer(pairs) = &params {
        if pairs.is_empty() {
            return Err("params: the (server . params) list is empty".to_owned());
        }
        for (index, (server, _)) in pairs.iter().enumerate() {
            if pairs[..index]
                .iter()
                .any(|(listed, _)| listed.id == server.id)
            {
                return Err(format!("params: '{}' is listed twice", server.name));
            }
        }
    }
    queue_request(run, pane, params, RequestMode::All, spec)
}

/// Queues a notification to every server `route` admits, with no callback
/// and no staleness tag (nothing to correlate a response against).
pub(crate) fn lsp_notify(
    run: &mut RunState<'_>,
    bid: BufferId,
    method: String,
    params: Params,
    route: RouteSpec,
) -> Result<(), String> {
    reject_feature_on_standard_method(run, route.feature, &method)?;
    run.push_effect(Effect::LspNotify(PendingLspNotify {
        bid,
        method,
        params,
        route,
    }))
}

/// Every server attached to `bid`, whatever its state, in order.
pub(crate) fn lsp_servers(run: &mut RunState<'_>, bid: BufferId) -> Result<Vec<ServerRef>, String> {
    run.host.require_text(|h| h.lsp())?.lsp_servers(bid)
}

/// `(hash 'servers s 'err e)`: the servers a request of `feature` or
/// `method` would reach now with `e` `#f`, or no servers and the
/// `'unavailable` `err` a request sent now would get. Raises on a `feature`
/// given with a standard `method`, as a request does.
pub(crate) fn lsp_route(
    run: &mut RunState<'_>,
    bid: BufferId,
    feature: Option<LspFeature>,
    method: Option<String>,
) -> Result<ScriptValue, String> {
    if feature.is_none() && method.is_none() {
        return Err("give #:feature or #:method".to_owned());
    }
    if let Some(method) = &method {
        reject_feature_on_standard_method(run, feature, method)?;
    }
    let route = run
        .host
        .require_text(|h| h.lsp())?
        .lsp_route(bid, feature, method.as_deref())?;
    let (servers, err) = match route {
        LspRoute::Servers(servers) => (servers, ScriptValue::ABSENT),
        LspRoute::Unavailable(reason) => (
            Vec::new(),
            ScriptValue::LspErr {
                kind: LspErrKind::Unavailable,
                message: reason,
                code: None,
            },
        ),
    };
    Ok(ScriptValue::Hash(vec![
        (
            "servers",
            ScriptValue::List(servers.into_iter().map(ScriptValue::Server).collect()),
        ),
        ("err", err),
    ]))
}

/// A handle onto `server`'s wire `ServerCapabilities`, `#f` once it has
/// stopped.
pub(crate) fn lsp_capabilities(
    run: &mut RunState<'_>,
    server: &ServerRef,
) -> Result<ScriptValue, String> {
    Ok(wire_value(
        run.host
            .require_text(|h| h.lsp())?
            .lsp_capabilities(server.id),
    ))
}

/// What `server` advertises for `feature`, or for the one capability
/// `method` needs, as the provider's wire value; `#f` when it advertises
/// none or has stopped. Exactly one of the two is given.
pub(crate) fn lsp_capability(
    run: &mut RunState<'_>,
    server: &ServerRef,
    feature: Option<LspFeature>,
    method: Option<String>,
) -> Result<ScriptValue, String> {
    let query = match (feature, method.as_deref()) {
        (Some(feature), None) => CapabilityQuery::Feature(feature),
        (None, Some(method)) => CapabilityQuery::Method(method),
        _ => return Err("give exactly one of #:feature and #:method".to_owned()),
    };
    Ok(wire_value(
        run.host
            .require_text(|h| h.lsp())?
            .lsp_capability(server.id, query),
    ))
}

/// A value read from a server's own capabilities, `#f` for none.
fn wire_value(value: Option<std::sync::Arc<serde_json::Value>>) -> ScriptValue {
    value.map_or(ScriptValue::ABSENT, |value| ScriptValue::Json {
        value,
        origin: WireOrigin::Local,
    })
}

/// One `(hash 'name 'languages 'root 'state 'pending)` per running server
/// instance.
pub(crate) fn lsp_server_status(run: &mut RunState<'_>) -> Result<ScriptValue, String> {
    let entries = run.host.require_text(|h| h.lsp())?.lsp_server_status();
    Ok(ScriptValue::List(
        entries
            .into_iter()
            .map(|entry| {
                ScriptValue::Hash(vec![
                    ("name", ScriptValue::String(entry.name.as_str().to_owned())),
                    (
                        "languages",
                        ScriptValue::List(
                            entry
                                .languages
                                .into_iter()
                                .map(ScriptValue::String)
                                .collect(),
                        ),
                    ),
                    (
                        "root",
                        ScriptValue::String(
                            hume_platform::path::strip_unc_prefix(entry.root)
                                .to_string_lossy()
                                .into_owned(),
                        ),
                    ),
                    ("state", ScriptValue::Symbol(entry.state.name())),
                    ("pending", ScriptValue::Int(entry.pending as i64)),
                ])
            })
            .collect(),
    ))
}

/// A new `#:supersede` key, equal only to itself.
pub(crate) fn lsp_supersede_key(run: &mut RunState<'_>) -> Result<SupersedeKey, String> {
    Ok(run.host.require_text(|h| h.lsp())?.new_supersede_key())
}

/// Cancels the request `bid` has pending under supersede `key`, as a new
/// request under `key` would, without sending one. Its callback never runs,
/// even when its answer is already queued. Nothing happens when none is
/// pending.
pub(crate) fn lsp_cancel(
    run: &mut RunState<'_>,
    bid: BufferId,
    key: SupersedeKey,
) -> Result<(), String> {
    run.push_effect(Effect::LspCancel { bid, key })
}

/// Whether `name` is registered once this eval's queued registrations and
/// unregistrations apply, each ranked as `Editor::apply_lsp_server_ops`
/// applies it: a same-eval registration is visible at once and an op that
/// will not apply is not. A host with no LSP capability errors whether or
/// not an op is queued.
pub(crate) fn lsp_server_registered(
    run: &mut RunState<'_>,
    name: &ServerName,
) -> Result<bool, String> {
    let mut held = run.host.require_text(|h| h.lsp())?.lsp_server_claim(name);
    for queued in run.queued_effects() {
        let Effect::LspServerOp(op) = &queued.effect else {
            continue;
        };
        match op {
            PendingLspServerOp::Register(reg) if reg.name == *name => {
                let _ = held.claim(reg.origin);
            }
            PendingLspServerOp::Unregister { name: n, origin } if n == name => {
                let _ = held.clear(*origin);
            }
            PendingLspServerOp::Register(_)
            | PendingLspServerOp::Unregister { .. }
            | PendingLspServerOp::SetLanguageServers { .. }
            | PendingLspServerOp::Stop { .. }
            | PendingLspServerOp::Restart { .. }
            | PendingLspServerOp::ShowStatus { .. } => {}
        }
    }
    Ok(held.by().is_some())
}

/// Registers `proc` as an `on-lsp-notification` handler that fires only for
/// a notification whose method is one of `methods`. `takes_done` is whether
/// the handler takes the event's `done`, as the host read it against the
/// event's shape. Same registry, init/plugin-load gate and plugin ownership
/// as any hook.
pub(crate) fn register_lsp_notification_hook(
    run: &mut RunState<'_>,
    methods: Vec<String>,
    proc: Rooted,
    takes_done: bool,
) -> Result<(), String> {
    if methods.is_empty() {
        return Err("methods must not be empty".to_owned());
    }
    hooks::register_entry(
        run,
        LSP_NOTIFICATION_EVENT,
        proc,
        Some(methods.into_boxed_slice()),
        takes_done,
    )
}
