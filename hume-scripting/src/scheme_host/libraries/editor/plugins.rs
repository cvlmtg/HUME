//! The plugins group of `(hume editor)`: `declare-plugin!`,
//! `declared-plugins`, `declared-plugin-ref`,
//! `plugin-config` and `plugin-dir`, and the private natives that
//! `load-plugin!` and the activation procedures of `editor.scm` call.

use hume_scheme::{Arity, Error, Heap, NamedParameter, Reader, Value};

use crate::attribution::PluginId;
use crate::host::{DeclaredNames, TypedNames};
use crate::procedures::plugins::{self, LoadStep, declare_arg_label};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{
    Layers, keyword, raise, string_list, string_or_absent, text_or_absent,
};
use crate::scheme_host::{EnvironmentOwner, ScriptCtx, convert, decode, keep};

const ENTRY: NamedParameter = keyword("entry");

const COMMANDS: NamedParameter = keyword("commands");

const TYPED_COMMANDS: NamedParameter = keyword("typed-commands");

const FUNCTIONS: NamedParameter = keyword("functions");

const EVENTS: NamedParameter = keyword("events");

const LANGUAGES: NamedParameter = keyword("languages");

const TEXT_FORMATTERS: NamedParameter = keyword("text-formatters");

const CONFIG: NamedParameter = keyword("config");

const DECLARE_PLUGIN: Keyed<1, 8> = Keyed {
    named: &[
        ENTRY,
        COMMANDS,
        TYPED_COMMANDS,
        FUNCTIONS,
        EVENTS,
        LANGUAGES,
        TEXT_FORMATTERS,
        CONFIG,
    ],
    function: declare_plugin,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("declare-plugin!", &DECLARE_PLUGIN),
    HostNative::new("declared-plugins", Arity::Exactly(0), declared_plugins),
    HostNative::new(
        "declared-plugin-ref",
        Arity::Exactly(1),
        declared_plugin_ref,
    ),
    HostNative::new("plugin-config", Arity::Exactly(0), plugin_config),
    HostNative::new("plugin-dir", Arity::Exactly(0), plugin_dir),
];

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[
    HostNative::new("%load-plugin!", Arity::Exactly(3), load_plugin),
    HostNative::new(
        "%begin-lazy-activation!",
        Arity::Exactly(2),
        begin_lazy_activation,
    ),
    HostNative::new(
        "%finish-lazy-activation!",
        Arity::Exactly(1),
        finish_lazy_activation,
    ),
    HostNative::new(
        "%finish-manifest-load!",
        Arity::Exactly(2),
        finish_manifest_load,
    ),
    HostNative::new("%entry-loaded?", Arity::Exactly(2), entry_loaded),
    HostNative::new("%new-environment", Arity::Exactly(0), new_environment),
    HostNative::new("%kept-environment", Arity::Exactly(1), kept_environment),
    HostNative::new("%keep-environment!", Arity::Exactly(2), keep_environment),
];

/// The text `declare-plugin!` raises for a `#:config`.
const DECLARE_CONFIG_HINT: &str =
    "declare-plugin!: takes no #:config; pass it with (load-plugin! name #:config ...)";

/// The list a keyword of `declare-plugin!` was given: the strings of
/// `arguments[at]` when the call supplied it (the boolean after it), none
/// otherwise.
fn declared_list(
    ctx: &ScriptCtx<'_>,
    heap: &Heap,
    slot: Option<Value>,
    keyword: &str,
) -> Result<Vec<String>, Error> {
    slot.map_or(Ok(Vec::new()), |list| {
        decode::strings(heap, list, &declare_arg_label(ctx, keyword))
    })
}

/// The typed commands `#:typed-commands` lists, each a name or a list of a
/// name and its aliases.
fn declared_typed(
    ctx: &ScriptCtx<'_>,
    heap: &Heap,
    slot: Option<Value>,
) -> Result<Vec<TypedNames>, Error> {
    let Some(list) = slot else {
        return Ok(Vec::new());
    };
    let label = declare_arg_label(ctx, "#:typed-commands");
    decode::list(heap, list, &label)?
        .into_iter()
        .map(|item| decode::typed_names(heap, item, &label))
        .collect()
}

/// `(declare-plugin! name #:entry #f #:commands '() #:typed-commands '()
/// #:functions '() #:events '() #:languages '() #:text-formatters '()
/// #:config)`: see [`plugins::declare_plugin`].
/// `#:config` is refused: a plugin's config comes from its `load-plugin!`.
fn declare_plugin(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name],
        named:
            [
                entry,
                commands,
                typed_commands,
                functions,
                events,
                languages,
                formatters,
                config,
            ],
        ..
    }: Arguments<1, 0, 8>,
) -> Result<Value, Error> {
    if config.is_some() {
        return Err(raise(DECLARE_CONFIG_HINT.to_owned()));
    }
    let name = decode::string(heap, name, "name")?.into_owned();
    let entry = decode::optional_string(heap, or_false(entry), "#:entry")?;
    let names = DeclaredNames {
        commands: declared_list(ctx, heap, commands, "#:commands")?,
        typed_commands: declared_typed(ctx, heap, typed_commands)?,
        functions: declared_list(ctx, heap, functions, "#:functions")?,
    };
    let events_label = declare_arg_label(ctx, "#:events");
    let events = events.map_or(Ok(Vec::new()), |events| {
        decode::list(heap, events, &events_label)?
            .into_iter()
            .map(|event| decode::symbol(heap, event, &events_label).map(str::to_owned))
            .collect()
    })?;
    let languages = declared_list(ctx, heap, languages, "#:languages")?;
    let formatters = declared_list(ctx, heap, formatters, "#:text-formatters")?;
    plugins::declare_plugin(ctx, &name, entry, names, events, languages, formatters)
        .map_err(raise)?;
    Ok(Value::Unspecified)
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
    let step = plugins::load_plugin(ctx, &name, config, git_ref).map_err(raise)?;
    Ok(match step {
        LoadStep::Done => convert::ABSENT,
        LoadStep::Manifest(path) => convert::string(heap, path),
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
    let path = plugins::begin_lazy_activation(ctx, &plugin, entry).map_err(raise)?;
    Ok(string_or_absent(heap, path))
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
    plugins::finish_manifest_load(run, failures, &name, failure).map_err(raise)?;
    Ok(Value::Unspecified)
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

/// `(%new-environment)`: the pair of an environment that defines nothing and
/// the declaration to evaluate in it before any other code, which imports
/// the layers.
fn new_environment(ctx: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let environment = heap.alloc_interaction_environment()?;
    let declaration = import_declaration(heap, ctx.layers);
    Ok(Value::Pair(heap.alloc_pair(environment, declaration)))
}

/// `(%kept-environment owner)`: the environment the code of `owner` runs in,
/// `#f` before `%keep-environment!` has given it one.
fn kept_environment(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let owner = environment_owner(heap, arguments[0])?;
    Ok(ctx
        .environments
        .get(&owner)
        .map_or(convert::ABSENT, |root| heap.rooted(root)))
}

/// `(%keep-environment! owner environment)`: makes `environment` the one
/// every later ask for `owner` answers.
fn keep_environment(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let owner = environment_owner(heap, arguments[0])?;
    ctx.environments.insert(owner, heap.root(arguments[1]));
    Ok(Value::Unspecified)
}

/// The declaration that imports every layer of `layers`, as the datum
/// `eval` reads.
fn import_declaration(heap: &mut Heap, layers: &Layers) -> Value {
    let text = layers.import_text();
    match Reader::new(&text).read(heap) {
        Ok(Some((declaration, _))) => declaration,
        Ok(None) | Err(_) => unreachable!("the import of the layers is one datum: {text}"),
    }
}
