//! The filesystem procedures both script hosts offer.

use std::path::Path;

use hume_platform::path::AbsolutePath;

/// `path`, taken as written, made absolute against `cwd` as
/// [`AbsolutePath::from_path`] makes it, its error naming `parameter`.
pub(crate) fn under_cwd(
    path: &Path,
    cwd: &AbsolutePath,
    parameter: &str,
) -> Result<AbsolutePath, String> {
    AbsolutePath::from_path(path, cwd).map_err(|e| format!("{parameter}: {}: {e}", path.display()))
}
