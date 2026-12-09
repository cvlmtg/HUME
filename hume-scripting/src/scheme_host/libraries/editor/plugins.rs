//! The plugins group of `(hume editor)`: `declare-plugin!`,
//! `loaded-plugins`, `declared-plugins`, `declared-plugin-ref`,
//! `plugin-config` and `plugin-dir`, and the private natives that
//! `load-plugin!` and the activation procedures of `editor.scm` call.

use std::path::Path;

use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::attribution::PluginId;
use crate::procedures::plugins::{self, LoadStep, declare_arg_label};
use crate::scheme_host::libraries::{
    Layers, keyword, raise, string_list, string_or_absent, supplied, text_or_absent,
};
use crate::scheme_host::{
    EnvironmentOwner, ScriptCtx, ScriptEmbedding, convert, decode, keep, report,
};
use crate::value::ScriptValue;

const ENTRY: NamedParameter = keyword("entry");

const COMMANDS: NamedParameter = keyword("commands");

const TYPED_COMMANDS: NamedParameter = keyword("typed-commands");

const EVENTS: NamedParameter = keyword("events");

const LANGUAGES: NamedParameter = keyword("languages");

const CONFIG: NamedParameter = keyword("config");

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "declare-plugin!",
        Parameters {
            required: 1,
            optional: 0,
            named: &[ENTRY, COMMANDS, TYPED_COMMANDS, EVENTS, LANGUAGES, CONFIG],
            rest: false,
        },
        declare_plugin,
    ),
    Native::<ScriptEmbedding>::new("loaded-plugins", Arity::Exactly(0), loaded_plugins),
    Native::<ScriptEmbedding>::new("declared-plugins", Arity::Exactly(0), declared_plugins),
    Native::<ScriptEmbedding>::new(
        "declared-plugin-ref",
        Arity::Exactly(1),
        declared_plugin_ref,
    ),
    Native::<ScriptEmbedding>::new("plugin-config", Arity::Exactly(0), plugin_config),
    Native::<ScriptEmbedding>::new("plugin-dir", Arity::Exactly(0), plugin_dir),
];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("%load-plugin!", Arity::Exactly(3), load_plugin),
    Native::<ScriptEmbedding>::new(
        "%begin-lazy-activation!",
        Arity::Exactly(2),
        begin_lazy_activation,
    ),
    Native::<ScriptEmbedding>::new(
        "%finish-lazy-activation!",
        Arity::Exactly(1),
        finish_lazy_activation,
    ),
    Native::<ScriptEmbedding>::new(
        "%finish-manifest-load!",
        Arity::Exactly(2),
        finish_manifest_load,
    ),
    Native::<ScriptEmbedding>::new("%error-report", Arity::Exactly(1), error_report),
    Native::<ScriptEmbedding>::new("%lazy-command-owner", Arity::Exactly(1), lazy_command_owner),
    Native::<ScriptEmbedding>::new("%entry-loaded?", Arity::Exactly(2), entry_loaded),
    Native::<ScriptEmbedding>::new("%environment", Arity::Exactly(1), environment),
    Native::<ScriptEmbedding>::new("%keep-environment!", Arity::Exactly(2), keep_environment),
];

/// The text `declare-plugin!` raises for a `#:config`.
const DECLARE_CONFIG_HINT: &str =
    "declare-plugin!: takes no #:config; pass it with (load-plugin! name #:config ...)";

/// The path as the text the Scheme of `editor.scm` loads it by.
fn path_text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("plugin path is not UTF-8 text: {}", path.display()))
}

/// The list a keyword of `declare-plugin!` was given: the strings of
/// `arguments[at]` when the call supplied it (the boolean after it), none
/// otherwise.
fn declared_list(
    ctx: &ScriptCtx<'_>,
    heap: &Heap,
    arguments: &[Value],
    at: usize,
    keyword: &str,
) -> Result<Vec<String>, Error> {
    if supplied(arguments, at + 1) {
        decode::strings(heap, arguments[at], &declare_arg_label(ctx, keyword))
    } else {
        Ok(Vec::new())
    }
}

/// `(declare-plugin! name #:entry #f #:commands '() #:typed-commands '()
/// #:events '() #:languages '() #:config)`: see [`plugins::declare_plugin`].
/// `#:config` is refused: a plugin's config comes from its `load-plugin!`.
fn declare_plugin(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    if supplied(arguments, 12) {
        return Err(raise(DECLARE_CONFIG_HINT.to_owned()));
    }
    let name = decode::string(heap, arguments[0], "name")?.into_owned();
    let entry = decode::optional_string(heap, arguments[1], "#:entry")?;
    let commands = declared_list(ctx, heap, arguments, 3, "#:commands")?;
    let typed_commands = declared_list(ctx, heap, arguments, 5, "#:typed-commands")?;
    let events_label = declare_arg_label(ctx, "#:events");
    let events = if supplied(arguments, 8) {
        decode::list(heap, arguments[7], &events_label)?
            .into_iter()
            .map(|event| decode::symbol(heap, event, &events_label).map(str::to_owned))
            .collect::<Result<_, _>>()?
    } else {
        Vec::new()
    };
    let languages = declared_list(ctx, heap, arguments, 9, "#:languages")?;
    plugins::declare_plugin(
        ctx,
        &name,
        entry,
        commands,
        typed_commands,
        events,
        languages,
    )
    .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(loaded-plugins)`: see [`plugins::loaded_plugins`].
fn loaded_plugins(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(string_list(heap, plugins::loaded_plugins(ctx)))
}

/// `(declared-plugins)`: see [`plugins::declared_plugins`].
fn declared_plugins(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(string_list(heap, plugins::declared_plugins(ctx)))
}

/// `(declared-plugin-ref name)`: see [`plugins::declared_plugin_ref`].
fn declared_plugin_ref(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let git_ref = plugins::declared_plugin_ref(ctx, &name).map_err(raise)?;
    Ok(string_or_absent(heap, git_ref))
}

/// `(plugin-config)`: the calling plugin's config, an empty hashmap when
/// none was passed. See [`plugins::plugin_config`].
fn plugin_config(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(match plugins::plugin_config(ctx).map_err(raise)? {
        Some(config) => convert::held(heap, &config),
        None => heap.alloc_hashmap(&[]),
    })
}

/// `(plugin-dir)`: see [`plugins::plugin_dir`].
fn plugin_dir(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let dir = plugins::plugin_dir(ctx).map_err(raise)?;
    Ok(text_or_absent(heap, dir.as_deref()))
}

/// `(%load-plugin! name config ref)`: what [`plugins::load_plugin`] leaves
/// `load-plugin!` to do: the path of the manifest to load, `#t` to activate
/// the plugin now, `#f` for nothing. `config` is a hashmap with symbol keys.
fn load_plugin(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?.into_owned();
    decode::symbol_keyed(heap, arguments[1], "#:config")?;
    let git_ref = decode::optional_string(heap, arguments[2], "#:ref")?;
    let config = keep(heap, arguments[1]);
    let step = plugins::load_plugin(ctx, &name, config, git_ref, path_text).map_err(raise)?;
    Ok(match step {
        LoadStep::Done => Value::Bool(false),
        LoadStep::Manifest(path) => Value::String(heap.alloc_string(path)),
        LoadStep::Activate => Value::Bool(true),
    })
}

/// `(%begin-lazy-activation! plugin entry)`: the path of the entry to load,
/// `#f` when there is nothing to activate. See
/// [`plugins::begin_lazy_activation`].
fn begin_lazy_activation(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let plugin = decode::string(heap, arguments[0], "plugin")?.into_owned();
    let entry = decode::optional_string(heap, arguments[1], "entry")?;
    let path = plugins::begin_lazy_activation(ctx, &plugin, entry, path_text).map_err(raise)?;
    Ok(string_or_absent(heap, path))
}

/// `(%error-report value)`: see [`report::error_report`]. The text a
/// plugin's failed body or manifest is logged with.
fn error_report(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let text = report::error_report(heap, arguments[0]);
    Ok(Value::String(heap.alloc_string(text)))
}

/// `(%finish-lazy-activation! failure)`: see
/// [`plugins::finish_lazy_activation`]. `failure` is `#f` or the report of
/// what the body raised.
fn finish_lazy_activation(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let failure = decode::optional_string(heap, arguments[0], "failure")?;
    let (run, failures) = ctx.run_and_failures();
    plugins::finish_lazy_activation(run, failures, failure).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%finish-manifest-load! name failure)`: see
/// [`plugins::finish_manifest_load`].
fn finish_manifest_load(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?.into_owned();
    let failure = decode::optional_string(heap, arguments[1], "failure")?;
    let (run, failures) = ctx.run_and_failures();
    plugins::finish_manifest_load(run, failures, &name, failure, |text| text).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(%lazy-command-owner name)`: the `(plugin entry label)` strings of the
/// entry that owns the lazy command `name`, `#f` for none. See
/// [`plugins::lazy_command_owner`].
fn lazy_command_owner(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(match plugins::lazy_command_owner(ctx, &name) {
        Some((plugin, entry, label)) => string_list(heap, vec![plugin, entry, label]),
        None => convert::script_value(heap, ScriptValue::ABSENT),
    })
}

/// `(%entry-loaded? plugin entry)`: see [`plugins::entry_loaded`].
fn entry_loaded(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let plugin = decode::string(heap, arguments[0], "plugin")?;
    let entry = decode::optional_string(heap, arguments[1], "entry")?;
    Ok(Value::Bool(
        plugins::entry_loaded(ctx, &plugin, entry).map_err(raise)?,
    ))
}

/// Whose environment `owner` names: a plugin's by its name, and for `#f`
/// the one HUME's runtime scripts share.
fn environment_owner(heap: &Heap, owner: Value) -> Result<EnvironmentOwner, Error> {
    Ok(match decode::optional_string(heap, owner, "owner")? {
        Some(name) => EnvironmentOwner::Plugin(PluginId::parse(&name).map_err(raise)?),
        None => EnvironmentOwner::Core,
    })
}

/// `(%environment owner)`: the pair of the environment the code of `owner`
/// runs in and what to evaluate in it before any of that code does. An
/// owner whose environment is kept gets it with `#f` in its place. Any
/// other gets a new environment with the declaration importing the layers,
/// and keeps it only once `%keep-environment!` says the declaration has run.
fn environment(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let owner = environment_owner(heap, arguments[0])?;
    if let Some(root) = ctx.environments.get(&owner) {
        let environment = heap.rooted(root);
        return Ok(Value::Pair(
            heap.alloc_pair(environment, Value::Bool(false)),
        ));
    }
    let environment = heap.alloc_interaction_environment()?;
    let declaration = import_declaration(heap, ctx.layers);
    Ok(Value::Pair(heap.alloc_pair(environment, declaration)))
}

/// `(%keep-environment! owner environment)`: makes `environment`, which
/// `%environment` made for `owner` and whose declaration has been
/// evaluated, the one every later ask for `owner` answers.
fn keep_environment(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let owner = environment_owner(heap, arguments[0])?;
    ctx.environments.insert(owner, heap.root(arguments[1]));
    Ok(Value::Unspecified)
}

/// `(import <set> ...)` over `layers`, as the datum `eval` reads.
fn import_declaration(heap: &mut Heap, layers: &Layers) -> Value {
    let sets: Vec<Value> = layers
        .import_sets()
        .into_iter()
        .map(|set| {
            let parts: Vec<Value> = set
                .into_iter()
                .map(|part| match part {
                    hume_scheme::LibraryNamePart::Identifier(name) => {
                        Value::Symbol(heap.intern(&name))
                    }
                    hume_scheme::LibraryNamePart::Integer(n) => Value::Fixnum(
                        i64::try_from(n).expect("a provided library's name part fits a fixnum"),
                    ),
                })
                .collect();
            heap.alloc_list(&parts)
        })
        .collect();
    let import = Value::Symbol(heap.intern("import"));
    let mut form = vec![import];
    form.extend(sets);
    heap.alloc_list(&form)
}
