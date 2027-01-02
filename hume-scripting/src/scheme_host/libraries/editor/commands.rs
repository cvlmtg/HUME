//! The commands group of `(hume editor)`: `define-command!`,
//! `define-function!`, `define-typed-command!`, `key-commands` and `run-command-as-key!`, and the private natives `call!`
//! is written over.

use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::ScriptValue;
use crate::command_name::check_quotable;
use crate::ids::ScriptPane;
use crate::procedures::commands::{self, Called, FirstArg, NativeArg};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise, string_list};
use crate::scheme_host::{ScriptCtx, convert, decode, keep, report};
use crate::types::LeadingParams;

const REPEATABLE: NamedParameter = keyword("repeatable");

const INLINE_OUTPUT: NamedParameter = keyword("inline-output");

const COMPLETE: NamedParameter = keyword("complete");

const USAGE: NamedParameter = keyword("usage");

const ALIASES: NamedParameter = keyword("aliases");

const DEFINE_COMMAND: Keyed<3, 2> = Keyed {
    named: &[REPEATABLE, INLINE_OUTPUT],
    function: config!(define_command),
};

const DEFINE_FUNCTION: Keyed<3, 1> = Keyed {
    named: &[INLINE_OUTPUT],
    function: config!(define_function),
};

const DEFINE_TYPED_COMMAND: Keyed<3, 4> = Keyed {
    named: &[ALIASES, INLINE_OUTPUT, COMPLETE, USAGE],
    function: config!(define_typed_command),
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("define-command!", &DEFINE_COMMAND),
    HostNative::with_parameters("define-function!", &DEFINE_FUNCTION),
    HostNative::with_parameters("define-typed-command!", &DEFINE_TYPED_COMMAND),
    HostNative::new("key-commands", Arity::Exactly(1), key_commands),
    HostNative::new("run-command-as-key!", Arity::Exactly(2), run_command_as_key),
];

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[
    HostNative::new("%enter-call-target!", Arity::Exactly(1), enter_call_target),
    HostNative::new("%enter-command!", Arity::Exactly(1), enter_command),
    HostNative::new("%leave-command!", Arity::Exactly(1), leave_command),
    HostNative::new("%arm-inline-output!", Arity::Exactly(1), arm_inline_output),
    HostNative::new(
        "%restore-inline-output!",
        Arity::Exactly(1),
        restore_inline_output,
    ),
    HostNative::new("%call-native!", Arity::Exactly(2), call_native),
    HostNative::new("%command-args", Arity::Exactly(3), command_args),
];

/// The name of a command to define, which must survive being quoted.
fn command_name(heap: &Heap, value: Value) -> Result<String, Error> {
    let name = decode::string(heap, value, "name")?;
    check_quotable(&name).map_err(raise)?;
    Ok(name.into_owned())
}

/// `(define-command! name doc proc #:repeatable #f #:inline-output #f)`: see
/// [`commands::define_command`]. A keyword left out is `#f`, its default.
fn define_command(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name, doc, proc],
        named: [repeatable, inline_output],
        ..
    }: Arguments<3, 0, 2>,
) -> Result<Value, Error> {
    let name = command_name(heap, name)?;
    let doc = decode::string(heap, doc, "doc")?.into_owned();
    let params = decode::command_params(
        heap,
        proc,
        "proc",
        "a command is given at most 3: pane, count, extend",
    )?;
    let repeatable = decode::boolean(or_false(repeatable), "#:repeatable")?;
    let inline_output = decode::boolean(or_false(inline_output), "#:inline-output")?;
    let proc = keep(heap, proc);
    commands::define_command(ctx, name, doc, proc, params, repeatable, inline_output)
        .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(define-function! name doc proc #:inline-output #f)`: see
/// [`commands::define_function`]. A keyword left out is `#f`, its default.
fn define_function(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name, doc, proc],
        named: [inline_output],
        ..
    }: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    let name = command_name(heap, name)?;
    let doc = decode::string(heap, doc, "doc")?.into_owned();
    let proc = decode::procedure(heap, proc, "proc")?;
    let inline_output = decode::boolean(or_false(inline_output), "#:inline-output")?;
    commands::define_function(ctx, name, doc, keep(heap, proc), inline_output).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(define-typed-command! name doc proc #:aliases '() #:inline-output #f
/// #:complete #f #:usage #f)`: see [`commands::define_typed_command`].
/// `#:aliases` lists the command's other names, `#:complete` is the name of
/// the completion source of its argument, `#:usage` the argument's notation.
fn define_typed_command(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [name, doc, proc],
        named: [aliases, inline_output, complete, usage],
        ..
    }: Arguments<3, 0, 4>,
) -> Result<Value, Error> {
    let name = command_name(heap, name)?;
    let doc = decode::string(heap, doc, "doc")?.into_owned();
    let params = decode::command_params(
        heap,
        proc,
        "proc",
        "a typed command is given at most 3: pane, arg, force",
    )?;
    let inline_output = decode::boolean(or_false(inline_output), "#:inline-output")?;
    let aliases = aliases.map_or(Ok(Vec::new()), |aliases| {
        decode::strings(heap, aliases, "#:aliases")
    })?;
    let completer = decode::optional_string(heap, or_false(complete), "#:complete")?;
    let usage = decode::optional_string(heap, or_false(usage), "#:usage")?;
    let proc = keep(heap, proc);
    let options = commands::TypedOptions {
        aliases,
        inline_output,
        completer,
        usage,
    };
    commands::define_typed_command(ctx, name, doc, proc, params, options).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(key-commands buffer)`: see [`commands::key_commands`].
fn key_commands(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let buffer = decode::live_buffer(heap, ctx, arguments[0], "buffer")?;
    let rows = commands::key_commands(ctx, buffer).map_err(raise)?;
    Ok(convert::script_value(heap, rows))
}

/// `(run-command-as-key! pane name)`: see [`commands::run_command_as_key`].
fn run_command_as_key(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let pane = decode::focused_pane(heap, ctx, arguments[0], "pane")?;
    let name = decode::string(heap, arguments[1], "name")?;
    commands::run_command_as_key(ctx, pane, &name).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// What `call!` reaches as the value Scheme reads: `(command n proc .
/// depth)` for a script command passed `n` of pane, count and extend,
/// `(function proc . depth)`, `(lazy plugin entry label)` or `(native)`.
fn called_value(heap: &mut Heap, called: Called) -> Value {
    let (kind, rest) = match called {
        Called::Command {
            proc,
            depth,
            params,
        } => {
            let entered = convert::entered_command(heap, &proc, depth);
            let params = convert::integer(params.count());
            ("command", Value::Pair(heap.alloc_pair(params, entered)))
        }
        Called::Function { proc, depth } => {
            ("function", convert::entered_command(heap, &proc, depth))
        }
        Called::Lazy(entry) => {
            let label = entry.to_string();
            let owner = vec![
                entry.plugin.to_string(),
                entry.file.as_str().to_owned(),
                label,
            ];
            ("lazy", string_list(heap, owner))
        }
        Called::Native => ("native", Value::EmptyList),
    };
    let kind = Value::Symbol(heap.intern(kind));
    Value::Pair(heap.alloc_pair(kind, rest))
}

/// `(%enter-call-target! name)`: what `call!` reaches by `name`, as
/// [`called_value`] writes it, with a script command's or function's `call!`
/// frame entered and the depth the matching `%leave-command!` restores.
/// Raises the message `call!` raises for a name it cannot reach. See
/// [`commands::enter_call_target`].
fn enter_call_target(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let called = commands::enter_call_target(ctx, &name).map_err(raise)?;
    Ok(called_value(heap, called))
}

/// `(%enter-command! name)`: `#f` when no script command or script function
/// is defined as `name`, else what [`called_value`] writes for it. See
/// [`commands::enter_command`].
fn enter_command(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(match commands::enter_command(ctx, &name) {
        Some(called) => called_value(heap, called),
        None => convert::ABSENT,
    })
}

/// `(%leave-command! depth)`: see [`commands::leave_command`]. A body the
/// call left open fails with the text of the reason.
fn leave_command(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let depth = decode::non_negative(arguments[0], "depth")?;
    let (run, failures) = ctx.run_and_failures();
    commands::leave_command(run, failures, depth);
    Ok(Value::Unspecified)
}

/// `(%arm-inline-output! name)`: the depth to restore back to, `#f` when
/// `name` brackets no output. See [`commands::arm_inline_output`].
fn arm_inline_output(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(match commands::arm_inline_output(ctx, &name) {
        Some(depth) => convert::integer(depth),
        None => convert::ABSENT,
    })
}

/// `(%restore-inline-output! depth)`: see [`commands::restore_inline_output`].
fn restore_inline_output(
    ctx: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let depth = decode::non_negative(arguments[0], "depth")?;
    commands::restore_inline_output(ctx, depth).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `value` as the argument of a native command.
fn native_arg(heap: &Heap, value: Value) -> NativeArg {
    match value {
        Value::Fixnum(n) => NativeArg::Int(n),
        Value::String(string) => NativeArg::Text(heap.string(string).to_str().into_owned()),
        Value::Char(c) => NativeArg::Char(c),
        _ => NativeArg::Other,
    }
}

/// The arguments `call!` passes the editor command `name` after its name:
/// the ones before the first keyword, and the count and extend flag the
/// keywords after them name, `#:count` and `#:extend`, each given at most
/// once, in either order. See [`commands::call_keywords`].
fn command_call_args<'a>(
    heap: &Heap,
    name: &str,
    args: &'a [Value],
) -> Result<(&'a [Value], (hume_core::Count, bool)), Error> {
    let keywords_at = args
        .iter()
        .position(|arg| matches!(arg, Value::Keyword(_)))
        .unwrap_or(args.len());
    let (positional, keywords) = args.split_at(keywords_at);
    let mut count = None;
    let mut extend = None;
    for pair in keywords.chunks(2) {
        let Value::Keyword(keyword) = pair[0] else {
            return Err(raise(format!(
                "'{name}': #:count and #:extend come after every other argument"
            )));
        };
        let keyword = heap.symbol_name(keyword);
        let Some(&value) = pair.get(1) else {
            return Err(raise(format!("'{name}': #:{keyword} has no value")));
        };
        let twice = match keyword {
            "count" => count
                .replace(decode::non_negative(value, "#:count")?)
                .is_some(),
            "extend" => extend
                .replace(decode::boolean(value, "#:extend")?)
                .is_some(),
            _ => {
                return Err(raise(format!(
                    "'{name}': unknown keyword #:{keyword}; a command takes #:count and #:extend"
                )));
            }
        };
        if twice {
            return Err(raise(format!("'{name}': #:{keyword} is given twice")));
        }
    }
    Ok((positional, commands::call_keywords(count, extend)))
}

/// The pane an editor command called through `call!` acts on: the first of
/// its `positional` arguments.
fn first_arg(heap: &Heap, positional: &[Value]) -> FirstArg {
    match positional.first() {
        None => FirstArg::Missing,
        Some(&pane) => heap
            .opaque::<ScriptPane>(pane)
            .map_or(FirstArg::NotAPane, |pane| FirstArg::Pane(pane.0)),
    }
}

/// `(%call-native! name args)`: runs the native command `name` on the pane
/// that starts the list `args`, answering whether it ran. See
/// [`commands::call_native`].
fn call_native(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let args = decode::list(heap, arguments[1], "args")?;
    let (positional, keywords) = command_call_args(heap, &name, &args)?;
    let first = first_arg(heap, positional);
    let rest = positional.get(1..).unwrap_or_default();
    let native: Vec<NativeArg> = rest.iter().map(|&arg| native_arg(heap, arg)).collect();
    let shown = || {
        let items: Vec<String> = rest.iter().map(|&arg| report::written(heap, arg)).collect();
        format!("({})", items.join(" "))
    };
    commands::call_native(ctx, &name, first, native, keywords, shown)
        .map(Value::Bool)
        .map_err(raise)
}

/// `(%command-args name params args)`: the arguments the procedure of the
/// script command `name` is applied to for the list `args` `call!` was
/// given: the first `params` of the pane, the count and the extend flag, as
/// a key press passes them, then what `args` holds between the pane and its
/// keywords. A command passed no pane needs none in `args`.
fn command_args(
    _: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let params = decode::non_negative(arguments[1], "params")?;
    let params = u16::try_from(params)
        .ok()
        .and_then(|params| LeadingParams::of(params, false))
        .ok_or_else(|| {
            raise(format!(
                "params: a command is passed at most three, not {params}"
            ))
        })?;
    let args = decode::list(heap, arguments[2], "args")?;
    let (positional, (count, extend)) = command_call_args(heap, &name, &args)?;
    let pane = match first_arg(heap, positional).pane(&name).map_err(raise)? {
        Some(_) => positional[0],
        None if params.count() == 0 => convert::ABSENT,
        None => return Err(raise(commands::pane_hint(&name))),
    };
    let count = convert::script_value(heap, ScriptValue::Count(count));
    let mut applied = params.leading(pane, count, Value::Bool(extend));
    applied.extend(positional.iter().skip(1));
    Ok(heap.alloc_list(&applied))
}
