//! Frames with a label on every word in view, for
//! `benches/word_labels.rs`.

use std::path::Path;

use hume_engine::pipeline::RenderContext;
use hume_platform::dirs::Dirs;
use hume_rope::line::ContentLine;
use hume_rope::offset::ExclusiveRange;

use super::{Keys, assert_setup_clean, headless_editor, write_bench_file};
use crate::cli::ConfigSource;
use crate::editor::Editor;

/// The text a [`WordLabelBench`] opens.
#[derive(Clone, Copy)]
pub enum WordLabelSample {
    /// One-cluster words that all start with `w`, a space between them: the
    /// most words a view holds.
    OneClusterWords,
    /// Twelve words of prose to a line.
    Prose,
}

impl WordLabelSample {
    fn text(self) -> String {
        let line = match self {
            Self::OneClusterWords => "w ".repeat(100),
            Self::Prose => {
                "the labels of a pick are drawn over the words in view each frame".into()
            }
        };
        format!("{line}\n").repeat(100)
    }
}

/// A headless editor at 200x60 on a [`WordLabelSample`], wrapping off and
/// `word-jump-labels` set to `first-letter`, which labels every word in
/// view.
pub struct WordLabelBench {
    editor: Editor,
    grid: hume_grid::Grid,
}

impl WordLabelBench {
    const WIDTH: u16 = 200;
    const HEIGHT: u16 = 60;

    /// Writes `sample` under `root` and opens it, then presses `keys` and
    /// draws one frame.
    ///
    /// # Panics
    /// Panics if the editor cannot start or the setup logs an error.
    pub fn new(root: &Path, sample: WordLabelSample, keys: &str) -> Self {
        let file = root.join("words.txt");
        write_bench_file(&file, &sample.text());
        let mut editor = headless_editor(&file, Dirs::none(), ConfigSource::Skip);
        editor.resize_terminal(Self::WIDTH, Self::HEIGHT);
        editor.settle();
        Keys::parse(&format!(
            ":set global wrap-mode=none<ret>:set global word-jump-labels=first-letter<ret>{keys}"
        ))
        .press(&mut editor);
        let mut bench = Self {
            editor,
            grid: hume_grid::Grid::new(Self::WIDTH, Self::HEIGHT),
        };
        bench.editor.settle();
        bench.frame();
        assert_setup_clean(&bench.editor);
        bench
    }

    fn focused_pane(&self) -> hume_core::PaneRef {
        let pid = self.editor.view.focused_pane();
        hume_core::PaneRef::new(self.editor.focused_buffer_id(), pid)
    }

    /// How many cells of the focused pane a frame draws a label over.
    pub fn label_cells(&self) -> usize {
        let text = self.editor.doc().text();
        self.editor
            .state
            .input
            .find::<crate::editor::input_stack::KeyReadLayer>()
            .and_then(|reads| reads.labels_shown_in(self.focused_pane(), text))
            .map_or(0, |pick| pick.cells().count())
    }

    /// One frame: the scroll pass, then the render into a grid.
    pub fn frame(&mut self) {
        let mut ctx = RenderContext::new();
        let frame = self.editor.prepare_frame(&mut ctx);
        self.editor.render_into(&mut self.grid, &mut ctx, frame);
    }

    /// The part of a frame that hands the focused pane's labels to its
    /// render, which reads the pane's ids alone.
    pub fn hand_labels_to_render(&mut self) {
        let pane = self.focused_pane();
        let painted = hume_engine::scope_headers::PaintedText::default();
        let start = ContentLine::default();
        self.editor
            .update_label_providers(&[crate::editor::decoration_providers::PaintedPane {
                pid: pane.pane(),
                bid: pane.buffer(),
                lines: ExclusiveRange::new(start, start),
                painted: &painted,
                insert_line: None,
            }]);
    }
}
