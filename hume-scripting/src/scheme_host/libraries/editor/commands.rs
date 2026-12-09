//! The commands group of `(hume editor)`: `define-command!`,
//! `define-typed-command!` and `command-plugin`, and the private natives
//! `call!` is written over.

use std::borrow::Cow;

use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::builtins::ids::ScriptPane;
use crate::command_name::check_quotable;
use crate::procedures::commands::{self, FirstArg, NativeArg};
use crate::scheme_host::libraries::raise;
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, decode, keep, report};

const REPEATABLE: NamedParameter = NamedParameter {
    name: "repeatable",
    required: false,
};

const INLINE_OUTPUT: NamedParameter = NamedParameter {
    name: "inline-output",
    required: false,
};

const COMPLETE: NamedParameter = NamedParameter {
    name: "complete",
    required: false,
};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "define-command!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[REPEATABLE, INLINE_OUTPUT],
            rest: false,
        },
        config!(define_command),
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "define-typed-command!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[INLINE_OUTPUT, COMPLETE],
            rest: false,
        },
        config!(define_typed_command),
    ),
    Native::<ScriptEmbedding>::new("command-plugin", Arity::Exactly(1), command_plugin),
];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("%enter-command!", Arity::Exactly(1), enter_command),
    Native::<ScriptEmbedding>::new("%leave-command!", Arity::Exactly(1), leave_command),
    Native::<ScriptEmbedding>::new("%arm-inline-output!", Arity::Exactly(1), arm_inline_output),
    Native::<ScriptEmbedding>::new(
        "%restore-inline-output!",
        Arity::Exactly(1),
        restore_inline_output,
    ),
    Native::<ScriptEmbedding>::new("%call-native!", Arity::Exactly(2), call_native),
];

/// The name of a command to define, which must survive being quoted.
fn command_name(heap: &Heap, value: Value) -> Result<String, Error> {
    let name = decode::string(heap, value, "name")?;
    check_quotable(&name).map_err(raise)?;
    Ok(name.into_owned())
}

/// `(define-command! name doc proc #:repeatable #f #:inline-output #f)`: see
/// [`commands::define_command`]. The unsupplied value of a keyword is `#f`,
/// which is its default.
fn define_command(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = command_name(heap, arguments[0])?;
    let doc = decode::string(heap, arguments[1], "doc")?.into_owned();
    let shape = decode::command_shape(heap, arguments[2], "proc")?;
    let repeatable = decode::boolean(arguments[3], "#:repeatable")?;
    let inline_output = decode::boolean(arguments[5], "#:inline-output")?;
    let proc = keep(heap, arguments[2]);
    commands::define_command(ctx, name, doc, proc, shape, repeatable, inline_output)
        .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(define-typed-command! name doc proc #:inline-output #f #:complete #f)`:
/// see [`commands::define_typed_command`]. `#:complete` is the name of the
/// completion source of the command's argument.
fn define_typed_command(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = command_name(heap, arguments[0])?;
    let doc = decode::string(heap, arguments[1], "doc")?.into_owned();
    let shape = decode::command_shape(heap, arguments[2], "proc")?;
    let inline_output = decode::boolean(arguments[3], "#:inline-output")?;
    let completer = decode::optional(arguments[5], |source| {
        decode::string(heap, source, "#:complete").map(Cow::into_owned)
    })?;
    let proc = keep(heap, arguments[2]);
    commands::define_typed_command(ctx, name, doc, proc, shape, inline_output, completer)
        .map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(command-plugin name)`: the owner of the command `name`, as
/// [`commands::command_plugin`] says.
fn command_plugin(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let owner = commands::command_plugin(ctx, &name);
    Ok(Value::String(heap.alloc_string(owner)))
}

/// A frame depth as the fixnum Scheme holds it.
fn depth_value(depth: usize) -> Value {
    Value::Fixnum(i64::try_from(depth).unwrap_or(i64::MAX))
}

/// `(%enter-command! name)`: `#f` when no mappable script command is defined
/// as `name`, else the pair of its procedure and the depth the matching
/// `%leave-command!` restores. See [`commands::enter_command`].
fn enter_command(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    Ok(match commands::enter_command(ctx, &name) {
        Some((proc, depth)) => {
            let proc = heap.rooted(proc.scheme());
            let depth = depth_value(depth);
            Value::Pair(heap.alloc_pair(proc, depth))
        }
        None => Value::Bool(false),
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
    commands::leave_command(run, failures, depth, |text| text);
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
        Some(depth) => depth_value(depth),
        None => Value::Bool(false),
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
        Value::Bool(b) => NativeArg::Bool(b),
        Value::String(string) => NativeArg::Text(heap.string(string).to_str().into_owned()),
        Value::Char(c) => NativeArg::Char(c),
        _ => NativeArg::Other,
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
    let (first, rest) = match args.split_first() {
        None => (FirstArg::Missing, &[][..]),
        Some((&pane, rest)) => (
            heap.opaque::<ScriptPane>(pane)
                .map_or(FirstArg::NotAPane, |pane| FirstArg::Pane(pane.0)),
            rest,
        ),
    };
    let native: Vec<NativeArg> = rest.iter().map(|&arg| native_arg(heap, arg)).collect();
    let shown = || {
        let items: Vec<String> = rest.iter().map(|&arg| report::written(heap, arg)).collect();
        format!("({})", items.join(" "))
    };
    commands::call_native(ctx, &name, first, &native, shown)
        .map(Value::Bool)
        .map_err(raise)
}
