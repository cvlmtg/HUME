//! The docs of every command HUME ships, as the `:` line and the key-hint
//! box show them.

use super::*;

/// Every core plugin, loaded, and each lazy one activated, so each of its
/// commands carries the doc its definition gives.
fn editor_with_every_core_command() -> (Editor, Vec<tempfile::TempDir>) {
    let runtime_dir = repo_runtime_dir();
    let init = core_plugins_init();
    let (mut ed, dirs) = setup_editor_with_init_scripting(&init, Some(&runtime_dir));
    for (name, plugin, _) in ed.state.config.registry.lazy_stubs() {
        ed.activate_lazy_plugin(&plugin, &name);
    }
    let errors = error_log(&ed);
    assert!(
        errors.is_empty(),
        "loading the core plugins logged {errors:?}"
    );
    (ed, dirs)
}

/// The `:` menu shows a doc on one row beside its command, and the help box
/// shows the usage on its own line, so a doc is one line that neither
/// repeats the command's name nor spells out its usage.
#[test]
fn every_shipped_typed_command_has_a_one_line_doc_without_its_usage() {
    let (ed, _dirs) = editor_with_every_core_command();
    let registry = &ed.state.config.registry;
    assert!(
        registry.get_typed("lsp-status").is_some(),
        "the core plugins' typed commands must be registered"
    );
    let bad: Vec<String> = registry
        .typed_commands()
        .filter(|tc| {
            let doc = tc.doc.as_ref();
            doc.is_empty()
                || doc.contains('\n')
                || doc.starts_with(':')
                || doc.contains(&format!(":{}", tc.name))
        })
        .map(|tc| format!("{}: {:?}", tc.name, tc.doc))
        .collect();
    assert!(bad.is_empty(), "docs not in shape: {bad:#?}");
}

/// The key-hint box shows a key's doc beside it, cut at the doc budget, so a
/// shipped command's doc is one line that fits whole.
#[test]
fn every_shipped_command_has_a_one_line_doc_that_fits_the_key_hints() {
    use hume_ui::key_hints::KEY_HINT_DOC_CELLS;
    let (ed, _dirs) = editor_with_every_core_command();
    let registry = &ed.state.config.registry;
    assert!(
        registry.get_mappable("undotree/toggle").is_some(),
        "the core plugins' commands must be registered"
    );
    let mut bad: Vec<String> = registry
        .names()
        .filter_map(|name| registry.get_mappable(name))
        .filter_map(|cmd| {
            let doc = cmd.shown_doc();
            let width = hume_rope::width::chrome_width(&doc);
            (doc.is_empty() || doc.contains('\n') || width > KEY_HINT_DOC_CELLS)
                .then(|| format!("{width:>3} {}: {doc}", cmd.name()))
        })
        .collect();
    bad.sort();
    assert!(
        bad.is_empty(),
        "{} docs not in shape:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
