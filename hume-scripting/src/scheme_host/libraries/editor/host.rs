//! The private native through which `editor.scm` hands the host the
//! procedures Rust calls.

use hume_scheme::{Error, Heap, NamedParameter, Native, Parameters, Value};

use crate::scheme_host::{HostProcedures, ScriptCtx, ScriptEmbedding};

/// A keyword of `%host-procedures!`, which a call must supply.
const fn procedure(name: &'static str) -> NamedParameter {
    NamedParameter {
        name,
        required: true,
    }
}

/// The keywords of `%host-procedures!`, each naming one procedure.
const PROCEDURES: [NamedParameter; 5] = [
    procedure("activate-plugin"),
    procedure("finish-paste"),
    procedure("call-held-handler"),
    procedure("bundled-language-config"),
    procedure("load-runtime-script"),
];

pub(in crate::scheme_host) const PRIVATE: &[Native<ScriptEmbedding>] =
    &[Native::<ScriptEmbedding>::with_parameters(
        "%host-procedures!",
        Parameters {
            required: 0,
            optional: 0,
            named: &PROCEDURES,
            rest: false,
        },
        host_procedures,
    )];

/// `(%host-procedures! #:activate-plugin p #:finish-paste p
/// #:call-held-handler p #:bundled-language-config p #:load-runtime-script
/// p)`: roots the procedures of `editor.scm` the host calls, which the
/// library hands over when it loads. Each is named, so the call site shows
/// which procedure serves which call. `arguments` holds, per keyword in the
/// order of [`PROCEDURES`], its value and whether the call supplied it.
fn host_procedures(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let procedure = |at: usize| heap.root(arguments[2 * at]);
    *ctx.host_procedures = Some(HostProcedures {
        activate_plugin: procedure(0),
        finish_paste: procedure(1),
        call_held_handler: procedure(2),
        bundled_language_config: procedure(3),
        load_runtime_script: procedure(4),
    });
    Ok(Value::Unspecified)
}
