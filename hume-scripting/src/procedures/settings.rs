//! The settings procedures both script hosts share.

use hume_core::{
    BufferId, BufferIntrinsicOption, BufferOptionWrite, LanguageOptionText, OptionInput,
    OptionValue, ScopeStyleInput,
};

use super::label::key_label;
use crate::run_state::RunState;
use crate::types::{Effect, QueuedEffect};

/// The keys of the statusline's sections hash, each a list of element names.
pub(crate) const SECTION_KEYS: &[&str] = &["left", "center", "right"];

/// The list `set-scope-styles!` takes, named in its errors.
pub(crate) const SCOPE_STYLES: &str = "styles";

/// The keys of a scope style, of which only `scope` is required.
pub(crate) const SCOPE_STYLE_KEYS: &[&str] = &["scope", "fg", "bg", "underline", "modifiers"];

/// The keys of a scope style's `underline` hash.
pub(crate) const UNDERLINE_KEYS: &[&str] = &["style", "color"];

/// Sets the global setting `key` to `value`, which the editor's settings
/// layer validates whoever calls. A `BufferIntrinsicOption` (`language`,
/// `line-ending`) has no global value and is refused there.
pub(crate) fn set_option(
    run: &mut RunState<'_>,
    key: &str,
    value: OptionInput,
) -> Result<(), String> {
    let origin = run.registration_origin();
    run.editor()
        .settings()
        .set_global_option(key, value, origin)
}

/// Sets the styles of `styles`, refused whole for an empty scope or a scope
/// named twice; the editor refuses a bad color, modifier or underline name
/// the same way.
pub(crate) fn set_scope_styles(
    run: &mut RunState<'_>,
    styles: Vec<ScopeStyleInput>,
) -> Result<(), String> {
    if let Some(i) = styles.iter().position(|style| style.scope.is_empty()) {
        return Err(format!(
            "{}: must not be empty",
            key_label(SCOPE_STYLES, i, "scope")
        ));
    }
    let mut seen = rustc_hash::FxHashSet::default();
    if let Some(twice) = styles
        .iter()
        .find(|style| !seen.insert(style.scope.as_str()))
    {
        return Err(format!(
            "{SCOPE_STYLES}: scope '{}' appears twice",
            twice.scope
        ));
    }
    let origin = run.registration_origin();
    run.editor().settings().set_scope_styles(styles, origin)
}

/// Sets `key`'s per-buffer override on `buffer` to `value`. A `language`
/// write is queued as [`Effect::SetBufferLanguage`] rather than made here: it
/// can activate plugins, which must not happen inside the current eval.
pub(crate) fn set_buffer_option(
    run: &mut RunState<'_>,
    buffer: BufferId,
    key: &str,
    value: OptionInput,
) -> Result<(), String> {
    let origin = run.registration_origin();
    let written = run
        .editor()
        .settings()
        .set_buffer_option(key, value, buffer, origin)?;
    if let BufferOptionWrite::Language(language) = written {
        run.push_effect(Effect::SetBufferLanguage {
            buffer,
            language,
            origin,
        })?;
    }
    Ok(())
}

/// `key`'s global value, ignoring any buffer override.
pub(crate) fn get_option(run: &mut RunState<'_>, key: &str) -> Result<OptionValue, String> {
    run.editor().settings().get_global_option(key)
}

/// The effective value of `key` for `buffer`: its override if one is set,
/// else the global default. `language` reads the buffer's language name
/// (`""` for none), including a change queued earlier in this eval.
pub(crate) fn get_buffer_option(
    run: &mut RunState<'_>,
    buffer: BufferId,
    key: &str,
) -> Result<OptionValue, String> {
    // The language changes queued so far this eval live on the run, not on
    // the host, so this read ranks them onto the buffer's own.
    if key == BufferIntrinsicOption::Language.name() {
        let language = effective_language(run, buffer);
        return Ok(OptionValue::Str(
            LanguageOptionText::encode(language.as_deref()).to_owned(),
        ));
    }
    run.editor().settings().get_buffer_option(key, buffer)
}

/// `buffer`'s language as a script sees it: the buffer's stored language with
/// every `"language"` write queued so far this eval ranked onto it as the
/// editor will apply them, `None` for none.
fn effective_language(run: &mut RunState<'_>, buffer: BufferId) -> Option<String> {
    let mut language = run.editor().buffers().buffer_stored_language(buffer);
    for QueuedEffect { effect, .. } in run.queued_effects() {
        if let Effect::SetBufferLanguage {
            buffer: written_to,
            language: written,
            origin,
        } = effect
            && *written_to == buffer
            && language.by.claim(*origin).is_applied()
        {
            language.name.clone_from(written);
        }
    }
    language.name
}
