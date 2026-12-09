//! Plugin lifecycle builtins: `%declare-plugin!`, `%load-plugin!`,
//! `resolve-plugin-path`, `declared-plugins`, `declared-plugin-ref`,
//! `loaded-plugins`.
//!
//! `%declare-plugin!` backs the Scheme `declare-plugin!` wrapper: it declares
//! one lazy entry. `%load-plugin!` backs `load-plugin!`: a plugin with a
//! `manifest.scm` is lazy, one without loads eagerly. Both wrappers are defined
//! in the bootstrap; see `builtins/mod.rs`. The builtins that activate a
//! declared entry live in `activation`.

use steel::rerrs::SteelErr;
use steel::rvals::SteelVal;

use crate::{Rooted, SteelCtx};

use super::SteelResult;
use super::args::{
    ABSENT, list_items, list_to_strings, optional_string_arg, string_list, symbol_hash,
};
use super::errors::generic_err;
use super::hooks::event_symbol_arg;
use crate::procedures::plugins::{self, LoadStep, declare_arg_label};
use paths::require_program_for_path;

// ── Builtins ──────────────────────────────────────────────────────────────────

/// `(%declare-plugin! name entry commands typed-commands events languages)`:
/// backs the Scheme `declare-plugin!` wrapper. Top-level only, so a plugin
/// can never declare another plugin.
///
/// `#:events` are event-name symbols, decoded as `register-hook!` decodes
/// its own; the other lists are strings. Every list is decoded before the
/// shared function validates any of them. See [`plugins::declare_plugin`].
pub(crate) fn declare_plugin(
    ctx: &mut SteelCtx,
    name: String,
    entry: SteelVal,
    commands: SteelVal,
    typed_commands: SteelVal,
    events: SteelVal,
    languages: SteelVal,
) -> SteelResult {
    let entry = optional_string_arg(entry, "plugin entry")?;
    let commands = list_to_strings(commands, &declare_arg_label(ctx, "#:commands"))?;
    let typed_commands =
        list_to_strings(typed_commands, &declare_arg_label(ctx, "#:typed-commands"))?;
    let evt_label = declare_arg_label(ctx, "#:events");
    let events = list_items(events, &evt_label)?
        .iter()
        .map(|v| event_symbol_arg(v, &evt_label).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let languages = list_to_strings(languages, &declare_arg_label(ctx, "#:languages"))?;
    plugins::declare_plugin(
        ctx,
        &name,
        entry,
        commands,
        typed_commands,
        events,
        languages,
    )
    .map_err(generic_err)?;
    Ok(SteelVal::Void)
}

/// `(resolve-plugin-path name)`: return the resolved path string if the
/// plugin file exists on disk, or `#f` if absent.  Raises a Steel error for
/// malformed names.
pub(crate) fn resolve_plugin_path(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(path_value(
        plugins::resolve_plugin_path(ctx, &name).map_err(generic_err)?,
    ))
}

/// `(%load-plugin! name config ref)`: Rust primitive backing the Scheme
/// `load-plugin!` wrapper. `config` is a hash with symbol keys and `ref` is
/// `#f` or a string.
///
/// Answers what [`plugins::load_plugin`] leaves to do: a `(require "<abs
/// manifest.scm>")` string the wrapper evaluates and hands the outcome of to
/// `%finish-manifest-load!`, `#t` to activate the plugin now, or `#f` for
/// nothing.
pub(crate) fn load_plugin(
    ctx: &mut SteelCtx,
    name: String,
    config: SteelVal,
    git_ref: SteelVal,
) -> SteelResult {
    let git_ref = optional_string_arg(git_ref, "#:ref")?;
    check_config(&config)?;
    let step = plugins::load_plugin(ctx, &name, Rooted::new(config), git_ref, |manifest| {
        require_program_for_path(manifest, "plugin manifest")
    })
    .map_err(generic_err)?;
    Ok(match step {
        LoadStep::Done => ABSENT,
        LoadStep::Manifest(program) => SteelVal::StringV(program.into()),
        LoadStep::Activate => SteelVal::BoolV(true),
    })
}

/// `(loaded-plugins)`: return a Steel list of plugin names whose `plugin.scm`
/// entry is in `Loaded` state.
pub(crate) fn loaded_plugins(ctx: &mut SteelCtx) -> SteelResult {
    Ok(string_list(plugins::loaded_plugins(ctx)))
}

/// `(declared-plugins)`: return a Steel list of every declared plugin name,
/// `core:*` included.
pub(crate) fn declared_plugins(ctx: &mut SteelCtx) -> SteelResult {
    Ok(string_list(plugins::declared_plugins(ctx)))
}

/// `(declared-plugin-ref name)`: the `#:ref` the last `load-plugin!` of
/// `name` passed, or `#f`. Raises for a malformed name.
pub(crate) fn declared_plugin_ref(ctx: &mut SteelCtx, name: String) -> SteelResult {
    Ok(plugins::declared_plugin_ref(ctx, &name)
        .map_err(generic_err)?
        .map_or(ABSENT, |git_ref| SteelVal::StringV(git_ref.into())))
}

/// `#:config` is a hash with symbol keys, the shape of every structured value
/// a script passes.
fn check_config(config: &SteelVal) -> Result<(), SteelErr> {
    let SteelVal::HashMapV(map) = config else {
        steel::stop!(TypeMismatch => "#:config must be a hash, got {}", config);
    };
    match map.keys().find(|key| !matches!(key, SteelVal::SymbolV(_))) {
        Some(SteelVal::StringV(key)) => steel::stop!(TypeMismatch =>
            "#:config: key {:?} must be a symbol: '{}", key.as_str(), key),
        Some(key) => steel::stop!(TypeMismatch => "#:config: key {} must be a symbol", key),
        None => Ok(()),
    }
}

/// `(plugin-config)`: return the calling plugin's `#:config` value, or an
/// empty hash if none was passed.
pub(crate) fn plugin_config(ctx: &mut SteelCtx) -> SteelResult {
    Ok(match plugins::plugin_config(ctx).map_err(generic_err)? {
        Some(config) => config.value().clone(),
        None => symbol_hash([]),
    })
}

/// `(plugin-dir)`: the directory holding the calling plugin's own files, or
/// `#f` when the root for that plugin's kind is unset. The calling plugin is
/// `(plugin-config)`'s.
pub(crate) fn plugin_dir(ctx: &mut SteelCtx) -> SteelResult {
    Ok(path_value(plugins::plugin_dir(ctx).map_err(generic_err)?))
}

/// A path as a Steel string, `#f` for none.
fn path_value(path: Option<std::path::PathBuf>) -> SteelVal {
    path.map_or(ABSENT, |p| {
        SteelVal::StringV(p.to_string_lossy().into_owned().into())
    })
}

pub(super) mod activation;
pub(crate) mod paths;

//
// Parsing tests (valid/invalid plugin names, segments) live in
// `hume_scripting::attribution::tests` alongside `PluginId::parse`.  The tests here
// cover only the builtins' Steel-facing behaviour.

#[cfg(test)]
mod tests;
