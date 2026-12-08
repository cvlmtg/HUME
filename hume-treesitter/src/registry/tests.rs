use std::path::Path;

use super::{
    DetectPaths, FileSkip, LanguageId, LanguageRegistry, LoadReport, RegisterError, Skipped,
    detect_language,
};
use hume_core::{
    BlockCommentTokens, ConfigOrigin, FileExtension, GrammarSource, LanguageField, LanguageFields,
    LanguageIdentity, LineCommentTokens, OptionalQuery, QueryFile, QueryFiles, WriteOutcome,
};
use hume_engine::theme::ScopeRegistry;
use hume_platform::path::AbsolutePath;
use ropey::Rope;
use test_fixtures::{
    grammar_parser_path, grammar_query_path, require_grammars, require_helix_query,
};

/// Write `src` to `<tmp>/<filename>` and return its path (kept alive via the
/// returned `TempDir`).
fn write_temp_scm(filename: &str, src: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(filename);
    std::fs::write(&path, src).unwrap();
    (dir, path)
}

/// The language `reg` detects for a file opened at `as_opened` that resolves
/// to `resolved`, both root-anchored literals, with `first_line` as its first
/// line.
fn detect_linked(
    as_opened: &str,
    resolved: &str,
    first_line: Option<&str>,
    reg: &LanguageRegistry,
) -> Option<LanguageId> {
    let as_opened = AbsolutePath::rooted(as_opened);
    let resolved = AbsolutePath::rooted(resolved);
    let paths = DetectPaths {
        as_opened: &as_opened,
        resolved: &resolved,
    };
    detect_language(
        Some(paths),
        &Rope::from_str(first_line.unwrap_or_default()),
        reg,
    )
}

/// The language `reg` detects for a file opened at `path`, a root-anchored
/// literal that is also its resolved path, with `first_line` as its first line.
fn detect_at(path: &str, first_line: Option<&str>, reg: &LanguageRegistry) -> Option<LanguageId> {
    detect_linked(path, path, first_line, reg)
}

/// The id a registration gave, which must have applied.
fn applied(written: Result<(LanguageId, WriteOutcome), RegisterError>) -> LanguageId {
    let (id, outcome) = written.expect("the test detection data is valid");
    assert_eq!(outcome, WriteOutcome::Applied);
    id
}

/// The rust fixture grammar with `queries`.
fn rust_source(queries: QueryFiles) -> GrammarSource {
    GrammarSource {
        path: grammar_parser_path("rust"),
        symbol: "tree_sitter_rust".to_owned(),
        queries,
    }
}

#[test]
fn check_grammar_of_a_grammar_that_loads_registers_nothing() {
    require_grammars(&["rust"]);
    let reg = LanguageRegistry::for_testing();

    reg.check_grammar(
        "rust",
        &rust_source(QueryFiles::new(grammar_query_path("rust"))),
    )
    .expect("the rust fixture grammar loads");

    assert!(!reg.has_grammar("rust"));
}

#[test]
fn check_grammar_with_highlights_that_do_not_compile_fails() {
    require_grammars(&["rust"]);
    let (_dir, hl_path) = write_temp_scm("highlights.scm", "(no_such_node) @keyword");
    let reg = LanguageRegistry::for_testing();

    let err = reg
        .check_grammar("rust", &rust_source(QueryFiles::new(hl_path)))
        .unwrap_err();

    assert!(
        matches!(err, super::RegisterError::QueryBuild(_)),
        "{err:?}"
    );
}

#[test]
fn attach_grammar_with_valid_injections_populates_bundle() {
    require_grammars(&["rust"]);
    let hl_path = grammar_query_path("rust");
    let (_dir, inj_path) = write_temp_scm(
        "injections.scm",
        r#"((_) @injection.content (#set! injection.language "markdown"))"#,
    );

    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let bundle = reg
        .attach_grammar(
            "rust",
            &rust_source(
                QueryFiles::new(hl_path.clone()).with(OptionalQuery::Injections, inj_path.clone()),
            ),
            ConfigOrigin::User,
            &mut scope_reg,
        )
        .expect("attach with valid injections must succeed")
        .expect("no higher origin holds the grammar");

    let injections = bundle
        .injections
        .as_ref()
        .expect("injections query must be populated");
    assert_eq!(injections.patterns.len(), 1);
    assert_eq!(
        injections.patterns[0].language.as_deref(),
        Some("markdown"),
        "static #set! injection.language must be captured"
    );
}

#[test]
fn attach_grammar_without_injections_file_leaves_injections_none() {
    require_grammars(&["rust"]);
    let hl_path = grammar_query_path("rust");

    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let bundle = reg
        .attach_grammar(
            "rust",
            &rust_source(QueryFiles::new(hl_path.clone())),
            ConfigOrigin::User,
            &mut scope_reg,
        )
        .expect("attach without injections must succeed")
        .expect("no higher origin holds the grammar");

    assert!(
        bundle.injections.is_none(),
        "no injections file given → injections must stay None"
    );
}

/// Attach rust with `kind`'s query file at `path`: the grammar loads with
/// no `kind` query, and its one report says why the file was left out.
fn attach_leaving_out(kind: OptionalQuery, path: std::path::PathBuf) -> FileSkip {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    let bundle = reg
        .attach_grammar(
            "rust",
            &rust_source(QueryFiles::new(grammar_query_path("rust")).with(kind, path)),
            ConfigOrigin::User,
            &mut ScopeRegistry::new(),
        )
        .expect("the grammar still loads")
        .expect("no higher origin holds the grammar");
    let present = match kind {
        OptionalQuery::Injections => bundle.injections.is_some(),
        OptionalQuery::TextObjects => bundle.textobjects.is_some(),
        OptionalQuery::Indents => bundle.indents.is_some(),
        OptionalQuery::Context => bundle.context.is_some(),
        OptionalQuery::Folds => bundle.folds.is_some(),
        OptionalQuery::Locals => bundle.locals.is_some(),
    };
    assert!(!present, "{} must be left out", kind.file_name());
    let mut reports = reg.take_load_reports();
    match (reports.pop(), reports.is_empty()) {
        (Some((_, LoadReport::Skipped(Skipped::File { kind: k, reason }))), true) if k == kind => {
            reason
        }
        other => panic!("expected one report leaving out {kind:?}, got {other:?}"),
    }
}

#[test]
fn an_injections_scm_that_does_not_compile_is_left_out() {
    let (_dir, path) = write_temp_scm("injections.scm", "(this is not valid query syntax");
    let reason = attach_leaving_out(OptionalQuery::Injections, path);
    assert!(matches!(reason, FileSkip::Build(_)), "{reason:?}");
}

#[test]
fn a_textobjects_scm_that_does_not_compile_is_left_out() {
    let (_dir, path) = write_temp_scm("textobjects.scm", "(this is not valid query syntax");
    let reason = attach_leaving_out(OptionalQuery::TextObjects, path);
    assert!(matches!(reason, FileSkip::Build(_)), "{reason:?}");
}

#[test]
fn a_context_scm_naming_an_unknown_node_is_left_out() {
    let (_dir, path) = write_temp_scm("context.scm", "(nonexistent_node) @context");
    let reason = attach_leaving_out(OptionalQuery::Context, path);
    assert!(matches!(reason, FileSkip::Build(_)), "{reason:?}");
}

#[test]
fn a_folds_scm_capturing_no_fold_is_left_out() {
    let (_dir, path) = write_temp_scm("folds.scm", "(block) @region");
    let reason = attach_leaving_out(OptionalQuery::Folds, path);
    assert!(
        matches!(reason, FileSkip::NamesNothing("a @fold capture")),
        "{reason:?}"
    );
}

#[test]
fn a_context_scm_capturing_no_context_is_left_out() {
    let (_dir, path) = write_temp_scm("context.scm", "(function_item) @scope");
    let reason = attach_leaving_out(OptionalQuery::Context, path);
    assert!(
        matches!(
            reason,
            FileSkip::NamesNothing(r#"a @context capture or a #make-range! "context""#)
        ),
        "{reason:?}"
    );
}

#[test]
fn an_injections_scm_capturing_no_content_is_left_out() {
    let (_dir, path) = write_temp_scm(
        "injections.scm",
        r#"((macro_invocation (token_tree) @block) (#set! injection.language "rust"))"#,
    );
    let reason = attach_leaving_out(OptionalQuery::Injections, path);
    assert!(
        matches!(
            reason,
            FileSkip::NamesNothing("an @injection.content capture")
        ),
        "{reason:?}"
    );
}

#[test]
fn a_textobjects_scm_capturing_no_object_is_left_out() {
    let (_dir, path) = write_temp_scm("textobjects.scm", "(function_item) @function");
    let reason = attach_leaving_out(OptionalQuery::TextObjects, path);
    assert!(
        matches!(
            reason,
            FileSkip::NamesNothing(
                "an object capture such as @function.inside, or a #make-range! naming one"
            )
        ),
        "{reason:?}"
    );
}

#[test]
fn an_indents_scm_capturing_no_indent_is_left_out() {
    let (_dir, path) = write_temp_scm("indents.scm", "(block) @scope");
    let reason = attach_leaving_out(OptionalQuery::Indents, path);
    assert!(
        matches!(
            reason,
            FileSkip::NamesNothing("an indent capture such as @indent or @outdent")
        ),
        "{reason:?}"
    );
}

#[test]
fn a_missing_injections_scm_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let reason = attach_leaving_out(OptionalQuery::Injections, dir.path().join("injections.scm"));
    assert!(matches!(reason, FileSkip::Read(_)), "{reason:?}");
}

#[test]
fn a_locals_scm_that_does_not_compile_is_left_out() {
    let (_dir, path) = write_temp_scm("locals.scm", "(nonexistent_node) @local.scope");
    let reason = attach_leaving_out(OptionalQuery::Locals, path);
    assert!(matches!(reason, FileSkip::Build(_)), "{reason:?}");
}

#[test]
fn a_locals_scm_capturing_nothing_it_reads_is_left_out() {
    let (_dir, path) = write_temp_scm("locals.scm", "(identifier) @name");
    let reason = attach_leaving_out(OptionalQuery::Locals, path);
    assert!(
        matches!(
            reason,
            FileSkip::NamesNothing("a @local.scope, @local.definition or @local.reference capture")
        ),
        "{reason:?}"
    );
}

#[test]
fn every_fixture_locals_scm_loads_with_nothing_skipped() {
    for name in ["c", "python", "rust"] {
        require_grammars(&[name]);
        let highlights = std::fs::read_to_string(grammar_query_path(name))
            .expect("read the fixture highlights.scm");
        let bundle = crate::test_support::make_bundle(
            name,
            &format!("tree_sitter_{name}"),
            &highlights,
            &[(
                OptionalQuery::Locals,
                &crate::test_support::fixture_query(name, OptionalQuery::Locals),
            )],
        );
        assert!(bundle.locals.is_some(), "{name}'s locals.scm names locals");
    }
}

#[test]
fn a_skipped_part_reads_as_its_file_and_why() {
    let (_dir, path) = write_temp_scm("folds.scm", "(block) @region");
    let reason = attach_leaving_out(OptionalQuery::Folds, path);
    let skipped = Skipped::File {
        kind: OptionalQuery::Folds,
        reason,
    };
    assert_eq!(
        skipped.to_string(),
        "folds.scm is left out: it names nothing to use, it needs a @fold capture"
    );
}

#[test]
fn a_highlights_pattern_with_an_unsupported_predicate_is_skipped() {
    let skipped = crate::test_support::rust_skips(
        "(identifier) @variable\n\n((identifier) @function (#frobnicate! @function))\n",
        &[],
    );
    let [skip @ Skipped::Pattern { file, .. }] = skipped.as_slice() else {
        panic!("expected one skipped pattern, got {skipped:?}");
    };
    assert_eq!(*file, QueryFile::Highlights);
    assert_eq!(
        skip.to_string(),
        "highlights.scm: Query error at 3:1. Invalid predicate: #frobnicate! is not supported; \
         the pattern is left out"
    );
}

#[test]
fn a_file_whose_only_capturing_pattern_is_skipped_names_nothing() {
    for (kind, src) in [
        (
            OptionalQuery::Injections,
            "((macro_invocation (token_tree) @injection.content) (#frobnicate! @injection.content))",
        ),
        (
            OptionalQuery::TextObjects,
            "((function_item) @function.around (#frobnicate! @function.around))",
        ),
        (
            OptionalQuery::Indents,
            "((block) @indent (#frobnicate! @indent))",
        ),
        (
            OptionalQuery::Context,
            "((function_item) @context (#frobnicate! @context))",
        ),
        (OptionalQuery::Folds, "((block) @fold (#frobnicate! @fold))"),
        (
            OptionalQuery::Locals,
            "((block) @local.scope (#frobnicate! @local.scope))",
        ),
    ] {
        let skipped = crate::test_support::rust_skips("", &[(kind, src)]);
        let [
            Skipped::Pattern { file, .. },
            Skipped::File {
                kind: left_out,
                reason: FileSkip::NamesNothing(_),
            },
        ] = skipped.as_slice()
        else {
            panic!("{kind:?}: expected the pattern and the file left out, got {skipped:?}");
        };
        assert_eq!(*file, QueryFile::Optional(kind));
        assert_eq!(*left_out, kind);
    }
}

#[test]
fn a_highlights_pattern_both_local_and_not_is_skipped() {
    let skipped = crate::test_support::rust_skips(
        "(identifier) @variable\n((identifier) @function (#is? local) (#is-not? local))\n",
        &[],
    );
    let [skip @ Skipped::Pattern { file, .. }] = skipped.as_slice() else {
        panic!("expected one skipped pattern, got {skipped:?}");
    };
    assert_eq!(*file, QueryFile::Highlights);
    assert_eq!(
        skip.to_string(),
        "highlights.scm: Query error at 2:1. Invalid predicate: #is? local and #is-not? local \
         never hold together; the pattern is left out"
    );
}

#[test]
fn a_highlights_pattern_reading_locals_is_not_skipped() {
    let skipped = crate::test_support::rust_skips(
        "((identifier) @function (#is-not? local))\n((identifier) @variable (#is? local))\n",
        &[],
    );
    assert!(skipped.is_empty(), "{skipped:?}");
}

#[test]
fn check_grammar_passes_a_grammar_with_a_skipped_part() {
    require_grammars(&["rust"]);
    let (_dir, path) = write_temp_scm("folds.scm", "((block) @fold (#frobnicate! @fold))");
    let reg = LanguageRegistry::for_testing();
    reg.check_grammar(
        "rust",
        &rust_source(QueryFiles::new(grammar_query_path("rust")).with(OptionalQuery::Folds, path)),
    )
    .expect("a skipped pattern leaves the grammar loading");
}

#[test]
fn attach_grammar_with_valid_textobjects_populates_bundle() {
    require_grammars(&["rust"]);
    let hl_path = grammar_query_path("rust");
    let to_path = require_helix_query("rust", OptionalQuery::TextObjects.file_name());

    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let bundle = reg
        .attach_grammar(
            "rust",
            &rust_source(
                QueryFiles::new(hl_path.clone()).with(OptionalQuery::TextObjects, to_path.clone()),
            ),
            ConfigOrigin::User,
            &mut scope_reg,
        )
        .expect("attach with valid textobjects must succeed")
        .expect("no higher origin holds the grammar");

    let textobjects = bundle
        .textobjects
        .as_ref()
        .expect("textobjects query must be populated");
    assert!(
        textobjects.defines(
            crate::textobjects::ObjectKind::Function,
            crate::textobjects::ObjectSpan::Around
        ),
        "function.around must be defined by the real rust textobjects query"
    );
}

#[test]
fn attach_grammar_without_textobjects_file_leaves_textobjects_none() {
    require_grammars(&["rust"]);
    let hl_path = grammar_query_path("rust");

    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let bundle = reg
        .attach_grammar(
            "rust",
            &rust_source(QueryFiles::new(hl_path.clone())),
            ConfigOrigin::User,
            &mut scope_reg,
        )
        .expect("attach without textobjects must succeed")
        .expect("no higher origin holds the grammar");

    assert!(
        bundle.textobjects.is_none(),
        "no textobjects file given → textobjects must stay None"
    );
}

#[test]
fn query_files_get_returns_what_with_stored_per_kind() {
    let files = QueryFiles::new("hl.scm".into());
    assert_eq!(files.highlights(), Path::new("hl.scm"));
    for kind in OptionalQuery::ALL {
        assert_eq!(files.get(kind), None, "{kind:?} is unset on a fresh set");
    }

    for kind in OptionalQuery::ALL {
        let path = format!("{}-path", kind.name());
        let files = QueryFiles::new("hl.scm".into()).with(kind, path.clone().into());
        assert_eq!(files.get(kind), Some(Path::new(&path)));
        for other in OptionalQuery::ALL.into_iter().filter(|&k| k != kind) {
            assert_eq!(files.get(other), None, "{other:?} stays unset");
        }
    }
}

#[test]
fn language_registry_by_ext_lookup_empty() {
    let reg = LanguageRegistry::for_testing();
    assert!(reg.by_file_name("f.rs", None).is_none());
}

#[test]
fn language_registry_remove_is_idempotent() {
    let mut reg = LanguageRegistry::for_testing();
    assert!(!reg.remove("rust"));
}

#[test]
fn register_identity_then_defined_id_returns_its_id() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("toml", &["toml"], &[], &[]).unwrap();
    let id = reg
        .defined_id("toml")
        .expect("identity should be registered");
    assert_eq!(reg.name_of(id), "toml");
    assert!(
        reg.by_file_name("f.toml", None).is_some(),
        "extension lookup must work after identity reg"
    );
    // Unknown ext should not match.
    assert!(reg.by_file_name("f.yaml", None).is_none());
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn roots_of_returns_the_configured_markers() {
    let mut reg = LanguageRegistry::for_testing();
    let id = reg.register_identity("go", &["go"], &[], &[]).unwrap();
    assert_eq!(
        set_roots(&mut reg, id, &["go.work", "go.mod"], ConfigOrigin::User),
        WriteOutcome::Applied
    );
    assert_eq!(reg.roots_of(id), ["go.work", "go.mod"]);
}

#[test]
fn roots_of_an_interned_language_without_identity_is_empty() {
    let mut reg = LanguageRegistry::for_testing();
    let id = reg.intern("bare");
    assert!(reg.roots_of(id).is_empty());
}

#[test]
fn reregistering_an_identity_keeps_its_configured_roots() {
    let mut reg = LanguageRegistry::for_testing();
    let id = reg
        .register_identity_no_rebuild("go", LanguageIdentity::default(), ConfigOrigin::Bundled)
        .0;
    assert_eq!(
        set_roots(&mut reg, id, &["go.mod"], ConfigOrigin::User),
        WriteOutcome::Applied
    );
    applied(reg.register_identity_by("go", &["go"], &[], &[], ConfigOrigin::User));
    assert_eq!(reg.roots_of(id), ["go.mod"]);
}

fn tsx() -> (LanguageRegistry, LanguageId) {
    let mut reg = LanguageRegistry::for_testing();
    let id = reg
        .register_identity_no_rebuild("tsx", LanguageIdentity::default(), ConfigOrigin::Bundled)
        .0;
    (reg, id)
}

fn set_roots(
    reg: &mut LanguageRegistry,
    id: LanguageId,
    roots: &[&str],
    by: ConfigOrigin,
) -> WriteOutcome {
    let fields = LanguageFields {
        roots: Some(strings(roots)),
        ..LanguageFields::default()
    };
    configure_one(reg, id, fields, by)
}

fn set_id(
    reg: &mut LanguageRegistry,
    id: LanguageId,
    lsp_language_id: &str,
    by: ConfigOrigin,
) -> WriteOutcome {
    let fields = LanguageFields {
        lsp_language_id: Some(lsp_language_id.to_string()),
        ..LanguageFields::default()
    };
    configure_one(reg, id, fields, by)
}

/// The outcome of a write that gives one field.
fn configure_one(
    reg: &mut LanguageRegistry,
    id: LanguageId,
    fields: LanguageFields,
    by: ConfigOrigin,
) -> WriteOutcome {
    match reg.configure_fields(id, fields, by).as_slice() {
        [(_, outcome)] => *outcome,
        outcomes => panic!("one field given, outcomes {outcomes:?}"),
    }
}

#[test]
fn configure_fields_reports_each_given_field_in_order() {
    let (mut reg, id) = tsx();
    let all = || LanguageFields {
        roots: Some(strings(&["package.json"])),
        lsp_language_id: Some("typescriptreact".to_string()),
        comment_tokens: Some(LineCommentTokens::from_strs(&["//"])),
        block_comment_tokens: Some(BlockCommentTokens::from_pairs(&[("/*", "*/")])),
    };
    let tagged = |outcome| LanguageField::ALL.map(|field| (field, outcome)).to_vec();

    assert_eq!(
        reg.configure_fields(id, all(), ConfigOrigin::User),
        tagged(WriteOutcome::Applied)
    );
    assert_eq!(
        reg.configure_fields(id, all(), ConfigOrigin::User),
        tagged(WriteOutcome::Ignored)
    );
    assert_eq!(
        reg.configure_fields(id, LanguageFields::default(), ConfigOrigin::User),
        []
    );
}

fn fill_tsx_bundled(reg: &mut LanguageRegistry, id: LanguageId) {
    reg.fill_bundled(
        id,
        LanguageFields {
            roots: Some(strings(&["package.json"])),
            lsp_language_id: Some("typescriptreact".to_string()),
            ..LanguageFields::default()
        },
    );
}

#[test]
fn bundled_values_fill_a_language_with_none_configured() {
    let (mut reg, id) = tsx();
    assert!(!reg.bundled_loaded(id));

    fill_tsx_bundled(&mut reg, id);

    assert!(reg.bundled_loaded(id));
    assert_eq!(reg.roots_of(id), ["package.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "typescriptreact");
}

#[test]
fn bundled_values_never_replace_configured_ones() {
    let (mut reg, id) = tsx();
    let user = ConfigOrigin::User;
    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], user),
        WriteOutcome::Applied
    );
    assert_eq!(
        set_id(&mut reg, id, "tsx-custom", user),
        WriteOutcome::Applied
    );

    fill_tsx_bundled(&mut reg, id);

    assert_eq!(reg.roots_of(id), ["deno.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "tsx-custom");
}

#[test]
fn bundled_values_fill_only_the_fields_left_unset() {
    let (mut reg, id) = tsx();
    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], ConfigOrigin::User),
        WriteOutcome::Applied
    );

    fill_tsx_bundled(&mut reg, id);

    assert_eq!(reg.roots_of(id), ["deno.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "typescriptreact");
}

#[test]
fn a_configured_value_replaces_a_bundled_one() {
    let (mut reg, id) = tsx();
    let user = ConfigOrigin::User;
    fill_tsx_bundled(&mut reg, id);

    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], user),
        WriteOutcome::Applied
    );
    assert_eq!(
        set_id(&mut reg, id, "tsx-custom", user),
        WriteOutcome::Applied
    );

    assert_eq!(reg.roots_of(id), ["deno.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "tsx-custom");
}

#[test]
fn a_second_configured_value_is_ignored() {
    let (mut reg, id) = tsx();
    let user = ConfigOrigin::User;
    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], user),
        WriteOutcome::Applied
    );
    assert_eq!(set_id(&mut reg, id, "first", user), WriteOutcome::Applied);

    assert_eq!(
        set_roots(&mut reg, id, &["package.json"], user),
        WriteOutcome::Ignored
    );
    assert_eq!(set_id(&mut reg, id, "second", user), WriteOutcome::Ignored);

    assert_eq!(reg.roots_of(id), ["deno.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "first");
}

#[test]
fn a_second_plugin_value_is_ignored() {
    let (mut reg, id) = tsx();
    let plugin = ConfigOrigin::Plugin;
    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], plugin),
        WriteOutcome::Applied
    );

    assert_eq!(
        set_roots(&mut reg, id, &["package.json"], plugin),
        WriteOutcome::Ignored
    );

    assert_eq!(reg.roots_of(id), ["deno.json"]);
}

#[test]
fn a_user_value_replaces_a_plugin_value() {
    let (mut reg, id) = tsx();
    let (user, plugin) = (ConfigOrigin::User, ConfigOrigin::Plugin);
    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], plugin),
        WriteOutcome::Applied
    );
    assert_eq!(
        set_id(&mut reg, id, "plugin", plugin),
        WriteOutcome::Applied
    );

    assert_eq!(
        set_roots(&mut reg, id, &["package.json"], user),
        WriteOutcome::Applied
    );
    assert_eq!(set_id(&mut reg, id, "user", user), WriteOutcome::Applied);

    assert_eq!(reg.roots_of(id), ["package.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "user");
}

#[test]
fn a_plugin_value_after_a_user_value_is_shadowed() {
    let (mut reg, id) = tsx();
    let (user, plugin) = (ConfigOrigin::User, ConfigOrigin::Plugin);
    assert_eq!(
        set_roots(&mut reg, id, &["package.json"], user),
        WriteOutcome::Applied
    );
    assert_eq!(set_id(&mut reg, id, "user", user), WriteOutcome::Applied);

    assert_eq!(
        set_roots(&mut reg, id, &["deno.json"], plugin),
        WriteOutcome::Shadowed
    );
    assert_eq!(
        set_id(&mut reg, id, "plugin", plugin),
        WriteOutcome::Shadowed
    );

    assert_eq!(reg.roots_of(id), ["package.json"]);
    assert_eq!(reg.lsp_language_id_of(id), "user");
}

#[test]
fn an_empty_bundled_fill_still_marks_the_language_loaded() {
    let mut reg = LanguageRegistry::for_testing();
    let id = reg
        .register_identity_no_rebuild("plain", LanguageIdentity::default(), ConfigOrigin::Bundled)
        .0;

    reg.fill_bundled(id, LanguageFields::default());

    assert!(reg.bundled_loaded(id));
    assert!(reg.roots_of(id).is_empty());
    assert_eq!(reg.lsp_language_id_of(id), "plain");
}

fn set_line(
    reg: &mut LanguageRegistry,
    id: LanguageId,
    tokens: &[&str],
    by: ConfigOrigin,
) -> WriteOutcome {
    let fields = LanguageFields {
        comment_tokens: Some(LineCommentTokens::from_strs(tokens)),
        ..LanguageFields::default()
    };
    configure_one(reg, id, fields, by)
}

fn set_block(
    reg: &mut LanguageRegistry,
    id: LanguageId,
    pairs: &[(&str, &str)],
    by: ConfigOrigin,
) -> WriteOutcome {
    let fields = LanguageFields {
        block_comment_tokens: Some(BlockCommentTokens::from_pairs(pairs)),
        ..LanguageFields::default()
    };
    configure_one(reg, id, fields, by)
}

fn fill_comment_tokens(reg: &mut LanguageRegistry, id: LanguageId) {
    reg.fill_bundled(
        id,
        LanguageFields {
            comment_tokens: Some(LineCommentTokens::from_strs(&["//"])),
            block_comment_tokens: Some(BlockCommentTokens::from_pairs(&[("/*", "*/")])),
            ..LanguageFields::default()
        },
    );
}

#[test]
fn a_language_without_comment_tokens_has_none() {
    let (reg, id) = tsx();
    assert_eq!(reg.comment_tokens_of(id), None);
}

#[test]
fn all_comment_tokens_lists_every_language_that_has_some() {
    let (mut reg, tsx) = tsx();
    let (lua, _) =
        reg.register_identity_no_rebuild("lua", LanguageIdentity::default(), ConfigOrigin::User);
    let (_, plain) =
        reg.register_identity_no_rebuild("plain", LanguageIdentity::default(), ConfigOrigin::User);
    assert_eq!(plain, WriteOutcome::Applied);
    for (id, token) in [(tsx, "//"), (lua, "--")] {
        assert_eq!(
            set_line(&mut reg, id, &[token], ConfigOrigin::User),
            WriteOutcome::Applied
        );
    }

    let mut lines: Vec<String> = reg
        .all_comment_tokens()
        .filter_map(|tokens| tokens.line().map(|line| line.primary().to_owned()))
        .collect();
    lines.sort();

    assert_eq!(lines, ["--", "//"]);
}

#[test]
fn bundled_comment_tokens_fill_both_kinds() {
    let (mut reg, id) = tsx();

    fill_comment_tokens(&mut reg, id);

    let tokens = reg.comment_tokens_of(id).expect("comment tokens");
    assert_eq!(tokens.line(), Some(&LineCommentTokens::from_strs(&["//"])));
    assert_eq!(
        tokens.block(),
        Some(&BlockCommentTokens::from_pairs(&[("/*", "*/")]))
    );
}

#[test]
fn configured_line_tokens_keep_the_bundled_block_tokens() {
    let (mut reg, id) = tsx();
    assert_eq!(
        set_line(&mut reg, id, &["#"], ConfigOrigin::User),
        WriteOutcome::Applied
    );

    fill_comment_tokens(&mut reg, id);

    let tokens = reg.comment_tokens_of(id).expect("comment tokens");
    assert_eq!(tokens.line(), Some(&LineCommentTokens::from_strs(&["#"])));
    assert_eq!(
        tokens.block(),
        Some(&BlockCommentTokens::from_pairs(&[("/*", "*/")]))
    );
}

#[test]
fn configured_comment_tokens_replace_bundled_ones() {
    let (mut reg, id) = tsx();
    let user = ConfigOrigin::User;
    fill_comment_tokens(&mut reg, id);

    assert_eq!(set_line(&mut reg, id, &["#"], user), WriteOutcome::Applied);
    assert_eq!(
        set_block(&mut reg, id, &[("<!--", "-->")], user),
        WriteOutcome::Applied
    );

    let tokens = reg.comment_tokens_of(id).expect("comment tokens");
    assert_eq!(tokens.line(), Some(&LineCommentTokens::from_strs(&["#"])));
    assert_eq!(
        tokens.block(),
        Some(&BlockCommentTokens::from_pairs(&[("<!--", "-->")]))
    );
}

#[test]
fn comment_tokens_follow_the_configurer_tiers() {
    let (mut reg, id) = tsx();
    let (user, plugin) = (ConfigOrigin::User, ConfigOrigin::Plugin);
    assert_eq!(
        set_block(&mut reg, id, &[("/*", "*/")], user),
        WriteOutcome::Applied
    );
    assert_eq!(
        set_block(&mut reg, id, &[("(*", "*)")], user),
        WriteOutcome::Ignored
    );
    assert_eq!(
        set_block(&mut reg, id, &[("{-", "-}")], plugin),
        WriteOutcome::Shadowed
    );
    assert_eq!(
        set_line(&mut reg, id, &["--"], plugin),
        WriteOutcome::Applied
    );
    assert_eq!(
        set_line(&mut reg, id, &[";"], plugin),
        WriteOutcome::Ignored
    );

    let tokens = reg.comment_tokens_of(id).expect("comment tokens");
    assert_eq!(tokens.line(), Some(&LineCommentTokens::from_strs(&["--"])));
    assert_eq!(
        tokens.block(),
        Some(&BlockCommentTokens::from_pairs(&[("/*", "*/")]))
    );
}

#[test]
fn an_attached_bundle_names_its_language() {
    require_grammars(&["rust"]);
    let hl_path = grammar_query_path("rust");
    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    reg.intern("markdown");

    let bundle = reg
        .attach_grammar(
            "rust",
            &rust_source(QueryFiles::new(hl_path.clone())),
            ConfigOrigin::User,
            &mut scope_reg,
        )
        .expect("attach rust")
        .expect("no higher origin holds the grammar");

    assert_eq!(Some(bundle.language), reg.id_of("rust"));
}

#[test]
fn register_identity_with_globs_lookup() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("makefile", &[], &["Makefile", "GNUmakefile"], &[])
        .unwrap();
    assert_eq!(
        reg.by_glob(&AbsolutePath::rooted("/x/Makefile")),
        reg.id_of("makefile")
    );
    assert_eq!(reg.by_glob(&AbsolutePath::rooted("/x/Cargo.toml")), None);
}

#[test]
fn remove_clears_glob_and_shebang_entries() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("python", &["py"], &["*.py"], &["python"])
        .unwrap();
    assert!(reg.by_file_name("f.py", None).is_some());
    assert!(reg.by_interpreter("python").is_some());
    assert!(reg.by_glob(&AbsolutePath::rooted("/x/foo.py")).is_some());

    reg.remove("python");

    assert!(reg.by_file_name("f.py", None).is_none());
    assert!(reg.by_interpreter("python").is_none());
    assert!(reg.by_glob(&AbsolutePath::rooted("/x/foo.py")).is_none());
}

/// Dropping a shared extension from one language's definition leaves it to
/// the others.
#[test]
fn a_language_dropping_a_shared_extension_leaves_it_to_the_others() {
    for (dropping, keeping) in [("c", "cpp"), ("cpp", "c")] {
        let mut reg = LanguageRegistry::for_testing();
        reg.register_identity("c", &["c", "h"], &[], &[]).unwrap();
        reg.register_identity("cpp", &["cpp", "h"], &[], &[])
            .unwrap();
        assert_eq!(
            define(&mut reg, dropping, dropping, ConfigOrigin::User),
            WriteOutcome::Applied
        );

        assert_eq!(
            reg.by_file_name("f.h", None),
            reg.id_of(keeping),
            "{dropping} dropped .h"
        );
        assert_eq!(
            reg.by_file_name(&format!("f.{dropping}"), None),
            reg.id_of(dropping)
        );
    }
}

/// Dropping a shared interpreter from one language's definition leaves it
/// to the others.
#[test]
fn a_language_dropping_a_shared_interpreter_leaves_it_to_the_others() {
    for (dropping, keeping) in [("tcl", "wish"), ("wish", "tcl")] {
        let mut reg = LanguageRegistry::for_testing();
        reg.register_identity("tcl", &[], &[], &["tclsh"]).unwrap();
        reg.register_identity("wish", &[], &[], &["tclsh"]).unwrap();
        applied(reg.register_identity_by(dropping, &[], &[], &[], ConfigOrigin::User));

        assert_eq!(
            reg.by_interpreter("tclsh"),
            reg.id_of(keeping),
            "{dropping} dropped tclsh"
        );
    }
}

/// A language defined after another, from a lower origin, does not take
/// the interpreter they share.
#[test]
fn a_later_lower_definition_does_not_take_an_interpreter() {
    let (user, plugin, bundled) = (
        ConfigOrigin::User,
        ConfigOrigin::Plugin,
        ConfigOrigin::Bundled,
    );
    for (higher, lower) in [(user, plugin), (user, bundled), (plugin, bundled)] {
        let mut reg = LanguageRegistry::for_testing();
        for (name, by) in [("first", higher), ("later", lower)] {
            applied(reg.register_identity_by(name, &[], &[], &["swipl"], by));
        }

        assert_eq!(
            reg.by_interpreter("swipl"),
            reg.id_of("first"),
            "{higher:?} over {lower:?}"
        );
    }
}

/// A `define-language!` override in `init.scm` (e.g. adding an extension to
/// an already-grammared language) must not undo the grammar `grammars.scm`
/// attached at startup. Identity and grammar are independent facts.
///
/// If `register_identity_no_rebuild` cleared `grammars[id]`, both
/// `has_grammar` and `grammar_snapshot` would come back empty here.
#[test]
fn attached_grammar_survives_identity_re_registration() {
    require_grammars(&["rust"]);
    let hl_path = grammar_query_path("rust");

    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    reg.attach_grammar(
        "rust",
        &rust_source(QueryFiles::new(hl_path.clone())),
        ConfigOrigin::User,
        &mut scope_reg,
    )
    .expect("attach must succeed")
    .expect("no higher origin holds the grammar");
    assert!(reg.has_grammar("rust"), "sanity: grammar attached");

    // Re-register identity, as `define-language!` would from init.scm to add
    // an extra extension.
    applied(reg.register_identity_by("rust", &["rs", "mylang"], &[], &[], ConfigOrigin::User));

    assert!(
        reg.has_grammar("rust"),
        "identity re-registration must keep the attached grammar"
    );
    let id = reg.id_of("rust").expect("rust must still be interned");
    assert!(
        reg.loaded_grammar(id).is_some(),
        "loaded_grammar(id) must still resolve after re-registration"
    );
    assert!(
        matches!(
            reg.grammar_snapshot().get("rust"),
            Some(super::SnapshotGrammar::Loaded(_))
        ),
        "grammar_snapshot must still carry rust after re-registration"
    );

    // The identity replacement itself must still have taken effect.
    let detected = detect_at("/x/foo.mylang", None, &reg);
    assert_eq!(detected, reg.id_of("rust"));
}

/// With no `lsp_language_id` override, the wire `languageId` falls back to
/// the language's own name.
#[test]
fn lsp_language_id_of_falls_back_to_name_when_unset() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("rust", &["rs"], &[], &[]).unwrap();
    let id = reg.id_of("rust").unwrap();
    assert_eq!(reg.lsp_language_id_of(id), "rust");
}

/// A configured `languageId` is returned verbatim instead of the name: the
/// case the override exists for (`tsx` -> `typescriptreact`).
#[test]
fn lsp_language_id_of_returns_the_configured_override() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("tsx", &["tsx"], &[], &[]).unwrap();
    let id = reg.id_of("tsx").unwrap();
    assert_eq!(
        set_id(&mut reg, id, "typescriptreact", ConfigOrigin::User),
        WriteOutcome::Applied
    );
    assert_eq!(reg.lsp_language_id_of(id), "typescriptreact");
}

/// The `languageId` is per-language configuration, not identity:
/// `define-language!` replacing the detection data leaves it in place.
#[test]
fn identity_re_registration_keeps_the_configured_lsp_language_id() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("tsx", &["tsx"], &[], &[]).unwrap();
    let id = reg.id_of("tsx").unwrap();
    assert_eq!(
        set_id(&mut reg, id, "typescriptreact", ConfigOrigin::User),
        WriteOutcome::Applied
    );

    applied(reg.register_identity_by("tsx", &["tsx", "mytsx"], &[], &[], ConfigOrigin::User));

    assert_eq!(reg.lsp_language_id_of(id), "typescriptreact");
}

#[test]
fn detect_language_by_extension() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("rust", &["rs"], &[], &[]).unwrap();
    let id = detect_at("/x/foo.rs", None, &reg);
    assert_eq!(id, reg.id_of("rust"));
    // A different extension must not detect.
    let no_match = detect_at("/x/foo.py", None, &reg);
    assert!(no_match.is_none());
}

#[test]
fn detect_language_by_glob() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("makefile", &[], &["Makefile", "GNUmakefile"], &[])
        .unwrap();
    let id = detect_at("/project/Makefile", None, &reg);
    assert_eq!(id, reg.id_of("makefile"));
    let no_match = detect_at("/project/other", None, &reg);
    assert!(no_match.is_none());
}

#[test]
fn a_glob_with_a_directory_matches_the_end_of_the_path() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("yaml", &["yaml"], &[], &[]).unwrap();
    reg.register_identity("gha", &[], &[".github/workflows/*.yaml"], &[])
        .unwrap();
    assert_eq!(
        detect_at("/repo/.github/workflows/ci.yaml", None, &reg),
        reg.id_of("gha")
    );
    assert_eq!(detect_at("/repo/ci.yaml", None, &reg), reg.id_of("yaml"));
}

#[test]
fn a_glob_matches_whole_path_components_only() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("git-config", &[], &[".git/config"], &[])
        .unwrap();
    assert_eq!(
        detect_at("/repo/.git/config", None, &reg),
        reg.id_of("git-config")
    );
    assert_eq!(detect_at("/repo/x.git/config", None, &reg), None);
}

/// A file opened through a symlink is detected by the path it was opened
/// as, then by the path the link resolves to.
#[test]
fn a_symlinked_file_is_detected_by_either_path() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("git-config", &[], &[".config/git/config"], &[])
        .unwrap();
    reg.register_identity("toml", &["toml"], &[], &[]).unwrap();
    assert_eq!(
        detect_linked(
            "/h/.config/git/config",
            "/h/dotfiles/git/config",
            None,
            &reg
        ),
        reg.id_of("git-config")
    );
    assert_eq!(
        detect_linked("/h/current", "/h/release.toml", None, &reg),
        reg.id_of("toml")
    );
}

#[test]
fn a_dotted_extension_matches_before_the_last_one() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("map", &["map"], &[], &[]).unwrap();
    reg.register_identity("json", &["json", "js.map"], &[], &[])
        .unwrap();
    assert_eq!(detect_at("/x/app.js.map", None, &reg), reg.id_of("json"));
    assert_eq!(detect_at("/x/app.css.map", None, &reg), reg.id_of("map"));
}

#[test]
fn a_dotfiles_leading_dot_does_not_start_an_extension() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("bash", &["bashrc"], &[], &[])
        .unwrap();
    assert_eq!(detect_at("/home/u/.bashrc", None, &reg), None);
    assert_eq!(detect_at("/home/u/x.bashrc", None, &reg), reg.id_of("bash"));
}

#[test]
fn detect_language_glob_beats_extension() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("typescript", &["ts"], &[], &[])
        .unwrap();
    reg.register_identity("tsconfig", &[], &["tsconfig.json", "*.config.json"], &[])
        .unwrap();
    reg.register_identity("json", &["json"], &[], &[]).unwrap();
    let id = detect_at("/x/tsconfig.json", None, &reg);
    assert_eq!(id, reg.id_of("tsconfig"));
    // A plain .json that no glob covers still detects as json.
    let plain = detect_at("/x/other.json", None, &reg);
    assert_eq!(plain, reg.id_of("json"));
}

#[test]
fn detect_language_glob_tiebreak_last_registered_wins() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("generic-json", &[], &["*.json"], &[])
        .unwrap();
    reg.register_identity("strict-json", &[], &["*.json"], &[])
        .unwrap();
    assert_eq!(
        detect_at("/x/config.json", None, &reg),
        reg.id_of("strict-json"),
    );

    let mut reg2 = LanguageRegistry::for_testing();
    reg2.register_identity("strict-json", &[], &["*.json"], &[])
        .unwrap();
    reg2.register_identity("generic-json", &[], &["*.json"], &[])
        .unwrap();
    assert_eq!(
        detect_at("/x/config.json", None, &reg2),
        reg2.id_of("generic-json"),
    );
}

/// A glob from a higher origin wins over a later, lower definition's glob
/// matching the same file.
#[test]
fn detect_language_glob_from_a_higher_origin_wins() {
    let mut reg = LanguageRegistry::for_testing();
    for (name, glob, by) in [
        ("mine", "Dockerfile.dev", ConfigOrigin::User),
        ("docker", "Dockerfile*", ConfigOrigin::Plugin),
    ] {
        applied(reg.register_identity_by(name, &[], &[glob], &[], by));
    }

    assert_eq!(
        detect_at("/x/Dockerfile.dev", None, &reg),
        reg.id_of("mine")
    );
}

#[test]
fn detect_language_by_shebang() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("python", &["py"], &[], &["python"])
        .unwrap();
    let id = detect_at("/x/script", Some("#!/usr/bin/env python3"), &reg);
    assert_eq!(id, reg.id_of("python"));
    // Some other shebang must not match.
    let no_match = detect_at("/x/script", Some("#!/bin/bash"), &reg);
    assert!(no_match.is_none());
}

#[test]
fn detect_language_shebang_direct_path() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("bash", &["sh"], &[], &["bash"])
        .unwrap();
    // Extension wins over shebang.
    let id = detect_at("/x/run.sh", Some("#!/bin/bash"), &reg);
    assert_eq!(id, reg.id_of("bash"));
    // Without extension, shebang is used.
    let id2 = detect_at("/x/run", Some("#!/bin/bash"), &reg);
    assert_eq!(id2, reg.id_of("bash"));
}

/// `perl` and `prolog` both claim `pl`, each with its own shebang, and
/// `python` has its shebang.
fn perl_and_prolog() -> LanguageRegistry {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("perl", &["pl"], &[], &["perl"])
        .unwrap();
    reg.register_identity("prolog", &["pl"], &[], &["swipl"])
        .unwrap();
    reg.register_identity("python", &["py"], &[], &["python"])
        .unwrap();
    reg
}

/// The shebang decides between bundled languages and between the user's.
#[test]
fn the_shebang_decides_an_extension_several_languages_share() {
    let mut users = LanguageRegistry::for_testing();
    for (name, interpreter) in [("perl", "perl"), ("prolog", "swipl")] {
        applied(users.register_identity_by(name, &["pl"], &[], &[interpreter], ConfigOrigin::User));
    }
    for reg in [perl_and_prolog(), users] {
        let swipl = detect_at("/x/t.pl", Some("#!/usr/bin/env swipl"), &reg);
        let perl = detect_at("/x/t.pl", Some("#!/usr/bin/perl"), &reg);
        assert_eq!(swipl, reg.id_of("prolog"));
        assert_eq!(perl, reg.id_of("perl"));
    }
}

#[test]
fn a_shared_extension_without_a_deciding_shebang_is_one_of_its_languages() {
    let reg = perl_and_prolog();
    let claimants = [reg.id_of("perl"), reg.id_of("prolog")];
    for first_line in [Some("#!/usr/bin/env python3"), Some("print 1;"), None] {
        let id = detect_at("/x/sölve.pl", first_line, &reg);
        assert!(
            id.is_some() && claimants.contains(&id),
            "{first_line:?}: {id:?}"
        );
    }
}

#[test]
fn a_higher_origins_language_gets_a_shared_extension_whatever_the_shebang() {
    for by in [ConfigOrigin::User, ConfigOrigin::Plugin] {
        let mut reg = perl_and_prolog();
        assert_eq!(define(&mut reg, "mine", "pl", by), WriteOutcome::Applied);
        let id = detect_at("/x/t.pl", Some("#!/usr/bin/env swipl"), &reg);
        assert_eq!(id, reg.id_of("mine"), "{by:?}");
    }
}

/// The shebang decides a shared extension through any language its
/// interpreter names, not only the one an extensionless script opens as.
#[test]
fn the_shebang_decides_an_extension_through_any_language_naming_its_interpreter() {
    let mut reg = perl_and_prolog();
    applied(reg.register_identity_by("perl-tests", &["t"], &[], &["perl"], ConfigOrigin::User));

    let id = detect_at("/x/x.pl", Some("#!/usr/bin/perl"), &reg);
    assert_eq!(id, reg.id_of("perl"));
}

#[test]
fn a_longer_extension_wins_over_a_shorter_shared_one() {
    let mut reg = perl_and_prolog();
    reg.register_identity("perl-test", &["t.pl"], &[], &[])
        .unwrap();
    let id = detect_at("/x/a.t.pl", Some("#!/usr/bin/env swipl"), &reg);
    assert_eq!(id, reg.id_of("perl-test"));
}

#[test]
fn a_glob_wins_over_a_shared_extension() {
    let mut reg = perl_and_prolog();
    reg.register_identity("latexmk", &[], &["latexmkrc.pl"], &[])
        .unwrap();
    let id = detect_at("/x/latexmkrc.pl", Some("#!/usr/bin/env swipl"), &reg);
    assert_eq!(id, reg.id_of("latexmk"));
}

/// Only the first line is read for a shebang, and a long interpreter path
/// stays whole.
#[test]
fn the_shebang_is_read_from_the_whole_first_line() {
    let reg = interpreters();
    let shebang = "#!/nix/store/0123456789abcdfghijklmnpqrsvwxyz-python3-3.12.4/bin/python3";
    let paths = DetectPaths {
        as_opened: &AbsolutePath::rooted("/x/run"),
        resolved: &AbsolutePath::rooted("/x/run"),
    };
    let text = Rope::from_str(&format!("{shebang}\n#!/usr/bin/lua\n"));
    assert_eq!(
        detect_language(Some(paths), &text, &reg),
        reg.id_of("python")
    );
}

/// `python` and `lua` registered, as the bundled data names them.
fn interpreters() -> LanguageRegistry {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("python", &[], &[], &["python"])
        .unwrap();
    reg.register_identity("lua", &[], &[], &["lua"]).unwrap();
    reg
}

#[test]
fn a_version_after_the_interpreter_name_is_ignored() {
    let reg = interpreters();
    for line in [
        "#!/usr/bin/python3.12",
        "#!/usr/bin/env python3",
        "#! /usr/bin/python3",
    ] {
        assert_eq!(
            detect_at("/x/run", Some(line), &reg),
            reg.id_of("python"),
            "{line}"
        );
    }
    assert_eq!(
        detect_at("/x/run", Some("#!/usr/bin/lua5.4"), &reg),
        reg.id_of("lua")
    );
}

#[test]
fn env_options_and_assignments_before_the_command_are_skipped() {
    let reg = interpreters();
    for line in [
        "#!/usr/bin/env -S python3 -u",
        "#!/usr/bin/env PYTHONDONTWRITEBYTECODE=1 python3",
        "#!/usr/bin/env -u PYTHONPATH python3",
        "#!/usr/bin/env --chdir /tmp python3",
        "#!/usr/bin/env -i -- python3",
        "#!/usr/bin/env /usr/local/bin/python3",
        "#!/usr/bin/env -L root python3",
        "#!/usr/bin/env -U root/daemon python3",
    ] {
        assert_eq!(
            detect_at("/x/run", Some(line), &reg),
            reg.id_of("python"),
            "{line}"
        );
    }
}

#[test]
fn an_interpreter_named_with_its_version_beats_the_unversioned_name() {
    let mut reg = interpreters();
    reg.register_identity("python2", &[], &[], &["python2"])
        .unwrap();
    assert_eq!(
        detect_at("/x/run", Some("#!/usr/bin/python2"), &reg),
        reg.id_of("python2")
    );
    assert_eq!(
        detect_at("/x/run", Some("#!/usr/bin/python3"), &reg),
        reg.id_of("python")
    );
}

#[test]
fn a_minor_version_falls_back_to_a_major_versioned_name_first() {
    let mut reg = interpreters();
    reg.register_identity("python3", &[], &[], &["python3"])
        .unwrap();
    reg.register_identity("perl5", &[], &[], &["perl5"])
        .unwrap();
    for line in ["#!/usr/bin/python3.12", "#!/usr/bin/env python3.12"] {
        assert_eq!(
            detect_at("/x/run", Some(line), &reg),
            reg.id_of("python3"),
            "{line}"
        );
    }
    assert_eq!(
        detect_at("/x/run", Some("#!/usr/bin/perl5.36.0"), &reg),
        reg.id_of("perl5")
    );
    assert_eq!(
        detect_at("/x/run", Some("#!/usr/bin/lua5.4"), &reg),
        reg.id_of("lua")
    );
}

#[test]
fn a_backslash_separated_interpreter_path_detects_by_its_last_name() {
    let reg = interpreters();
    assert_eq!(
        detect_at("/x/run", Some(r"#!C:\Python312\python"), &reg),
        reg.id_of("python")
    );
}

#[test]
fn a_bare_version_is_no_interpreter_name() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("python", &[], &[], &["python"])
        .unwrap();
    assert_eq!(detect_at("/x/run", Some("#!/usr/bin/3.12"), &reg), None);
}

#[test]
fn detect_language_no_match() {
    let reg = LanguageRegistry::for_testing();
    assert!(detect_at("/x/foo.xyz", None, &reg).is_none());
    assert!(detect_language(None, &Rope::new(), &reg).is_none());
}

/// Extensions are matched case-sensitively, so `"c"` and `"C"` map to
/// distinct languages: `foo.c` detects as `c`, `foo.C` detects as `cpp`.
///
/// Folding extensions to lowercase would send both files to cpp, the
/// later-registered language.
#[test]
fn extension_matching_is_case_sensitive() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_identity("c", &["c"], &[], &[]).unwrap();
    reg.register_identity("cpp", &["C"], &[], &[]).unwrap();
    assert_eq!(detect_at("/x/foo.c", None, &reg), reg.id_of("c"),);
    assert_eq!(detect_at("/x/foo.C", None, &reg), reg.id_of("cpp"),);
    // Sanity: unrelated extension is still None.
    assert!(detect_at("/x/foo.rs", None, &reg).is_none());
}

#[test]
fn register_grammar_opens_nothing() {
    let mut reg = LanguageRegistry::for_testing();

    let id = reg
        .register_grammar(
            "missing",
            GrammarSource::missing("missing"),
            ConfigOrigin::User,
        )
        .expect("an empty slot takes a grammar");

    assert!(reg.has_grammar("missing"));
    assert!(reg.grammar_available(id));
    assert!(reg.loaded_grammar(id).is_none());
    assert_eq!(reg.defined_id("missing"), Some(id));
    assert_eq!(reg.take_bundled_pending(), vec![id]);
}

#[test]
fn load_grammar_compiles_once() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let id = reg
        .register_grammar(
            "rust",
            rust_source(QueryFiles::new(grammar_query_path("rust"))),
            ConfigOrigin::User,
        )
        .expect("an empty slot takes a grammar");

    let first = reg.load_grammar(id, &mut scope_reg).expect("rust loads");
    let second = reg
        .load_grammar(id, &mut scope_reg)
        .expect("a loaded grammar loads again");

    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert!(std::sync::Arc::ptr_eq(
        &first,
        reg.loaded_grammar(id).expect("rust is loaded")
    ));
}

#[test]
fn a_failed_load_is_queued_once_then_is_unavailable() {
    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let id = reg
        .register_grammar(
            "missing",
            GrammarSource::missing("missing"),
            ConfigOrigin::User,
        )
        .expect("an empty slot takes a grammar");

    assert!(reg.load_grammar(id, &mut scope_reg).is_none());
    assert!(reg.load_grammar(id, &mut scope_reg).is_none());

    let reports = reg.take_load_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].0, id);
    assert!(matches!(
        reports[0].1,
        LoadReport::Failed(super::RegisterError::GrammarLoad(_))
    ));
    assert!(reg.take_load_reports().is_empty(), "taken once");
    assert!(!reg.has_grammar("missing"));
    assert!(!reg.grammar_available(id));
}

#[test]
fn re_registering_a_failed_grammar_makes_it_available_again() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let id = reg
        .register_grammar("rust", GrammarSource::missing("rust"), ConfigOrigin::User)
        .expect("an empty slot takes a grammar");
    assert!(reg.load_grammar(id, &mut scope_reg).is_none());

    reg.register_grammar(
        "rust",
        rust_source(QueryFiles::new(grammar_query_path("rust"))),
        ConfigOrigin::User,
    );

    assert!(reg.has_grammar("rust"));
    let bundle = reg.load_grammar(id, &mut scope_reg).expect("rust loads");
    assert_eq!(bundle.language, id);
}

#[test]
fn a_failed_attach_keeps_the_prior_bundle() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    let mut scope_reg = ScopeRegistry::new();
    let prior = reg
        .attach_grammar(
            "rust",
            &rust_source(QueryFiles::new(grammar_query_path("rust"))),
            ConfigOrigin::User,
            &mut scope_reg,
        )
        .expect("rust attaches")
        .expect("no higher origin holds the grammar");

    let result = reg.attach_grammar(
        "rust",
        &GrammarSource::missing("rust"),
        ConfigOrigin::User,
        &mut scope_reg,
    );

    assert!(result.is_err());
    let id = reg.id_of("rust").expect("rust is interned");
    assert!(std::sync::Arc::ptr_eq(
        &prior,
        reg.loaded_grammar(id).expect("the prior bundle stays")
    ));
}

#[test]
fn config_gen_is_unique_across_registries() {
    require_grammars(&["rust"]);
    let attach = || {
        LanguageRegistry::for_testing()
            .attach_grammar(
                "rust",
                &rust_source(QueryFiles::new(grammar_query_path("rust"))),
                ConfigOrigin::User,
                &mut ScopeRegistry::new(),
            )
            .expect("rust attaches")
            .expect("no higher origin holds the grammar")
    };

    let first = attach();
    let second = attach();

    assert_ne!(first.config_gen, second.config_gen);
}

#[cfg(unix)]
mod unix;

// ── Origin ranking ───────────────────────────────────────────────────────

// ── Grammar ranking ──────────────────────────────────────────────────────

/// The rust fixture grammar with its highlights query.
fn rust_grammar() -> GrammarSource {
    rust_source(QueryFiles::new(grammar_query_path("rust")))
}

/// Whether `name`'s held grammar is the rust fixture: it loads, where a
/// [`GrammarSource::missing`] one fails.
fn holds_rust(reg: &mut LanguageRegistry, name: &str) -> bool {
    let id = reg.id_of(name).expect("the name is interned");
    reg.load_grammar(id, &mut ScopeRegistry::new()).is_some()
}

#[test]
fn a_plugins_grammar_does_not_replace_the_users() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar("rust", rust_grammar(), ConfigOrigin::User);

    let shadowed =
        reg.register_grammar("rust", GrammarSource::missing("rust"), ConfigOrigin::Plugin);

    assert_eq!(shadowed, None);
    assert!(holds_rust(&mut reg, "rust"));
}

#[test]
fn a_users_grammar_replaces_a_plugins_and_a_plugins_replaces_a_bundled_one() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar("rust", rust_grammar(), ConfigOrigin::Plugin);
    let replaced = reg.register_grammar("rust", GrammarSource::missing("rust"), ConfigOrigin::User);
    assert_eq!(replaced, reg.id_of("rust"));
    assert!(!holds_rust(&mut reg, "rust"));

    reg.register_grammar("go", rust_grammar(), ConfigOrigin::Bundled);
    reg.register_grammar("go", GrammarSource::missing("go"), ConfigOrigin::Plugin);
    assert!(!holds_rust(&mut reg, "go"));
}

#[test]
fn a_second_grammar_from_one_origin_replaces_the_first() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar("rust", rust_grammar(), ConfigOrigin::User);

    let replaced = reg.register_grammar("rust", GrammarSource::missing("rust"), ConfigOrigin::User);

    assert_eq!(replaced, reg.id_of("rust"));
    assert!(!holds_rust(&mut reg, "rust"));
}

#[test]
fn a_loaded_grammar_keeps_the_origin_that_registered_it() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar("rust", rust_grammar(), ConfigOrigin::User);
    assert!(holds_rust(&mut reg, "rust"));

    let shadowed =
        reg.register_grammar("rust", GrammarSource::missing("rust"), ConfigOrigin::Plugin);

    assert_eq!(shadowed, None);
    let id = reg.id_of("rust").expect("rust is interned");
    assert!(reg.loaded_grammar(id).is_some(), "the loaded bundle stays");
}

#[test]
fn a_shadowed_attach_compiles_nothing() {
    require_grammars(&["rust"]);
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar("rust", rust_grammar(), ConfigOrigin::User);

    let attached = reg
        .attach_grammar(
            "rust",
            &GrammarSource::missing("rust"),
            ConfigOrigin::Plugin,
            &mut ScopeRegistry::new(),
        )
        .expect("a shadowed attach opens no library, so it cannot fail");

    assert!(attached.is_none());
    assert!(holds_rust(&mut reg, "rust"));
}

// ── Identity ranking ─────────────────────────────────────────────────────

/// `name`'s detection data, as `define-language!` from `by` would set it,
/// with one extension.
fn define(
    reg: &mut LanguageRegistry,
    name: &str,
    extension: &str,
    by: ConfigOrigin,
) -> WriteOutcome {
    let identity = LanguageIdentity {
        extensions: vec![FileExtension::new(extension.to_owned()).unwrap()],
        ..LanguageIdentity::default()
    };
    reg.register_identity_no_rebuild(name, identity, by).1
}

#[test]
fn a_user_definition_replaces_the_bundled_one_and_a_plugins_does_not_replace_it() {
    let mut reg = LanguageRegistry::for_testing();
    assert_eq!(
        define(&mut reg, "tsx", "tsx", ConfigOrigin::Bundled),
        WriteOutcome::Applied
    );
    assert_eq!(
        define(&mut reg, "tsx", "utsx", ConfigOrigin::User),
        WriteOutcome::Applied
    );
    assert_eq!(
        define(&mut reg, "tsx", "ptsx", ConfigOrigin::Plugin),
        WriteOutcome::Shadowed
    );
    let tsx = reg.id_of("tsx");
    assert_eq!(reg.by_file_name("a.utsx", None), tsx);
    assert_eq!(reg.by_file_name("a.tsx", None), None);
    assert_eq!(reg.by_file_name("a.ptsx", None), None);
}

#[test]
fn a_second_definition_from_one_tier_is_ignored() {
    let mut reg = LanguageRegistry::for_testing();
    assert_eq!(
        define(&mut reg, "tsx", "first", ConfigOrigin::Plugin),
        WriteOutcome::Applied
    );
    assert_eq!(
        define(&mut reg, "tsx", "second", ConfigOrigin::Plugin),
        WriteOutcome::Ignored
    );
    assert_eq!(reg.by_file_name("a.first", None), reg.id_of("tsx"));
    assert_eq!(reg.by_file_name("a.second", None), None);
}

/// A grammar defines the language it names with no detection data, which
/// a later definition from any tier then gives it.
#[test]
fn a_grammar_defines_its_language_and_leaves_its_detection_to_a_definition() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar(
        "zlang",
        rust_source(QueryFiles::new("unused.scm".into())),
        ConfigOrigin::User,
    );
    let zlang = reg.defined_id("zlang");
    assert!(zlang.is_some(), "a grammar defines its language");
    assert!(reg.iter_names().any(|name| name == "zlang"));

    assert_eq!(
        define(&mut reg, "zlang", "zl", ConfigOrigin::Bundled),
        WriteOutcome::Applied
    );
    assert_eq!(reg.by_file_name("a.zl", None), zlang);
}

/// Removing a language its grammar alone defined leaves it undefined, with
/// no grammar.
#[test]
fn remove_takes_away_a_language_only_its_grammar_defined() {
    let mut reg = LanguageRegistry::for_testing();
    reg.register_grammar(
        "zlang",
        rust_source(QueryFiles::new("unused.scm".into())),
        ConfigOrigin::User,
    );

    reg.remove("zlang");

    assert_eq!(reg.defined_id("zlang"), None);
    assert!(!reg.has_grammar("zlang"));
}

/// A grammar loads only with an ABI in `GRAMMAR_ABI`, both ends included.
#[test]
fn require_abi_accepts_the_supported_range_and_refuses_either_side() {
    let (min, max) = (*super::GRAMMAR_ABI.start(), *super::GRAMMAR_ABI.end());
    assert!(super::require_abi("zlang", min).is_ok());
    assert!(super::require_abi("zlang", max).is_ok());
    for abi in [min - 1, max + 1] {
        assert!(
            matches!(
                super::require_abi("zlang", abi),
                Err(super::RegisterError::AbiIncompatible { ref name, abi: got })
                    if name == "zlang" && got == abi
            ),
            "ABI {abi} must be refused"
        );
    }
}
