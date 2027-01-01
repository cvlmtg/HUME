//! Headless editors for the criterion benches, a module per subject. Each names
//! the `benches/` file it is for; what several of them set up is here.

pub(crate) mod buffer_words;
pub(crate) mod colorizer;
pub(crate) mod command_palette;
pub(crate) mod conceal;
pub(crate) mod diagnostics;
pub(crate) mod language_scripts;
pub(crate) mod long_line;
pub(crate) mod markdown;
pub(crate) mod markdown_preview;
pub(crate) mod on_paste;
pub(crate) mod path_completion;
pub(crate) mod plugin_render;
pub(crate) mod selection_history;
pub(crate) mod shells;
pub(crate) mod undotree;
pub(crate) mod word_labels;

use std::path::Path;

use hume_decorations::{ConcealEntry, ConcealEntrySpan};
use hume_engine::pipeline::RenderContext;
use hume_engine::providers::ConcealText;
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_rope::offset::{CharOffset, ExclusiveRange};

use super::{Driver, Editor};
use crate::cli::{ConfigSource, FileArg};

/// Undo kept bounded, so the timed loops do not grow it.
const UNDO_LEVELS: &str = ":set global undo-levels=100<ret>";

const SOURCE: &str = "bench";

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

/// Writes `text` to `file`, the file a bench opens.
///
/// # Panics
/// Panics if the file cannot be written.
fn write_bench_file(file: &Path, text: &str) {
    std::fs::write(file, text).expect("the bench file is written");
}

/// Writes `init` to `<root>/config/init.scm` and `text` to
/// `<root>/<file_name>`, then starts the editor on the file with no
/// terminal, `<root>/data/` as its data dir and the repo's `runtime/`.
fn plugin_editor(root: &Path, init: &str, file_name: &str, text: &str) -> Editor {
    let config = root.join("config");
    std::fs::create_dir_all(&config).expect("the config dir is made");
    std::fs::write(config.join("init.scm"), init).expect("init.scm is written");
    let file = root.join(file_name);
    write_bench_file(&file, text);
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

/// How often, and how long apart, setup looks for a worker thread's parse
/// ([`wait_for_parse`]) or the end of a plugin's first render or walk, which
/// can also wait on a timer ([`settle_until`]).
const SETUP_TRIES: usize = 1_000;

const SETUP_PAUSE: std::time::Duration = std::time::Duration::from_millis(5);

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
