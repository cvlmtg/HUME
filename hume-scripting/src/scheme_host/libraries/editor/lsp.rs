//! The language-server group of `(hume editor)` that registers servers,
//! sends requests and notifications, reads server status, builds request
//! params and tracked positions, and converts a server's wire positions and
//! locations.

use std::borrow::Cow;

use hume_core::{ListTier, LspServerConfig};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::builtins::args::ENV_PAIR_SHAPE;
use crate::host::SupersedeKey;
use crate::json::JsonHandle;
use crate::procedures::hooks;
use crate::procedures::lsp::{self, RequestSpec};
use crate::scheme_host::libraries::{keyword, raise, supplied};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};
use crate::types::{RouteSpec, WhenUnavailable};
use crate::{ScriptValue, ServerRef};

const COMMAND: NamedParameter = NamedParameter {
    name: "command",
    required: true,
};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "register-lsp-server!",
        Parameters {
            required: 1,
            optional: 0,
            named: &[
                COMMAND,
                keyword("args"),
                keyword("init-options"),
                keyword("settings"),
                keyword("env"),
            ],
            rest: false,
        },
        register_lsp_server,
    ),
    Native::<ScriptEmbedding>::new(
        "unregister-lsp-server!",
        Arity::Exactly(1),
        unregister_lsp_server,
    ),
    Native::<ScriptEmbedding>::new(
        "set-language-servers!",
        Arity::Exactly(2),
        set_language_servers,
    ),
    Native::<ScriptEmbedding>::new(
        "set-default-language-servers!",
        Arity::Exactly(2),
        set_default_language_servers,
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-language-servers",
        Arity::Exactly(1),
        lsp_language_servers,
    ),
    Native::<ScriptEmbedding>::new("lsp-stop!", Arity::Exactly(1), cmd!(lsp_stop)),
    Native::<ScriptEmbedding>::new("lsp-restart!", Arity::Exactly(1), cmd!(lsp_restart)),
    Native::<ScriptEmbedding>::new("lsp-show-status!", Arity::Exactly(1), cmd!(lsp_show_status)),
    Native::<ScriptEmbedding>::with_parameters(
        "lsp-request!",
        Parameters {
            required: 4,
            optional: 0,
            named: &[
                keyword("feature"),
                keyword("to"),
                keyword("unavailable"),
                keyword("allow-stale"),
                keyword("supersede"),
                keyword("require-focus"),
                keyword("tracked"),
            ],
            rest: false,
        },
        cmd!(lsp_request),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "lsp-request-all!",
        Parameters {
            required: 4,
            optional: 0,
            named: &[
                keyword("feature"),
                keyword("unavailable"),
                keyword("allow-stale"),
                keyword("supersede"),
                keyword("require-focus"),
                keyword("tracked"),
            ],
            rest: false,
        },
        cmd!(lsp_request_all),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "lsp-notify!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[keyword("feature"), keyword("to")],
            rest: false,
        },
        cmd!(lsp_notify),
    ),
    Native::<ScriptEmbedding>::new(
        "register-lsp-notification-hook!",
        Arity::Exactly(2),
        config!(register_lsp_notification_hook),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-capabilities",
        Arity::Exactly(1),
        cmd!(lsp_capabilities),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "lsp-capability",
        Parameters {
            required: 1,
            optional: 0,
            named: &[keyword("feature"), keyword("method")],
            rest: false,
        },
        cmd!(lsp_capability),
    ),
    Native::<ScriptEmbedding>::new("lsp-servers", Arity::Exactly(1), cmd!(lsp_servers)),
    Native::<ScriptEmbedding>::with_parameters(
        "lsp-route",
        Parameters {
            required: 1,
            optional: 0,
            named: &[keyword("feature"), keyword("method")],
            rest: false,
        },
        cmd!(lsp_route),
    ),
    Native::<ScriptEmbedding>::new("lsp-server-name", Arity::Exactly(1), lsp_server_name),
    Native::<ScriptEmbedding>::new(
        "lsp-server-status",
        Arity::Exactly(0),
        cmd!(lsp_server_status),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-server-registered?",
        Arity::Exactly(1),
        lsp_server_registered,
    ),
    Native::<ScriptEmbedding>::new("lsp-supersede-key", Arity::Exactly(0), lsp_supersede_key),
    Native::<ScriptEmbedding>::new("lsp-cancel!", Arity::Exactly(2), cmd!(lsp_cancel)),
    Native::<ScriptEmbedding>::new(
        "lsp-document-params",
        Arity::Exactly(1),
        cmd!(lsp_document_params),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-position-params",
        Arity::Exactly(1),
        cmd!(lsp_position_params),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-primary-range-params",
        Arity::Exactly(1),
        cmd!(lsp_primary_range_params),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-linewise-ranges-params",
        Arity::Exactly(1),
        cmd!(lsp_linewise_ranges_params),
    ),
    Native::<ScriptEmbedding>::new("track-position!", Arity::Exactly(1), cmd!(track_position)),
    Native::<ScriptEmbedding>::new(
        "tracked-position-params",
        Arity::Exactly(1),
        cmd!(tracked_position_params),
    ),
    Native::<ScriptEmbedding>::new(
        "untrack-position!",
        Arity::Exactly(1),
        cmd!(untrack_position),
    ),
    Native::<ScriptEmbedding>::new(
        "keep-tracked-position!",
        Arity::Exactly(1),
        cmd!(keep_tracked_position),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-position->char-offset",
        Arity::Exactly(2),
        cmd!(lsp_position_to_char_offset),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-range->char-range",
        Arity::Exactly(2),
        cmd!(lsp_range_to_char_range),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-label-offsets->text",
        Arity::Exactly(2),
        lsp_label_offsets_to_text,
    ),
    Native::<ScriptEmbedding>::new("lsp-location", Arity::Exactly(2), lsp_location),
    Native::<ScriptEmbedding>::new(
        "lsp-locations->places",
        Arity::Exactly(1),
        cmd!(lsp_locations_to_places),
    ),
    Native::<ScriptEmbedding>::new(
        "lsp-locations->merged-places",
        Arity::Exactly(1),
        cmd!(lsp_locations_to_merged_places),
    ),
];

/// `(register-lsp-server! name #:command c #:args '() #:init-options #f
/// #:settings #f #:env '())`: `#:env` is a list of `("KEY" . "VALUE")`
/// pairs. See [`lsp::register_lsp_server`].
fn register_lsp_server(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::server_name(heap, arguments[0], "name")?;
    let command = decode::string(heap, arguments[1], "#:command")?.into_owned();
    let args = if supplied(arguments, 4) {
        decode::strings(heap, arguments[3], "#:args")?
    } else {
        Vec::new()
    };
    let init_options = decode::optional(arguments[5], |options| {
        decode::json(heap, options, "#:init-options")
    })?;
    let settings = decode::optional(arguments[7], |settings| {
        decode::json(heap, settings, "#:settings")
    })?;
    let env = if supplied(arguments, 10) {
        decode::string_pairs(heap, arguments[9], "#:env", ENV_PAIR_SHAPE)?
    } else {
        Vec::new()
    };
    let config = LspServerConfig {
        command,
        args,
        init_options,
        settings,
        env,
    };
    lsp::register_lsp_server(ctx, name, config).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(unregister-lsp-server! name)`: see [`lsp::unregister_lsp_server`].
fn unregister_lsp_server(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::server_name(heap, arguments[0], "name")?;
    lsp::unregister_lsp_server(ctx, name).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The one decode behind `set-language-servers!` and
/// `set-default-language-servers!`: they differ in the tier the list sets.
fn queue_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    arguments: &[Value],
    tier: ListTier,
) -> Result<Value, Error> {
    let language = decode::string(heap, arguments[0], "language")?.into_owned();
    let entries = decode::server_list(heap, arguments[1], "entries")?;
    lsp::set_language_servers(ctx, tier, language, entries).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-language-servers! language entries)`: see
/// [`lsp::set_language_servers`].
fn set_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    queue_language_servers(ctx, heap, arguments, ListTier::Explicit)
}

/// `(set-default-language-servers! language entries)`: the default tier of
/// [`lsp::set_language_servers`].
fn set_default_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    queue_language_servers(ctx, heap, arguments, ListTier::Default)
}

/// `(lsp-language-servers language)`: see [`lsp::lsp_language_servers`].
fn lsp_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let language = decode::string(heap, arguments[0], "language")?.into_owned();
    let servers = lsp::lsp_language_servers(ctx, &language).map_err(raise)?;
    Ok(convert::script_value(heap, servers))
}

/// `(lsp-stop! target)`: `target` is a server, a pane or a server name. See
/// [`lsp::lsp_stop`].
fn lsp_stop(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let target = decode::server_target(ctx, heap, arguments[0], "target")?;
    lsp::lsp_stop(ctx, target).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-restart! target)`: see [`lsp::lsp_restart`].
fn lsp_restart(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let target = decode::server_target(ctx, heap, arguments[0], "target")?;
    lsp::lsp_restart(ctx, target).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-show-status! pane)`: see [`lsp::lsp_show_status`].
fn lsp_show_status(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let pane = decode::focused_handle(ctx, pane, "pane")?;
    lsp::lsp_show_status(ctx, pane).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The routing keywords every request and notification shares. `to` is
/// `None` for `lsp-request-all!`, which takes no `#:to`.
fn route_spec(heap: &Heap, feature: Value, to: Option<Value>) -> Result<RouteSpec, Error> {
    Ok(RouteSpec {
        feature: decode::feature(heap, feature, "#:feature")?,
        to: to
            .map(|to| decode::optional(to, |to| decode::opaque::<ServerRef>(heap, to, "#:to")))
            .transpose()?
            .flatten(),
    })
}

/// The options both requests share. `options` holds the value and supplied
/// flag of `#:unavailable`, `#:allow-stale`, `#:supersede`,
/// `#:require-focus` and `#:tracked`, in that order.
fn request_spec(
    ctx: &ScriptCtx<'_>,
    heap: &Heap,
    method: Value,
    callback: Value,
    route: RouteSpec,
    options: &[Value],
) -> Result<RequestSpec, Error> {
    Ok(RequestSpec {
        method: decode::string(heap, method, "method")?.into_owned(),
        route,
        callback: decode::callback(heap, callback, "callback", 2, ctx)?,
        when_unavailable: decode::optional(options[0], |unavailable| {
            decode::symbol_of(heap, unavailable, "#:unavailable", &WhenUnavailable::NAMED)
        })?
        .unwrap_or_default(),
        allow_stale: decode::boolean(options[2], "#:allow-stale")?,
        supersede: decode::optional(options[4], |key| {
            decode::opaque::<SupersedeKey>(heap, key, "#:supersede")
        })?,
        require_focus: decode::boolean(options[6], "#:require-focus")?,
        tracked: decode::optional(options[8], |token| decode::token(token, "#:tracked"))?,
    })
}

/// `(lsp-request! pane method params callback #:feature #f #:to #f
/// #:unavailable 'error #:allow-stale #f #:supersede #f #:require-focus #f
/// #:tracked #f)`: `callback` takes two arguments. See [`lsp::lsp_request`].
fn lsp_request(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let params = decode::params(heap, arguments[2], "params")?;
    let route = route_spec(heap, arguments[4], Some(arguments[6]))?;
    let spec = request_spec(
        ctx,
        heap,
        arguments[1],
        arguments[3],
        route,
        &arguments[8..],
    )?;
    let pane = decode::requester_pane(ctx, pane, "pane")?;
    lsp::lsp_request(ctx, pane, params, spec).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-request-all! pane method params callback #:feature #f
/// #:unavailable 'error #:allow-stale #f #:supersede #f #:require-focus #f
/// #:tracked #f)`: `params` is a hashmap every server receives or a list of
/// `(server . params)` pairs. See [`lsp::lsp_request_all`].
fn lsp_request_all(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let params = decode::request_params(heap, arguments[2], "params")?;
    let route = route_spec(heap, arguments[4], None)?;
    let spec = request_spec(
        ctx,
        heap,
        arguments[1],
        arguments[3],
        route,
        &arguments[6..],
    )?;
    let pane = decode::requester_pane(ctx, pane, "pane")?;
    lsp::lsp_request_all(ctx, pane, params, spec).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-notify! pane method params #:feature #f #:to #f)`: see
/// [`lsp::lsp_notify`].
fn lsp_notify(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let method = decode::string(heap, arguments[1], "method")?.into_owned();
    let params = decode::params(heap, arguments[2], "params")?;
    let route = route_spec(heap, arguments[3], Some(arguments[5]))?;
    let bid = decode::live_buffer_of(ctx, pane, "pane")?;
    lsp::lsp_notify(ctx, bid, method, params, route).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-servers pane)`: see [`lsp::lsp_servers`].
fn lsp_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    let servers = lsp::lsp_servers(ctx, bid).map_err(raise)?;
    let servers: Vec<Value> = servers
        .into_iter()
        .map(|server| heap.alloc_opaque(server))
        .collect();
    Ok(heap.alloc_list(&servers))
}

/// `(lsp-route pane #:feature #f #:method #f)`: see [`lsp::lsp_route`].
fn lsp_route(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let feature = decode::feature(heap, arguments[1], "#:feature")?;
    let method = decode::optional(arguments[3], |method| {
        decode::string(heap, method, "#:method").map(Cow::into_owned)
    })?;
    let bid = decode::live_buffer_of(ctx, pane, "pane")?;
    let route = lsp::lsp_route(ctx, bid, feature, method).map_err(raise)?;
    Ok(convert::script_value(heap, route))
}

/// `(lsp-server-name server)`: the name `server` was registered under.
fn lsp_server_name(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let server = decode::opaque::<ServerRef>(heap, arguments[0], "server")?;
    Ok(Value::String(
        heap.alloc_string(server.name.as_str().to_owned()),
    ))
}

/// `(register-lsp-notification-hook! methods proc)`: `methods` is a string
/// or a list of them. See [`lsp::register_lsp_notification_hook`].
fn register_lsp_notification_hook(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let methods = decode::string_or_strings(heap, arguments[0], "methods")?;
    let shape = hooks::known_event(ctx, lsp::LSP_NOTIFICATION_EVENT).map_err(raise)?;
    let (proc, takes_done) = decode::handler(heap, arguments[1], "proc", shape)?;
    lsp::register_lsp_notification_hook(ctx, methods, proc, takes_done).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-capabilities server)`: see [`lsp::lsp_capabilities`].
fn lsp_capabilities(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let server = decode::opaque::<ServerRef>(heap, arguments[0], "server")?;
    let capabilities = lsp::lsp_capabilities(ctx, &server).map_err(raise)?;
    Ok(convert::script_value(heap, capabilities))
}

/// `(lsp-capability server #:feature #f #:method #f)`: see
/// [`lsp::lsp_capability`].
fn lsp_capability(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let server = decode::opaque::<ServerRef>(heap, arguments[0], "server")?;
    let feature = decode::feature(heap, arguments[1], "#:feature")?;
    let method = decode::optional(arguments[3], |method| {
        decode::string(heap, method, "#:method").map(Cow::into_owned)
    })?;
    let capability = lsp::lsp_capability(ctx, &server, feature, method).map_err(raise)?;
    Ok(convert::script_value(heap, capability))
}

/// `(lsp-server-status)`: see [`lsp::lsp_server_status`].
fn lsp_server_status(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    let status = lsp::lsp_server_status(ctx).map_err(raise)?;
    Ok(convert::script_value(heap, status))
}

/// `(lsp-server-registered? name)`: see [`lsp::lsp_server_registered`].
fn lsp_server_registered(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::server_name(heap, arguments[0], "name")?;
    let registered = lsp::lsp_server_registered(ctx, &name).map_err(raise)?;
    Ok(Value::Bool(registered))
}

/// `(lsp-supersede-key)`: see [`lsp::lsp_supersede_key`].
fn lsp_supersede_key(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    _: &[Value],
) -> Result<Value, Error> {
    let key = lsp::lsp_supersede_key(ctx).map_err(raise)?;
    Ok(heap.alloc_opaque(key))
}

/// `(lsp-cancel! pane key)`: see [`lsp::lsp_cancel`].
fn lsp_cancel(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let key = decode::opaque::<SupersedeKey>(heap, arguments[1], "key")?;
    let bid = decode::live_buffer_of(ctx, pane, "pane")?;
    lsp::lsp_cancel(ctx, bid, key).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-document-params pane)`: see [`lsp::lsp_document_params`]. It reads
/// only the buffer, so a pane value that shows nothing works.
fn lsp_document_params(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_pane_buffer(heap, ctx, arguments[0], "pane")?;
    Ok(convert::script_value(heap, lsp::lsp_document_params(bid)))
}

/// `(lsp-position-params pane)`: see [`lsp::lsp_position_params`].
fn lsp_position_params(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let params = lsp::lsp_position_params(ctx, pane).map_err(raise)?;
    Ok(convert::script_value(heap, params))
}

/// `(lsp-primary-range-params pane)`: see [`lsp::lsp_primary_range_params`].
fn lsp_primary_range_params(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let params = lsp::lsp_primary_range_params(ctx, pane).map_err(raise)?;
    Ok(convert::script_value(heap, params))
}

/// `(lsp-linewise-ranges-params pane)`: see
/// [`lsp::lsp_linewise_ranges_params`].
fn lsp_linewise_ranges_params(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let params = lsp::lsp_linewise_ranges_params(ctx, pane).map_err(raise)?;
    Ok(convert::script_value(heap, params))
}

/// `(track-position! pane)`: see [`lsp::track_position`].
fn track_position(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::shown_pane(heap, ctx, arguments[0], "pane")?;
    let token = lsp::track_position(ctx, pane).map_err(raise)?;
    Ok(convert::script_value(heap, ScriptValue::Token(token)))
}

/// `(tracked-position-params token)`: `token` is a `track-position!` result,
/// or `#f` for a position already gone. See [`lsp::tracked_position_params`].
fn tracked_position_params(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    let params = lsp::tracked_position_params(ctx, token).map_err(raise)?;
    Ok(convert::script_value(heap, params))
}

/// `(keep-tracked-position! token)`: see [`lsp::keep_tracked_position`].
fn keep_tracked_position(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    lsp::keep_tracked_position(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(untrack-position! token)`: see [`lsp::untrack_position`].
fn untrack_position(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let token = decode::token_or_none(arguments[0], "token")?;
    lsp::untrack_position(ctx, token).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-position->char-offset pane position)`: `position` is a wire
/// position of a server's response. See [`lsp::lsp_position_to_char_offset`].
fn lsp_position_to_char_offset(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let position = decode::opaque::<JsonHandle>(heap, arguments[1], "position")?;
    let bid = decode::live_buffer_of(ctx, pane, "pane")?;
    let offset = lsp::lsp_position_to_char_offset(ctx, bid, &position).map_err(raise)?;
    Ok(convert::script_value(heap, offset))
}

/// `(lsp-range->char-range pane range)`: `range` is a wire range of a
/// server's response. See [`lsp::lsp_range_to_char_range`].
fn lsp_range_to_char_range(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::pane(heap, arguments[0], "pane")?;
    let range = decode::opaque::<JsonHandle>(heap, arguments[1], "range")?;
    let bid = decode::live_buffer_of(ctx, pane, "pane")?;
    let range = lsp::lsp_range_to_char_range(ctx, bid, &range).map_err(raise)?;
    Ok(convert::script_value(heap, range))
}

/// `(lsp-label-offsets->text label offsets)`: see
/// [`lsp::lsp_label_offsets_to_text`].
fn lsp_label_offsets_to_text(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let label = decode::string(heap, arguments[0], "label")?;
    let offsets = decode::opaque::<JsonHandle>(heap, arguments[1], "offsets")?;
    let text = lsp::lsp_label_offsets_to_text(&label, &offsets).map_err(raise)?;
    Ok(Value::String(heap.alloc_string(text)))
}

/// `(lsp-location uri range)`: see [`lsp::lsp_location`].
fn lsp_location(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let uri = decode::string(heap, arguments[0], "uri")?.into_owned();
    let range = decode::opaque::<JsonHandle>(heap, arguments[1], "range")?;
    let location = lsp::lsp_location(uri, &range).map_err(raise)?;
    Ok(convert::script_value(heap, location))
}

/// `(lsp-locations->places locs)`: `locs` is a list of the locations of a
/// server's response. See [`lsp::lsp_locations_to_places`].
fn lsp_locations_to_places(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let locs = decode::json_handles(heap, arguments[0], "locs")?;
    let places = lsp::lsp_locations_to_places(ctx, locs).map_err(raise)?;
    Ok(convert::script_value(heap, places))
}

/// `(lsp-locations->merged-places locs)`: see
/// [`lsp::lsp_locations_to_merged_places`].
fn lsp_locations_to_merged_places(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let locs = decode::json_handles(heap, arguments[0], "locs")?;
    let merged = lsp::lsp_locations_to_merged_places(ctx, locs).map_err(raise)?;
    Ok(convert::script_value(heap, merged))
}
