//! The marker-annotated buffer/selection test DSL is `hume_editing::marked`,
//! wrapped for tests by `test_fixtures::testing` (`parse_state` /
//! `serialize_state` / `assert_state!` / `IntoTestResult`) so `hume-ops` can
//! use it too without depending on `hume-editor`.
//!
//! [`MockHost`] depends on `hume_engine` + `hume_scripting` and stays here,
//! with [`script_host`], the scripting host a test with no editor runs it on.
//! The headless editors the benches drive: [`SelectionHistoryBench`] for
//! `benches/selection_history.rs`, [`ConcealBench`] for `benches/conceal.rs`,
//! [`PluginRenderBench`] for `benches/markdown_preview.rs` and
//! `benches/colorizer.rs`, [`OnPasteBench`] for `benches/on_paste.rs`,
//! [`MarkdownBench`] for `benches/markdown_lists.rs` and
//! `benches/markdown_tables.rs`, [`BufferWordsBench`] for
//! `benches/buffer_words.rs`, [`UndotreeBench`] for `benches/undotree.rs`,
//! [`DiagnosticsBench`] for `benches/lsp_diagnostics.rs`,
//! [`ShellWordBench`] for `benches/shells.rs`, [`LongLineBench`] for
//! `benches/long_line.rs`, [`CommandPaletteBench`] for
//! `benches/command_palette.rs`, [`LanguageScriptsBench`] for
//! `benches/language_scripts.rs`, and [`WordLabelBench`] for
//! `benches/word_labels.rs`.

mod mock_host;
pub use crate::editor::bench::{
    BufferWordsBench, ColorizerSample, CommandPaletteBench, ConcealBench, DiagnosticsBench,
    DiagnosticsMix, Keys, LONG_LINE_MARKS, LanguageScriptsBench, ListSample, LongLineBench,
    LongLineSample, MarkdownBench, OnPasteBench, OpenedFiles, PasteHandlers, PluginRenderBench,
    PreviewSample, SHELL_DIALECTS, ScriptsPresent, SelectionHistoryBench, ShellWordBench,
    StoreSize, UndotreeBench, WordLabelBench, WordLabelSample, colorizer_bench,
    markdown_preview_bench,
};
pub use crate::editor::script_host;
pub use mock_host::MockHost;

// Not needed by the `test-util` external test crates `mock_host`'s own doc
// describes, narrower than this module's own `cfg(any(test, feature =
// "test-util"))` gate.
#[cfg(test)]
mod snapshot_theme;
#[cfg(test)]
pub(crate) use snapshot_theme::build_snapshot_theme;

#[cfg(test)]
mod tests;
