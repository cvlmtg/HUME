//! `(hume process)`: programs run for a script, in the foreground, in the
//! background and on the terminal.

use hume_scheme::{Arity, Error, Heap, NamedParameter, Value};

use super::{Arguments, Keyed, keyword, or_false, raise, text_or_absent};
use crate::host::{JobHandle, process_value};
use crate::procedures::process;
use crate::procedures::shapes::ENV_PAIR_SHAPE;
use crate::scheme_host::HostNative;
use crate::scheme_host::{ScriptCtx, convert, decode};

pub(super) const NAME: &[&str] = &["hume", "process"];

const CWD: NamedParameter = keyword("cwd");

const ENV: NamedParameter = keyword("env");

const RUN_CAPTURE: Keyed<2, 1> = Keyed {
    named: &[CWD],
    function: run_capture,
};

const SPAWN_ASYNC: Keyed<3, 1> = Keyed {
    named: &[CWD],
    function: cmd!(spawn_async),
};

const RUN_INLINE_OUTPUT: Keyed<2, 2> = Keyed {
    named: &[CWD, ENV],
    function: run_inline_output,
};

pub(in crate::scheme_host) const NATIVES: &[HostNative] = &[
    HostNative::with_parameters("run-capture!", &RUN_CAPTURE),
    HostNative::with_parameters("spawn-async!", &SPAWN_ASYNC),
    HostNative::new("cancel-async!", Arity::Exactly(1), cmd!(cancel_async)),
    HostNative::with_parameters("run-inline-output!", &RUN_INLINE_OUTPUT),
    HostNative::new("find-program", Arity::Exactly(1), find_program),
    HostNative::new("path-programs", Arity::Exactly(3), cmd!(path_programs)),
];

/// `(run-capture! cmd args #:cwd dir)`: see [`process::run_capture`]. A
/// hashmap `stdout`, `stderr` and `exit`, `#f` for no exit code.
fn run_capture(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [cmd, args],
        named: [cwd],
        ..
    }: Arguments<2, 0, 1>,
) -> Result<Value, Error> {
    let cmd = decode::string(heap, cmd, "cmd")?;
    let args = decode::strings(heap, args, "args")?;
    let cwd = ctx.optional_path_arg(heap, or_false(cwd), "#:cwd")?;
    let result = process::run_capture(ctx, &cmd, &args, cwd);
    Ok(convert::script_value(heap, process_value(result)))
}

/// `(spawn-async! cmd args callback #:cwd dir)`: see [`process::spawn_async`].
/// The job, for `cancel-async!`.
fn spawn_async(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [cmd, args, callback],
        named: [cwd],
        ..
    }: Arguments<3, 0, 1>,
) -> Result<Value, Error> {
    let cmd = decode::string(heap, cmd, "cmd")?;
    let args = decode::strings(heap, args, "args")?;
    let callback = decode::callback(heap, callback, "callback", 1, ctx)?;
    let cwd = ctx.optional_path_arg(heap, or_false(cwd), "#:cwd")?;
    let job = process::spawn_async(ctx, &cmd, args, cwd, callback).map_err(raise)?;
    Ok(heap.alloc_opaque(job))
}

/// `(cancel-async! job)`: stops the job or scan, which drops its callback
/// unfired. A job already finished or cancelled is a no-op.
fn cancel_async(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let job = decode::opaque::<JobHandle>(heap, arguments[0], "job")?;
    ctx.host
        .background()
        .and_then(|background| background.async_process())
        .map_err(raise)?
        .cancel_async(job);
    Ok(Value::Unspecified)
}

/// `(run-inline-output! cmd args #:cwd dir #:env pairs)`: see
/// [`process::run_inline_output`]. `pairs` is a list of `("KEY" . "VALUE")`.
fn run_inline_output(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        required: [cmd, args],
        named: [cwd, env],
        ..
    }: Arguments<2, 0, 2>,
) -> Result<Value, Error> {
    let cmd = decode::string(heap, cmd, "cmd")?;
    let args = decode::strings(heap, args, "args")?;
    let cwd = ctx.optional_path_arg(heap, or_false(cwd), "#:cwd")?;
    let env = env.map_or(Ok(Vec::new()), |env| {
        decode::string_pairs(heap, env, "#:env", ENV_PAIR_SHAPE)
    })?;
    process::run_inline_output(ctx, &cmd, &args, cwd, &env).map_err(raise)?;
    Ok(Value::Unspecified)
}

/// `(find-program name)`: see [`process::find_program`]. The path's text, or
/// `#f`.
fn find_program(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let name = decode::string(heap, arguments[0], "name")?;
    let found = process::find_program(ctx.host.read().buffers(), &name);
    Ok(text_or_absent(heap, found.as_deref()))
}

/// `(path-programs prefix extensions on-names)`: lists the programs on the
/// editor's search path whose names start with `prefix` in the background,
/// calling `on-names` with each batch of names found and whether the
/// listing ended. The scan, for `cancel-async!`.
fn path_programs(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let prefix = decode::string(heap, arguments[0], "prefix")?.into_owned();
    let extensions = decode::strings(heap, arguments[1], "extensions")?;
    let on_names = decode::callback(heap, arguments[2], "on-names", 2, ctx)?;
    let scan = ctx
        .host
        .background()
        .and_then(|background| background.async_process())
        .map_err(raise)?
        .scan_programs(prefix, extensions, on_names)
        .map_err(raise)?;
    Ok(heap.alloc_opaque(scan))
}
