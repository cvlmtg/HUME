//! The `require` form that loads a plugin's file.

/// Builds a quoted Steel string literal for `path` (`"…"`, backslashes
/// doubled so Windows paths like `C:\Users\…` survive embedding, since `\U` etc.
/// are invalid Steel escapes), or `None` if `path` contains `"`, which no
/// amount of escaping can embed in a Scheme string literal.
///
/// Also exposed as `crate::script_path_literal` in test builds, for call sites (any
/// `.scm` source built by string interpolation from a real filesystem path:
/// `open-buffer!`, `picker!`, `require`, …) that would otherwise hand-roll
/// this same escaping per site.
pub fn script_path_literal(path: &std::path::Path) -> Option<String> {
    let raw = path.to_string_lossy();
    if raw.contains('"') {
        return None;
    }
    let escaped = raw.replace('\\', "\\\\");
    Some(format!("\"{escaped}\""))
}

/// Builds `(require "<abs path>")`, rejecting a path containing `"` (which
/// can't be embedded in a Steel string literal) via [`script_path_literal`].
///
/// `kind` names what `path` is, for the error message (`"plugin"` /
/// `"plugin manifest"`).
pub(super) fn require_program_for_path(
    path: &std::path::Path,
    kind: &str,
) -> Result<String, String> {
    let Some(literal) = script_path_literal(path) else {
        return Err(format!(
            "{kind} path contains '\"', so it cannot be embedded in require: {}",
            path.display()
        ));
    };
    Ok(format!("(require {literal})"))
}
