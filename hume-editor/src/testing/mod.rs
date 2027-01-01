//! The marker-annotated buffer/selection test DSL is `hume_editing::marked`,
//! wrapped for tests by `test_fixtures::testing` (`parse_state` /
//! `serialize_state` / `assert_state!` / `IntoTestResult`) so `hume-ops` can
//! use it too without depending on `hume-editor`.
//!
//! [`MockHost`] depends on `hume_engine` + `hume_scripting` and stays here,
//! with [`script_host`], the scripting host a test with no editor runs it on.
//! The headless editors the benches drive are those of
//! `crate::editor::bench`, re-exported for the bench targets.

mod mock_host;
pub use crate::editor::bench::Keys;
pub use crate::editor::bench::buffer_words::BufferWordsBench;
pub use crate::editor::bench::colorizer::{ColorizerSample, colorizer_bench};
pub use crate::editor::bench::command_palette::CommandPaletteBench;
pub use crate::editor::bench::conceal::{ConcealBench, StoreSize};
pub use crate::editor::bench::diagnostics::{DiagnosticsBench, DiagnosticsMix};
pub use crate::editor::bench::language_scripts::{
    LanguageScriptsBench, OpenedFiles, ScriptsPresent,
};
pub use crate::editor::bench::long_line::{LONG_LINE_MARKS, LongLineBench, LongLineSample};
pub use crate::editor::bench::markdown::{ListSample, MarkdownBench};
pub use crate::editor::bench::markdown_preview::{PreviewSample, markdown_preview_bench};
pub use crate::editor::bench::on_paste::{OnPasteBench, PasteHandlers};
pub use crate::editor::bench::path_completion::PathCompletionBench;
pub use crate::editor::bench::plugin_render::PluginRenderBench;
pub use crate::editor::bench::selection_history::SelectionHistoryBench;
pub use crate::editor::bench::shells::{SHELL_DIALECTS, ShellWordBench};
pub use crate::editor::bench::undotree::UndotreeBench;
pub use crate::editor::bench::word_labels::{WordLabelBench, WordLabelSample};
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
