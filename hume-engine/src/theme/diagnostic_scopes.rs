//! Names of the theme scopes HUME's LSP diagnostics resolve by fixed name:
//! same purpose as `super::ui_scopes`, split into its own file since these
//! aren't `"ui.*"`-namespaced.
//!
//! [`ERROR_INLINE`] and its siblings have no Rust call site: a plugin's
//! `string-append` builds them (`lsp/severity-scope` in
//! `runtime/plugins/core/lsp/lib/diagnostics.scm`), and they are declared
//! here so the generator can offer them to the theme editor. The bare
//! severity names closing [`ALL`] are [`DiagSeverity::NAMES`], which a
//! diagnostic's `'severity` symbol carries to a script as its gutter-sign
//! scope, and which also color `:messages` text and list rows.
//!
//! `hume-engine/src/theme/loader/vocabulary.rs` renders [`ALL`] into
//! `tools/theme-editor/src/lib/vocabulary.generated.js`.

use hume_core::{DiagSeverity, Severity};

pub const ERROR: &str = "diagnostic.error";
pub const WARNING: &str = "diagnostic.warning";
pub const INFO: &str = "diagnostic.info";
pub const HINT: &str = "diagnostic.hint";

pub const ERROR_BADGE: &str = "error.badge";
pub const WARNING_BADGE: &str = "warning.badge";
pub const INFO_BADGE: &str = "info.badge";
pub const HINT_BADGE: &str = "hint.badge";

/// End-of-line diagnostic summary. See this module's own doc for why
/// nothing in Rust constructs this string.
pub const ERROR_INLINE: &str = "error.inline";
pub const WARNING_INLINE: &str = "warning.inline";
pub const INFO_INLINE: &str = "info.inline";
pub const HINT_INLINE: &str = "hint.inline";

/// Every name above, in the theme editor catalog's "Diagnostic" display
/// order: the four `diagnostic.<sev>` scopes, then the badges, then the
/// end-of-line summary, then the bare severity names, least-to-most-lenient
/// ([`DiagSeverity::NAMES`]).
pub const ALL: &[&str] = &{
    let [error, warning, info, hint] = DiagSeverity::NAMES;
    [
        ERROR,
        WARNING,
        INFO,
        HINT,
        ERROR_BADGE,
        WARNING_BADGE,
        INFO_BADGE,
        HINT_BADGE,
        ERROR_INLINE,
        WARNING_INLINE,
        INFO_INLINE,
        HINT_INLINE,
        error,
        warning,
        info,
        hint,
    ]
};

/// Editing-area scope of a diagnostic's highlight.
pub fn highlight(severity: DiagSeverity) -> &'static str {
    match severity {
        DiagSeverity::Error => ERROR,
        DiagSeverity::Warning => WARNING,
        DiagSeverity::Info => INFO,
        DiagSeverity::Hint => HINT,
    }
}

/// The diagnostic severity whose scopes style a message of `severity`.
/// `Trace` has no counterpart and takes `Hint`, the lowest-noise one.
fn styled_as(severity: Severity) -> DiagSeverity {
    match severity {
        Severity::Info => DiagSeverity::Info,
        Severity::Warning => DiagSeverity::Warning,
        Severity::Error => DiagSeverity::Error,
        Severity::Trace => DiagSeverity::Hint,
    }
}

/// Theme scope for a message severity's `[label]` badge in `:messages`:
/// carries a background fill, no underline.
///
/// A sub-key of the bare severity name, so a theme that leaves it unset falls
/// back to that name's plain color. `diagnostic.<severity>` styles the
/// squiggle under code, whose underline the badge must not take.
pub fn message_badge(severity: Severity) -> &'static str {
    match styled_as(severity) {
        DiagSeverity::Error => ERROR_BADGE,
        DiagSeverity::Warning => WARNING_BADGE,
        DiagSeverity::Info => INFO_BADGE,
        DiagSeverity::Hint => HINT_BADGE,
    }
}

/// Theme scope for a message severity's text in `:messages`: the bare
/// severity name.
pub fn message_text(severity: Severity) -> &'static str {
    styled_as(severity).name()
}
