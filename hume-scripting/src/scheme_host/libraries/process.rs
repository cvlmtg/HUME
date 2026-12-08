//! `(hume process)`: programs run for a script, in the foreground, in the
//! background and on the terminal.

use hume_scheme::{Arity, Error, Heap, NamedParameter, Native, Parameters, Value};

use super::raise;
use crate::ScriptValue;
use crate::builtins::args::ENV_PAIR_SHAPE;
use crate::host::{JobHandle, process_value};
use crate::procedures::RunContext;
use crate::procedures::process;
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

pub(super) const NAME: &[&str] = &["hume", "process"];

const CWD: NamedParameter = NamedParameter {
    name: "cwd",
    required: false,
};

const ENV: NamedParameter = NamedParameter {
    name: "env",
    required: false,
};

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::with_parameters(
        "run-capture!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[CWD],
            rest: false,
        },
        run_capture,
    ),
    Native::<ScriptEmbedding>::with_parameters(
        "spawn-async!",
        Parameters {
            required: 3,
            optional: 0,
            named: &[CWD],
            rest: false,
        },
        spawn_async,
    ),
    Native::<ScriptEmbedding>::new("cancel-async!", Arity::Exactly(1), cancel_async),
    Native::<ScriptEmbedding>::with_parameters(
        "run-inline-output!",
        Parameters {
            required: 2,
            optional: 0,
            named: &[CWD, ENV],
            rest: false,
        },
        run_inline_output,
    ),
    Native::<ScriptEmbedding>::new("find-program", Arity::Exactly(1), find_program),
    Native::<ScriptEmbedding>::new("path-programs", Arity::Exactly(3), path_programs),
];

/// `(run-capture! cmd args #:cwd dir)`: see [`process::run_capture`]. A
/// hashmap `stdout`, `stderr` and `exit`, `#f` for no exit code.
fn run_capture(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let cmd = decode::string(heap, arguments[0], "cmd")?;
    let args = decode::strings(heap, arguments[1], "args")?;
    let cwd = decode::optional(arguments[2], |dir| decode::path(heap, dir, "cwd"))?;
    let result = process::run_capture(ctx, &cmd, &args, cwd.as_deref()).map_err(raise)?;
    Ok(convert::script_value(heap, process_value(result)))
}

/// `(spawn-async! cmd args callback #:cwd dir)`: see [`process::spawn_async`].
/// The job, for `cancel-async!`.
fn spawn_async(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let cmd = decode::string(heap, arguments[0], "cmd")?;
    let args = decode::strings(heap, arguments[1], "args")?;
    let callback = decode::callback(heap, arguments[2], "callback", 1, ctx)?;
    let cwd = decode::optional(arguments[3], |dir| decode::path(heap, dir, "cwd"))?;
    let job = process::spawn_async(ctx, &cmd, args, cwd.as_deref(), callback).map_err(raise)?;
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
    ctx.async_process().map_err(raise)?.cancel_async(job);
    Ok(Value::Unspecified)
}

/// `(run-inline-output! cmd args #:cwd dir #:env pairs)`: see
/// [`process::run_inline_output`]. `pairs` is a list of `("KEY" . "VALUE")`.
fn run_inline_output(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let cmd = decode::string(heap, arguments[0], "cmd")?;
    let args = decode::strings(heap, arguments[1], "args")?;
    let cwd = decode::optional(arguments[2], |dir| decode::path(heap, dir, "cwd"))?;
    let (env, supplied) = (arguments[4], arguments[5]);
    let env = match supplied {
        Value::Bool(true) => decode::string_pairs(heap, env, "env", ENV_PAIR_SHAPE)?,
        _ => Vec::new(),
    };
    process::run_inline_output(ctx, &cmd, &args, cwd.as_deref(), &env).map_err(raise)?;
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
    let found = process::find_program(ctx.editor(), &name);
    Ok(convert::script_value(
        heap,
        found.map_or(ScriptValue::ABSENT, |path| {
            ScriptValue::String(path.to_string_lossy().into_owned())
        }),
    ))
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
        .async_process()
        .map_err(raise)?
        .scan_programs(prefix, extensions, on_names)
        .map_err(raise)?;
    Ok(heap.alloc_opaque(scan))
}
