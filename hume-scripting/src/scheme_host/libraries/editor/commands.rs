//! The commands group of `(hume editor)`: `define-command!`,
//! `define-typed-command!` and `command-plugin`, and the private natives
//! `call!` is written over.

use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use crate::command_name::check_quotable;
use crate::ids::ScriptPane;
use crate::procedures::commands::{self, Called, FirstArg, NativeArg};
use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed, or_false};
use crate::scheme_host::libraries::{keyword, raise, string_list};
use crate::scheme_host::{ScriptCtx, convert, decode, keep, report};

const REPEATABLE: NamedParameter = keyword("repeatable");

const INLINE_OUTPUT: NamedParameter = keyword("inline-output");

const COMPLETE: NamedParameter = keyword("complete");

const DEFINE_COMMAND: Keyed<3, 2> = Keyed {
    named: &[REPEATABLE, INLINE_OUTPUT],
    function: config!(define_command),
};

const DEFINE_TYPED_COMMAND: Keyed<3, 2> = Keyed {
    named: &[INLINE_OUTPUT, COMPLETE],
    function: config!(define_typed_command),
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("define-command!", &DEFINE_COMMAND),
    HostNative::with_parameters("define-typed-command!", &DEFINE_TYPED_COMMAND),
    HostNative::new("command-plugin", Arity::Exactly(1), command_plugin),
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
    let shape = decode::command_shape(heap, proc, "proc")?;
    let repeatable = decode::boolean(or_false(repeatable), "#:repeatable")?;
    let inline_output = decode::boolean(or_false(inline_output), "#:inline-output")?;
    let proc = keep(heap, proc);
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
    Arguments {
        required: [name, doc, proc],
        named: [inline_output, complete],
        ..
    }: Arguments<3, 0, 2>,
) -> Result<Value, Error> {
    let name = command_name(heap, name)?;
    let doc = decode::string(heap, doc, "doc")?.into_owned();
    let shape = decode::command_shape(heap, proc, "proc")?;
    let inline_output = decode::boolean(or_false(inline_output), "#:inline-output")?;
    let completer = decode::optional_string(heap, or_false(complete), "#:complete")?;
    let proc = keep(heap, proc);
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
    Ok(convert::string(heap, owner))
}

/// `(%enter-call-target! name)`: what `call!` reaches by `name`, as one of
/// `(script proc . depth)`, with the command's `call!` frame entered and the
/// depth the matching `%leave-command!` restores, `(lazy plugin entry
/// label)` for the entry whose activation defines it, or `(native)`. Raises
/// the message `call!` raises for a name it cannot reach. See
/// [`commands::enter_call_target`].
fn enter_call_target(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let called = commands::enter_call_target(ctx, &name).map_err(raise)?;
    let (kind, rest) = match called {
        Called::Script { proc, depth } => ("script", convert::entered_command(heap, &proc, depth)),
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
    Ok(Value::Pair(heap.alloc_pair(kind, rest)))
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
        Some((proc, depth)) => convert::entered_command(heap, &proc, depth),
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
    commands::call_native(ctx, &name, first, native, shown)
        .map(Value::Bool)
        .map_err(raise)
}
