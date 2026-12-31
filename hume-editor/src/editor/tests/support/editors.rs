//! Building an editor for a test.

use std::path::PathBuf;
use std::sync::Arc;

use hume_core::{BufferId, PaneId};
use hume_editing::selection::SelectionSet;
use hume_editing::text::BufferText;
use hume_engine::pipeline::EngineView;
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_platform::wake::no_op_wake;
use hume_treesitter::parse_worker::InlineParseBackend;
use test_fixtures::testing::parse_state;

use super::{pin_no_wrap, process_dirs, sels_at, temp_file};
use crate::editor::buffer::store::BufferStore;
use crate::editor::buffer::{NewBuffer, ViewLabel};
use crate::editor::pane_state::PaneView;
use crate::editor::search::SearchPattern;
use crate::editor::settings::EditorSettings;
use crate::editor::{Editor, EditorState, Mode};

/// The working directory a test editor starts in: the test binary's own.
pub(crate) fn test_cwd() -> AbsolutePath {
    AbsolutePath::current_dir().expect("current_dir")
}

/// Every setting at its default, for an editor started in [`test_cwd`].
pub(crate) fn default_settings() -> EditorSettings {
    EditorSettings::new(&test_cwd())
}

/// `Editor::open(path, ..)` with no-op wakeup and no resolved directories,
/// a relative `path` joined onto [`test_cwd`].
pub(in crate::editor::tests) fn open_headless(path: Option<PathBuf>) -> Editor {
    Editor::open(
        path.map(|path| AbsolutePath::from_path(&path, &test_cwd()).expect("a usable test path")),
        crate::editor::run::HEADLESS_TERMINAL,
        no_op_wake(),
        Dirs::none(),
        test_cwd(),
    )
    .expect("open")
}

/// The editor `hume <args>` starts in `cwd` with `dirs` and `config`, not
/// yet settled.
pub(in crate::editor::tests) fn start_headless(
    args: &[impl AsRef<std::path::Path>],
    cwd: &AbsolutePath,
    dirs: Dirs,
    config: crate::cli::ConfigSource,
) -> Editor {
    let files: Vec<_> = args
        .iter()
        .map(|arg| crate::cli::parse_file_arg(arg.as_ref(), cwd).expect("a usable file argument"))
        .collect();
    Editor::start(
        &files,
        crate::editor::Driver::Headless,
        dirs,
        config,
        cwd.clone(),
    )
    .expect("start")
}

/// Build an Editor pre-loaded with the given state string (same DSL as other tests).
pub(in crate::editor::tests) fn editor_from(input: &str) -> Editor {
    let (text, sels) = parse_state(input);
    Editor::for_testing_with(test_fixtures::testing::state(text, sels))
}

/// Build a kitty-protocol-enabled editor for testing Ctrl-motion bindings.
/// Mirrors interactive kitty mode: sets the flag AND installs the kitty-only
/// default keybinds that `Keymap::default()` omits.
pub(in crate::editor::tests) fn editor_from_kitty(input: &str) -> Editor {
    let mut ed = editor_from(input);
    ed.set_kitty_support(true);
    ed
}

/// An editor whose panes were sized by one frame at 80×25.
pub(in crate::editor::tests) fn sized_editor(text: &str) -> Editor {
    let mut ed = editor_from(text);
    ed.resize_terminal(80, 25);
    ed
}

/// `editor_from`'s twin for tests that supply raw content plus a cursor
/// offset rather than the marker DSL, with wrapping pinned off.
pub(in crate::editor::tests) fn unwrapped_editor(content: &str, head: usize) -> Editor {
    let text = BufferText::from(content);
    let sels = sels_at(&text, &[(head, head)], 0);
    let mut ed = Editor::for_testing_with(test_fixtures::testing::state(text, sels));
    pin_no_wrap(&mut ed);
    ed
}

/// `editor_from`'s sibling for `statusline::tests`, which needs a
/// language-tagged buffer but has no reason to reach `Buffer::language` or
/// `Editor::doc_mut`'s unrestricted `&mut Buffer` directly. Those stay
/// `pub(in crate::editor)`, and this narrow, purpose-built fixture is the
/// only thing `statusline::tests` imports across the subtree boundary.
pub(crate) fn editor_with_language(content: &str, lang_name: &str) -> Editor {
    let text = BufferText::from(content);
    let sels = sels_at(&text, &[(0, 0)], 0);
    let mut ed = Editor::for_testing_with(test_fixtures::testing::state(text, sels));
    let lang = ed.state.config.languages.intern(lang_name);
    ed.doc_mut().language = Some(lang);
    ed
}

/// The label `[name]`, for a `name` known to be accepted.
pub(in crate::editor::tests) fn view_label(name: &str) -> ViewLabel {
    ViewLabel::named(name).expect("view name")
}

/// `statusline::tests`' other cross-boundary shape: a read-only view
/// buffer, without handing that suite `NewBuffer` itself.
pub(crate) fn editor_with_read_only_view(content: &str, name: &str) -> Editor {
    Editor::for_testing_on(NewBuffer::View {
        text: BufferText::from(content),
        label: view_label(name),
    })
}

/// An editor on a read-only view buffer holding `initial`'s text, its pane
/// on `initial`'s selections.
pub(in crate::editor::tests) fn read_only_editor_from(initial: &str) -> Editor {
    let (text, sels) = parse_state(initial);
    let label = view_label("view");
    Editor::for_testing_on(NewBuffer::View { text, label }).seeded(sels)
}

/// `statusline::tests`' third cross-boundary shape: a buffer with an
/// explicit path, without handing that suite `NewBuffer` itself.
pub(crate) fn editor_with_path(content: &str, path: impl AsRef<std::path::Path>) -> Editor {
    let text = BufferText::from(content);
    let sels = sels_at(&text, &[(0, 0)], 0);
    Editor::for_testing_file(
        test_fixtures::testing::state(text, sels),
        crate::editor::buffer::BufferFile::at(path),
    )
}

/// `statusline::tests`' fourth cross-boundary shape: the second scratch
/// buffer of the session, opened by `:new` and focused.
pub(crate) fn editor_on_a_second_scratch() -> Editor {
    let mut ed = editor_from("-[h]>ello\n");
    ed.execute_typed("new", None)
        .expect(":new opens a scratch buffer");
    ed
}

/// Write `file_content` to a temp file, return an editor pointing at it.
///
/// The buffer's typed path is the raw tempfile path, its resolved path the
/// canonical one.
pub(in crate::editor::tests) fn editor_with_file(
    initial_state: &str,
    file_content: &str,
) -> (Editor, tempfile::TempPath) {
    let (path, tmp_path) = temp_file(file_content);
    let (text, sels) = parse_state(initial_state);
    let ed = Editor::for_testing_file(
        test_fixtures::testing::state(text, sels),
        crate::editor::buffer::BufferFile::on_disk_at(path),
    );
    (ed, tmp_path)
}

/// Build a 20-line buffer with the cursor on a given line for jump list tests.
pub(in crate::editor::tests) fn jump_editor(cursor_line: usize) -> Editor {
    let content: String = (0..20).map(|i| format!("line {i}\n")).collect();
    let text = BufferText::from(content.as_str());
    let pos = text.line_to_char(hume_rope::line::RopeyLine::new(cursor_line));
    let sels = sels_at(&text, &[(pos.index(), pos.index())], 0);
    let doc = test_fixtures::testing::state(text, sels);
    Editor::for_testing_with(doc)
}

// proptest requires `Debug` on strategy values; this minimal impl satisfies it.
impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Editor(buf={:?}, mode={:?})",
            self.doc().text().to_string(),
            self.state.mode()
        )
    }
}

impl Editor {
    /// Split the focused pane on `direction` with a new pane viewing `bid`,
    /// as a plain split does, and return the new pane. Focus stays where it
    /// was. Panics when the split does not fit.
    pub(in crate::editor) fn split_onto(
        &mut self,
        bid: BufferId,
        direction: hume_engine::pipeline::Direction,
    ) -> PaneId {
        crate::editor::commands::open_pane_in_layout(
            &mut self.state,
            &mut self.view,
            direction,
            None,
            |_, _| Ok::<_, hume_engine::pipeline::SplitTooSmall>(bid),
        )
        .expect("the split fits")
    }

    /// [`Self::for_testing`] on `state`'s text, the pane starting on
    /// `state`'s selections.
    pub(crate) fn for_testing_with(state: hume_editing::state::EditState) -> Self {
        Self::for_testing(state.text().clone()).seeded(state.into_selections())
    }

    /// [`Self::for_testing_with`] on a buffer bound to `file`, as opening the
    /// file makes one.
    pub(in crate::editor) fn for_testing_file(
        state: hume_editing::state::EditState,
        file: crate::editor::buffer::BufferFile,
    ) -> Self {
        Self::for_testing_on(NewBuffer::File {
            text: state.text().clone(),
            file,
            pending_dump: None,
        })
        .seeded(state.into_selections())
    }

    pub(in crate::editor::tests) fn seeded(mut self, sels: SelectionSet) -> Self {
        let bid = self.focused_buffer_id();
        self.seed_selections(bid, sels);
        self
    }

    /// Start the focused pane on `sels` for `bid`, as though it had first
    /// shown `bid` on them.
    pub(crate) fn seed_selections(&mut self, bid: BufferId, sels: SelectionSet) {
        let pid = self.view.focused_pane();
        crate::editor::pane_state::ensure(
            &mut self.state.panes.entries,
            &self.state.buffers,
            &self.view.panes,
            pid,
            bid,
        )
        .seed_selections(sels);
    }

    /// Construct a minimal `Editor` on a scratch buffer holding `text`, made
    /// in the editor's own store as startup makes one.
    ///
    /// Only the buffer and `view` are meaningful. All other fields are set to
    /// sensible defaults (Normal mode, default colors, no file path, etc.).
    /// Use the builder methods below to override specific fields.
    pub(crate) fn for_testing(text: BufferText) -> Self {
        Self::for_testing_on(NewBuffer::Scratch(text))
    }

    /// [`Self::for_testing`] on the buffer `new` describes.
    pub(in crate::editor) fn for_testing_on(new: NewBuffer) -> Self {
        let theme = crate::editor::theme::fallback_theme();
        let (mut engine_view, focus_key) =
            EngineView::new(theme, crate::editor::run::HEADLESS_TERMINAL);
        let (views, tabline_view) = crate::editor::run::register_chrome(&mut engine_view);
        let buffer_id = engine_view.buffers.insert(());
        let settings = default_settings();
        let history_capacity = settings.prompt_history_levels;

        let clock = crate::editor::clock::Clock::default();
        let mut buffers = BufferStore::new(clock.clone());
        buffers.open(buffer_id, new);
        let mut panes = PaneView::default();
        let unattached = panes.open(
            &mut engine_view,
            buffer_id,
            buffers.get_mut(buffer_id),
            settings.jump_list_capacity,
            crate::editor::pane_state::PaneChrome::Bare,
        );
        let focus = crate::editor::focus::Focus::new(&mut engine_view, focus_key, unattached);
        let (wake, detached) = crate::editor::pipe_run::Detached::pair();

        Self {
            state: EditorState {
                wake,
                buffers,
                clock,
                lsp: crate::editor::lsp::LspState::new_inline(),
                trust: crate::editor::trust::FolderTrust::of_everything(),
                settings,
                panes,
                history: crate::editor::minibuf::history::HistoryStore::new(history_capacity),
                views,
                tabline_view,
                dirs: process_dirs(),
                ..EditorState::base(
                    focus,
                    AbsolutePath::rooted(std::env::temp_dir()),
                    Box::new(InlineParseBackend::new()),
                )
            },
            view: engine_view,
            scripting: None,
            config_source: crate::cli::ConfigSource::Default,
            timers: crate::editor::timer_bridge::Timers::new(),
            viewport_debounce: rustc_hash::FxHashMap::default(),
            diagnostic_pull_debounce: rustc_hash::FxHashMap::default(),
            last_shown_lines: rustc_hash::FxHashMap::default(),
            tui: crate::editor::tui::Tui::Off,
            applied_mouse_mode: None,
            applied_cwd: None,
            startup_positions: Vec::new(),
            keeps_session: false,
            detached: Some(detached),
            input_backlog: std::collections::VecDeque::new(),
            inline_wait_console: None,
        }
    }

    pub(in crate::editor) fn with_search_regex(mut self, pattern: &str) -> Self {
        if let Ok(regex) = regex_cursor::engines::meta::Regex::new(pattern) {
            let bid = self.focused_buffer_id();
            self.state.buffers.get_mut(bid).search_pattern = Some(SearchPattern {
                regex: Arc::new(regex),
                pattern_str: pattern.to_string(),
            });
        }
        self.sync_search_cache();
        self
    }

    // ── Pane choke-points (test-only) ─────────────────────────────────────────

    /// Switch focus to `target`.
    ///
    /// Precondition: editor must be in Normal mode. Test-only shortcut, not
    /// `focus_pane`. This moves focus directly for tests that only need
    /// `mode()` to read Normal at the call site, skipping the production
    /// focus-change side effects (`focus_pane`'s own Insert-exit handling).
    pub(in crate::editor) fn switch_focused_pane(&mut self, target: PaneId) {
        debug_assert!(
            self.state.mode() == Mode::Normal,
            "focus-switch must only happen in Normal mode, got {:?}",
            self.state.mode(),
        );
        self.state.focus.set_for_test(&mut self.view, target);
    }

    /// Read-only accessor used by tests to inspect any pane's selections.
    pub(in crate::editor) fn selections_for(
        &self,
        pane: PaneId,
        buf: BufferId,
    ) -> Option<&hume_editing::selection::SelectionSet> {
        self.state
            .panes
            .buffer_state(pane, buf)
            .map(|s| s.selections())
    }
}
