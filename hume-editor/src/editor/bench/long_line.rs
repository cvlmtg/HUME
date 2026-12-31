//! Whole frames on very long lines, for `benches/long_line.rs`.

use std::path::Path;

use hume_decorations::ConcealEntry;
use hume_engine::pipeline::RenderContext;
use hume_platform::dirs::Dirs;

use super::{
    Keys, SOURCE, assert_setup_clean, headless_editor, hidden, plugin_editor, wait_for_parse,
    write_bench_file,
};
use crate::cli::ConfigSource;
use crate::editor::Editor;

/// The text a [`LongLineBench`] opens.
#[derive(Clone, Copy, Debug)]
pub enum LongLineSample {
    /// `lines` lines of minified JSON, each about `chars` chars: one object
    /// whose members are small arrays, [`LONG_LINE_MARKS`] of them keyed `Q`.
    Json { lines: usize, chars: usize },
    /// One line of `chars` double-width chars.
    Cjk { chars: usize },
    /// A line of `lead` plain chars, then a line of about `chars` chars of
    /// Markdown prose whose delimiters and link targets are concealed, as
    /// `core:markdown` conceals them. The concealed line is the second, so a
    /// cursor on the first leaves it unrevealed.
    Markdown { lead: usize, chars: usize },
}

/// How many members of a [`LongLineSample::Json`] line are keyed `Q`, for a
/// bench that puts a selection on each.
pub const LONG_LINE_MARKS: usize = 200;

impl LongLineSample {
    /// The sample's text, and the conceals set on it.
    fn text(self) -> (String, Vec<ConcealEntry>) {
        match self {
            Self::Json { lines, chars } => {
                const MEMBER: &str = r#""k":[1,2,{"a":"b"}],"#;
                const MARKED: &str = r#""Q":[1,2,{"a":"b"}],"#;
                let members = chars / MEMBER.len();
                let every = (members / LONG_LINE_MARKS).max(1);
                let mut line = String::with_capacity(chars + 16);
                line.push('{');
                for member in 0..members {
                    let marked = member % every == 0 && member / every < LONG_LINE_MARKS;
                    line.push_str(if marked { MARKED } else { MEMBER });
                }
                line.push_str("\"z\":0}\n");
                (line.repeat(lines), Vec::new())
            }
            Self::Cjk { chars } => {
                let mut line = "漢".repeat(chars);
                line.push('\n');
                (line, Vec::new())
            }
            Self::Markdown { lead, chars } => {
                const UNIT: &str = "**bold** and `code` see [link](https://example.com/page) then ";
                // What `UNIT` hides, in order.
                const HIDDEN: [&str; 6] =
                    ["**", "**", "`", "`", "[", "](https://example.com/page)"];
                let mut runs = Vec::new();
                let mut from = 0;
                for run in HIDDEN {
                    let start = from + UNIT[from..].find(run).expect("`UNIT` holds each run");
                    from = start + run.len();
                    runs.push((start, from));
                }
                let mut text = "x".repeat(lead);
                text.push('\n');
                let mut conceals = Vec::new();
                for _ in 0..chars / UNIT.len() {
                    let at = text.len();
                    conceals.extend(
                        runs.iter()
                            .map(|&(start, end)| hidden(at + start, at + end, None, None)),
                    );
                    text.push_str(UNIT);
                }
                text.push('\n');
                (text, conceals)
            }
        }
    }
}

/// A headless editor at 200x60 on a [`LongLineSample`], drawing whole
/// frames: the scroll pass and the render.
pub struct LongLineBench {
    editor: Editor,
    grid: hume_grid::Grid,
    /// Whether the next [`Self::j_or_k_then_frame`] presses `j` or `k`.
    down: bool,
}

impl LongLineBench {
    const WIDTH: u16 = 200;
    const HEIGHT: u16 = 60;

    /// Writes `sample` under `root` and opens it with wrapping on (`indent`)
    /// or off, then presses `keys` and draws one frame. With `syntax` the
    /// file is `.json`, read with the `json` grammar the caller installed
    /// under `<root>/data/grammars/`, and the first parse has landed.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the parse does not land or the
    /// setup logs an error.
    pub fn new(root: &Path, sample: LongLineSample, wrap: bool, syntax: bool, keys: &str) -> Self {
        let (text, conceals) = sample.text();
        let mut editor = if syntax {
            plugin_editor(root, "", "long.json", &text)
        } else {
            let file = root.join("long.txt");
            write_bench_file(&file, &text);
            headless_editor(&file, Dirs::none(), ConfigSource::Skip)
        };
        editor.resize_terminal(Self::WIDTH, Self::HEIGHT);
        if !conceals.is_empty() {
            let bid = editor.focused_buffer_id();
            editor
                .state
                .config
                .decorations
                .set_conceals(SOURCE.into(), bid, conceals);
        }
        editor.settle();
        if syntax {
            wait_for_parse(&mut editor);
        }
        let wrap_mode = if wrap { "indent" } else { "none" };
        Keys::parse(&format!(":set global wrap-mode={wrap_mode}<ret>{keys}")).press(&mut editor);
        let mut bench = Self {
            editor,
            grid: hume_grid::Grid::new(Self::WIDTH, Self::HEIGHT),
            down: true,
        };
        bench.editor.settle();
        bench.frame();
        assert_setup_clean(&bench.editor);
        bench
    }

    /// How many selections the focused pane has.
    pub fn selection_count(&self) -> usize {
        self.editor.current_view().len()
    }

    /// One frame: the scroll pass, then the render into a grid.
    pub fn frame(&mut self) {
        let mut ctx = RenderContext::new();
        let frame = self.editor.prepare_frame(&mut ctx);
        self.editor.render_into(&mut self.grid, &mut ctx, frame);
    }

    /// The text the focused pane's primary selection covers.
    pub fn primary_text(&self) -> String {
        self.editor.current_view().primary().slice().to_string()
    }

    /// Presses `keys`, settling after each.
    pub fn press(&mut self, keys: &Keys) {
        keys.press(&mut self.editor);
    }

    /// One `j` or `k` (alternating), settled, then the frame.
    pub fn j_or_k_then_frame(&mut self) {
        let key = if self.down { "j" } else { "k" };
        self.down = !self.down;
        Keys::parse(key).press(&mut self.editor);
        self.editor.settle_views();
        self.frame();
    }
}
