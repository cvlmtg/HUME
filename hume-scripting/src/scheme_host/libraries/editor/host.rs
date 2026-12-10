//! The private native through which `editor.scm` hands the host the
//! procedures Rust calls.

use hume_scheme::{Error, Heap, NamedParameter, Value};

use crate::scheme_host::HostNative;
use crate::scheme_host::libraries::{Arguments, Keyed};
use crate::scheme_host::{HostProcedures, ScriptCtx};

/// A keyword of `%host-procedures!`, which a call must supply.
const fn procedure(name: &'static str) -> NamedParameter {
    NamedParameter {
        name,
        required: true,
    }
}

/// `%host-procedures!`, whose keywords each name one procedure.
const HOST_PROCEDURES: Keyed<0, 5> = Keyed {
    named: &[
        procedure("activate-plugin"),
        procedure("finish-paste"),
        procedure("call-held-handler"),
        procedure("bundled-language-config"),
        procedure("load-runtime-script"),
    ],
    function: host_procedures,
};

pub(in crate::scheme_host) const PRIVATE: &[HostNative] = &[HostNative::with_parameters(
    "%host-procedures!",
    &HOST_PROCEDURES,
)];

/// `(%host-procedures! #:activate-plugin p #:finish-paste p
/// #:call-held-handler p #:bundled-language-config p #:load-runtime-script
/// p)`: roots the procedures of `editor.scm` the host calls, which the
/// library hands over when it loads. Each is named, so the call site shows
/// which procedure serves which call.
fn host_procedures(
    ctx: &mut ScriptCtx<'_>,
    heap: &mut Heap,
    Arguments {
        named:
            [
                activate_plugin,
                finish_paste,
                call_held_handler,
                bundled_language_config,
                load_runtime_script,
            ],
        ..
    }: Arguments<0, 0, 5>,
) -> Result<Value, Error> {
    let root =
        |slot: Option<Value>| heap.root(slot.expect("a call supplies every required keyword"));
    *ctx.host_procedures = Some(HostProcedures {
        activate_plugin: root(activate_plugin),
        finish_paste: root(finish_paste),
        call_held_handler: root(call_held_handler),
        bundled_language_config: root(bundled_language_config),
        load_runtime_script: root(load_runtime_script),
    });
    Ok(Value::Unspecified)
}
