//! The language-server group of `(hume editor)` that registers servers,
//! sends requests and notifications, reads server status, builds request
//! params and tracked positions, and converts a server's wire positions and
//! locations.

use hume_core::{ListTier, LspServerConfig};
use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::host::SupersedeKey;
use crate::json::JsonHandle;
use crate::procedures::hooks;
use crate::procedures::lsp::{self, RequestSpec};
use crate::procedures::shapes::ENV_PAIR_SHAPE;
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise};
use crate::scheme_host::{ScriptCtx, convert, decode};
use crate::types::{RouteSpec, WhenUnavailable};
use crate::{Callback, ScriptValue, ServerRef};

const COMMAND: NamedParameter = NamedParameter {
    name: "command",
    required: true,
};

const LSP_REQUEST: Keyed<4, 7> = Keyed {
    named: &[
        keyword("feature"),
        keyword("to"),
        keyword("unavailable"),
        keyword("allow-stale"),
        keyword("supersede"),
        keyword("require-focus"),
        keyword("tracked"),
    ],
    function: lsp_request,
};

const LSP_REQUEST_ALL: Keyed<4, 6> = Keyed {
    named: &[
        keyword("feature"),
        keyword("unavailable"),
        keyword("allow-stale"),
        keyword("supersede"),
        keyword("require-focus"),
        keyword("tracked"),
    ],
    function: lsp_request_all,
};

const REGISTER_LSP_SERVER: Keyed<1, 5> = Keyed {
    named: &[
        COMMAND,
        keyword("args"),
        keyword("init-options"),
        keyword("settings"),
        keyword("env"),
    ],
    function: register_lsp_server,
};

const LSP_NOTIFY: Keyed<3, 2> = Keyed {
    named: &[keyword("feature"), keyword("to")],
    function: lsp_notify,
};

const LSP_CAPABILITY: Keyed<1, 2> = Keyed {
    named: &[keyword("feature"), keyword("method")],
    function: lsp_capability,
};

const LSP_ROUTE: Keyed<1, 2> = Keyed {
    named: &[keyword("feature"), keyword("method")],
    function: lsp_route,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("register-lsp-server!", &REGISTER_LSP_SERVER),
    HostNative::new(
        "unregister-lsp-server!",
        Arity::Exactly(1),
        unregister_lsp_server,
    ),
    HostNative::new(
        "set-language-servers!",
        Arity::Exactly(2),
        set_language_servers,
    ),
    HostNative::new(
        "set-default-language-servers!",
        Arity::Exactly(2),
        set_default_language_servers,
    ),
    HostNative::new(
        "lsp-language-servers",
        Arity::Exactly(1),
        lsp_language_servers,
    ),
    HostNative::new("lsp-stop!", Arity::Exactly(1), cmd!(lsp_stop)),
    HostNative::new("lsp-restart!", Arity::Exactly(1), cmd!(lsp_restart)),
    HostNative::new("lsp-show-status!", Arity::Exactly(1), lsp_show_status),
    HostNative::with_parameters("lsp-request!", &LSP_REQUEST),
    HostNative::with_parameters("lsp-request-all!", &LSP_REQUEST_ALL),
    HostNative::with_parameters("lsp-notify!", &LSP_NOTIFY),
    HostNative::new(
        "register-lsp-notification-hook!",
        Arity::Exactly(2),
        config!(register_lsp_notification_hook),
    ),
    HostNative::new("lsp-capabilities", Arity::Exactly(1), lsp_capabilities),
    HostNative::with_parameters("lsp-capability", &LSP_CAPABILITY),
    HostNative::new("lsp-servers", Arity::Exactly(1), lsp_servers),
    HostNative::with_parameters("lsp-route", &LSP_ROUTE),
    HostNative::new("lsp-server-name", Arity::Exactly(1), lsp_server_name),
    HostNative::new("lsp-server-status", Arity::Exactly(0), lsp_server_status),
    HostNative::new(
        "lsp-server-registered?",
        Arity::Exactly(1),
        lsp_server_registered,
    ),
    HostNative::new("lsp-supersede-key", Arity::Exactly(0), lsp_supersede_key),
    HostNative::new("lsp-cancel!", Arity::Exactly(2), lsp_cancel),
    HostNative::new(
        "lsp-document-params",
        Arity::Exactly(1),
        lsp_document_params,
    ),
    HostNative::new(
        "lsp-position-params",
        Arity::Exactly(1),
        lsp_position_params,
    ),
    HostNative::new(
        "lsp-primary-range-params",
        Arity::Exactly(1),
        lsp_primary_range_params,
    ),
    HostNative::new(
        "lsp-linewise-ranges-params",
        Arity::Exactly(1),
        lsp_linewise_ranges_params,
    ),
    HostNative::new("track-position!", Arity::Exactly(1), track_position),
    HostNative::new(
        "tracked-position-params",
        Arity::Exactly(1),
        tracked_position_params,
    ),
    HostNative::new("untrack-position!", Arity::Exactly(1), untrack_position),
    HostNative::new(
        "keep-tracked-position!",
        Arity::Exactly(1),
        keep_tracked_position,
    ),
    HostNative::new(
        "lsp-position->char-offset",
        Arity::Exactly(2),
        lsp_position_to_char_offset,
    ),
    HostNative::new(
        "lsp-range->char-range",
        Arity::Exactly(2),
        lsp_range_to_char_range,
    ),
    HostNative::new(
        "lsp-label-offsets->text",
        Arity::Exactly(2),
        lsp_label_offsets_to_text,
    ),
    HostNative::new("lsp-location", Arity::Exactly(2), lsp_location),
    HostNative::new(
        "lsp-locations->places",
        Arity::Exactly(1),
        lsp_locations_to_places,
    ),
    HostNative::new(
        "lsp-locations->merged-places",
        Arity::Exactly(1),
        lsp_locations_to_merged_places,
    ),
];

/// `(register-lsp-server! name #:command c #:args '() #:init-options #f
/// #:settings #f #:env '())`: `#:env` is a list of `("KEY" . "VALUE")`
/// pairs. See [`lsp::register_lsp_server`].
fn register_lsp_server(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name],
        named: [command, args, init_options, settings, env],
        ..
    }: Arguments<1, 0, 5>,
) -> Result<Value, Error> {
    let name = decode::lsp::server_name(heap, name, "name")?;
    let command = decode::string(heap, or_false(command), "#:command")?.into_owned();
    let args = args.map_or(Ok(Vec::new()), |args| decode::strings(heap, args, "#:args"))?;
    let init_options = decode::optional(or_false(init_options), |options| {
        decode::json(heap, options, "#:init-options")
    })?;
    let settings = decode::optional(or_false(settings), |settings| {
        decode::json(heap, settings, "#:settings")
    })?;
    let env = env.map_or(Ok(Vec::new()), |env| {
        decode::string_pairs(heap, env, "#:env", ENV_PAIR_SHAPE)
    })?;
    let config = LspServerConfig {
        command,
        args,
        init_options,
        settings,
        env,
    };
    let permit = ctx.permit_outside("register-lsp-server!").map_err(raise)?;
    lsp::register_lsp_server(ctx, &permit, name, config).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(unregister-lsp-server! name)`: see [`lsp::unregister_lsp_server`].
fn unregister_lsp_server(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::lsp::server_name(heap, arguments[0], "name")?;
    lsp::unregister_lsp_server(ctx, name).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The one decode behind `set-language-servers!` and
/// `set-default-language-servers!`, the native `what`: they differ in the
/// tier the list sets.
fn queue_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &Heap,
    arguments: &[Value],
    what: &str,
    tier: ListTier,
) -> Result<Value, Error> {
    let language = decode::string(heap, arguments[0], "language")?.into_owned();
    let entries = decode::lsp::server_list(heap, arguments[1], "entries")?;
    let permit = ctx.permit_outside(what).map_err(raise)?;
    lsp::set_language_servers(ctx, &permit, tier, language, entries).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(set-language-servers! language entries)`: see
/// [`lsp::set_language_servers`].
fn set_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    queue_language_servers(
        ctx,
        heap,
        arguments,
        "set-language-servers!",
        ListTier::Explicit,
    )
}

/// `(set-default-language-servers! language entries)`: the default tier of
/// [`lsp::set_language_servers`].
fn set_default_language_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    queue_language_servers(
        ctx,
        heap,
        arguments,
        "set-default-language-servers!",
        ListTier::Default,
    )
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

/// `(lsp-stop! target)`: `target` is a server, a buffer, a pane or a server
/// name. See [`lsp::lsp_stop`].
fn lsp_stop(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let target = decode::lsp::server_target(ctx, heap, arguments[0], "target")?;
    lsp::lsp_stop(ctx, target).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-restart! target)`: see [`lsp::lsp_restart`].
fn lsp_restart(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let target = decode::lsp::server_target(ctx, heap, arguments[0], "target")?;
    let permit = ctx.permit_outside("lsp-restart!").map_err(raise)?;
    lsp::lsp_restart(ctx, &permit, target).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-show-status! pane)`: see [`lsp::lsp_show_status`].
fn lsp_show_status(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, arguments[0], "pane")?;
    lsp::lsp_show_status(ctx, pane).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// The routing keywords every request and notification shares. `to` is
/// `None` for `lsp-request-all!`, which takes no `#:to`.
fn route_spec(heap: &Heap, feature: Value, to: Option<Value>) -> Result<RouteSpec, Error> {
    Ok(RouteSpec {
        feature: decode::lsp::feature(heap, feature, "#:feature")?,
        to: to
            .map(|to| decode::optional(to, |to| decode::opaque::<ServerRef>(heap, to, "#:to")))
            .transpose()?
            .flatten(),
    })
}

/// The options both requests share: `#:unavailable`, `#:allow-stale`,
/// `#:supersede`, `#:require-focus` and `#:tracked`, in that order.
fn request_spec(
    heap: &Heap,
    method: Value,
    callback: Callback,
    route: RouteSpec,
    [unavailable, allow_stale, supersede, require_focus, tracked]: [Option<Value>; 5],
) -> Result<RequestSpec, Error> {
    Ok(RequestSpec {
        method: decode::string(heap, method, "method")?.into_owned(),
        route,
        callback,
        when_unavailable: decode::optional(or_false(unavailable), |unavailable| {
            decode::symbol_of(heap, unavailable, "#:unavailable", &WhenUnavailable::NAMED)
        })?
        .unwrap_or_default(),
        allow_stale: decode::boolean(or_false(allow_stale), "#:allow-stale")?,
        supersede: decode::optional(or_false(supersede), |key| {
            decode::opaque::<SupersedeKey>(heap, key, "#:supersede")
        })?,
        require_focus: decode::boolean(or_false(require_focus), "#:require-focus")?,
        tracked: decode::optional(or_false(tracked), |token| decode::token(token, "#:tracked"))?,
    })
}

/// `(lsp-request! buffer method params callback #:feature #f #:to #f
/// #:unavailable 'error #:allow-stale #f #:supersede #f #:require-focus #f
/// #:tracked #f)`: `callback` takes two arguments. See [`lsp::lsp_request`].
fn lsp_request(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, method, params, callback],
        named: [feature, to, options @ ..],
        ..
    }: Arguments<4, 0, 7>,
) -> Result<Value, Error> {
    let target = decode::target(heap, buffer, "buffer")?;
    let callback = decode::callback(heap, callback, "callback", 2, ctx)?;
    let target = decode::live_target_of(ctx, target, "buffer")?;
    let route = route_spec(heap, or_false(feature), Some(or_false(to)))?;
    let params = decode::params(heap, params, "params")?;
    let spec = request_spec(heap, method, callback, route, options)?;
    lsp::lsp_request(ctx, target, params, spec).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-request-all! buffer method params callback #:feature #f
/// #:unavailable 'error #:allow-stale #f #:supersede #f #:require-focus #f
/// #:tracked #f)`: `params` is a hashmap every server receives or a list of
/// `(server . params)` pairs. See [`lsp::lsp_request_all`].
fn lsp_request_all(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, method, params, callback],
        named: [feature, options @ ..],
        ..
    }: Arguments<4, 0, 6>,
) -> Result<Value, Error> {
    let target = decode::target(heap, buffer, "buffer")?;
    let callback = decode::callback(heap, callback, "callback", 2, ctx)?;
    let target = decode::live_target_of(ctx, target, "buffer")?;
    let route = route_spec(heap, or_false(feature), None)?;
    let params = decode::lsp::request_params(heap, params, "params")?;
    let spec = request_spec(heap, method, callback, route, options)?;
    lsp::lsp_request_all(ctx, target, params, spec).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-notify! buffer method params #:feature #f #:to #f)`: see
/// [`lsp::lsp_notify`].
fn lsp_notify(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer, method, params],
        named: [feature, to],
        ..
    }: Arguments<3, 0, 2>,
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let method = decode::string(heap, method, "method")?.into_owned();
    let params = decode::params(heap, params, "params")?;
    let route = route_spec(heap, or_false(feature), Some(or_false(to)))?;
    lsp::lsp_notify(ctx, bid, method, params, route).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-servers buffer)`: see [`lsp::lsp_servers`].
fn lsp_servers(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let servers = lsp::lsp_servers(ctx, bid).map_err(raise)?;
    let servers: Vec<Value> = servers
        .into_iter()
        .map(|server| heap.alloc_opaque(server))
        .collect();
    Ok(heap.alloc_list(&servers))
}

/// `(lsp-route buffer #:feature #f #:method #f)`: see [`lsp::lsp_route`].
fn lsp_route(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [buffer],
        named: [feature, method],
        ..
    }: Arguments<1, 0, 2>,
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, buffer, "buffer")?;
    let feature = decode::lsp::feature(heap, or_false(feature), "#:feature")?;
    let method = decode::optional_string(heap, or_false(method), "#:method")?;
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
    Arguments {
        required: [server],
        named: [feature, method],
        ..
    }: Arguments<1, 0, 2>,
) -> Result<Value, Error> {
    let server = decode::opaque::<ServerRef>(heap, server, "server")?;
    let feature = decode::lsp::feature(heap, or_false(feature), "#:feature")?;
    let method = decode::optional_string(heap, or_false(method), "#:method")?;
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
    let name = decode::lsp::server_name(heap, arguments[0], "name")?;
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

/// `(lsp-cancel! buffer key)`: see [`lsp::lsp_cancel`].
fn lsp_cancel(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let key = decode::opaque::<SupersedeKey>(heap, arguments[1], "key")?;
    lsp::lsp_cancel(ctx, bid, key).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(lsp-document-params buffer)`: see [`lsp::lsp_document_params`].
fn lsp_document_params(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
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

/// `(lsp-position->char-offset buffer position)`: `position` is a wire
/// position of a server's response. See [`lsp::lsp_position_to_char_offset`].
fn lsp_position_to_char_offset(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let position = decode::opaque::<JsonHandle>(heap, arguments[1], "position")?;
    let offset = lsp::lsp_position_to_char_offset(ctx, bid, &position).map_err(raise)?;
    Ok(convert::script_value(heap, offset))
}

/// `(lsp-range->char-range buffer range)`: `range` is a wire range of a
/// server's response. See [`lsp::lsp_range_to_char_range`].
fn lsp_range_to_char_range(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let bid = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let range = decode::opaque::<JsonHandle>(heap, arguments[1], "range")?;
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
    Ok(convert::string(heap, text))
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
