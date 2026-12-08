//! What a native does with the arguments it is given.
//!
//! Each decoder takes the heap, the argument and the parameter's name, and
//! refuses with an error that names the parameter and the kind it expected,
//! with the refused value as its irritant.

use hume_scheme::{Error, Heap, Value};

use super::ScriptCtx;
use crate::{Callback, Rooted};

/// The refusal of `value` for `parameter`, which expected `kind`.
fn refuse(parameter: &str, kind: &str, value: Value) -> Error {
    Error::new(format!("{parameter}: expected {kind}"), [value])
}

/// A procedure for a native to call later with `arguments` arguments,
/// rooted and credited to the code `ctx` is running.
pub(super) fn callback(
    heap: &Heap,
    value: Value,
    parameter: &str,
    arguments: usize,
    ctx: &ScriptCtx<'_>,
) -> Result<Callback, Error> {
    match heap.accepts(value, arguments) {
        None => Err(refuse(parameter, "a procedure", value)),
        Some(false) => Err(refuse(
            parameter,
            &format!(
                "a procedure that accepts {arguments} {}",
                if arguments == 1 {
                    "argument"
                } else {
                    "arguments"
                }
            ),
            value,
        )),
        Some(true) => Ok(Callback::new(
            Rooted::from_scheme(heap.root(value)),
            ctx.provenance(),
        )),
    }
}
