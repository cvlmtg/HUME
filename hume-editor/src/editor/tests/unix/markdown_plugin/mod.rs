// core:markdown: end-to-end plugin tests.
//
// Loads the real plugin from the repo's `runtime/` tree onto a full-chrome
// editor holding the markdown and markdown.inline grammar fixtures, opens a
// `.md` file as startup would, and asserts the decoration stores the
// plugin's setters fill. Expected offsets are counted by hand from each
// fixture text. The frame tests pin whole drawn frames as snapshots.

use super::*;

use hume_core::OptionalQuery;
use hume_decorations::{ConcealEntrySpan, EolTextEntry, InlayHintEntry, VirtualLineEntry};
use hume_engine::pane::WrapMode;
use hume_grid::Rect;
use hume_rope::line::ContentLine;
use test_fixtures::{require_grammars, require_helix_query};

use super::super::render_snapshot::render_to_styled_string;

const SOURCE: &str = "markdown-preview";

const WIDTH: u16 = 80;
const HEIGHT: u16 = 25;

/// An editor with the plugin loaded lazily, as `init.scm.example` loads it,
/// the clock held so each debounce runs out only when a test says, and
/// frames drawn at `size`.
struct Preview {
    ed: Editor,
    tmp: tempfile::TempDir,
    size: (u16, u16),
    _dirs: RealRuntimeDirs,
}

/// The markdown fixture's queries as PLUM installs them: highlights,
/// injections, context and folds.
fn markdown_queries() -> QueryFiles {
    [OptionalQuery::Context, OptionalQuery::Folds]
        .into_iter()
        .fold(markdown_query_files(), |files, kind| {
            files.with(kind, require_helix_query("markdown", kind.file_name()))
        })
}

/// The Markdown grammars an editor from [`preview_with`] has.
#[derive(Clone, Copy, PartialEq)]
enum Grammars {
    Both,
    BlockOnly,
    Neither,
}

/// An editor with `core:stdlib`, `core:paths` and the plugin loaded.
/// `config` is the script source of the plugin's `#:config`.
fn preview_with(config: Option<&str>, grammars: Grammars) -> Preview {
    let config = config.map(|c| format!(" #:config {c}")).unwrap_or_default();
    preview_loading(
        &format!("(load-plugin! \"core:paths\")\n(load-plugin! \"core:markdown\"{config})"),
        grammars,
    )
}

/// An editor whose `init.scm` loads `core:stdlib`, then runs `plugins`.
fn preview_loading(plugins: &str, grammars: Grammars) -> Preview {
    require_grammars(&["markdown", "markdown.inline"]);
    let tmp = tempfile::tempdir().unwrap();
    let (mut ed, dirs) = setup_with_init(tmp.path(), plugins);
    ed.state
        .config
        .languages
        .register_identity("markdown", &["md"], &[], &[])
        .unwrap();
    if grammars != Grammars::Neither {
        attach_fixture_grammar_with(
            &mut ed,
            "markdown",
            "tree_sitter_markdown",
            &markdown_queries(),
        );
    }
    if grammars == Grammars::Both {
        ed.state
            .config
            .languages
            .register_identity("markdown.inline", &[], &[], &[])
            .unwrap();
        attach_fixture_grammar(&mut ed, "markdown.inline", "tree_sitter_markdown_inline");
    }
    ed.state.clock.hold();
    ed.view.theme = crate::testing::build_snapshot_theme();
    Preview {
        ed,
        tmp,
        size: (WIDTH, HEIGHT),
        _dirs: dirs,
    }
}

fn preview() -> Preview {
    preview_with(None, Grammars::Both)
}

/// The plugin's editor on `a.md` holding `text`, rendered.
fn rendered(text: &str) -> (Preview, BufferId) {
    let mut p = preview();
    let bid = p.open("a.md", text);
    p.render();
    (p, bid)
}

/// The plugin's editor on `a.md` holding `marked`'s text, its open
/// announced, selected as `marked` marks it.
fn editing(marked: &str) -> Preview {
    let mut p = preview();
    p.open_marked("a.md", marked);
    p
}

/// The state after `keys`, given as key events, in Normal mode.
fn after_keys(marked: &str, keys: impl IntoIterator<Item = CanonicalKey>) -> String {
    let mut p = editing(marked);
    p.ed.feed_keys(keys);
    state(&p.ed)
}

/// The state after `keys`, each a character key, in Normal mode.
fn after(marked: &str, keys: &str) -> String {
    after_keys(marked, keys.chars().map(key))
}

/// [`editing`] with `'continue-lists` off.
fn editing_without_lists(marked: &str) -> Preview {
    let mut p = preview_with(
        Some("(hashmap (make-default-comparator) 'continue-lists #f)"),
        Grammars::Both,
    );
    p.open_marked("a.md", marked);
    p
}

/// Attaches a language server that finds definitions to `p`'s Markdown
/// buffers, and stubs the command that asks it ([`stub_goto_definition`]).
fn stub_server(p: &mut Preview) {
    attach_server(p, serde_json::json!({ "definitionProvider": true }));
    stub_goto_definition(p);
}

/// Attaches a running language server with `capabilities` to `p`'s Markdown
/// buffers.
fn attach_server(p: &mut Preview, capabilities: serde_json::Value) {
    let (mut backend, _, _) = hume_lsp::test_util::RecordingLspBackend::new();
    backend.respond_to(
        "initialize",
        serde_json::json!({ "capabilities": capabilities }),
    );
    p.ed.state.lsp = crate::editor::lsp::LspState::with_backend(Box::new(backend));
    run(
        &mut p.ed,
        p.tmp.path(),
        r#"(register-lsp-server! "marksman" #:command "marksman")
           (set-language-servers! "markdown" '("marksman"))"#,
    );
    pump_lsp(&mut p.ed);
    let attached = p.ed.state.lsp.instances_named_for_test("marksman");
    assert_eq!(attached.len(), 1, "the server runs");
}

/// Defines `lsp/goto-definition` as a command writing `?` at the start of
/// the buffer, so the text shows the language server was asked.
fn stub_goto_definition(p: &mut Preview) {
    run(
        &mut p.ed,
        p.tmp.path(),
        r#"(define-command! "lsp/goto-definition" "" (lambda (pane) (edit-text! pane (list (hashmap (make-default-comparator) 'start-char 0 'end-char 0 'text "?")))))"#,
    );
}

/// The plugin's editor, activated by a Markdown buffer, on `a.txt` holding
/// `marked`'s text, selected as `marked` marks it.
fn editing_plain(marked: &str) -> Preview {
    let mut p = preview();
    p.open("a.md", "x\n");
    p.ed.settle();
    let (text, _) = test_fixtures::testing::parse_state(marked);
    p.open("a.txt", &text.to_string());
    p.ed.settle();
    select_marked(&mut p.ed, marked);
    p
}

/// Binds each `(mode, keys)` of `bindings` everywhere to a command that
/// writes `!` at the start of the buffer. The plugin's keymap hides these
/// bindings in a buffer it is attached to, so the `!` shows it is absent.
fn bind_global_probe(p: &mut Preview, bindings: &[(&str, &str)]) {
    let binds: String = bindings
        .iter()
        .map(|(mode, keys)| format!(r#"(bind-key! '{mode} "{keys}" "global-probe")"#))
        .collect();
    run(
        &mut p.ed,
        p.tmp.path(),
        &format!(
            r#"(define-command! "global-probe" "" (lambda (pane) (edit-text! pane (list (hashmap (make-default-comparator) 'start-char 0 'end-char 0 'text "!"))))) {binds}"#
        ),
    );
}

impl Preview {
    /// Draws every frame at `width` x `height` cells.
    fn sized(self, width: u16, height: u16) -> Self {
        Self {
            size: (width, height),
            ..self
        }
    }

    /// Opens `text` as `<tmp>/<name>` in the focused pane.
    fn open(&mut self, name: &str, text: &str) -> BufferId {
        open_in(&mut self.ed, self.tmp.path(), name, text)
    }

    /// Opens `marked`'s text as `<tmp>/<name>`, announces its open, waits
    /// for its tree, and selects as `marked` marks it.
    fn open_marked(&mut self, name: &str, marked: &str) {
        let (text, _) = test_fixtures::testing::parse_state(marked);
        self.open(name, &text.to_string());
        self.parse();
        select_marked(&mut self.ed, marked);
    }

    /// Opens `marked`'s text as a scratch buffer set to Markdown, and
    /// selects as `marked` marks it. The open settles first, since its
    /// language detection replaces a language set before it runs.
    fn open_unsaved_marked(&mut self, marked: &str) {
        let (text, _) = test_fixtures::testing::parse_state(marked);
        let bid = open_other_buffer(&mut self.ed, &text.to_string());
        self.ed.settle();
        let markdown = self.ed.state.config.languages.intern("markdown");
        self.ed
            .set_buffer_language(bid, Some(markdown))
            .expect_open();
        self.ed.settle();
        select_marked(&mut self.ed, marked);
    }

    /// Makes the folder `<tmp>/notes/sub/` and writes each of `files`,
    /// empty, under `<tmp>/notes/`, making the folders it names.
    fn write_notes(&self, files: &[&str]) {
        let notes = self.tmp.path().join("notes");
        std::fs::create_dir_all(notes.join("sub")).unwrap();
        write_empty_files(&notes, files);
    }

    /// Makes the folder `<tmp>/<name>` the working directory.
    fn work_in(&mut self, name: &str) {
        let folder = self.tmp.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        self.ed
            .state
            .set_cwd(&AbsolutePath::rooted(folder))
            .expect("the working directory moves");
    }

    /// Draws frames until the focused buffer's tree matches its text: a
    /// parse runs on a worker thread, and a query made before the first one
    /// lands finds nothing.
    fn parse(&mut self) {
        let bid = self.ed.focused_buffer_id();
        let (width, height) = self.size;
        poll_until(
            &mut self.ed,
            |ed| {
                frame(ed, width, height);
                ed.state.clock.advance(Duration::from_millis(200));
                ed.settle();
            },
            |ed| ed.state.buffers.get(bid).current_layers().is_some(),
        );
        // Installing the tree queues OnSyntaxChanged, which the next settle drains.
        // Callers assert on what that hook does, so wait for it here.
        self.ed.settle();
    }

    /// [`Self::parse`], then lets every pending debounce run out, three
    /// times over: the syntax hook arms the render debounce, the viewport
    /// hook renders, and the debounced render renders again. No hook may
    /// have raised on the way.
    fn render(&mut self) {
        self.render_logging();
        assert_eq!(error_log(&self.ed), Vec::<String>::new());
    }

    /// [`Self::render`] without the check that no hook raised.
    fn render_logging(&mut self) {
        self.parse();
        for _ in 0..3 {
            self.frame();
            self.wait();
        }
    }

    fn frame(&mut self) {
        frame(&mut self.ed, self.size.0, self.size.1);
    }

    /// The styled frame at `size`, drawn in the snapshot theme, without its
    /// statusline row: that row names the temp file's path.
    fn snapshot(&mut self) -> String {
        let (width, height) = self.size;
        render_to_styled_string(&mut self.ed, Rect::new(0, 0, width, height))
            .lines()
            .take(usize::from(height) - 1)
            .map(|row| format!("{row}\n"))
            .collect()
    }

    /// Moves the held clock past every debounce and settles.
    fn wait(&mut self) {
        self.ed.state.clock.advance(Duration::from_millis(200));
        self.ed.settle();
    }

    fn conceals(&self, bid: BufferId) -> Vec<Conceal> {
        let ed = &self.ed;
        ed.state
            .config
            .decorations
            .conceals_for(SOURCE, bid)
            .iter()
            .map(|entry| {
                let text = match &entry.span {
                    ConcealEntrySpan::Hidden { text, .. } => text.as_ref(),
                    ConcealEntrySpan::Inserted { text, .. } => Some(text),
                };
                let (start, end) = (entry.chars().start.index(), entry.chars().end.index());
                Conceal {
                    start,
                    end,
                    text: text.map(|t| t.text.to_string()),
                    scope: text
                        .and_then(|t| t.scope)
                        .map(|s| scope_name(ed, s).to_owned()),
                    reveal: entry.reveal.map(|r| (r.start.index(), r.end.index())),
                }
            })
            .collect()
    }

    /// The start of each concealed range, for tests that only ask which
    /// elements were set.
    fn conceal_starts(&self, bid: BufferId) -> Vec<usize> {
        self.conceals(bid).iter().map(|c| c.start).collect()
    }

    /// `(line, scope)` of each line background, sorted.
    fn bands(&self, bid: BufferId) -> Vec<(usize, String)> {
        line_background_pairs(&self.ed, SOURCE, bid)
    }

    /// `(start, end, scope)` of each extra highlight, sorted.
    fn highlights(&self, bid: BufferId) -> Vec<(usize, usize, String)> {
        extra_highlight_triples(&self.ed, SOURCE, bid)
    }

    fn is_blank(&self, bid: BufferId) -> bool {
        self.conceals(bid).is_empty()
            && self.bands(bid).is_empty()
            && self.highlights(bid).is_empty()
    }
}

/// One stored conceal: its char range (an inserted one is empty at its
/// position), its text and scope name, and its reveal span in chars.
#[derive(Debug, PartialEq)]
struct Conceal {
    start: usize,
    end: usize,
    text: Option<String>,
    scope: Option<String>,
    reveal: Option<(usize, usize)>,
}

fn replaced(start: usize, end: usize, text: &str, scope: Option<&str>) -> Conceal {
    Conceal {
        start,
        end,
        text: Some(text.to_owned()),
        scope: scope.map(str::to_owned),
        reveal: None,
    }
}

fn hidden(start: usize, end: usize) -> Conceal {
    Conceal {
        start,
        end,
        text: None,
        scope: None,
        reveal: None,
    }
}

fn inserted(at: usize, text: &str, scope: &str) -> Conceal {
    replaced(at, at, text, Some(scope))
}

impl Conceal {
    fn revealing(self, start: usize, end: usize) -> Self {
        Self {
            reveal: Some((start, end)),
            ..self
        }
    }
}

fn band(line: usize, scope: &str) -> (usize, String) {
    (line, scope.to_owned())
}

fn bands(lines: std::ops::Range<usize>, scope: &str) -> Vec<(usize, String)> {
    lines.map(|line| band(line, scope)).collect()
}

fn highlight(start: usize, end: usize, scope: &str) -> (usize, usize, String) {
    (start, end, scope.to_owned())
}

/// The warnings `p`'s message log holds, oldest first.
fn warnings(p: &Preview) -> Vec<String> {
    p.ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == hume_core::Severity::Warning)
        .map(|e| e.text.to_string())
        .collect()
}

/// The scope of every table border.
const BORDER: &str = "punctuation.special";

/// A table conceal that replaces `start..end` with `text`.
fn bar(start: usize, end: usize, text: &str) -> Conceal {
    replaced(start, end, text, Some(BORDER))
}

/// A table conceal inserted at `at`.
fn edge(at: usize, text: &str) -> Conceal {
    inserted(at, text, BORDER)
}

/// `conceals`, each revealing over the chars `start..end`.
fn revealing(conceals: Vec<Conceal>, start: usize, end: usize) -> Vec<Conceal> {
    conceals
        .into_iter()
        .map(|c| c.revealing(start, end))
        .collect()
}

/// The char offset each line of `text` starts at.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for line in text.split_inclusive('\n') {
        starts.push(starts.last().unwrap() + line.chars().count());
    }
    starts
}

// ── Frames ────────────────────────────────────────────────────────────

/// One of each element, ending in a plain line the cursor sits on.
const SAMPLE: &str = "# Title

Some *emphasis*, **bold**, ~~strike~~ and `code`.
A [link](http://x) and &amp; entity, \\* escaped.

- bullet
- [ ] todo
- [x] done

> quote
lazy line

---

| Name | Qty |
|:-----|----:|
| apple | 3 |
| **kiwi** | 12 |

```rust
fn main() {}
```

end
";

/// The last line of `text`.
fn last_line(text: &str) -> usize {
    text.lines().count() - 1
}

/// The stored conceal texts.
fn conceal_texts(p: &Preview, bid: BufferId) -> Vec<String> {
    p.conceals(bid).into_iter().filter_map(|c| c.text).collect()
}

#[test]
fn full_sample() {
    let mut p = preview().sized(60, 32);
    let bid = p.open("a.md", SAMPLE);
    seek_to_line(&mut p.ed, last_line(SAMPLE));
    p.render();
    // `apple` and `Qty` set the widths: 5 and 3.
    assert!(conceal_texts(&p, bid).contains(&"├───────┼─────┤".to_owned()));
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn cursor_inside_a_table_reveals_the_whole_table() {
    let mut p = preview().sized(40, 12);
    // "Intro\n" 0..6, "\n" 6, the table on lines 2..=5, "\n" 47, "Outro\n".
    let text = "Intro\n\n| a | b |\n|---|---|\n| c | d |\n| e | f |\n\nOutro\n";
    let bid = p.open("a.md", text);
    seek_to_line(&mut p.ed, 5);
    p.render();
    assert!(
        p.conceals(bid)
            .contains(&edge(6, "┌───┬───┐").revealing(7, 47)),
        "the table's conceals are set, revealing over the table"
    );
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn wide_table_under_soft_wrap() {
    let mut p = preview().sized(40, 16);
    let text = "\n| a long first cell of text | a second cell that is long |\n|---|---|\n| x | y |\n\nend\n";
    let bid = p.open("a.md", text);
    pin_wrap(&mut p.ed, WrapMode::Soft { width: 0 });
    seek_to_line(&mut p.ed, last_line(text));
    p.render();
    // The columns are 25 and 26 wide.
    let rule = format!("├{}┼{}┤", "─".repeat(27), "─".repeat(28));
    assert!(conceal_texts(&p, bid).contains(&rule));
    insta::assert_snapshot!(p.snapshot());
}

/// The visible range follows the wrapped layout the preview's own conceals
/// shape, so a render that changes them must reach a range and conceals
/// that one more frame leaves as they are.
#[test]
fn a_wrapped_view_settles() {
    let mut p = preview().sized(40, 12);
    let paragraph = "some **bold** words and `code` ".repeat(4);
    let text = format!("# Title\n\n{paragraph}\n\n").repeat(20);
    let bid = p.open("a.md", &text);
    pin_wrap(&mut p.ed, WrapMode::Soft { width: 0 });
    let pid = p.ed.view.focused_pane();
    p.render();
    let settled = (visible_lines(&p.ed, pid), p.conceals(bid));

    p.frame();
    p.wait();

    assert_eq!((visible_lines(&p.ed, pid), p.conceals(bid)), settled);
}

/// A table whose first row would sit on the pane's last row, under the
/// empty line its top border is drawn on. The border is wider than the pane,
/// so its line takes a second row and pushes the row off screen: the border
/// is drawn whether or not the row is on screen.
#[test]
fn a_wide_table_below_the_last_row_keeps_its_top_border() {
    const BORDER: usize = 9;
    let mut p = preview().sized(40, 12);
    let rows = "| a long first cell of text | a second cell that is long |\n|---|---|\n| x | y |\n";
    let text = format!("{}## Docs\n\n{rows}", "x\n".repeat(BORDER - 1));
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    p.render();
    let settled = (visible_lines(&p.ed, pid), p.conceals(bid));
    assert_eq!(
        settled.0,
        0..BORDER + 1,
        "premise: the border's line ends the view"
    );
    let at = line_starts(&text)[BORDER];
    assert!(
        settled.1.iter().any(|c| c.start == at),
        "the top border is set"
    );

    p.frame();
    p.wait();

    assert_eq!((visible_lines(&p.ed, pid), p.conceals(bid)), settled);
}

/// A jump lands under a table that draws raw until the debounced render.
/// Drawn, its short rows are padded to its long row and wrap, so the cursor's
/// line moves down. A handler that runs after the plugin's reads the pane's
/// lines before the next frame, as `core:colorizer`'s does, and the view
/// still follows the cursor.
#[test]
fn a_viewport_read_after_the_render_keeps_the_cursor_in_view() {
    const HEIGHT: u16 = 21;
    let mut p = preview().sized(40, HEIGHT);
    let table = "| a | b |\n|---|---|\n| x | y |\n| x | y |\n| x | y |\n\
                 | a long first cell of text | a second cell that is long |\n";
    let text = format!("{}\n{table}\n{}end\n", "x\n".repeat(30), "y\n".repeat(4));
    p.open("a.md", &text);
    pin_wrap(&mut p.ed, WrapMode::Soft { width: 0 });
    p.render();
    run(
        &mut p.ed,
        p.tmp.path(),
        "(register-hook! 'on-viewport-changed (lambda (pane range headers) (pane-viewport-range pane)))",
    );

    seek_to_line(&mut p.ed, last_line(&text));
    p.frame();
    p.wait();
    let (_, row) = frame(&mut p.ed, 40, HEIGHT)
        .cursor_content_pos
        .expect("the cursor is on screen");

    // The pane is the frame less its statusline row, and the cursor keeps
    // the default scroll margin of 3 rows below it.
    assert_eq!(row, HEIGHT - 1 - 1 - 3);
    assert_eq!(error_log(&p.ed), Vec::<String>::new());
}

/// Two tables of long rows under `##` headings.
const HEADED_TABLES: &str = r#"# core:lsp-install
## Commands

| Command | Effect |
|---|---|
| `:lsp-install [name\|lang]` | Install a seeded server by name, or a language's first server. No argument means the buffer's language. A server already at the seeded version is only registered |
| `:lsp-uninstall <name>` | Unregister a server and delete its install directory. Completes every server on disk, orphans included |
| `:lsp-catalog` | Show every seeded server with its languages and its install status or blocker |
| `lsp-install/install-server` | Install `name` over its existing install. `:lsp-install` defers a reinstall to it so the running client has stopped first |

## Documentation

| Doc | Covers |
|---|---|
| [`docs/architecture.md`](docs/architecture.md) | File layout, the contract with `core:lsp`, install folders and receipts, the registration scan, the install lock |
| [`docs/catalogs.md`](docs/catalogs.md) | The generated catalogs, their record formats, how they are generated, the Mason pin |
| [`docs/install.md`](docs/install.md) | The install pipeline, blockers, verifying and unpacking, toolchain installs, the commands, the discovery hint |

The wider rationale (why two pins, why receipts) is in `docs/LSP-INSTALL.md` in the
repository.
"#;

/// The cursor on the last line puts the second table's last row on the top
/// row, under the two header rows. Concealed, that row is padded to the
/// table's width and wraps, so it decides which line the body starts at, and
/// every render must draw it the same way.
#[test]
fn a_table_row_under_the_header_rows_settles() {
    const UNDER_HEADERS: usize = 16;
    let mut p = preview().sized(145, 9);
    let bid = p.open("a.md", HEADED_TABLES);
    let pid = p.ed.view.focused_pane();
    p.render();
    keys(&mut p.ed, "ge");
    p.render();
    assert_eq!(
        p.ed.pane_viewport(pid).top().line.index(),
        UNDER_HEADERS,
        "premise: the table's last row is on the top row"
    );
    let settled = (visible_lines(&p.ed, pid), p.conceals(bid));

    p.frame();
    p.wait();

    assert_eq!((visible_lines(&p.ed, pid), p.conceals(bid)), settled);
}

/// A code block between two lines of text.
const CODE: &str = "Text\n\n```rust\nfn main() {\n}\n```\n\nend\n";

#[test]
fn code_block_with_the_cursor_outside() {
    let mut p = preview().sized(30, 12);
    p.open("a.md", CODE);
    seek_to_line(&mut p.ed, last_line(CODE));
    p.render();
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn code_block_with_the_cursor_inside() {
    let mut p = preview().sized(30, 12);
    p.open("a.md", CODE);
    seek_to_line(&mut p.ed, 3);
    p.render();
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn unicode_table_cells() {
    let mut p = preview().sized(40, 12);
    let text = "\n| 漢字 | e\u{301} |\n|---|---|\n| a | bb |\n| 🎉 | ä |\n\nend\n";
    let bid = p.open("a.md", text);
    seek_to_line(&mut p.ed, last_line(text));
    p.render();
    // `漢字` and the emoji's columns: 4 and 2 wide.
    assert!(conceal_texts(&p, bid).contains(&"├──────┼────┤".to_owned()));
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn closed_section_fold_and_closed_fenced_block_fold() {
    let mut p = preview().sized(30, 10);
    // `# One`'s section on lines 0..=3, the fence on lines 5..=8 inside
    // `# Two`'s, `end` on line 10.
    let text = "# One\na\nb\n\n# Two\n```sh\nx\ny\n```\n\nend\n";
    p.open("a.md", text);
    p.render();
    seek_to_line(&mut p.ed, 0);
    keys(&mut p.ed, "zc");
    seek_to_line(&mut p.ed, 5);
    keys(&mut p.ed, "zc");
    seek_to_line(&mut p.ed, 10);
    p.render();
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn heading_as_a_sticky_header_row() {
    let mut p = preview().sized(30, 10);
    let text = format!("# Head\n{}", "x\n".repeat(40));
    p.open("a.md", &text);
    seek_to_line(&mut p.ed, 30);
    p.render();
    insta::assert_snapshot!(p.snapshot());
}

/// A heading far above the top line keeps its inline formatting in its
/// header row.
#[test]
fn heading_with_a_code_span_as_a_sticky_header_row() {
    let mut p = preview().sized(30, 10);
    let text = format!("## `foo` bar\n{}", "x\n".repeat(40));
    p.open("a.md", &text);
    seek_to_line(&mut p.ed, 30);
    p.render();
    insta::assert_snapshot!(p.snapshot());
}

/// A code block ending right above a heading drawn in a header row, far
/// above the pane's body: no row shows the block, so it is not drawn.
#[test]
fn a_header_row_fetches_no_line_above_its_heading() {
    let mut p = preview().sized(30, 10);
    let fence = "```\ncode\n```\n";
    let text = format!("{fence}## heading\n{}", "x\n".repeat(40));
    let bid = p.open("a.md", &text);
    seek_to_line(&mut p.ed, 30);
    p.render();
    let pid = p.ed.view.focused_pane();
    assert_eq!(
        super::super::scope_headers::drawn_lines(&mut p.ed, pid, 1),
        [3],
        "premise: the heading is drawn in a header row"
    );

    let heading_start = fence.chars().count();
    assert_eq!(
        p.conceal_starts(bid)
            .into_iter()
            .filter(|&start| start < heading_start)
            .collect::<Vec<_>>(),
        Vec::<usize>::new()
    );
    assert_eq!(
        p.bands(bid)
            .into_iter()
            .filter(|(line, _)| *line < 3)
            .collect::<Vec<_>>(),
        Vec::<(usize, String)>::new()
    );
}

/// A wrapping heading with an inlay hint, a table with EOL text on its last
/// row, a code block with a virtual line above it, and a closed section,
/// the cursor on `cursor_line` (`end` is line 9).
fn decorated_sample(cursor_line: usize) -> Preview {
    let mut p = preview().sized(40, 18);
    let text = "# A heading long enough to wrap past the edge\n\n| a | b |\n|---|---|\n| c | d |\n\n```sh\necho hi\n```\nend\n\n# Folded\nhidden\n";
    let bid = p.open("a.md", text);
    pin_wrap(&mut p.ed, WrapMode::Soft { width: 0 });
    p.render();
    seek_to_line(&mut p.ed, 11);
    keys(&mut p.ed, "zc");
    let decorations = &mut p.ed.state.config.decorations;
    decorations.set_inlay_hints(
        "test".to_owned(),
        bid,
        vec![InlayHintEntry {
            pos: co(10),
            text: ": hint".into(),
            side: hume_core::Side::After,
        }],
    );
    let warning = p.ed.view.registry.intern("diagnostic.warning");
    let decorations = &mut p.ed.state.config.decorations;
    decorations.set_eol_text(
        "test".to_owned(),
        bid,
        vec![EolTextEntry {
            line: ContentLine::new(4),
            text: "eol".into(),
            scope: warning,
            hide_on_insert_line: false,
        }],
    );
    decorations.set_virtual_lines(
        "test".to_owned(),
        bid,
        vec![VirtualLineEntry {
            line: ContentLine::new(6),
            content: hume_rope::spanned::SpannedText::plain("virtual".to_owned()),
            side: hume_core::Side::Before,
            scope: warning,
        }],
    );
    seek_to_line(&mut p.ed, cursor_line);
    p.render();
    assert!(
        conceal_texts(&p, bid).contains(&"├───┼───┤".to_owned()),
        "the table renders"
    );
    p
}

#[test]
fn conceals_beside_other_decorations_under_soft_wrap() {
    let mut p = decorated_sample(9);
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn conceals_beside_other_decorations_with_the_cursor_on_the_heading() {
    let mut p = decorated_sample(0);
    insta::assert_snapshot!(p.snapshot());
}

// ── Popups ───────────────────────────────────────────────────────────────

/// A popup's Markdown: a heading, emphasis, a list, a code block and a
/// table.
const POPUP: &str = "# Title\n\nSome *emphasis* and `code`.\n\n- one\n- two\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| c | d |";

impl Preview {
    /// Shows `text` as a markdown popup docked at the bottom of the screen,
    /// from a typed command.
    fn popup_show(&mut self, text: &str) {
        run(
            &mut self.ed,
            self.tmp.path(),
            &format!(
                r#"(define-typed-command! "go" "" (lambda (pane)
                     (popup-show! pane {text:?} #:lang "markdown" #:anchor 'bottom)))"#
            ),
        );
        type_cmd(&mut self.ed, ":go");
    }

    /// The docked popup's rows.
    fn popup_rows(&self) -> Vec<String> {
        self.ed
            .state
            .views
            .popup_band
            .read()
            .as_ref()
            .map(|rows| rows.lines.texts())
            .expect("the popup shows")
    }
}

#[test]
fn a_markdown_popup_draws_without_its_syntax() {
    let mut p = preview().sized(40, 50);
    p.popup_show(POPUP);
    p.frame();
    assert_eq!(error_log(&p.ed), Vec::<String>::new());
    insta::assert_snapshot!(p.snapshot());
}

#[test]
fn a_popup_activates_the_plugin_with_no_markdown_buffer_open() {
    let mut p = preview();
    assert_eq!(
        p.ed.scripting
            .as_ref()
            .expect("the host is installed")
            .activation_formatter_plugins("markdown")
            .len(),
        1,
        "no markdown buffer has activated the plugin"
    );
    p.popup_show("# a");
    p.frame();
    assert_eq!(p.popup_rows(), ["⠈▌ a"]);
    assert_eq!(error_log(&p.ed), Vec::<String>::new());
}

#[test]
fn the_completion_documentation_box_draws_markdown_without_its_syntax() {
    let mut p = preview();
    run(
        &mut p.ed,
        p.tmp.path(),
        &completion_source(
            "test",
            r#"(list (hashmap (make-default-comparator) "label" "foo" "documentation" (hashmap (make-default-comparator) "kind" "markdown" "value" "**bold** text")))"#,
            "",
        ),
    );
    p.ed.feed_key(key('i'));
    p.ed.feed_key(key_ctrl(' '));
    p.ed.settle();
    p.frame();
    let rows =
        p.ed.state
            .views
            .completion_doc
            .read()
            .as_ref()
            .map(|state| state.rows.lines.texts())
            .expect("the documentation box shows");
    assert_eq!(rows, ["bold text"]);
    assert_eq!(error_log(&p.ed), Vec::<String>::new());
}

mod follow_link;
mod headings;
mod lifecycle;
mod link_paste;
mod link_paths;
mod lists;
mod render_blocks;
mod render_inline;
mod render_tables;
mod render_viewport;
mod styles;
mod table_moves;
mod tables;
mod tasks;
mod with_paths;
mod without_paths;
