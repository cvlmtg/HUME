//! Server registration and per-language server lists, and the commands
//! that stop, restart and report a running server.

use steel::rerrs::{ErrorKind, SteelErr};
use steel::rvals::{FromSteelVal, SteelVal};

use hume_core::{ListEntry, ListTier, LspFeature, LspFeatureSet, LspServerConfig, ServerName};

use crate::SteelCtx;
use crate::host::FocusedHandle;
use crate::procedures::lsp as procedure;
use crate::procedures::panes::PaneNeed;
use crate::procedures::shapes::ENV_PAIR_SHAPE;
use crate::types::LspServerTarget;

use crate::builtins::SteelResult;
use crate::builtins::args::{
    BuiltinArg, LiveBuffer, hash_entry, list_to_string_pairs, list_to_strings, optional_json_arg,
    optional_list_items, string_arg, symbol_enum_arg,
};
use crate::builtins::errors::generic_err;

/// A registration or list-entry server name, as [`ServerName::parse`]
/// accepts it.
pub(super) fn server_name_arg(val: SteelVal, ctx_name: &str) -> Result<ServerName, SteelErr> {
    let name = string_arg(val, ctx_name)?;
    procedure::server_name(&name, ctx_name).map_err(generic_err)
}

/// `(%register-lsp-server! name command args init-options settings env)`
///
/// Callable from init.scm, plugin activation, or a command/hook body,
/// unlike `%define-language!`, this is not gated to init/activation-only.
/// Queues a registration keyed by `name`: see
/// [`procedure::register_lsp_server`].
///
/// `args` is a list of strings; `env` is a list of
/// `("KEY" . "VALUE")` dotted pairs, applied additively to the spawned
/// process's inherited environment.
// Each param is a positional/keyword arg the `builtins!` table maps 1:1 from
// `register-lsp-server!`'s own Steel signature. Bundling them into a struct
// would break that direct correspondence for no benefit, since every arg is
// already decoded and validated independently right below.
#[allow(clippy::too_many_arguments)]
pub(crate) fn register_lsp_server(
    ctx: &mut SteelCtx,
    name: SteelVal,
    command: SteelVal,
    args_val: SteelVal,
    init_options: SteelVal,
    settings: SteelVal,
    env_val: SteelVal,
) -> SteelResult {
    let name = server_name_arg(name, "name")?;
    let config = LspServerConfig {
        command: string_arg(command, "command")?,
        args: list_to_strings(args_val, "args")?,
        init_options: optional_json_arg(init_options, "init-options")?,
        settings: optional_json_arg(settings, "settings")?,
        env: list_to_string_pairs(env_val, "env", ENV_PAIR_SHAPE)?,
    };
    procedure::register_lsp_server(ctx, name, config).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(unregister-lsp-server! name)`: queues removal of `name`'s
/// registration; see [`procedure::unregister_lsp_server`].
pub(crate) fn unregister_lsp_server(ctx: &mut SteelCtx, name: SteelVal) -> SteelResult {
    let name = server_name_arg(name, "name")?;
    procedure::unregister_lsp_server(ctx, name).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// One server-list entry: a server name, or a hash with a `'name` and at
/// most one of `'only-features`/`'except-features`. Every shape error
/// raises, so a typo cannot widen a filter.
fn list_entry_arg(item: SteelVal, ctx_name: &str) -> Result<ListEntry, SteelErr> {
    if !matches!(item, SteelVal::HashMapV(_)) {
        return procedure::list_entry(server_name_arg(item, ctx_name)?, None, None)
            .map_err(generic_err);
    }
    let entry = hash_entry(item, ctx_name, procedure::SERVER_ENTRY_KEYS)?;
    let name = server_name_arg(entry.required("name")?, ctx_name)?;
    let only = entry
        .optional("only-features")
        .map(|only| feature_set_arg(only, "only-features", ctx_name))
        .transpose()?;
    let except = entry
        .optional("except-features")
        .map(|except| feature_set_arg(except, "except-features", ctx_name))
        .transpose()?;
    procedure::list_entry(name, only, except).map_err(generic_err)
}

/// A list of feature names, the value of a list entry's `key`.
fn feature_set_arg(val: SteelVal, key: &str, ctx_name: &str) -> Result<LspFeatureSet, SteelErr> {
    let label = format!("{ctx_name} '{key}");
    list_to_strings(val, &label)?
        .iter()
        .map(|name| symbol_enum_arg(name, &label, &LspFeature::NAMED))
        .collect()
}

/// The one decode behind `set-language-servers!` and
/// `set-default-language-servers!`: they differ only in the tier the list
/// sets. `entries` is a list of server names/hashes, or `#f` to clear the
/// list from the calling code's origin.
fn queue_language_servers(
    ctx: &mut SteelCtx,
    language: SteelVal,
    entries: SteelVal,
    tier: ListTier,
) -> SteelResult {
    let language = string_arg(language, "language")?;
    let entries = optional_list_items(entries, "entries")?
        .map(|items| {
            items
                .into_iter()
                .map(|item| list_entry_arg(item, "entries"))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    procedure::set_language_servers(ctx, tier, language, entries).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(set-language-servers! language entries)`: `language`'s ordered server
/// list, ranked as `RunState::registration_origin`: the user's beats a
/// plugin's whatever the call order.
pub(crate) fn set_language_servers(
    ctx: &mut SteelCtx,
    language: SteelVal,
    entries: SteelVal,
) -> SteelResult {
    queue_language_servers(ctx, language, entries, ListTier::Explicit)
}

/// `(set-default-language-servers! language entries)`: a default list for
/// `language`, which applies only while no explicit list is set, whichever
/// origins wrote them. Among defaults the highest origin's applies.
pub(crate) fn set_default_language_servers(
    ctx: &mut SteelCtx,
    language: SteelVal,
    entries: SteelVal,
) -> SteelResult {
    queue_language_servers(ctx, language, entries, ListTier::Default)
}

/// `(lsp-language-servers language)` → the servers `language`'s buffers
/// attach to, in order: one `(hash 'name n)` per server, with
/// `'only-features` or `'except-features` (a list of feature symbols) when
/// its list entry filters it. Reads through this eval's queued list writes
/// and registrations, as `lsp-server-registered?` does.
pub(crate) fn lsp_language_servers(ctx: &mut SteelCtx, language: SteelVal) -> SteelResult {
    let language = string_arg(language, "language")?;
    Ok(procedure::lsp_language_servers(ctx, &language)
        .map_err(generic_err)?
        .into_steel_return())
}

/// `(lsp-stop! target)`: `target` a server value (that running server), a
/// pane (every server attached to its buffer) or a string/symbol (every
/// running instance of that server name).
/// Queues a stop, applied at the end of the current eval (see
/// `Editor::apply_lsp_server_ops`); the report of how many servers stopped is
/// emitted by that same drain.
pub(crate) fn lsp_stop(ctx: &mut SteelCtx, target: LspServerTarget) -> SteelResult {
    procedure::lsp_stop(ctx, target).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(lsp-restart! target)`: same argument shape as `lsp-stop!`. Queues a
/// stop-then-respawn, applied at the end of the current eval.
pub(crate) fn lsp_restart(ctx: &mut SteelCtx, target: LspServerTarget) -> SteelResult {
    procedure::lsp_restart(ctx, target).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(lsp-show-status! pane)`: queues opening the `[lsp-status]` read-only
/// view on `pane`, applied at the end of the current eval. The editor checks
/// then that `pane` is still the focused pane, and reports a refusal instead
/// of opening the view.
pub(crate) fn lsp_show_status(ctx: &mut SteelCtx, pane: FocusedHandle) -> SteelResult {
    procedure::lsp_show_status(ctx, pane).map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(lsp-stop! target)` / `(lsp-restart! target)`'s `target` argument, ahead
/// of [`BuiltinArg::resolve`]'s liveness check on the `Buffer` case. A
/// server value names that one instance, a pane decodes like [`LiveBuffer`]
/// (only its buffer is used), and a
/// string or symbol names a registered server (required: there is no
/// "focused buffer" fallback to decode `#f` into).
#[derive(Debug)]
pub(crate) enum LspTargetArg {
    Server(crate::ServerRef),
    Buffer(LiveBuffer),
    Name(String),
}

impl FromSteelVal for LspTargetArg {
    fn from_steelval(val: &SteelVal) -> Result<Self, SteelErr> {
        if let Some(server) = crate::ServerRef::from_steel_val(val) {
            return Ok(LspTargetArg::Server(server));
        }
        if let Ok(pane) = LiveBuffer::from_steelval(val) {
            return Ok(LspTargetArg::Buffer(pane));
        }
        match val {
            SteelVal::StringV(s) => Ok(LspTargetArg::Name(s.to_string())),
            SteelVal::SymbolV(s) => Ok(LspTargetArg::Name(s.to_string())),
            _ => Err(SteelErr::new(
                ErrorKind::TypeMismatch,
                "expected a server, a pane or a server name".to_string(),
            )),
        }
    }
}

impl BuiltinArg for LspTargetArg {
    const PANE_NEED: Option<PaneNeed> = LiveBuffer::PANE_NEED;
    type Out = crate::types::LspServerTarget;
    fn resolve(
        self,
        ctx: &mut crate::SteelCtx,
        arg: &'static str,
    ) -> Result<crate::types::LspServerTarget, SteelErr> {
        match self {
            LspTargetArg::Server(server) => Ok(crate::types::LspServerTarget::Server(server.id)),
            LspTargetArg::Buffer(pane) => Ok(crate::types::LspServerTarget::Buffer(
                pane.resolve(ctx, arg)?,
            )),
            LspTargetArg::Name(server) => procedure::server_name(&server, arg)
                .map(crate::types::LspServerTarget::Name)
                .map_err(generic_err),
        }
    }
}
