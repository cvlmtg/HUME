//! The private native through which `editor.scm` hands the host the
//! procedures Rust calls.

use hume_scheme::{Arity, Error, Heap, Native, Value};

use crate::scheme_host::{HostProcedures, ScriptCtx, ScriptEmbedding};

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] =
    &[Native::<ScriptEmbedding>::new(
        "%host-procedures!",
        Arity::Exactly(5),
        host_procedures,
    )];

/// `(%host-procedures! activate-plugin finish-paste call-held-handler
/// bundled-language-config load-runtime-script)`: roots the procedures of
/// `editor.scm` the host calls, which the library hands over when it loads.
fn host_procedures(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    *ctx.host_procedures = Some(HostProcedures {
        activate_plugin: heap.root(arguments[0]),
        finish_paste: heap.root(arguments[1]),
        call_held_handler: heap.root(arguments[2]),
        bundled_language_config: heap.root(arguments[3]),
        load_runtime_script: heap.root(arguments[4]),
    });
    Ok(Value::Unspecified)
}
