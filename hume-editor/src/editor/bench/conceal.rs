//! A concealed Markdown buffer, for `benches/conceal.rs`.

use std::path::Path;

use hume_core::Side;
use hume_decorations::{ConcealEntry, EolTextEntry, InlayHintEntry};
use hume_engine::pipeline::RenderContext;
use hume_platform::dirs::Dirs;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use super::{
    Keys, SOURCE, assert_setup_clean, headless_editor, hidden, markdown_sample, write_bench_file,
};
use crate::cli::ConfigSource;
use crate::editor::Editor;
use crate::editor::geometry::LayoutKey;

/// How many conceals a bench's store holds.
#[derive(Clone, Copy, Debug)]
pub enum StoreSize {
    /// The conceals of the first [`VIEWPORT_LINES`] lines, widened to every
    /// table a held line belongs to: a stand-in for what a pane-viewport-range
    /// render sets, sized to the plugin's own store on the sample.
    Viewport,
    /// The conceals of every line, about 10k on the 5,000-line sample.
    AllLines,
}

/// Lines the viewport stand-in holds. The plugin's render of an 80x25 pane at
/// the top of the sample sets 86 conceals; with the table's four pipes per
/// line and two conceals on every other line, 38 lines give the same count.
const VIEWPORT_LINES: usize = 38;

impl StoreSize {
    /// Whether the store holds the conceals of buffer line `line`.
    fn holds(self, line: usize) -> bool {
        match self {
            Self::Viewport => line < VIEWPORT_LINES,
            Self::AllLines => true,
        }
    }
}

/// The conceals a Markdown plugin sets on [`markdown_sample`]: two per
/// heading (its marker and the space after it), two per emphasis or code run
/// and one per table pipe, a table's sharing its whole line span as the
/// reveal unit. `size` keeps the entries of the lines it holds and of every
/// table with a line it holds.
fn sample_conceals(text: &str, size: StoreSize) -> Vec<ConcealEntry> {
    let mut entries = Vec::new();
    // The first line, first char and pipe offsets of the table being scanned.
    let mut table: Option<(usize, usize, Vec<usize>)> = None;
    let mut in_fence = false;
    let mut line_start = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let body = line.trim_end_matches('\n');
        if body.starts_with('|') {
            let (_, _, pipes) = table.get_or_insert((n, line_start, Vec::new()));
            pipes.extend(body.match_indices('|').map(|(i, _)| line_start + i));
        } else if let Some((first_line, first, pipes)) = table.take()
            && (first_line..n).any(|line| size.holds(line))
        {
            let reveal = ExclusiveRange::new(CharOffset::new(first), CharOffset::new(line_start));
            entries.extend(
                pipes
                    .into_iter()
                    .map(|at| hidden(at, at + 1, Some("\u{2502}"), Some(reveal))),
            );
        }
        if body.starts_with("```") {
            in_fence = !in_fence;
        } else if size.holds(n) && !in_fence && body.starts_with("## ") {
            entries.push(hidden(line_start, line_start + 2, Some("\u{258c}"), None));
            entries.push(hidden(line_start + 2, line_start + 3, None, None));
        } else if size.holds(n) && !in_fence && !body.starts_with('|') {
            let run = ["**", "*", "`"]
                .into_iter()
                .find_map(|delim| body.find(delim).map(|open| (delim, open)));
            if let Some((delim, open)) = run {
                let close = open
                    + delim.len()
                    + body[open + delim.len()..]
                        .find(delim)
                        .expect("a run closes");
                for at in [open, close] {
                    entries.push(hidden(
                        line_start + at,
                        line_start + at + delim.len(),
                        None,
                        None,
                    ));
                }
            }
        }
        line_start += line.len();
    }
    entries
}

/// A headless editor on a [`markdown_sample`] with soft wrap and, when
/// given a [`StoreSize`], the conceals a Markdown plugin sets on it.
pub struct ConcealBench {
    editor: Editor,
    /// Whether the next [`Self::reveal_all_j_then_settle`] presses `j` or `k`.
    down: bool,
}

impl ConcealBench {
    /// Writes a `lines`-line sample to `file`, opens it at 80x25 with soft
    /// wrap and draws one frame, with `conceals` set first when given.
    ///
    /// # Panics
    /// Panics if the editor cannot start or the setup logs an error.
    pub fn new(file: &Path, lines: usize, conceals: Option<StoreSize>) -> Self {
        let text = markdown_sample(lines);
        write_bench_file(file, &text);
        let editor = headless_editor(file, Dirs::none(), ConfigSource::Skip);
        let mut bench = Self { editor, down: true };
        bench.editor.resize_terminal(80, 25);
        bench.editor.settle();
        Keys::parse(":set global wrap-mode=soft<ret>").press(&mut bench.editor);
        if let Some(size) = conceals {
            let bid = bench.editor.focused_buffer_id();
            bench.editor.state.config.decorations.set_conceals(
                SOURCE.into(),
                bid,
                sample_conceals(&text, size),
            );
        }
        bench.draw();
        assert_setup_clean(&bench.editor);
        bench
    }

    fn draw(&mut self) {
        self.editor.settle();
        self.editor.prepare_frame(&mut RenderContext::new());
    }

    /// Selects every match of `pattern` in the buffer, returning how many
    /// selections the pane then holds.
    pub fn select_matches(&mut self, pattern: &str) -> usize {
        Keys::parse(&format!("%s{pattern}<ret>")).press(&mut self.editor);
        self.editor.current_view().len()
    }

    /// Sets an inlay hint at the start of every line and EOL text at its
    /// end, and draws a frame with them.
    ///
    /// # Panics
    /// Panics if the frame leaves the pane's mirrors as they were.
    pub fn add_inline_text_on_every_line(&mut self) {
        let bid = self.editor.focused_buffer_id();
        let scope = self.editor.view.registry.intern("diagnostic.error");
        let text = self.editor.state.buffers.get(bid).text();
        let lines = || (0..text.content_line_count().get()).map(ContentLine::new);
        let hints = lines()
            .map(|line| InlayHintEntry {
                pos: text.line_to_char(line.into()),
                text: ": usize".into(),
                side: Side::Before,
            })
            .collect();
        let eol_text = lines()
            .map(|line| EolTextEntry {
                line,
                text: "mismatched types".into(),
                scope,
                hide_on_insert_line: true,
            })
            .collect();
        let decorations = &mut self.editor.state.config.decorations;
        decorations.set_inlay_hints(SOURCE.into(), bid, hints);
        decorations.set_eol_text(SOURCE.into(), bid, eol_text);
        let pid = self.editor.view.focused_pane();
        self.draw();
        assert!(
            !self.editor.state.panes.entries[pid]
                .render
                .eol_text()
                .is_empty(),
            "the pane mirrors the new text"
        );
    }

    /// Rebuilds the pane's mirrors of its buffer's decorations, as the next
    /// frame does after an edit bumps the decoration generation.
    pub fn mirror_rebuild(&mut self) {
        let pid = self.editor.view.focused_pane();
        self.editor.state.panes.entries[pid].mirrored = None;
        self.editor
            .state
            .sync_layout_mirrors(&mut self.editor.view, pid);
    }

    /// The focused pane's layout key, which reads every selection.
    pub fn layout_key(&mut self) {
        std::hint::black_box(self.focused_key());
    }

    fn focused_key(&self) -> LayoutKey {
        let Editor { state, view, .. } = &self.editor;
        let pid = view.focused_pane();
        let gutter = state.gutter_inputs(view, pid);
        state.drawn_layout_key(view, pid, state.pane_size(view, pid), gutter)
    }

    /// One `j` or `k` (alternating), settled: the cursor moves over the raw
    /// layout and the view follows by the layout the move leaves.
    pub fn reveal_all_j_then_settle(&mut self) {
        let key = if self.down { "j" } else { "k" };
        self.down = !self.down;
        Keys::parse(key).press(&mut self.editor);
        self.editor.settle_views();
    }

    /// Lays out every line of the buffer once with the pane's soft wrap.
    pub fn format_every_line(&mut self) {
        self.editor.view.begin_frame();
        let pid = self.editor.view.focused_pane();
        let inputs = self.focused_key().inputs();
        let bid = self.editor.focused_buffer_id();
        let text = self.editor.state.buffers.get(bid).text();
        let mut map = self.editor.view.panes[pid].display_lines(text.rope(), inputs);
        for line in 0..text.content_line_count().get() {
            std::hint::black_box(map.block(ContentLine::new(line)));
        }
    }
}
