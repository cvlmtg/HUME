//! `(hume platform)`: the operating system, the architecture and the running
//! editor's version.

use hume_scheme::{Arity, Error, Heap, Native, Value};

use super::raise;
use crate::procedures::platform::{version, version_at_least};
use crate::scheme_host::{ScriptCtx, ScriptEmbedding, convert, decode};

pub(super) const NAME: &[&str] = &["hume", "platform"];

pub(in crate::scheme_host) const NATIVES: &[Native<ScriptEmbedding>] = &[
    Native::<ScriptEmbedding>::new("platform-os", Arity::Exactly(0), platform_os),
    Native::<ScriptEmbedding>::new("platform-arch", Arity::Exactly(0), platform_arch),
    Native::<ScriptEmbedding>::new("hume-version", Arity::Exactly(0), hume_version),
    Native::<ScriptEmbedding>::new("hume-version>=?", Arity::Exactly(3), hume_version_at_least),
];

/// `(platform-os)`: the symbol `std::env::consts::OS` spells.
fn platform_os(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Symbol(heap.intern(std::env::consts::OS)))
}

/// `(platform-arch)`: the symbol `std::env::consts::ARCH` spells.
fn platform_arch(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(Value::Symbol(heap.intern(std::env::consts::ARCH)))
}

/// `(hume-version)`: a hashmap `major`, `minor`, `patch` and `commit`, the
/// short sha on a dev build and `#f` on a release.
fn hume_version(_: &mut ScriptCtx<'_>, heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(convert::script_value(heap, version()))
}

/// `(hume-version>=? major minor patch)`: see [`version_at_least`].
fn hume_version_at_least(
    _: &mut ScriptCtx<'_>,
    _: &mut Heap,
    arguments: &[Value],
) -> Result<Value, Error> {
    let major = decode::non_negative(arguments[0], "major")?;
    let minor = decode::non_negative(arguments[1], "minor")?;
    let patch = decode::non_negative(arguments[2], "patch")?;
    version_at_least(major, minor, patch)
        .map(Value::Bool)
        .map_err(raise)
}
