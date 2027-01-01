//! Rules about text that several crates agree on.

/// Whether `ch` is inline blank space: a space, a tab, a no-break space or an
/// ideographic space. The one definition of the blank chars a line's leading
/// whitespace, a word boundary and a comment token's edges treat as space.
pub fn is_space_char(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\u{a0}' | '\u{3000}')
}

/// Returns `true` if `s` is a valid, safe filesystem path segment.
///
/// A valid segment is:
/// - Non-empty
/// - Not `.` or `..`
/// - Contains no `/`, `\`, `"`, `:`, or NUL character
///
/// Dots elsewhere are permitted (e.g. `v1.2.3`).  The `\`, `"`, and `:`
/// rejections are cross-platform intentional: on Unix all three are
/// technically valid filename characters, but `\` is unsafe in portable
/// paths, `"` is invalid in Windows filenames (and unsafe to embed in quoted
/// contexts), and `:` after a single letter makes `PathBuf::push` treat the
/// segment as a drive-relative root on Windows, replacing the sandboxed base
/// path entirely instead of joining onto it (e.g. `c:evil` under
/// `data_dir/plugins/`).
///
/// Used to validate plugin-name components and path arguments before they are
/// joined onto sandboxed base directories.
pub fn is_safe_segment(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c != '/' && c != '\\' && c != '"' && c != '\0' && c != ':')
}

#[cfg(test)]
mod tests;
