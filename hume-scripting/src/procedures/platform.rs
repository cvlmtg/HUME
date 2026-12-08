//! The platform procedures both hosts share: the running editor's version.

use crate::ScriptValue;

/// The hashmap `hume-version` returns: `major`, `minor` and `patch` of the
/// running editor, and `commit`, the short sha on a dev build and `#f` on a
/// release.
pub(crate) fn version() -> ScriptValue {
    let number = |n: u32| ScriptValue::Int(n.into());
    let commit = hume_platform::version::COMMIT.map_or(ScriptValue::ABSENT, |sha| {
        ScriptValue::String(sha.to_owned())
    });
    ScriptValue::Hash(vec![
        ("major", number(hume_platform::version::MAJOR)),
        ("minor", number(hume_platform::version::MINOR)),
        ("patch", number(hume_platform::version::PATCH)),
        ("commit", commit),
    ])
}

/// Whether the running editor is at least `major.minor.patch`. A dev build
/// counts as the release it is heading toward. `Err` names a component that
/// no version has.
pub(crate) fn version_at_least(major: usize, minor: usize, patch: usize) -> Result<bool, String> {
    let component = |n: usize| u32::try_from(n).map_err(|_| format!("{n} is out of range"));
    Ok(hume_platform::version::at_least(
        component(major)?,
        component(minor)?,
        component(patch)?,
    ))
}
