//! Fixture grammars, and the layers a parse gave.

use std::sync::Arc;

use hume_core::{BufferId, ConfigOrigin, GrammarSource, QueryFiles};
use hume_treesitter::registry::{GrammarBundle, LanguageId};

use crate::editor::Editor;

/// Attach the real `markdown` grammar fixture, no injections. Its callers
/// only check that top-level spans reach a popup, not fenced-code
/// injection (covered end-to-end for buffers by `injections_editor.rs`).
pub(in crate::editor::tests) fn register_markdown(ed: &mut Editor) {
    ed.state
        .config
        .languages
        .register_identity("markdown", &["md"], &[], &[])
        .unwrap();
    attach_fixture_grammar(ed, "markdown", "tree_sitter_markdown");
}

/// Attach `name`'s compiled grammar fixture to `ed`, with its own
/// `highlights.scm` and no other query.
///
/// The shape ~15 grammar tests need; [`attach_fixture_grammar_with`] covers
/// the rest. Neither interns the language or sets it on a buffer, and neither
/// drains the parse worker: which of those a test wants differs
/// (some assert on the undrained state, some register an identity first), so
/// folding them in here would flatten distinctions the tests are making.
///
/// Callers are responsible for `require_grammars`: a missing fixture must
/// panic naming the fix, which is that helper's job, not this one's.
pub(in crate::editor::tests) fn attach_fixture_grammar(
    ed: &mut Editor,
    name: &str,
    symbol: &str,
) -> Arc<GrammarBundle> {
    let highlights = test_fixtures::grammar_query_path(name);
    attach_fixture_grammar_with(ed, name, symbol, &QueryFiles::new(highlights))
}

/// [`attach_fixture_grammar`] for a grammar that also needs an injections or
/// textobjects query. Both attach it as the user's and return the attached
/// bundle, for the tests that compare identity across a re-attach.
pub(in crate::editor::tests) fn attach_fixture_grammar_with(
    ed: &mut Editor,
    name: &str,
    symbol: &str,
    queries: &QueryFiles,
) -> Arc<GrammarBundle> {
    ed.state
        .config
        .languages
        .attach_grammar(
            name,
            &fixture_source(name, symbol, queries),
            ConfigOrigin::User,
            &mut ed.view.registry,
        )
        .unwrap_or_else(|e| panic!("attach {name} grammar: {e}"))
        .expect("a user grammar replaces any other")
}

/// [`attach_fixture_grammar`] without loading the grammar, as startup
/// registers one: it loads the first time something needs it.
pub(in crate::editor::tests) fn register_fixture_grammar(
    ed: &mut Editor,
    name: &str,
    symbol: &str,
) -> LanguageId {
    let highlights = test_fixtures::grammar_query_path(name);
    register_fixture_grammar_with(ed, name, symbol, &QueryFiles::new(highlights))
}

/// [`attach_fixture_grammar_with`] without loading the grammar.
pub(in crate::editor::tests) fn register_fixture_grammar_with(
    ed: &mut Editor,
    name: &str,
    symbol: &str,
    queries: &QueryFiles,
) -> LanguageId {
    ed.state
        .config
        .languages
        .register_grammar(
            name,
            fixture_source(name, symbol, queries),
            ConfigOrigin::User,
        )
        .expect("a user grammar replaces any other")
}

/// `name`'s compiled grammar fixture with `queries`.
pub(in crate::editor::tests) fn fixture_source(
    name: &str,
    symbol: &str,
    queries: &QueryFiles,
) -> GrammarSource {
    GrammarSource {
        path: test_fixtures::grammar_parser_path(name),
        symbol: symbol.to_owned(),
        queries: queries.clone(),
    }
}

/// The markdown fixture's highlights with the pinned Helix injections query.
pub(in crate::editor::tests) fn markdown_query_files() -> QueryFiles {
    let injections = hume_core::OptionalQuery::Injections;
    QueryFiles::new(test_fixtures::grammar_query_path("markdown")).with(
        injections,
        test_fixtures::require_helix_query("markdown", injections.file_name()),
    )
}

/// Whether `bid` has committed syntax layers.
pub(in crate::editor::tests) fn has_layers(ed: &Editor, bid: BufferId) -> bool {
    ed.state
        .buffers
        .get(bid)
        .syntax
        .as_ref()
        .and_then(|syn| syn.layers())
        .is_some()
}

/// Whether `bid`'s committed syntax layers include one of the language `name`.
pub(in crate::editor::tests) fn has_layer_of(ed: &Editor, bid: BufferId, name: &str) -> bool {
    let id = ed.state.config.languages.id_of(name);
    ed.state
        .buffers
        .get(bid)
        .syntax
        .as_ref()
        .and_then(|syn| syn.layers())
        .is_some_and(|layers| layers.layers.iter().any(|l| Some(l.bundle.language) == id))
}
