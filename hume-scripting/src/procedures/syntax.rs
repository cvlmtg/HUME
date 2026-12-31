//! The language and syntax procedures: defining and
//! configuring languages, registering grammars, and reading what a query
//! captures in a syntax tree.

use hume_core::{
    BufferId, FileExtension, FileGlob, GrammarSource, HostToken, LanguageFields, LanguageIdentity,
    OptionalQuery, ShebangInterpreter,
};

use hume_platform::path::AbsolutePath;

use crate::host::{Captures, ShownHandle};
use crate::procedures::buffers::{content_line_arg, every_line, line_range_bounds, live_text};
use crate::procedures::fs::{FsError, data_file_names};
use crate::run_state::{EvalSession, OutsidePermit, RunState};
use crate::{Effect, GrammarReg, PendingLanguageReg};

/// Queues the identity of language `name`: its file extensions, globs and
/// shebang interpreters, ranked by the origin of the code that made it.
/// `Err` names `name` for a value any of them refuses. Only valid while
/// `init.scm` or a plugin loads.
pub(crate) fn define_language(
    run: &mut RunState<'_>,
    name: String,
    extensions: Vec<String>,
    globs: Vec<String>,
    shebangs: Vec<String>,
) -> Result<(), String> {
    let extensions = extensions
        .into_iter()
        .map(FileExtension::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{name:?}: {e}"))?;
    let globs = globs
        .iter()
        .map(|glob| {
            FileGlob::new(glob).map_err(|e| format!("{name:?}: invalid glob {glob:?}: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let shebangs = shebangs
        .into_iter()
        .map(ShebangInterpreter::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{name:?}: {e}"))?;
    let origin = run.registration_origin();
    run.push_effect(Effect::LanguageReg(PendingLanguageReg::Identity {
        name,
        identity: LanguageIdentity {
            extensions,
            globs,
            shebangs,
        },
        origin,
    }))
}

/// Queues the per-language `fields` of `name`: a field left `None` stays as
/// it is. Applied in queue order after any definition queued before it,
/// ranked by the origin of the code that made it.
pub(crate) fn configure_language(
    run: &mut RunState<'_>,
    name: String,
    fields: LanguageFields,
) -> Result<(), String> {
    let origin = run.registration_origin();
    run.push_effect(Effect::LanguageReg(PendingLanguageReg::Configure {
        name,
        fields,
        origin,
    }))
}

/// Registers the grammar `source` as `name`'s, ranked by the origin of the
/// code that made it.
///
/// While `init.scm` loads it queues the registration, and the grammar loads
/// the first time a buffer or an injection needs it. Otherwise it loads at
/// once, so a grammar that cannot load fails the call, and a sweep of the
/// open buffers is queued.
pub(crate) fn register_grammar(
    run: &mut RunState<'_>,
    permit: &OutsidePermit,
    name: String,
    source: GrammarSource,
) -> Result<(), String> {
    let reg = GrammarReg {
        name,
        source,
        origin: run.registration_origin(),
        permit: permit.clone(),
    };
    if run.session() == EvalSession::Init {
        return run.push_effect(Effect::LanguageReg(PendingLanguageReg::Grammar(reg)));
    }
    if run.host.write()?.language().attach_grammar(&reg)? {
        run.push_effect(Effect::GrammarSweep(reg.name))?;
    }
    Ok(())
}

/// Loads the grammar `source` as `name`'s would load, registering
/// nothing. `Err` when it cannot load: its library does not open, its ABI is
/// out of range, or its `highlights.scm` cannot be read or does not compile.
/// The same in init and at runtime, and whatever origin holds `name`'s
/// grammar; refused while the session cannot change the editor, since the
/// load opens the library.
pub(crate) fn check_grammar(
    run: &mut RunState<'_>,
    permit: &OutsidePermit,
    name: &str,
    source: GrammarSource,
) -> Result<(), String> {
    run.host
        .write()?
        .language()
        .check_grammar(permit, name, &source)
}

/// The key of every optional query a grammar registration accepts and the
/// file each one is read from.
pub(crate) fn grammar_optional_queries() -> Vec<(&'static str, &'static str)> {
    OptionalQuery::ALL
        .into_iter()
        .map(|kind| (kind.name(), kind.file_name()))
        .collect()
}

/// Whether `name` has a grammar, loaded or yet to load; `false` once its
/// load has failed. It never loads one.
pub(crate) fn language_has_grammar(run: &mut RunState<'_>, name: &str) -> bool {
    run.host.read().language().has_grammar(name)
}

/// The matches of `query` in `bid`'s buffer over every layer of
/// `language`, each as the entries of its captures. With `ranges`, a match
/// is returned when the node its pattern is rooted at intersects the lines
/// of one of them, with every capture of the match; `None` is the whole
/// buffer. Empty when the buffer has no tree for its current text. `Err`
/// when `language` has no grammar, `query` does not compile, or a range is
/// past the buffer's line count or ends before it starts.
pub(crate) fn syntax_captures(
    run: &mut RunState<'_>,
    bid: BufferId,
    language: &str,
    query: &str,
    ranges: Option<Vec<(usize, usize)>>,
) -> Result<Captures, String> {
    // Checked first, so a host with no syntax support says so before the
    // buffer or the ranges are read.
    run.host.live()?.syntax()?;
    let line_count = live_text(run.host.live()?.buffers(), bid)?.content_line_count();
    let ranges = match ranges {
        Some(ranges) => ranges
            .into_iter()
            .map(|(start, end)| line_range_bounds(start, end, &"#:ranges", line_count))
            .collect::<Result<Vec<_>, _>>()?,
        None => vec![every_line(line_count)],
    };
    run.host
        .live()?
        .syntax()?
        .syntax_captures(bid, language, query, &ranges)
}

/// Whether a fold starts on content `line` in `pane`'s pane. `Err` for a
/// `line` past the buffer's last content line.
pub(crate) fn fold_start(
    run: &mut RunState<'_>,
    pane: ShownHandle,
    line: usize,
) -> Result<bool, String> {
    let text = live_text(run.host.live()?.buffers(), pane.buffer())?;
    let line = content_line_arg(line, text.content_line_count())?;
    run.host.live()?.syntax()?.fold_start(pane, line)
}

/// [`syntax_captures`] over the text `parsed` names, a text formatter's
/// second argument, and every one of its lines. It reads the tree
/// the editor parsed the text into and never parses. `Err` when `parsed`
/// names nothing because its call has returned, `language` has no grammar,
/// or `query` does not compile.
pub(crate) fn parsed_text_captures(
    run: &mut RunState<'_>,
    parsed: HostToken,
    language: &str,
    query: &str,
) -> Result<Captures, String> {
    run.host
        .live()?
        .language()
        .parsed_text_captures(parsed, language, query)
}

/// The stems of the data files under `<runtime>/scheme/languages`, sorted:
/// the languages the editor bundles configuration for. Empty with no runtime
/// directory and when the directory is missing.
pub(crate) fn bundled_languages(runtime: Option<&AbsolutePath>) -> Result<Vec<String>, FsError> {
    let Some(dir) = languages_dir(runtime)? else {
        return Ok(Vec::new());
    };
    data_file_names(&dir)
}

/// `<runtime>/scheme/languages`, the directory of the bundled data files,
/// `None` with no runtime directory.
pub(crate) fn languages_dir(
    runtime: Option<&AbsolutePath>,
) -> Result<Option<AbsolutePath>, FsError> {
    let Some(runtime) = runtime else {
        return Ok(None);
    };
    let dir = runtime.join("scheme").join("languages");
    AbsolutePath::from_path(&dir, runtime)
        .map(Some)
        .map_err(|e| FsError::at(&dir, &e))
}
