//! The platform procedures both hosts share: the running editor's version.

/// The keys of the hashmap `hume-version` returns.
pub(crate) const MAJOR_KEY: &str = "major";
pub(crate) const MINOR_KEY: &str = "minor";
pub(crate) const PATCH_KEY: &str = "patch";
pub(crate) const COMMIT_KEY: &str = "commit";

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
