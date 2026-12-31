//! A Markdown buffer drawn by `core:markdown`, for
//! `benches/markdown_preview.rs`.

use std::path::Path;

use super::markdown_sample;
use super::plugin_render::{BenchPlugin, PluginRenderBench, PluginStore};

/// The text [`markdown_preview_bench`] opens, its first screen being what
/// each render draws.
#[derive(Clone, Copy, Debug)]
pub enum PreviewSample {
    /// The 5,000-line [`markdown_sample`].
    Prose,
    /// A table of 400 rows under a heading, many screens tall: a render that
    /// shows one of its rows fetches and draws all of them.
    TallTable,
}

/// Rows of the [`PreviewSample::TallTable`] table.
const TALL_TABLE_ROWS: usize = 400;

/// Pipes on each row of the tall table, each one conceal.
const PIPES_PER_ROW: usize = 4;

impl PreviewSample {
    fn text(self) -> String {
        match self {
            Self::Prose => markdown_sample(5_000),
            Self::TallTable => {
                let mut text =
                    String::from("## Table\n\n| name | value | note |\n|------|-------|------|\n");
                for n in 0..TALL_TABLE_ROWS {
                    text.push_str(&format!("| row {n} | {n} | *text* |\n"));
                }
                text.push_str("\nAfter the table.\n");
                text
            }
        }
    }
}

pub(super) const MARKDOWN_PREVIEW: BenchPlugin = BenchPlugin {
    init: "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:markdown\")\n",
    store: PluginStore::Conceals("markdown-preview"),
    skips_painted: false,
};

/// A [`PluginRenderBench`] on `sample`, with `core:markdown` loaded
/// and the `markdown` and `markdown.inline` grammars read from
/// `<root>/data/grammars/`, where the caller installs them as PLUM does.
///
/// # Panics
/// Panics as [`PluginRenderBench::drawn`] does, or if the render drew less
/// than the whole tall table.
pub fn markdown_preview_bench(
    root: &Path,
    sample: PreviewSample,
    width: u16,
    height: u16,
) -> PluginRenderBench {
    let file_name = format!("{sample:?}.md");
    let bench = PluginRenderBench::drawn(
        root,
        &MARKDOWN_PREVIEW,
        &file_name,
        &sample.text(),
        (width, height),
        true,
    );
    if let PreviewSample::TallTable = sample {
        let conceals = MARKDOWN_PREVIEW.store.count(&bench.editor);
        assert!(
            conceals >= PIPES_PER_ROW * TALL_TABLE_ROWS,
            "the render drew {conceals} conceals, not the whole table"
        );
    }
    bench
}
