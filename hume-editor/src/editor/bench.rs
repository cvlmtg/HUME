//! Headless editors for the criterion benches: a pane with a full selection
//! history (`benches/selection_history.rs`), a concealed Markdown buffer
//! (`benches/conceal.rs`), and a file drawn by a real plugin: a Markdown
//! buffer by `core:markdown` (`benches/markdown_preview.rs`) and color
//! literals by `core:colorizer` (`benches/colorizer.rs`); a paste over
//! many selections with `on-paste` handlers (`benches/on_paste.rs`);
//! `core:markdown`'s list renumbering (`benches/markdown_lists.rs`) and table
//! selection (`benches/markdown_tables.rs`); `core:buffer-words`'s walk
//! (`benches/buffer_words.rs`); `core:undotree`'s drawer
//! (`benches/undotree.rs`); `core:lsp`'s diagnostics reads
//! (`benches/lsp_diagnostics.rs`); the `|` line's shell-word parse
//! (`benches/shells.rs`); whole frames on very long lines
//! (`benches/long_line.rs`); opening `core:pickers`' command palette
//! (`benches/command_palette.rs`); the scripts of the languages of many
//! files opened at once (`benches/language_scripts.rs`); and frames with a
//! label on every word in view (`benches/word_labels.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hume_core::{DiagSeverity, OptionValue, Side};
use hume_decorations::{ConcealEntry, ConcealEntrySpan, EolTextEntry, InlayHintEntry};
use hume_engine::pipeline::RenderContext;
use hume_engine::providers::ConcealText;
use hume_lsp::backend::ServerId;
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use hume_rope::position_encoding::PositionEncoding;
use termina::event::{Event, Modifiers, MouseEvent, MouseEventKind};

use super::event::EditorEvent;
use super::lsp::diagnostics::StoredDiag;
use super::{Driver, Editor};
use crate::cli::{ConfigSource, FileArg};

/// Undo kept bounded, so the timed loops do not grow it.
const UNDO_LEVELS: &str = ":set global undo-levels=100<ret>";

/// A line selection and its collapse, ten times: 20 entries.
const FILL_HISTORY: &str = "x;x;x;x;x;x;x;x;x;x;";

/// Keys parsed once, outside the timed loop.
pub struct Keys(Vec<hume_scripting::CanonicalKey>);

impl Keys {
    /// `keys` in golf-stream notation (`<esc>`, `<c-p>`).
    ///
    /// # Panics
    /// Panics if `keys` does not parse.
    pub fn parse(keys: &str) -> Self {
        Self(hume_scripting::parse_key_stream(keys).expect("bench keys parse"))
    }

    /// Feeds each key to `editor`, settling after each as `run_keys` does.
    fn press(&self, editor: &mut Editor) {
        for &key in &self.0 {
            editor.step(key);
            editor.settle();
        }
    }
}

/// An editor on one file, its pane with a cursor on each of the first lines
/// and a full selection history.
pub struct SelectionHistoryBench {
    editor: Editor,
}

/// An editor opened on `file` with no terminal, reading `config` from `dirs`.
fn headless_editor(file: &Path, dirs: Dirs, config: ConfigSource) -> Editor {
    headless_editor_on(&[file], dirs, config)
}

/// [`headless_editor`] opened on `files`, the first focused.
fn headless_editor_on(files: &[&Path], dirs: Dirs, config: ConfigSource) -> Editor {
    let cwd = AbsolutePath::current_dir().expect("the bench runs in a directory");
    let files: Vec<FileArg> = files
        .iter()
        .map(|file| FileArg {
            path: AbsolutePath::from_path(file, &cwd).expect("the bench file has a path"),
            pos: None,
        })
        .collect();
    Editor::start(&files, Driver::Headless, dirs, config, cwd).expect("the editor starts headless")
}

/// Writes `init` to `<root>/config/init.scm` and `text` to
/// `<root>/<file_name>`, then starts the editor on the file with no
/// terminal, `<root>/data/` as its data dir and the repo's `runtime/`.
fn plugin_editor(root: &Path, init: &str, file_name: &str, text: &str) -> Editor {
    let config = root.join("config");
    std::fs::create_dir_all(&config).expect("the config dir is made");
    std::fs::write(config.join("init.scm"), init).expect("init.scm is written");
    let file = root.join(file_name);
    std::fs::write(&file, text).expect("the bench file is written");
    let dirs = Dirs {
        config: Some(config),
        data: Some(root.join("data")),
        runtime: Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("hume-editor sits under the workspace root")
                .join("runtime"),
        ),
        ..Dirs::none()
    };
    headless_editor(&file, dirs, ConfigSource::Default)
}

/// Settles `editor` until the focused buffer's parse of its current text
/// has landed, with the layers of every grammar it injects. A parse that
/// lands after the text moved on is dropped, so a timed loop that edits
/// before every settle keeps the tree setup leaves.
///
/// # Panics
/// Panics if the parse does not land within the setup's tries.
fn wait_for_parse(editor: &mut Editor) {
    let parsed = (0..SETUP_TRIES).any(|_| {
        editor.settle();
        let parsed = editor.doc().current_layers().is_some();
        if !parsed {
            std::thread::sleep(SETUP_PAUSE);
        }
        parsed
    });
    assert!(parsed, "the file's first parse did not land");
}

fn assert_setup_clean(editor: &Editor) {
    let mut log = Vec::new();
    editor
        .state
        .message_log
        .write_log(&mut log)
        .expect("a Vec takes the log");
    assert_eq!(
        editor.state.message_log.totals().0,
        0,
        "the setup logged an error:\n{}",
        String::from_utf8_lossy(&log)
    );
}

impl SelectionHistoryBench {
    /// Opens `file` with no config, puts a cursor on each of its first
    /// `cursors` lines (at least two) and fills the history.
    ///
    /// # Panics
    /// Panics if `cursors` is under two, the editor cannot start or the
    /// setup logs an error.
    pub fn new(file: &Path, cursors: usize) -> Self {
        assert!(cursors >= 2, "the setup copies the first cursor down");
        let editor = headless_editor(file, Dirs::none(), ConfigSource::Skip);
        let mut bench = Self { editor };
        bench.editor.settle();
        bench.press(&Keys::parse(&format!(
            "{UNDO_LEVELS}{}C{FILL_HISTORY}",
            cursors - 1
        )));
        assert_setup_clean(&bench.editor);
        bench
    }

    /// Feeds `keys` one at a time, settling after each as `run_keys` does.
    pub fn press(&mut self, keys: &Keys) {
        keys.press(&mut self.editor);
    }

    /// How many selections the focused pane has.
    pub fn selection_count(&self) -> usize {
        self.editor.current_view().len()
    }
}

/// A Markdown file of `lines` lines: a heading every 10 lines, prose with one
/// emphasis or code run per line, a 5-row table every 50 and a fenced block
/// every 100. ASCII only, so a char offset is a byte offset.
fn markdown_sample(lines: usize) -> String {
    let mut text = String::new();
    for n in 0..lines {
        match (n % 10, n % 50, n % 100) {
            (0, ..) => text.push_str(&format!("## Heading {n}\n")),
            (_, 21, _) => text.push_str("| name | value | note |\n"),
            (_, 22, _) => text.push_str("|------|-------|------|\n"),
            (_, 23..=25, _) => text.push_str(&format!("| row {n} | {n} | text |\n")),
            (.., 62) => text.push_str("```rust\n"),
            (.., 63..=65) => text.push_str(&format!("let value_{n} = {n};\n")),
            (.., 66) => text.push_str("```\n"),
            _ => {
                let run = match n % 3 {
                    0 => format!("**bold {n}**"),
                    1 => format!("*italic {n}*"),
                    _ => format!("`code {n}`"),
                };
                text.push_str(&format!(
                    "Line {n} of the prose, with a {run} run and enough words after it \
                     to wrap past the right edge of a pane (item {n}).\n"
                ));
            }
        }
    }
    text
}

/// A `Hidden` conceal over chars `start..end` drawing `glyph` in its place
/// when set.
fn hidden(
    start: usize,
    end: usize,
    glyph: Option<&str>,
    reveal: Option<ExclusiveRange<CharOffset>>,
) -> ConcealEntry {
    ConcealEntry {
        span: ConcealEntrySpan::Hidden {
            chars: ExclusiveRange::new(CharOffset::new(start), CharOffset::new(end)),
            text: glyph.map(|g| ConcealText {
                text: g.into(),
                scope: None,
            }),
        },
        reveal,
    }
}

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

const SOURCE: &str = "bench";

impl ConcealBench {
    /// Writes a `lines`-line sample to `file`, opens it at 80x25 with soft
    /// wrap and draws one frame, with `conceals` set first when given.
    ///
    /// # Panics
    /// Panics if the editor cannot start or the setup logs an error.
    pub fn new(file: &Path, lines: usize, conceals: Option<StoreSize>) -> Self {
        let text = markdown_sample(lines);
        std::fs::write(file, &text).expect("the bench file is written");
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
        let pid = self.editor.view.focused_pane();
        let size = self.editor.state.pane_size(&self.editor.view, pid);
        std::hint::black_box(
            self.editor
                .state
                .drawn_layout_key(&self.editor.view, pid, size),
        );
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
        let size = self.editor.state.pane_size(&self.editor.view, pid);
        let inputs = self
            .editor
            .state
            .drawn_layout_key(&self.editor.view, pid, size)
            .inputs();
        let bid = self.editor.focused_buffer_id();
        let text = self.editor.state.buffers.get(bid).text();
        let mut map = self.editor.view.panes[pid].display_lines(text.rope(), inputs);
        for line in 0..text.content_line_count().get() {
            std::hint::black_box(map.block(ContentLine::new(line)));
        }
    }
}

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

/// The text [`colorizer_bench`] opens. Every sample but the minified one and
/// the theme is 5,000 lines.
#[derive(Clone, Copy, Debug)]
pub enum ColorizerSample {
    /// Prose with no color literal, in a `.txt` file.
    Prose,
    /// One `#rrggbb` per line, each line's color distinct, in a `.txt` file.
    Hex,
    /// One `oklch(<lightness> 0.4 <hue>)` per line, outside sRGB, in a `.txt`
    /// file. The hue is distinct on each line and the lightness cycles over
    /// 60%-80%: at one lightness every hue maps onto one sRGB boundary curve
    /// of about 1,250 colors, so a page of lines can show none the session
    /// has not styled.
    Oklch,
    /// One minified CSS line of this many chars, rules with a hex literal, an
    /// `rgb()` call and a color name each, then two short rules, in a `.css`
    /// file so names are looked up.
    Minified(usize),
    /// A [`Self::Minified`] line of the plugin's default render budget on
    /// every line, opened with that budget, so a render spends it all on the
    /// densest content.
    LongLines,
    /// Prose lines of this many chars with no color literal, in a `.txt`
    /// file: a render walks the whole screen, the chars
    /// [`PluginRenderBench::walked_chars`] counts.
    Screen(usize),
    /// A bundled theme with the longest `[palette]` table, in a `.toml`
    /// file: its scope lines name palette colors, and the table is below
    /// the first screen.
    Theme,
}

/// Lines of every [`ColorizerSample`] but the minified one and the theme.
const COLORIZER_LINES: usize = 5_000;

/// The rule a [`ColorizerSample::Minified`] line repeats.
const MINIFIED_RULE: &str = ".a{color:#fff;background:rgb(1,2,3);border-color:red}";

/// The default of `core:colorizer`'s `'max-render-chars`, read from the
/// plugin's own config call.
fn colorizer_default_budget() -> usize {
    const PLUGIN: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../runtime/plugins/core/colorizer/plugin.scm"
    ));
    let (_, after) = PLUGIN
        .split_once("'max-render-chars ")
        .expect("plugin.scm reads 'max-render-chars");
    after
        .split_whitespace()
        .next()
        .and_then(|default| default.parse().ok())
        .expect("'max-render-chars has a number for its default")
}

/// `chars` minified CSS chars: [`MINIFIED_RULE`] repeated, padded with
/// spaces.
fn minified_line(chars: usize) -> String {
    let mut line = MINIFIED_RULE.repeat(chars / MINIFIED_RULE.len());
    line.push_str(&" ".repeat(chars - line.len()));
    line
}

/// [`ColorizerSample::Prose`]'s line `n`, without its newline.
fn prose_line(n: usize) -> String {
    format!("Line {n} of plain prose, with no literal in it and only the number {n}.")
}

impl ColorizerSample {
    fn file_name(self) -> String {
        match self {
            Self::Prose => "prose.txt".into(),
            Self::Hex => "hex.txt".into(),
            Self::Oklch => "oklch.txt".into(),
            Self::Minified(chars) => format!("minified_{chars}.css"),
            Self::LongLines => "long_lines.css".into(),
            Self::Screen(chars) => format!("screen_{chars}.txt"),
            Self::Theme => "theme.toml".into(),
        }
    }

    fn text(self) -> String {
        let lines =
            |line: &dyn Fn(usize) -> String| (0..COLORIZER_LINES).map(line).collect::<String>();
        match self {
            Self::Prose => lines(&|n| format!("{}\n", prose_line(n))),
            // An odd step is invertible modulo 2^24, so no two lines share a color.
            Self::Hex => lines(&|n| {
                format!(
                    "Line {n} sets the color #{:06x} on item {n}.\n",
                    n * 0x01_0101 % 0x100_0000
                )
            }),
            Self::Oklch => lines(&|n| {
                let lightness = 60 + n % 21;
                let hue = n as f64 * 360.0 / COLORIZER_LINES as f64;
                format!("Line {n} sets oklch({lightness}% 0.4 {hue:.3}) on item {n}.\n")
            }),
            Self::Minified(chars) => {
                format!(
                    "{}\n.b{{color:blue}}\n.c{{margin:0}}\n",
                    minified_line(chars)
                )
            }
            Self::LongLines => {
                let line = minified_line(colorizer_default_budget());
                lines(&|_| format!("{line}\n"))
            }
            Self::Screen(chars) => lines(&|n| {
                let line: String = prose_line(n).chars().cycle().take(chars).collect();
                format!("{line}\n")
            }),
            Self::Theme => include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../runtime/themes/github_dark.toml"
            ))
            .to_owned(),
        }
    }
}

/// A plugin a [`PluginRenderBench`] loads: the `init.scm` that loads it as a
/// user's does, and the store its render fills. `skips_painted` says its
/// render does nothing on a text and view it has painted, so a render it
/// is to time follows [`PluginRenderBench::touch`].
struct BenchPlugin {
    init: &'static str,
    store: PluginStore,
    skips_painted: bool,
}

/// The decoration store a plugin fills for the focused buffer, by the
/// plugin's decoration source.
#[derive(Clone, Copy)]
enum PluginStore {
    Conceals(&'static str),
    ExtraHighlights(&'static str),
}

impl PluginStore {
    /// How many entries the store holds for the focused buffer.
    fn count(self, editor: &Editor) -> usize {
        let bid = editor.focused_buffer_id();
        let decorations = &editor.state.config.decorations;
        match self {
            Self::Conceals(source) => decorations.conceals_for(source, bid).len(),
            Self::ExtraHighlights(source) => decorations.extra_highlights_for(source, bid).len(),
        }
    }

    /// Empties the store for the focused buffer.
    fn clear(self, editor: &mut Editor) {
        let bid = editor.focused_buffer_id();
        let decorations = &mut editor.state.config.decorations;
        match self {
            Self::Conceals(source) => decorations.set_conceals(source.into(), bid, Vec::new()),
            Self::ExtraHighlights(source) => {
                decorations.set_extra_highlights(source.into(), bid, Vec::new());
            }
        }
    }
}

const MARKDOWN_PREVIEW: BenchPlugin = BenchPlugin {
    init: "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:markdown\")\n",
    store: PluginStore::Conceals("markdown-preview"),
    skips_painted: false,
};

/// `core:colorizer`, with a render budget no sample reaches.
const COLORIZER: BenchPlugin = BenchPlugin {
    init: "(load-plugin! \"core:stdlib\")\n\
     (load-plugin! \"core:colorizer\" #:config (hashmap (make-default-comparator) 'max-render-chars 1000000))\n",
    store: PluginStore::ExtraHighlights("colorizer"),
    skips_painted: true,
};

/// `core:colorizer` with its default render budget.
const COLORIZER_DEFAULT: BenchPlugin = BenchPlugin {
    init: "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:colorizer\")\n",
    store: PluginStore::ExtraHighlights("colorizer"),
    skips_painted: true,
};

/// How often, and how long apart, setup looks for a worker thread's parse
/// ([`wait_for_parse`]) or the end of a plugin's first render or walk, which
/// can also wait on a timer ([`settle_until`]).
const SETUP_TRIES: usize = 1_000;
const SETUP_PAUSE: std::time::Duration = std::time::Duration::from_millis(5);

/// Draws frames until `drawn` holds and no timer is left to fire inside a
/// timed loop.
///
/// # Panics
/// Panics if that takes more than the setup's tries.
fn settle_until(editor: &mut Editor, drawn: impl Fn(&Editor) -> bool) {
    for _ in 0..SETUP_TRIES {
        editor.settle();
        editor.prepare_frame(&mut RenderContext::new());
        if drawn(editor) && editor.timers.is_empty() {
            return;
        }
        std::thread::sleep(SETUP_PAUSE);
    }
    panic!("the plugin did not draw, or a timer stayed pending");
}

/// A headless editor started as a user's would, with a plugin loaded by its
/// `init.scm`, showing a file the plugin has drawn. Built by
/// [`markdown_preview_bench`] or [`colorizer_bench`].
pub struct PluginRenderBench {
    editor: Editor,
}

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

/// A [`PluginRenderBench`] on `sample`, with `core:colorizer` loaded.
///
/// # Panics
/// Panics as [`PluginRenderBench::drawn`] does.
pub fn colorizer_bench(
    root: &Path,
    sample: ColorizerSample,
    width: u16,
    height: u16,
) -> PluginRenderBench {
    let plugin = match sample {
        ColorizerSample::LongLines => &COLORIZER_DEFAULT,
        _ => &COLORIZER,
    };
    PluginRenderBench::drawn(
        root,
        plugin,
        &sample.file_name(),
        &sample.text(),
        (width, height),
        !matches!(sample, ColorizerSample::Prose | ColorizerSample::Screen(_)),
    )
}

impl PluginRenderBench {
    /// Writes `text` to `<root>/<file_name>` and `plugin`'s `init.scm` to
    /// `<root>/config/init.scm`, then starts the editor on the file at
    /// `size`, width by height, with `<root>/data/` as its data dir and the
    /// repo's `runtime/`. Once the plugin has drawn, its store is emptied
    /// and refilled by one [`Self::render`]; `paints` says the sample has
    /// something to draw.
    ///
    /// # Panics
    /// Panics if the editor cannot start, a sample that `paints` is not
    /// drawn, a pending timer outlasts the wait, or the setup logs an error.
    fn drawn(
        root: &Path,
        plugin: &BenchPlugin,
        file_name: &str,
        text: &str,
        (width, height): (u16, u16),
        paints: bool,
    ) -> Self {
        let mut editor = plugin_editor(root, plugin.init, file_name, text);
        editor.resize_terminal(width, height);
        let mut bench = Self { editor };
        settle_until(&mut bench.editor, |editor| {
            !paints || plugin.store.count(editor) > 0
        });
        // The hook the timed loop fires renders on its own: with the store
        // emptied, only that render can refill it.
        plugin.store.clear(&mut bench.editor);
        if plugin.skips_painted {
            bench.touch();
        }
        bench.render();
        if paints {
            assert!(
                plugin.store.count(&bench.editor) > 0,
                "the viewport hook drew nothing"
            );
        }
        assert_setup_clean(&bench.editor);
        bench
    }

    /// The focused pane's `on-viewport-changed`, fired as its debounce timer
    /// fires it, and settled: one render of the visible lines.
    pub fn render(&mut self) {
        let pid = self.editor.view.focused_pane();
        self.editor.queue_viewport_change(pid);
        self.editor.settle();
    }

    /// Deletes the focused pane's selection and undoes it, then draws the
    /// frame: the text is as it was, at a new generation, so the next
    /// [`Self::render`] paints it in full.
    pub fn touch(&mut self) {
        for command in ["delete-char-forward", "undo"] {
            self.editor
                .execute_keymap_command(command, hume_core::Count::UNTYPED, false);
        }
        self.editor.settle();
        self.editor.prepare_frame(&mut RenderContext::new());
    }

    /// [`Self::render`], then the frame that draws what it set.
    pub fn render_then_frame(&mut self) {
        self.render();
        std::hint::black_box(self.editor.prepare_frame(&mut RenderContext::new()));
    }

    /// How many whole pages of lines lie below the focused pane's viewport,
    /// a page being the pane's text height, the distance `page-down` scrolls.
    pub fn screens_below(&mut self) -> usize {
        let pid = self.editor.view.focused_pane();
        let height = usize::from(self.editor.state.pane_size(&self.editor.view, pid).height());
        let shown =
            super::geometry::shown_lines(&mut self.editor.state, &mut self.editor.view, pid)
                .visible;
        let bid = self.editor.view.panes[pid].buffer_id();
        let lines = self
            .editor
            .state
            .buffers
            .get(bid)
            .text()
            .content_line_count();
        lines.end_exclusive().lines_since(shown.end) / height
    }

    /// One `page-down`, the frame drawn after it, then
    /// [`Self::render_then_frame`]. Called while [`Self::screens_below`] is
    /// at least 1, every line the render paints is one the plugin has not
    /// painted before.
    pub fn scroll_render_then_frame(&mut self) {
        self.editor
            .execute_keymap_command("page-down", hume_core::Count::UNTYPED, false);
        self.editor.prepare_frame(&mut RenderContext::new());
        self.render_then_frame();
    }

    /// One wheel notch down over the focused pane, the frame drawn after it,
    /// then [`Self::render_then_frame`]: the render shows the lines the
    /// last one showed, moved up by `mouse-scroll-lines`, and as many new
    /// ones below.
    pub fn wheel_render_then_frame(&mut self) {
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: Modifiers::NONE,
        };
        self.editor.handle_input(Event::Mouse(wheel));
        self.editor.prepare_frame(&mut RenderContext::new());
        self.render_then_frame();
    }

    /// Turns soft wrap off for every pane and draws a frame, so a wheel notch
    /// scrolls by buffer lines however long they are.
    pub fn wrap_off(&mut self) {
        Keys::parse(":set global wrap-mode=none<ret>").press(&mut self.editor);
        self.editor.prepare_frame(&mut RenderContext::new());
    }

    /// The first buffer line the focused pane shows.
    pub fn top_line(&mut self) -> usize {
        let pid = self.editor.view.focused_pane();
        super::geometry::shown_lines(&mut self.editor.state, &mut self.editor.view, pid)
            .visible
            .start
            .index()
    }

    /// The chars `core:colorizer` walks to paint the focused pane with no
    /// line skipped: every char of the lines it shows, newlines left out.
    pub fn walked_chars(&mut self) -> usize {
        let pid = self.editor.view.focused_pane();
        let shown =
            super::geometry::shown_lines(&mut self.editor.state, &mut self.editor.view, pid)
                .visible;
        let bid = self.editor.view.panes[pid].buffer_id();
        let text = self.editor.state.buffers.get(bid).text();
        shown
            .iter()
            .map(|line| {
                let lines = text.lines();
                lines
                    .newline(line)
                    .offset()
                    .chars_since(lines.start(line).offset())
            })
            .sum()
    }

    /// How many scope names the session's registry holds: it grows when a
    /// render names a scope the session has not seen.
    pub fn scope_count(&self) -> usize {
        self.editor.view.registry.len()
    }
}

/// The `on-paste` handlers an [`OnPasteBench`] registers.
#[derive(Clone, Copy, Debug)]
pub enum PasteHandlers {
    None,
    /// This many handlers that change nothing.
    Unchanged(usize),
    /// `core:markdown`'s, which makes a pasted URL or path a link.
    Markdown,
}

impl PasteHandlers {
    fn init(self) -> String {
        match self {
            Self::None => String::new(),
            Self::Unchanged(n) => {
                "(register-hook! 'on-paste (lambda (pane pasted previous) #f))\n".repeat(n)
            }
            Self::Markdown => MARKDOWN_PREVIEW.init.to_owned(),
        }
    }
}

/// An editor on a Markdown file with a word selected on each of its first
/// lines, and the `on-paste` handlers its `init.scm` registers.
pub struct OnPasteBench {
    editor: Editor,
    undo: Keys,
}

impl OnPasteBench {
    /// Writes a file of `selections` lines and the `init.scm` that registers
    /// `handlers` under `root`, starts the editor on the file with the
    /// `<root>/data/` data dir and the repo's `runtime/`, waits for the
    /// file's parse, and selects the first word of every line.
    ///
    /// # Panics
    /// Panics if `selections` is zero, the editor cannot start, the parse
    /// does not land, or the setup logs an error.
    pub fn new(root: &Path, handlers: PasteHandlers, selections: usize) -> Self {
        assert!(selections > 0, "a paste needs a selection");
        let text: String = (0..selections)
            .map(|n| format!("word{n} and the rest of line {n}\n"))
            .collect();
        let mut editor = plugin_editor(root, &handlers.init(), "words.md", &text);
        wait_for_parse(&mut editor);
        let copies = match selections {
            1 => String::new(),
            n => format!("{}C", n - 1),
        };
        Keys::parse(&format!("{UNDO_LEVELS}{copies}miw")).press(&mut editor);
        assert_setup_clean(&editor);
        Self {
            editor,
            undo: Keys::parse("u"),
        }
    }

    /// How many selections the focused pane has.
    pub fn selection_count(&self) -> usize {
        self.editor.current_view().len()
    }

    /// The first line once `text` is pasted, before the paste is undone.
    pub fn first_line_pasting(&mut self, text: &str) -> String {
        self.paste(text);
        let pasted = self.editor.doc().text().to_string();
        self.undo.press(&mut self.editor);
        pasted.lines().next().unwrap_or_default().to_owned()
    }

    /// A terminal paste of `text` over every selection, then its undo.
    pub fn paste_then_undo(&mut self, text: &str) {
        self.paste(text);
        self.undo.press(&mut self.editor);
    }

    fn paste(&mut self, text: &str) {
        self.editor
            .handle_input(termina::event::Event::Paste(text.to_owned()));
        self.editor.settle();
    }
}

/// A list for a [`MarkdownBench`] to open, one `<marker> item <k>` line per
/// item.
#[derive(Clone, Copy, Debug)]
pub enum ListSample {
    /// This many items, numbered from 1 on.
    Ordered(usize),
    /// This many items, each numbered 1.
    Uniform(usize),
    /// This many items, each marked `-`.
    Bullet(usize),
}

impl ListSample {
    /// How many items the list holds.
    pub fn items(self) -> usize {
        match self {
            Self::Ordered(n) | Self::Uniform(n) | Self::Bullet(n) => n,
        }
    }

    /// The marker the item at `index`, from 0, carries in a list marked as
    /// this sample is.
    pub fn marker(self, index: usize) -> String {
        match self {
            Self::Ordered(_) => format!("{}.", index + 1),
            Self::Uniform(_) => "1.".to_owned(),
            Self::Bullet(_) => "-".to_owned(),
        }
    }

    /// The list's text.
    pub fn text(self) -> String {
        (0..self.items())
            .map(|k| format!("{} item {k}\n", self.marker(k)))
            .collect()
    }
}

/// A headless editor on a Markdown file, with `core:markdown` loaded by its
/// `init.scm` and the preview off, so a render debounce that fires inside a
/// timed loop draws nothing.
pub struct MarkdownBench {
    editor: Editor,
}

impl MarkdownBench {
    /// Writes `text` to `<root>/bench.md` and the `init.scm` that loads
    /// `core:markdown`, its `'continue-lists` set to `lists`, under `root`,
    /// starts the editor on the file with the `<root>/data/` data dir and the
    /// repo's `runtime/`, and waits for the file's first parse.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the parse does not land, or the
    /// setup logs an error.
    pub fn new(root: &Path, text: &str, lists: bool) -> Self {
        let init = format!(
            "(load-plugin! \"core:stdlib\")\n\
             (load-plugin! \"core:markdown\" #:config (hashmap (make-default-comparator) 'preview #f 'continue-lists {}))\n",
            if lists { "#t" } else { "#f" }
        );
        let mut editor = plugin_editor(root, &init, "bench.md", text);
        wait_for_parse(&mut editor);
        Keys::parse(UNDO_LEVELS).press(&mut editor);
        assert_setup_clean(&editor);
        Self { editor }
    }

    /// Feeds `keys` one at a time, settling after each as `run_keys` does.
    pub fn press(&mut self, keys: &Keys) {
        keys.press(&mut self.editor);
    }

    /// The focused buffer's text.
    pub fn text(&self) -> String {
        self.editor.doc().text().to_string()
    }

    /// How many selections the focused pane holds.
    pub fn selection_count(&self) -> usize {
        self.editor.current_view().len()
    }
}

/// An editor on a file of words with `core:buffer-words` loaded at its
/// default budget, its first walk finished and the cursor on the middle
/// line, so a walk from it reads a window on each side.
pub struct BufferWordsBench {
    editor: Editor,
}

impl BufferWordsBench {
    /// Writes a file of `lines` lines of `chars` chars, words that differ
    /// from line to line, opens it with `core:buffer-words` loaded, lets its
    /// first walk finish, and moves the cursor to the middle line.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the walk does not finish, or the
    /// setup logs an error.
    pub fn new(root: &Path, lines: usize, chars: usize) -> Self {
        let text: String = (0..lines)
            .map(|n| {
                let mut line = String::new();
                for k in 0.. {
                    if line.len() >= chars {
                        break;
                    }
                    line.push_str(&format!("w{n}x{k} "));
                }
                line.truncate(chars);
                line.push('\n');
                line
            })
            .collect();
        let init = "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:buffer-words\")\n";
        let mut editor = plugin_editor(root, init, "words.txt", &text);
        settle_until(&mut editor, |_| true);
        Keys::parse(&format!(":{}<ret>", lines / 2 + 1)).press(&mut editor);
        assert_setup_clean(&editor);
        Self { editor }
    }

    /// Runs whatever timer is due, so the next [`Self::restart`] runs no
    /// tick of the walk it cancels.
    pub fn settle(&mut self) {
        self.editor.settle();
    }

    /// The walk restarted from the cursor's line, as a global `word-chars`
    /// change restarts it: its first tick reads a window of lines on each
    /// side of the cursor and splits them into words.
    pub fn restart(&mut self) {
        let value = OptionValue::Str(self.editor.state.settings.word_chars.clone());
        self.editor.state.queue_event(EditorEvent::OnOptionChanged {
            key: "word-chars".into(),
            value,
        });
        self.editor.settle();
    }
}

/// An editor on a buffer with a long undo history, `core:undotree`'s drawer
/// showing it.
pub struct UndotreeBench {
    editor: Editor,
    undo_next: bool,
}

impl UndotreeBench {
    /// Opens a one-line file with `core:undotree` loaded, deletes one char
    /// `revisions` times, each delete a revision, and opens the drawer.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the drawer does not open, or the
    /// setup logs an error.
    pub fn new(root: &Path, revisions: usize) -> Self {
        let text = format!("{}\n", "x".repeat(revisions + 1));
        let init = "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:undotree\")\n";
        let mut editor = plugin_editor(root, init, "history.txt", &text);
        editor.settle();
        for _ in 0..revisions {
            editor.execute_keymap_command("delete-char-forward", hume_core::Count::UNTYPED, false);
        }
        editor.execute_keymap_command("undotree/toggle", hume_core::Count::UNTYPED, false);
        editor.settle();
        assert!(editor.state.input.drawer().is_some(), "the drawer opened");
        assert_setup_clean(&editor);
        Self {
            editor,
            undo_next: true,
        }
    }

    /// `undo` and `redo` in turn, settled: each moves the current revision,
    /// and the drawer renders the tree again.
    pub fn undo_or_redo(&mut self) {
        let command = if self.undo_next { "undo" } else { "redo" };
        self.undo_next = !self.undo_next;
        self.editor
            .execute_keymap_command(command, hume_core::Count::UNTYPED, false);
        self.editor.settle();
    }
}

/// The severities of a [`DiagnosticsBench`]'s diagnostics, one per line.
#[derive(Clone, Copy)]
pub enum DiagnosticsMix {
    /// An error on every line.
    Errors,
    /// Error, warning, info and hint on consecutive lines, in turn.
    AllSeverities,
}

/// An editor with `core:lsp` loaded on a buffer whose diagnostics store
/// holds one diagnostic per line, stored as a server's publish leaves them.
pub struct DiagnosticsBench {
    editor: Editor,
    bid: hume_core::BufferId,
}

/// The source `core:lsp` sets its diagnostic signs under.
const LSP_DIAGNOSTICS: &str = "lsp-diagnostics";

/// The command a [`DiagnosticsBench`]'s `init.scm` defines to read the
/// focused buffer's diagnostics and drop them.
const READ_DIAGNOSTICS: &str = "bench/read-diagnostics";

impl DiagnosticsBench {
    /// Opens a Rust file of `count` lines, which loads `core:lsp`, stores a
    /// diagnostic of the severity `mix` gives on each line, and runs
    /// `on-diagnostics-changed` and the read command once.
    ///
    /// # Panics
    /// Panics if the editor cannot start, the hook sets no sign, or the
    /// setup logs an error.
    pub fn new(root: &Path, count: usize, mix: DiagnosticsMix) -> Self {
        let text: String = (0..count)
            .map(|n| format!("let value_{n} = {n};\n"))
            .collect();
        let init = format!(
            "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:lsp\")\n\
             (define-command! \"{READ_DIAGNOSTICS}\" \"Read the buffer's diagnostics.\"\n  \
             (lambda (pane) (buffer-diagnostics pane) #t))\n"
        );
        let mut editor = plugin_editor(root, &init, "diagnostics.rs", &text);
        editor.settle();
        let bid = editor.focused_buffer_id();
        let server = hume_scripting::ServerRef {
            id: ServerId(0),
            name: hume_core::ServerName::parse("bench").expect("a valid server name"),
        };
        let lines = editor.state.buffers.get(bid).text().lines();
        let diags = (0..count)
            .map(|n| {
                let start = lines.start(ContentLine::new(n)).offset();
                let message = format!("value_{n} is never read");
                let severity = match mix {
                    DiagnosticsMix::Errors => DiagSeverity::Error,
                    DiagnosticsMix::AllSeverities => DiagSeverity::ALL[n % DiagSeverity::ALL.len()],
                };
                StoredDiag {
                    start,
                    end: start.shift(3),
                    severity,
                    raw: Arc::new(serde_json::json!({
                        "range": {
                            "start": {"line": n, "character": 0},
                            "end": {"line": n, "character": 3},
                        },
                        "severity": severity.rank() + 1,
                        "message": message,
                    })),
                    message,
                    code: None,
                    source: None,
                    server: server.clone(),
                    encoding: PositionEncoding::Utf16,
                }
            })
            .collect();
        editor
            .state
            .buffer_positions
            .diagnostics
            .replace(server.id, bid, diags);
        let mut bench = Self { editor, bid };
        bench.publish();
        let signs = bench
            .editor
            .state
            .config
            .decorations
            .signs_for(LSP_DIAGNOSTICS, bid);
        assert!(!signs.is_empty(), "the hook set no sign");
        bench.read();
        assert_setup_clean(&bench.editor);
        bench
    }

    /// `on-diagnostics-changed` for the buffer, settled: `core:lsp` reads its
    /// diagnostics and sets its end-of-line summary and gutter signs.
    pub fn publish(&mut self) {
        self.editor
            .state
            .queue_event(EditorEvent::OnDiagnosticsChanged { buffer: self.bid });
        self.editor.settle();
    }

    /// One `buffer-diagnostics` call from a script, its result dropped.
    pub fn read(&mut self) {
        self.editor
            .execute_keymap_command(READ_DIAGNOSTICS, hume_core::Count::UNTYPED, false);
    }
}

/// The `|` line a [`ShellWordBench`] parses: a pipeline of quoted, escaped
/// and variable words, as long as a long command line gets.
const SHELL_LINE: &str = "grep -rn \"needle in $HOME\" ~/src/project/lib 'a b' | sort -k2 \
     | awk '{print $1}' > ~/out/file\\ name.txt && cat ${TMPDIR}/notes.md %TEMP%\\x.txt \
     $env:PATH `\"q`\" | tee \"$XDG_CONFIG_HOME/hume/a log.txt\" ; ls ~/Documents/Some\\ Dir/";

/// The shell dialects `runtime/scheme/shells.scm` ships, each parsed by its
/// `shell/<dialect>-parse`. [`ShellWordBench::new`] checks them against the
/// names the file registers.
pub const SHELL_DIALECTS: [&str; 4] = ["posix", "fish", "pwsh", "cmd"];

/// The names `runtime/scheme/shells.scm` passes to `register-shell-dialect!`.
fn registered_shell_dialects() -> Vec<String> {
    const SHELLS: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../runtime/scheme/shells.scm"
    ));
    SHELLS
        .split("(register-shell-dialect! \"")
        .skip(1)
        .filter_map(|after| after.split_once('"').map(|(name, _)| name.to_owned()))
        .collect()
}

/// An editor whose `init.scm` defines one command per shipped shell dialect,
/// `bench/parse-<dialect>`, that parses [`SHELL_LINE`] with the cursor at
/// its end, as a `Tab` on the `|` prompt does.
pub struct ShellWordBench {
    editor: Editor,
}

impl ShellWordBench {
    /// Starts the editor on an empty file with those commands defined, and
    /// runs each once.
    ///
    /// # Panics
    /// Panics if [`SHELL_DIALECTS`] is not the list `shells.scm` registers,
    /// the editor cannot start, or the setup or a parse logs an error.
    pub fn new(root: &Path) -> Self {
        assert_eq!(
            registered_shell_dialects(),
            SHELL_DIALECTS,
            "the bench parses every dialect shells.scm registers"
        );
        let line = SHELL_LINE.replace('\\', "\\\\").replace('"', "\\\"");
        let mut init = format!("(define bench/line \"{line}\")\n");
        for dialect in SHELL_DIALECTS {
            init.push_str(&format!(
                "(define-command! \"bench/parse-{dialect}\" \"Parse the bench line.\"\n  \
                 (lambda (pane) (shell/{dialect}-parse bench/line (string-length bench/line)) #t))\n"
            ));
        }
        let editor = plugin_editor(root, &init, "empty.txt", "\n");
        let mut bench = Self { editor };
        for dialect in SHELL_DIALECTS {
            bench.parse(dialect);
        }
        assert_setup_clean(&bench.editor);
        bench
    }

    /// `shell/<dialect>-parse` of the line, from a command.
    pub fn parse(&mut self, dialect: &str) {
        self.editor.execute_keymap_command(
            &format!("bench/parse-{dialect}"),
            hume_core::Count::UNTYPED,
            false,
        );
    }
}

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
            std::fs::write(&file, &text).expect("the bench file is written");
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
        std::fs::write(&file, sample.text()).expect("the bench file is written");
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
            .find::<super::input_stack::KeyReadLayer>()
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
            .update_label_providers(&[super::decoration_providers::PaintedPane {
                pid: pane.pane(),
                bid: pane.buffer(),
                lines: ExclusiveRange::new(start, start),
                painted: &painted,
                insert_line: None,
            }]);
    }
}

/// An editor configured by `runtime/init.scm.example`, with a keymap
/// attached to its buffer and Extend mode on: the most keymaps and layers a
/// key is looked up in when `core:pickers`' command palette lists what each
/// key runs.
pub struct CommandPaletteBench {
    editor: Editor,
    open: Keys,
    close: Keys,
}

impl CommandPaletteBench {
    /// Starts the editor on a one-line file with that configuration.
    ///
    /// # Panics
    /// Panics if the editor cannot start, `H` opens no palette, or the setup
    /// logs an error.
    pub fn new(root: &Path) -> Self {
        let init = format!(
            "{}{}",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../runtime/init.scm.example"
            )),
            r#"
(bind-key! 'normal "space q" "move-left" #:keymap "bench")
(bind-key! 'extend "space q" "move-right" #:keymap "bench")
(define-command! "bench/attach" "Attach the bench keymap."
  (lambda (pane) (attach-keymap! pane "bench")))
"#
        );
        let mut editor = plugin_editor(root, &init, "palette.txt", "text\n");
        editor.settle();
        for command in ["bench/attach", "toggle-extend"] {
            editor.execute_keymap_command(command, hume_core::Count::UNTYPED, false);
        }
        editor.settle();
        assert_eq!(
            editor.state.mode(),
            hume_engine::types::EditorMode::Extend,
            "the palette opens from Extend mode"
        );
        let mut bench = Self {
            editor,
            open: Keys::parse("H"),
            close: Keys::parse("<esc>"),
        };
        bench.open();
        assert!(
            bench.editor.state.input.picker().is_some(),
            "H opens the palette"
        );
        bench.close.press(&mut bench.editor);
        assert_setup_clean(&bench.editor);
        bench
    }

    /// `H`, which lists every row and opens the palette over them, then
    /// `Esc`, which closes it.
    pub fn open_then_close(&mut self) {
        self.open();
        self.close.press(&mut self.editor);
    }

    /// `H`, which lists every row and opens the palette over them.
    pub(in crate::editor) fn open(&mut self) {
        self.open.press(&mut self.editor);
    }
}

/// Which scripts the languages of a [`LanguageScriptsBench`] have.
#[derive(Clone, Copy)]
pub enum ScriptsPresent {
    /// Neither `languages/` directory exists.
    None,
    /// HUME's `languages/`.
    Shipped,
    /// HUME's, and a user's with a script for CSS.
    ShippedAndUser,
}

/// The directories and files of a session opened on many files of one
/// language.
pub struct LanguageScriptsBench {
    files: Vec<PathBuf>,
    dirs: Dirs,
}

/// A session with its files open and their languages' events queued.
pub struct OpenedFiles(Editor);

impl LanguageScriptsBench {
    /// `count` files named `*.<extension>` under `root`, after one of no
    /// language, which the session focuses. The runtime directory is a copy
    /// of HUME's Scheme with the scripts `present` names.
    ///
    /// # Panics
    /// Panics if a file cannot be written, or a session on them logs an error
    /// or gives a CSS buffer another `word-chars` or `indent-width` than
    /// `present` sets.
    pub fn new(root: &Path, count: usize, extension: &str, present: ScriptsPresent) -> Self {
        let hume = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("hume-editor sits under the workspace root")
            .join("runtime");
        let runtime = root.join("runtime");
        copy_files(&hume.join("scheme"), &runtime.join("scheme"));
        copy_files(
            &hume.join("scheme/languages"),
            &runtime.join("scheme/languages"),
        );
        let config = root.join("config");
        std::fs::create_dir_all(&config).expect("the config dir is made");
        let (shipped, user) = match present {
            ScriptsPresent::None => (false, false),
            ScriptsPresent::Shipped => (true, false),
            ScriptsPresent::ShippedAndUser => (true, true),
        };
        if shipped {
            copy_files(&hume.join("languages"), &runtime.join("languages"));
        }
        if user {
            let languages = config.join("languages");
            std::fs::create_dir_all(&languages).expect("the languages dir is made");
            std::fs::write(
                languages.join("css.scm"),
                r#"(set-buffer-option! (language-script-buffer) "indent-width" 2)"#,
            )
            .expect("the user's script is written");
        }
        let names = std::iter::once("focused".to_owned())
            .chain((0..count).map(|n| format!("file_{n}.{extension}")));
        let files = names
            .map(|name| {
                let file = root.join(name);
                std::fs::write(&file, "a { margin: -4px; }\n").expect("the bench file is written");
                file
            })
            .collect();
        let bench = Self {
            files,
            dirs: Dirs {
                config: Some(config),
                data: Some(root.join("data")),
                runtime: Some(runtime),
                ..Dirs::none()
            },
        };

        let mut opened = bench.open();
        opened.settle();
        assert_setup_clean(&opened.0);
        let css = extension == "css";
        let expected = ((css && shipped).then_some("-"), (css && user).then_some(2));
        let matching = opened
            .0
            .state
            .buffers
            .iter()
            .filter(|(_, buffer)| buffer.language.is_some())
            .filter(|(_, buffer)| {
                let set = &buffer.overrides;
                (set.word_chars.as_deref(), set.indent_width) == expected
            })
            .count();
        assert_eq!(matching, count, "each file's language ran its scripts");
        bench
    }

    /// Opens the files, up to where their languages' scripts would run.
    ///
    /// # Panics
    /// Panics if the editor cannot start.
    pub fn open(&self) -> OpenedFiles {
        let files: Vec<&Path> = self.files.iter().map(PathBuf::as_path).collect();
        OpenedFiles(headless_editor_on(
            &files,
            self.dirs.clone(),
            ConfigSource::Default,
        ))
    }
}

impl OpenedFiles {
    /// Detects the languages and runs what they queue.
    pub fn settle(&mut self) {
        self.0.settle();
    }
}

/// Copies the files directly in `from` into `to`, which it makes.
fn copy_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("the copy's dir is made");
    for entry in std::fs::read_dir(from).expect("the source dir is read") {
        let entry = entry.expect("the source dir's entry is read");
        if entry.file_type().expect("the entry has a type").is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).expect("the file is copied");
        }
    }
}
