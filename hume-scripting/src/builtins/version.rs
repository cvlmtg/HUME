//! Running-editor version builtins.
//!
//! | Steel name           | Signature                                          | Notes                                           |
//! |----------------------|----------------------------------------------------|-------------------------------------------------|
//! | `hume-version`       | `() → (hash 'major 'minor 'patch 'commit)`         | `commit`: short sha on a dev build, `#f` on a release |
//! | `hume-version>=?`    | `int int int → bool`                               | numeric comparison only; the commit is never ordered |

use steel::rvals::SteelVal;

use super::SteelResult;
use super::args::{ABSENT, symbol_hash, usize_arg};
use super::errors::generic_err;
use crate::procedures::platform::{COMMIT_KEY, MAJOR_KEY, MINOR_KEY, PATCH_KEY, version_at_least};

/// `(hume-version)`: `(hash 'major 'minor 'patch 'commit)` of the running
/// editor.
pub(crate) fn hume_version() -> SteelResult {
    let commit = match hume_platform::version::COMMIT {
        Some(sha) => SteelVal::StringV(sha.into()),
        None => ABSENT,
    };
    Ok(symbol_hash([
        (
            MAJOR_KEY,
            SteelVal::IntV(hume_platform::version::MAJOR as isize),
        ),
        (
            MINOR_KEY,
            SteelVal::IntV(hume_platform::version::MINOR as isize),
        ),
        (
            PATCH_KEY,
            SteelVal::IntV(hume_platform::version::PATCH as isize),
        ),
        (COMMIT_KEY, commit),
    ]))
}

/// `(hume-version>=? major minor patch)`: whether the running editor is at
/// least that version; see [`version_at_least`].
pub(crate) fn hume_version_at_least(
    major: SteelVal,
    minor: SteelVal,
    patch: SteelVal,
) -> SteelResult {
    let major = usize_arg(major, "major")?;
    let minor = usize_arg(minor, "minor")?;
    let patch = usize_arg(patch, "patch")?;
    version_at_least(major, minor, patch)
        .map(SteelVal::BoolV)
        .map_err(generic_err)
}

#[cfg(test)]
mod tests;
