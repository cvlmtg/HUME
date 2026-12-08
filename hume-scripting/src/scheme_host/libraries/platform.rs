//! `(hume platform)`: the operating system, the architecture and the running
//! editor's version.

use hume_scheme::{Arity, Error, Heap, Native, Value};

use super::raise;
use crate::ScriptValue;
use crate::procedures::platform::{COMMIT_KEY, MAJOR_KEY, MINOR_KEY, PATCH_KEY, version_at_least};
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
    let number = |n: u32| ScriptValue::Int(n.into());
    let commit = hume_platform::version::COMMIT.map_or(ScriptValue::ABSENT, |sha| {
        ScriptValue::String(sha.to_owned())
    });
    Ok(convert::script_value(
        heap,
        ScriptValue::Hash(vec![
            (MAJOR_KEY, number(hume_platform::version::MAJOR)),
            (MINOR_KEY, number(hume_platform::version::MINOR)),
            (PATCH_KEY, number(hume_platform::version::PATCH)),
            (COMMIT_KEY, commit),
        ]),
    ))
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
