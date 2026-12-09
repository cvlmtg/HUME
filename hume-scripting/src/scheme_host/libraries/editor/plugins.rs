//! The plugins group of `(hume editor)`: `declare-plugin!`,
//! `loaded-plugins`, `declared-plugins`, `declared-plugin-ref`,
//! `plugin-config` and `plugin-dir`, and the private natives that
//! `load-plugin!` and the activation procedures of `editor.scm` call.

use std::path::Path;

use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::attribution::PluginId;
use crate::procedures::plugins::{self, LoadStep, declare_arg_label};
use crate::scheme_host::libraries::{
    raise, string_list, string_or_absent, supplied, text_or_absent,
};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode, keep, layers};
use crate::value::ScriptValue;

const ENTRY: NamedParameter = NamedParameter {
    name: "entry",
    required: false,
};

const COMMANDS: NamedParameter = NamedParameter {
    name: "commands",
    required: false,
};

const TYPED_COMMANDS: NamedParameter = NamedParameter {
    name: "typed-commands",
    required: false,
};

const EVENTS: NamedParameter = NamedParameter {
    name: "events",
    required: false,
};

const LANGUAGES: NamedParameter = NamedParameter {
    name: "languages",
    required: false,
};

const CONFIG: NamedParameter = NamedParameter {
    name: "config",
    required: false,
};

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
    Native::<ScriptEmbedding>::new("%lazy-command-owner", Arity::Exactly(1), lazy_command_owner),
    Native::<ScriptEmbedding>::new("%entry-loaded?", Arity::Exactly(2), entry_loaded),
    Native::<ScriptEmbedding>::new("%plugin-environment", Arity::Exactly(1), plugin_environment),
];

/// The text `declare-plugin!` raises for a `#:config`.
const DECLARE_CONFIG_HINT: &str =
    "declare-plugin!: takes no #:config; pass it with (load-plugin! name #:config ...)";

/// The entry file `value` names, `#f` for the plugin's main file, read for
/// the parameter `parameter`.
fn entry_file(heap: &Heap, value: Value, parameter: &str) -> Result<Option<String>, Error> {
    decode::optional(value, |file| {
        decode::string(heap, file, parameter).map(std::borrow::Cow::into_owned)
    })
}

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
    let entry = entry_file(heap, arguments[1], "#:entry")?;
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
        Some(config) => heap.rooted(config.scheme()),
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
    let git_ref = decode::optional(arguments[2], |value| {
        decode::string(heap, value, "#:ref").map(std::borrow::Cow::into_owned)
    })?;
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
    let entry = entry_file(heap, arguments[1], "entry")?;
    let path = plugins::begin_lazy_activation(ctx, &plugin, entry, path_text).map_err(raise)?;
    Ok(string_or_absent(heap, path))
}

/// The text of the failure `value` carries: `#f` for none.
fn failure(heap: &Heap, value: Value) -> Result<Option<String>, Error> {
    decode::optional(value, |text| {
        decode::string(heap, text, "failure").map(std::borrow::Cow::into_owned)
    })
}

/// `(%finish-lazy-activation! failure)`: see
/// [`plugins::finish_lazy_activation`]. `failure` is `#f` or the text of what
/// the body raised.
fn finish_lazy_activation(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let failure = failure(heap, arguments[0])?;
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
    let failure = failure(heap, arguments[1])?;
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
    let entry = entry_file(heap, arguments[1], "entry")?;
    Ok(Value::Bool(
        plugins::entry_loaded(ctx, &plugin, entry).map_err(raise)?,
    ))
}

/// `(%plugin-environment plugin)`: the pair of the environment the code of
/// `plugin` runs in and what to evaluate in it before any of that code
/// does. The environment is made on the first ask, and the second element is
/// the declaration importing [`layers`]; later asks answer the same
/// environment with `#f` in its place.
fn plugin_environment(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "plugin")?;
    let id = PluginId::parse(&name).map_err(raise)?;
    if let Some(root) = ctx.plugin_environments.get(&id) {
        let environment = heap.rooted(root);
        return Ok(Value::Pair(
            heap.alloc_pair(environment, Value::Bool(false)),
        ));
    }
    let environment = heap.alloc_interaction_environment()?;
    ctx.plugin_environments.insert(id, heap.root(environment));
    let declaration = import_declaration(heap);
    Ok(Value::Pair(heap.alloc_pair(environment, declaration)))
}

/// `(import <set> ...)` over [`layers`], as the datum `eval` reads.
fn import_declaration(heap: &mut Heap) -> Value {
    let sets: Vec<Value> = layers()
        .into_iter()
        .map(|set| {
            let parts: Vec<Value> = set
                .into_iter()
                .map(|part| match part {
                    hume_scheme::LibraryNamePart::Identifier(name) => {
                        Value::Symbol(heap.intern(&name))
                    }
                    hume_scheme::LibraryNamePart::Integer(n) => {
                        Value::Fixnum(i64::try_from(n).unwrap_or(i64::MAX))
                    }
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
