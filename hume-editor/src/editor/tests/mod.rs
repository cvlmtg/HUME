// Shared imports and harness helpers used by all test submodules.
// Each submodule does `use super::*;` to access these.

use hume_ops::register::Pieces;
use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;
use hume_platform::wake::no_op_wake;
use hume_scripting::host::{CommandDispatch, NativeCall, UiWrites};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use crate::editor::EditorState;
use crate::editor::buffer::ReplaceSource;
use crate::editor::buffer::store::BufferStore;
use crate::editor::buffer::{NewBuffer, ViewLabel};
use crate::editor::commands::FocusedPane;
use crate::editor::completion::CommandLineHelp;
use crate::editor::minibuf::history::HistoryKind;
use crate::editor::pane_state::PaneView;
use crate::editor::search::SearchPattern;
use crate::editor::settings::EditorSettings;
use hume_core::{BufferId, ConfigOrigin, Count, GrammarSource, PaneId, QueryFiles, Severity};
use hume_decorations::LineHighlight;
use hume_editing::selection::{EditView, SelectionSet};
use hume_editing::text::BufferText;
use hume_engine::pipeline::EngineView;
use hume_engine::types::ScopeId;
use hume_scripting::CanonicalKey;
use hume_treesitter::parse_worker::InlineParseBackend;
use hume_treesitter::registry::{GrammarBundle, LanguageId};
use termina::event::{
    Event as TerminalEvent, KeyCode, KeyEvent, Modifiers, MouseButton, MouseEvent, MouseEventKind,
};
use test_fixtures::testing::{parse_state, serialize_state};

use super::{Editor, Mode};

// ── Harness ───────────────────────────────────────────────────────────────────

/// Build an Editor pre-loaded with the given state string (same DSL as other tests).
fn editor_from(input: &str) -> Editor {
    let (text, sels) = parse_state(input);
    Editor::for_testing_with(test_fixtures::testing::state(text, sels))
}

/// A scripting host on the clock, the directories and the grammar-library
/// wait of `ed`, as `Editor::load_config` builds one.
fn new_host(ed: &Editor) -> hume_scripting::SchemeHost {
    hume_scripting::SchemeHost::new(
        ed.state.clock.clone(),
        &ed.state.dirs,
        &ed.state.library_wait,
    )
}

use crate::testing::script_host as bare_host;

/// Evaluates `src` on `ed`'s scripting host, or a new one when it has none,
/// and installs the host as `ed.scripting`. [`TEST_PRELUDE`] is defined
/// first, on the source's first line.
///
/// Not a fit for a test that needs `live_host!`'s LSP/timer access instead of
/// a bare `EditorHostImpl`, or one that inspects `eval_source`'s `Result`
/// itself rather than treating a failed eval as a test-harness bug.
fn attach_script(ed: &mut Editor, src: &str) {
    let mut host = editor_host(ed);
    let mut init_host = crate::editor::host_impl::EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.eval_source(&format!("{TEST_PRELUDE} {src}"), &mut init_host)
        .expect("the test's script source must evaluate");
    ed.scripting = Some(host);
    activate_asked(ed);
}

/// An editor over `initial_state` with the script commands `source` defines.
fn editor_with_script(initial_state: &str, source: &str) -> Editor {
    let mut ed = editor_from(initial_state);
    attach_script(&mut ed, source);
    ed
}

/// Whether the next key will be read as a character or a label letter, for
/// a command or a script callback.
fn reading_key(ed: &Editor) -> bool {
    ed.state
        .input
        .find::<crate::editor::input_stack::KeyReadLayer>()
        .is_some()
}

/// The working directory a test editor starts in: the test binary's own.
pub(crate) fn test_cwd() -> AbsolutePath {
    AbsolutePath::current_dir().expect("current_dir")
}

/// Every setting at its default, for an editor started in [`test_cwd`].
pub(crate) fn default_settings() -> EditorSettings {
    EditorSettings::new(&test_cwd())
}

/// Opens `path`, an absolute path, through the open funnel `:e` uses, and
/// returns its buffer.
pub(in crate::editor) fn open_path(ed: &mut Editor, path: impl AsRef<std::path::Path>) -> BufferId {
    crate::editor::buffer::lifecycle::open_or_dedup_and_notify(
        &mut ed.view,
        &mut ed.state,
        AbsolutePath::rooted(path),
    )
    .expect("the test file opens")
    .0
}

/// `Editor::open(path, ..)` with no-op wakeup and no resolved directories,
/// a relative `path` joined onto [`test_cwd`].
fn open_headless(path: Option<PathBuf>) -> Editor {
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
fn start_headless(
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

/// Build a kitty-protocol-enabled editor for testing Ctrl-motion bindings.
/// Mirrors interactive kitty mode: sets the flag AND installs the kitty-only
/// default keybinds that `Keymap::default()` omits.
fn editor_from_kitty(input: &str) -> Editor {
    let mut ed = editor_from(input);
    ed.set_kitty_support(true);
    ed
}

/// `ed`'s focused pane paired with the buffer it shows: the pane a test
/// hands a command or a pane-taking host call, as dispatch does for a key.
fn focused_pane(ed: &Editor) -> hume_core::PaneRef {
    hume_core::PaneRef::new(ed.focused_buffer_id(), ed.view.focused_pane())
}

/// The width of each of `panes` on screen.
fn widths(ed: &Editor, panes: &[PaneId]) -> Vec<u16> {
    panes.iter().map(|&p| ed.pane_size(p).width()).collect()
}

/// The height of each of `panes` on screen.
fn heights(ed: &Editor, panes: &[PaneId]) -> Vec<u16> {
    panes.iter().map(|&p| ed.pane_size(p).height()).collect()
}

/// An editor whose panes were sized by one frame at 80×25.
fn sized_editor(text: &str) -> Editor {
    let mut ed = editor_from(text);
    ed.resize_terminal(80, 25);
    ed
}

/// `a | b | c` on the 80×25 terminal, 26 columns each once the two seams
/// take theirs, focused on `b`.
fn width_split_of_three_focused_on_the_middle() -> (Editor, [PaneId; 3]) {
    let mut ed = sized_editor("-[h]>ello\n");
    let a = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let b = ed.view.focused_pane();
    ed.execute_typed("vsplit", None).unwrap();
    let c = ed.view.focused_pane();
    ed.state.focus.set_for_test(&mut ed.view, b);
    pretty_assertions::assert_eq!(widths(&ed, &[a, b, c]), vec![26, 26, 26], "setup");
    (ed, [a, b, c])
}

/// Pin the focused pane to `WrapMode::None`, so a display line is a buffer
/// line regardless of the global default, which wraps (`DEFAULT_WRAP_STYLE`,
/// `hume-engine/src/pane.rs`). Shared by every test that reasons about
/// buffer-line columns or viewport rows rather than display-line wrapping.
fn pin_no_wrap(ed: &mut Editor) {
    pin_wrap(ed, hume_engine::pane::WrapMode::None);
}

/// Pin the focused pane to `mode`, leaving no saved mode to restore.
fn pin_wrap(ed: &mut Editor, mode: hume_engine::pane::WrapMode) {
    let focused_pid = ed.view.focused_pane();
    ed.view.panes[focused_pid].set_wrap(hume_engine::pane::WrapOverride {
        mode: Some(mode),
        saved: None,
    });
}

/// `editor_from`'s twin for tests that supply raw content plus a cursor
/// offset rather than the marker DSL, with wrapping pinned off.
fn unwrapped_editor(content: &str, head: usize) -> Editor {
    let text = BufferText::from(content);
    let sels = sels_at(&text, &[(head, head)], 0);
    let mut ed = Editor::for_testing_with(test_fixtures::testing::state(text, sels));
    pin_no_wrap(&mut ed);
    ed
}

/// `n` lines, each holding its own 0-based index: a buffer whose scroll
/// tests need to reach a distant line by number without caring what the line
/// contains.
fn numbered_lines(n: usize) -> String {
    (0..n).map(|i| format!("{i}\n")).collect()
}

/// Test-only shorthand for a char offset literal. Every test in this tree
/// constructs positions from bare integers, so this is the one place that
/// wraps them into `CharOffset` rather than every call site doing it inline.
pub(crate) fn co(n: usize) -> hume_rope::offset::CharOffset {
    hume_rope::offset::CharOffset::new(n)
}

/// The cluster that starts at char `n` of `rope`. Panics when `n` is not a
/// cluster start, so a test's literal position stays the one it names.
pub(in crate::editor) fn cluster_at(
    rope: &ropey::Rope,
    n: usize,
) -> hume_rope::cluster::ClusterStart {
    let cluster = hume_rope::grapheme::snap_to_cluster(rope.slice(..), co(n))
        .expect("the char lies in the text");
    assert_eq!(
        cluster.start().offset(),
        co(n),
        "char {n} is not a cluster start"
    );
    cluster.start()
}

/// Selections of `text` from `(anchor, head)` char offsets, each a cluster
/// start, the one at `primary` primary.
pub(in crate::editor) fn sels_at(
    text: &BufferText,
    pairs: &[(usize, usize)],
    primary: usize,
) -> SelectionSet {
    let sels = pairs
        .iter()
        .map(|&(anchor, head)| test_fixtures::testing::sel(text, anchor, head))
        .collect();
    SelectionSet::new(text, sels, primary)
}

/// Replace the focused pane's selections with `(anchor, head)` char offsets
/// of its buffer's text.
pub(in crate::editor) fn select(ed: &mut Editor, pairs: &[(usize, usize)], primary: usize) {
    let sels = sels_at(ed.doc().text(), pairs, primary);
    ed.set_current_selections(sels);
}

/// Replace the focused pane's selections with the ones `marked` shows. Its
/// text must be the focused buffer's.
pub(in crate::editor) fn select_marked(ed: &mut Editor, marked: &str) {
    let (text, sels) = parse_state(marked);
    assert_eq!(
        text.to_string(),
        ed.doc().text().to_string(),
        "marked text is not the buffer's"
    );
    let view = EditView::bind(&text, &sels);
    let pairs: Vec<_> = view
        .iter()
        .map(|s| (s.anchor().offset().index(), s.head().offset().index()))
        .collect();
    select(ed, &pairs, view.primary().index());
}

/// See [`co`]: the same convenience, for a line-relative byte offset.
pub(in crate::editor) fn bc(n: usize) -> hume_rope::column::ByteCol {
    hume_rope::column::ByteCol::new(n)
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
fn view_label(name: &str) -> ViewLabel {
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
fn read_only_editor_from(initial: &str) -> Editor {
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

/// Attach the real `markdown` grammar fixture, no injections. Its callers
/// only check that top-level spans reach a popup, not fenced-code
/// injection (covered end-to-end for buffers by `injections_editor.rs`).
fn register_markdown(ed: &mut Editor) {
    ed.state
        .config
        .languages
        .register_identity("markdown", &["md"], &[], &[])
        .unwrap();
    attach_fixture_grammar(ed, "markdown", "tree_sitter_markdown");
}

/// Attach `name`'s compiled grammar fixture to `ed`, with its own
/// `highlights.scm` and no other query.
///
/// The shape ~15 grammar tests need; [`attach_fixture_grammar_with`] covers
/// the rest. Neither interns the language or sets it on a buffer, and neither
/// drains the parse worker: which of those a test wants differs
/// (some assert on the undrained state, some register an identity first), so
/// folding them in here would flatten distinctions the tests are making.
///
/// Callers are responsible for `require_grammars`: a missing fixture must
/// panic naming the fix, which is that helper's job, not this one's.
fn attach_fixture_grammar(ed: &mut Editor, name: &str, symbol: &str) -> Arc<GrammarBundle> {
    let highlights = test_fixtures::grammar_query_path(name);
    attach_fixture_grammar_with(ed, name, symbol, &QueryFiles::new(highlights))
}

/// [`attach_fixture_grammar`] for a grammar that also needs an injections or
/// textobjects query. Both attach it as the user's and return the attached
/// bundle, for the tests that compare identity across a re-attach.
fn attach_fixture_grammar_with(
    ed: &mut Editor,
    name: &str,
    symbol: &str,
    queries: &QueryFiles,
) -> Arc<GrammarBundle> {
    ed.state
        .config
        .languages
        .attach_grammar(
            name,
            &fixture_source(name, symbol, queries),
            ConfigOrigin::User,
            &mut ed.view.registry,
        )
        .unwrap_or_else(|e| panic!("attach {name} grammar: {e}"))
        .expect("a user grammar replaces any other")
}

/// [`attach_fixture_grammar`] without loading the grammar, as startup
/// registers one: it loads the first time something needs it.
fn register_fixture_grammar(ed: &mut Editor, name: &str, symbol: &str) -> LanguageId {
    let highlights = test_fixtures::grammar_query_path(name);
    register_fixture_grammar_with(ed, name, symbol, &QueryFiles::new(highlights))
}

/// [`attach_fixture_grammar_with`] without loading the grammar.
fn register_fixture_grammar_with(
    ed: &mut Editor,
    name: &str,
    symbol: &str,
    queries: &QueryFiles,
) -> LanguageId {
    ed.state
        .config
        .languages
        .register_grammar(
            name,
            fixture_source(name, symbol, queries),
            ConfigOrigin::User,
        )
        .expect("a user grammar replaces any other")
}

/// `name`'s compiled grammar fixture with `queries`.
fn fixture_source(name: &str, symbol: &str, queries: &QueryFiles) -> GrammarSource {
    GrammarSource {
        path: test_fixtures::grammar_parser_path(name),
        symbol: symbol.to_owned(),
        queries: queries.clone(),
    }
}

/// The markdown fixture's highlights with the pinned Helix injections query.
fn markdown_query_files() -> QueryFiles {
    let injections = hume_core::OptionalQuery::Injections;
    QueryFiles::new(test_fixtures::grammar_query_path("markdown")).with(
        injections,
        test_fixtures::require_helix_query("markdown", injections.file_name()),
    )
}

/// Whether `bid` has committed syntax layers.
fn has_layers(ed: &Editor, bid: BufferId) -> bool {
    ed.state
        .buffers
        .get(bid)
        .syntax
        .as_ref()
        .and_then(|syn| syn.layers())
        .is_some()
}

/// Whether `bid`'s committed syntax layers include one of the language `name`.
fn has_layer_of(ed: &Editor, bid: BufferId, name: &str) -> bool {
    let id = ed.state.config.languages.id_of(name);
    ed.state
        .buffers
        .get(bid)
        .syntax
        .as_ref()
        .and_then(|syn| syn.layers())
        .is_some_and(|layers| layers.layers.iter().any(|l| Some(l.bundle.language) == id))
}

/// Serialize the editor's current buffer + selection state.
fn state(ed: &Editor) -> String {
    serialize_state(ed.doc().text(), ed.current_selections())
}

/// `kind`'s prompt-history ring, oldest first.
fn history(ed: &Editor, kind: HistoryKind) -> Vec<String> {
    ed.state
        .history
        .get(kind)
        .entries()
        .iter()
        .cloned()
        .collect()
}

/// The events queued so far, in order.
fn queued_events(ed: &Editor) -> Vec<&crate::editor::event::EditorEvent> {
    ed.state
        .config
        .pending_work
        .iter()
        .filter_map(|w| match w {
            crate::editor::event::PendingWork::Event(e) => Some(e),
            crate::editor::event::PendingWork::Call { .. }
            | crate::editor::event::PendingWork::CommandAsKey { .. } => None,
        })
        .collect()
}

/// Replace the focused buffer's text with `text`, as restoring a crash dump
/// does, on a buffer no pipe holds and whose language closes nothing.
fn reload_from_dump(ed: &mut Editor, text: &str) {
    ed.reload_buffer_in_place(
        FocusedPane::current(&ed.view),
        ReplaceSource::Dump(BufferText::from(text)),
    )
    .expect("the buffer is not held")
    .expect_open();
}

/// Every queued `PendingWork::Call` in `pending_work`, in FIFO order,
/// ignoring the other items, for tests that assert on
/// specific queued callbacks (an `lsp-request!`/timer/prompt/menu/drawer/
/// picker callback). The proc and each held argument read back as the
/// editor's host reads them, and as the stand-ins they are in an editor
/// with no host.
fn pending_calls(
    ed: &Editor,
) -> Vec<(
    hume_scripting::ScriptValue,
    Vec<hume_scripting::ScriptValue>,
)> {
    use hume_scripting::ScriptValue;
    let read = |held: &hume_scripting::Rooted| match &ed.scripting {
        Some(host) => host.read_for_test(held),
        None => held.read_for_test(),
    };
    ed.state
        .config
        .pending_work
        .iter()
        .filter_map(|w| match w {
            crate::editor::event::PendingWork::Call { call, .. } => Some((
                read(call.proc()),
                call.args()
                    .iter()
                    .map(|arg| match arg {
                        ScriptValue::Held(held) => read(held),
                        built => built.clone(),
                    })
                    .collect(),
            )),
            crate::editor::event::PendingWork::Event(_)
            | crate::editor::event::PendingWork::CommandAsKey { .. } => None,
        })
        .collect()
}

/// `StatusElement::Custom(name)`'s rendered text for the focused buffer:
/// the render side of `(set-statusline-text! buffer name text)`.
fn custom_text(ed: &Editor, name: &str) -> String {
    let colors = crate::statusline::colors::EditorColors::default();
    let statusline = ed.statusline();
    let (text, _) = crate::statusline::render_element(
        &crate::statusline::StatusElement::Custom(name.into()),
        &statusline,
        &colors,
        "",
    );
    text.into_owned()
}

/// The open drawer's rows as it lists them, before they are cut to the
/// band's width. Every drawer assertion reads through this instead of
/// reaching into the drawer by hand. A lazy drawer's rows are rendered by a
/// frame (`frame`/`render`), so read them after one.
fn drawer_rows(ed: &Editor) -> Vec<String> {
    listed_drawer_rows(ed)
        .into_iter()
        .map(|row| row.text().to_owned())
        .collect()
}

/// [`drawer_rows`]' rows themselves.
fn listed_drawer_rows(ed: &Editor) -> Vec<hume_ui::list_row::ListRow> {
    ed.state
        .input
        .drawer()
        .expect("drawer must be open")
        .rows
        .listed()
        .into_iter()
        .map(|row| row.expect("every row is rendered").clone())
        .collect()
}

/// A `(start, end, scope, selected_scope)` char range over a list row's text.
type ExpectedSpan = (usize, usize, &'static str, Option<&'static str>);

/// A list row's own scope, and its spans.
type ExpectedRow<'a> = (Option<&'static str>, &'a [ExpectedSpan]);

/// List rows with `texts` and `rows[i]`'s scope and spans, interned in
/// `registry`.
fn expected_rows(
    registry: &mut hume_engine::theme::ScopeRegistry,
    texts: Vec<String>,
    rows: &[ExpectedRow<'_>],
) -> Vec<hume_ui::list_row::ListRow> {
    assert_eq!(texts.len(), rows.len(), "{texts:?}");
    texts
        .into_iter()
        .zip(rows)
        .map(|(text, &(scope, spans))| {
            let spans = spans
                .iter()
                .map(|&(start, end, scope, selected)| (start, end, (scope, selected)))
                .collect();
            let content = hume_rope::spanned::SpannedText::new(text, spans)
                .expect("expected spans fit their row")
                .map_payload(|(scope, selected)| hume_ui::list_row::SpanScopes {
                    scope: registry.intern(scope),
                    selected: selected.map(|selected| registry.intern(selected)),
                });
            hume_ui::list_row::ListRow::styled(content)
                .with_scope(scope.map(|scope| registry.intern(scope)))
        })
        .collect()
}

/// Asserts that the open drawer's row `i` carries `rows[i]`'s scope
/// and spans, and no other span.
fn assert_drawer_styles(ed: &mut Editor, rows: &[ExpectedRow]) {
    let listed = listed_drawer_rows(ed);
    let texts = listed.iter().map(|row| row.text().to_owned()).collect();
    assert_eq!(listed, expected_rows(&mut ed.view.registry, texts, rows));
}

/// Asserts that the open menu's row `i` carries `rows[i]`'s scope
/// and spans, and no other span.
fn assert_menu_styles(ed: &mut Editor, rows: &[ExpectedRow]) {
    let menu = ed.state.input.menu().expect("menu must be open");
    let shown: Vec<_> = menu.rows().iter().map(|row| row.main.clone()).collect();
    let texts = shown.iter().map(|row| row.text().to_owned()).collect();
    assert_eq!(shown, expected_rows(&mut ed.view.registry, texts, rows));
}

/// The text of the picker view's rows: `None` for a row not rendered yet.
fn picker_view_rows(ed: &Editor) -> Vec<Option<String>> {
    let guard = ed.state.views.picker.read();
    guard
        .as_ref()
        .expect("picker must be showing")
        .rows
        .iter()
        .map(|row| row.as_ref().map(|row| row.text().to_owned()))
        .collect()
}

/// Asserts that the picker view's row `i` carries `rows[i]`'s scope
/// and spans, and no other span.
fn assert_picker_styles(ed: &mut Editor, rows: &[ExpectedRow]) {
    let shown: Vec<_> = {
        let guard = ed.state.views.picker.read();
        let state = guard.as_ref().expect("picker must be showing");
        state
            .rows
            .iter()
            .map(|row| {
                hume_ui::list_row::ListRow::clone(row.as_ref().expect("every row is rendered"))
            })
            .collect()
    };
    let texts = shown.iter().map(|row| row.text().to_owned()).collect();
    assert_eq!(shown, expected_rows(&mut ed.view.registry, texts, rows));
}

/// The `:` line's current input, `""` when no minibuffer is open.
fn minibuf_input(ed: &Editor) -> &str {
    ed.state.minibuf().map(|mb| mb.line().text()).unwrap_or("")
}

/// Every candidate's `insert_text` in the open minibuffer completion
/// popup, in ranked order.
fn minibuf_candidates(ed: &Editor) -> Vec<String> {
    let session = ed.state.input.minibuf_completion().expect("popup open");
    (0..session.len())
        .map(|i| session.selected_item(i).unwrap().insert_text().to_owned())
        .collect()
}

/// Each menu row's label, then the text in its right-hand column.
fn row_pairs(rows: Vec<hume_ui::menu::MenuRow>) -> Vec<(String, Option<String>)> {
    rows.into_iter()
        .map(|row| (row.main.text().to_owned(), row.trailing))
        .collect()
}

/// Every row of the open minibuffer completion popup, in ranked order, as
/// [`row_pairs`].
fn minibuf_rows(ed: &Editor) -> Vec<(String, Option<String>)> {
    let session = ed.state.input.minibuf_completion().expect("popup open");
    row_pairs(session.rows_in(0..session.len()))
}

/// Menu rows as text for a snapshot, one row per line: the label, then the
/// text of its right-hand column after ` | `.
fn rows_text(rows: Vec<(String, Option<String>)>) -> String {
    rows.into_iter()
        .map(|(label, trailing)| format!("{label} | {}", trailing.unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rows of the menu the `:` line shows as it is typed, as [`row_pairs`],
/// or `None` when it shows no menu.
fn command_menu_rows(ed: &Editor) -> Option<Vec<(String, Option<String>)>> {
    match ed.state.command_line_help()? {
        CommandLineHelp::Menu { rows, .. } => Some(row_pairs(rows)),
        CommandLineHelp::Command { .. } => None,
    }
}

/// [`command_menu_rows`] as [`rows_text`].
fn command_menu_text(ed: &Editor) -> String {
    rows_text(command_menu_rows(ed).expect("the line shows the command menu"))
}

/// The last status-line message, `""` when none is set.
fn status(ed: &Editor) -> String {
    ed.state.status_msg.text().unwrap_or_default().to_owned()
}

/// The refusal of a change to `ed`'s focused buffer while it is read-only.
fn read_only_refusal(ed: &Editor) -> String {
    format!("{} is read-only", ed.doc().display_name())
}

/// Whether the message log holds an error containing `needle`.
fn has_error(ed: &Editor, needle: &str) -> bool {
    ed.state
        .message_log
        .entries()
        .any(|e| e.severity == Severity::Error && e.text.contains(needle))
}

/// Open a buffer holding `text` and switch the focused pane to it.
fn open_other_buffer(ed: &mut Editor, text: &str) -> BufferId {
    let bid = ed.open_scratch(BufferText::from(text));
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    bid
}

/// The text of every error in the message log, oldest first.
fn error_log(ed: &Editor) -> Vec<String> {
    log_at(ed, Severity::Error)
}

/// What the report of a script error names: its message, and the
/// expression it places the error at, which is the call that raised it.
/// The expression is read from the report's source line at the report's
/// column, up to the parenthesis that closes it.
fn raised(report: &str) -> (String, String) {
    placed(report).unwrap_or_else(|| panic!("the report names no place: {report}"))
}

/// Whether an error of `errors` says `message` and was raised by a call of
/// `procedure`.
fn raised_by(errors: &[String], procedure: &str, message: &str) -> bool {
    let call = format!("({procedure} ");
    errors
        .iter()
        .filter_map(|error| placed(error))
        .any(|(said, at)| said.contains(message) && at.starts_with(&call))
}

/// [`raised`], or `None` for a report that names no place.
fn placed(report: &str) -> Option<(String, String)> {
    let mut lines = report.lines();
    let message = lines.next()?;
    let (place, source) = (lines.next()?, lines.next()?);
    let column: usize = place.rsplit(':').next()?.parse().ok()?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut expression = String::new();
    for c in source.chars().skip(column - 1) {
        expression.push(c);
        match c {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '(' if !in_string => depth += 1,
            ')' if !in_string => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    Some((message.to_owned(), expression))
}

/// The text of every warning in the message log, oldest first.
fn warning_log(ed: &Editor) -> Vec<String> {
    log_at(ed, Severity::Warning)
}

/// The warnings logged that refuse something outside the editor.
fn refusals(ed: &Editor) -> Vec<String> {
    warning_log(ed)
        .into_iter()
        .filter(|warning| warning.contains("refused"))
        .collect()
}

/// Whether `call` was refused for a file of an untrusted folder in view.
fn refused(ed: &Editor, call: &str) -> bool {
    let refusal = format!("{call}: refused while a file in");
    refusals(ed).iter().any(|logged| logged.contains(&refusal))
}

/// `path`, which exists, with its symlinks resolved, as a buffer's path is.
fn canonical(path: &std::path::Path) -> AbsolutePath {
    AbsolutePath::canonicalize(path).unwrap()
}

/// `base/relative`, created with its missing parents, as the canonical path
/// a buffer's folder is.
pub(in crate::editor) fn made_folder(base: &std::path::Path, relative: &str) -> AbsolutePath {
    let folder = base.join(relative);
    std::fs::create_dir_all(&folder).unwrap();
    canonical(&folder)
}

/// Makes `folder` the root of a git repository, creating it when absent.
pub(in crate::editor) fn make_repository(folder: &std::path::Path) {
    std::fs::create_dir_all(folder.join(".git")).unwrap();
}

/// Shows `file` in the focused pane, as `:e` does, and settles.
fn view_file(ed: &mut Editor, file: &std::path::Path) {
    ed.execute_typed("e", Some(file.to_str().unwrap()))
        .expect(":e opens the file");
    ed.settle();
}

fn log_at(ed: &Editor, severity: Severity) -> Vec<String> {
    ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == severity)
        .map(|e| e.text.to_string())
        .collect()
}

/// Runs `git <args>` in `dir`, asserting success.
fn git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} in {dir:?} failed");
}

/// `git init -q` plus a local commit identity: a fresh sandbox has neither,
/// and `git commit` fails without one.
fn git_init(dir: &std::path::Path) {
    git(dir, &["init", "-q"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
}

/// Extracts and parses the `params` payload back out of a scripted
/// `publishDiagnostics` notification `Message`, for tests that call
/// `ingest_publish_diagnostics`/`dispatch_lsp_action` directly rather than
/// through `drain_lsp`'s batch loop (needed to exercise two separate ingest
/// calls in sequence (batch coalescing would otherwise collapse two
/// same-drain publishes into one before ingest ever saw the first), or to
/// republish outside the initial drain).
fn params_of(msg: hume_lsp::codec::Message) -> lsp_types::PublishDiagnosticsParams {
    match msg {
        hume_lsp::codec::Message::Notification { params, .. } => {
            serde_json::from_value(params).unwrap()
        }
        other => panic!("expected a Notification, got {other:?}"),
    }
}

/// Menu or drawer rows `items`, plain, each its own payload.
pub(in crate::editor) fn script_rows(
    items: &[&str],
) -> hume_core::NonEmpty<(hume_scripting::host::RowDisplay, hume_scripting::Rooted)> {
    let rows = items
        .iter()
        .map(|s| {
            let display = hume_scripting::host::RowDisplay {
                content: hume_rope::spanned::SpannedText::plain(s.to_string()),
                scope: None,
            };
            let payload = hume_scripting::Rooted::for_test(marker(s));
            (display, payload)
        })
        .collect();
    hume_core::NonEmpty::new(rows).expect("a test list has items")
}

/// Drawer rows `items`, already rendered, each its own payload.
pub(in crate::editor) fn drawer_items(items: &[&str]) -> hume_scripting::host::DrawerItems {
    hume_scripting::host::DrawerItems::Rows(script_rows(items))
}

/// A drawer layer over plain rows `items`, each its own payload, whose
/// `Enter` calls `on_select`.
pub(in crate::editor) fn plain_drawer(
    items: &[&str],
    on_select: hume_scripting::ScriptValue,
) -> crate::editor::input_stack::DrawerLayer {
    use crate::editor::input_stack::{DrawerLayer, DrawerRows};
    let rows = DrawerRows::script(
        drawer_items(items),
        hume_scripting::Callback::for_test(on_select),
        &mut hume_engine::theme::ScopeRegistry::new(),
    )
    .expect("an empty registry has room for every row's scopes");
    DrawerLayer::new(rows, hume_core::TruncateEnd::Tail, 0)
}

/// Opens a drawer with `items` through `EditorHostImpl`'s `UiHost` impl
/// directly (bypassing Scheme), for tests exercising the host seam's own
/// token contract. Returns the live token; panics if `drawer-show-list!` refused the
/// items or the stack read the request as stale. Neither is under test at
/// any of this helper's callers.
fn open_drawer_via_host(ed: &mut Editor, items: &[&str]) -> hume_core::HostToken {
    use crate::editor::host_impl::EditorHostImpl;

    let pane = focused_pane(ed);
    EditorHostImpl::new(&mut ed.state, &mut ed.view)
        .drawer_show_list(
            hume_scripting::host::FocusedHandle::for_test(pane),
            drawer_items(items),
            hume_scripting::Callback::for_test(hume_scripting::ScriptValue::Bool(false)),
            0,
            hume_core::TruncateEnd::Tail,
        )
        .unwrap()
        .expect("drawer-show-list! must open, not read as stale")
}

/// A picker keymap entry that runs the callback `name` marks on the selected
/// row.
fn picker_binding(key: CanonicalKey, name: &str) -> hume_scripting::host::PickerBinding {
    hume_scripting::host::PickerBinding {
        spec: name.to_string(),
        key,
        binding: hume_scripting::host::PickerProc::OnItem(hume_scripting::Callback::for_test(
            marker(name),
        )),
    }
}

/// Opens a picker over `items`, each its own payload, with `keymap` and
/// `opts`, through `picker::open_picker` directly (bypassing Scheme).
fn open_test_session(
    ed: &mut Editor,
    items: &[&str],
    keymap: Vec<hume_scripting::host::PickerBinding>,
    opts: hume_scripting::host::PickerOpts,
) {
    use crate::editor::input_stack::picker;
    let mut session =
        picker::PickerSession::new(keymap, opts, Vec::new()).expect("no key is bound twice");
    session.push(
        items
            .iter()
            .map(|s| picker::PickerItem::line((*s).to_owned()))
            .collect(),
    );
    picker::open_picker(&mut ed.state, &ed.view, session).expect("no `.` is in progress");
}

/// [`open_test_session`] with no keymap and default options.
fn open_test_picker(ed: &mut Editor, items: &[&str]) {
    open_test_session(ed, items, Vec::new(), Default::default());
}

/// Opens an empty live picker with no keymap, its query-change callback
/// the marker `"on-query-change"`, through `picker::open_picker` directly.
fn open_live_test_picker(ed: &mut Editor) {
    use crate::editor::input_stack::picker;
    let session = picker::PickerSession::new_live(
        Vec::new(),
        hume_scripting::host::LivePickerOpts {
            common: hume_scripting::host::PickerCommonOpts {
                truncate: hume_core::TruncateEnd::Head,
                ..Default::default()
            },
            on_query_change: hume_scripting::Callback::for_test(marker("on-query-change")),
        },
    )
    .expect("an empty keymap binds no key twice");
    picker::open_picker(&mut ed.state, &ed.view, session).expect("no `.` is in progress");
}

/// A Scheme completion source named `name` that answers `items` (Scheme
/// item literals, e.g. the list [`completion_labels`] builds) synchronously,
/// registered with `#:target 'buffer` plus `extra` keywords. The one shape
/// every completion test's script starts from, so the registration syntax
/// is spelled once.
fn completion_source(name: &str, items: &str, extra: &str) -> String {
    format!(
        r#"(register-completion-source! "{name}"
             (lambda (id pane prefix) (completion-emit! id {items}))
             #:target 'buffer {extra})"#
    )
}

/// The ranked labels the open Insert-mode completion menu would show, top
/// 20.
fn menu_labels(ed: &Editor) -> Vec<String> {
    ed.state
        .input
        .buffer_completion()
        .map(|s| {
            s.top(20, &ed.state.config.completion_sources)
                .iter()
                .map(|v| v.label.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Ctrl-Space, then settle so the queued script source answers.
fn trigger_completion(ed: &mut Editor) {
    ed.feed_key(key_ctrl(' '));
    ed.settle();
}

/// A Scheme list of one hashmap of `"label"` per name of `labels`.
fn completion_labels(labels: &[&str]) -> String {
    let items: Vec<String> = labels
        .iter()
        .map(|l| format!(r#"(hashmap (make-default-comparator) "label" "{l}")"#))
        .collect();
    format!("(list {})", items.join(" "))
}

/// Registers one source answering `labels` and triggers it (Ctrl-Space,
/// then settle so the queued script call answers), for a test that just
/// needs a live Insert-mode session on the focused buffer. The editor must
/// already be in Insert mode; installs a fresh scripting host.
fn open_completion_session(ed: &mut Editor, labels: &[&str]) {
    let tmp = tempfile::tempdir().unwrap();
    run(
        ed,
        tmp.path(),
        &completion_source("test", &completion_labels(labels), ""),
    );
    ed.feed_key(key_ctrl(' '));
    ed.settle();
}

/// Feed `text`'s chars one by one through `feed_key`, for typing inside
/// an already-open Insert or minibuffer session, unlike [`type_text`],
/// which enters and leaves Insert itself.
fn type_chars(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.feed_key(key(ch));
    }
}

/// A script string value, the stand-in tests use for a script's payload.
pub(in crate::editor) fn marker(name: &str) -> hume_scripting::ScriptValue {
    hume_scripting::ScriptValue::String(name.to_owned())
}

/// The text of a script value that is a string, panicking on any other kind.
pub(in crate::editor) fn payload_str(value: &hume_scripting::ScriptValue) -> &str {
    match value {
        hume_scripting::ScriptValue::String(s) => s,
        other => panic!("expected a string payload, got {other:?}"),
    }
}

/// A normal (no modifier) character key event.
pub(in crate::editor) fn key(ch: char) -> CanonicalKey {
    KeyCode::Char(ch).into()
}

fn key_esc() -> CanonicalKey {
    KeyCode::Escape.into()
}

pub(in crate::editor) fn key_ctrl(ch: char) -> CanonicalKey {
    CanonicalKey::new(KeyCode::Char(ch), Modifiers::CONTROL)
}

fn key_enter() -> CanonicalKey {
    KeyCode::Enter.into()
}

fn key_up() -> CanonicalKey {
    KeyCode::Up.into()
}

fn key_down() -> CanonicalKey {
    KeyCode::Down.into()
}

fn key_pageup() -> CanonicalKey {
    KeyCode::PageUp.into()
}

fn key_pagedown() -> CanonicalKey {
    KeyCode::PageDown.into()
}

fn key_tab() -> CanonicalKey {
    KeyCode::Tab.into()
}

fn key_shift_tab() -> CanonicalKey {
    CanonicalKey::new(KeyCode::BackTab, Modifiers::SHIFT)
}

pub(in crate::editor) fn key_backspace() -> CanonicalKey {
    KeyCode::Backspace.into()
}

fn key_delete() -> CanonicalKey {
    KeyCode::Delete.into()
}

pub(in crate::editor) fn key_left() -> CanonicalKey {
    KeyCode::Left.into()
}

pub(in crate::editor) fn key_right() -> CanonicalKey {
    KeyCode::Right.into()
}

fn key_f2() -> CanonicalKey {
    KeyCode::Function(2).into()
}

fn key_end() -> CanonicalKey {
    KeyCode::End.into()
}

/// The terminal event that reports `key` pressed.
fn terminal_key(key: CanonicalKey) -> TerminalEvent {
    TerminalEvent::Key(KeyEvent::new(key.code(), key.modifiers()))
}

/// A left-button-down mouse event at the given screen coordinates.
fn mouse_left_down(x: u16, y: u16) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

fn mouse_drag(x: u16, y: u16) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

/// A left-button-release mouse event: the tail of a gesture that began
/// before whatever's on top of the stack right now, unlike `mouse_left_down`.
fn mouse_left_up(x: u16, y: u16) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

/// A wheel-scroll event at terminal-absolute `(x, y)`. `mouse::wheel_scroll`
/// hit-tests these against the panes the last frame drew (`editor/mouse.rs`)
/// to pick which pane to scroll. `down` picks the direction, matching
/// `WheelScroll::down`.
fn mouse_wheel_at(x: u16, y: u16, down: bool) -> TerminalEvent {
    TerminalEvent::Mouse(MouseEvent {
        kind: if down {
            MouseEventKind::ScrollDown
        } else {
            MouseEventKind::ScrollUp
        },
        column: x,
        row: y,
        modifiers: Modifiers::NONE,
    })
}

/// [`mouse_wheel_at`] at `(0, 0)`. With no frame drawn it misses every pane
/// and takes `wheel_scroll`'s focused-pane fallback; after one it lands on
/// the top-left pane.
fn mouse_wheel(down: bool) -> TerminalEvent {
    mouse_wheel_at(0, 0, down)
}

/// Type a colon command into the editor via `handle_key`, going through the
/// mini-buffer path (and thus `%`/`#` expansion). Useful when testing typed
/// commands that must be verified end-to-end through the keymap dispatcher.
fn type_cmd(ed: &mut Editor, cmd: &str) {
    for ch in cmd.chars() {
        ed.feed_key(key(ch));
    }
    ed.feed_key(key_enter());
}

/// Types each character of `text` through `handle_key`.
fn keys(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.handle_key(key(ch));
    }
}

/// Types each character of `text` through `feed_event`, which settles after
/// each one as the run loop does.
fn press(ed: &mut Editor, text: &str) {
    for ch in text.chars() {
        ed.feed_event(key(ch));
    }
}

/// Bind `keys` to `command` in the global keymap's `mode` layer, as a
/// user's `bind-key!` would.
fn bind_global(ed: &mut Editor, mode: hume_core::BindMode, keys: &[CanonicalKey], command: &str) {
    ed.state
        .config
        .keymap
        .bind(mode, keys, command.into(), ConfigOrigin::User);
}

/// Bind `keys` to `command` in a keymap attached to the focused buffer.
fn bind_here(
    ed: &mut Editor,
    mode: hume_core::BindMode,
    keys: &[CanonicalKey],
    command: &'static str,
) {
    let bid = ed.focused_buffer_id();
    let local = &mut ed.state.config.local_keymaps;
    local.bind(
        "test".into(),
        mode,
        keys,
        command.into(),
        ConfigOrigin::User,
    );
    local.attach(bid, "test").expect("bound above");
}

/// Types `|command` Enter through `handle_key`, which starts a Normal-mode
/// pipe run and leaves it in flight.
fn type_pipe(ed: &mut Editor, command: &str) {
    for ch in std::iter::once('|').chain(command.chars()) {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_enter());
}

/// The command `.` would repeat now.
fn last_command(ed: &Editor) -> Option<&str> {
    ed.state.last_action().map(|a| a.command.as_ref())
}

fn text(ed: &Editor) -> String {
    ed.doc().text().to_string()
}

fn busy(ed: &Editor, bid: BufferId) -> bool {
    ed.state.buffers.get(bid).is_busy()
}

/// `type_cmd`'s twin, routed through `handle_input` (see `Editor::feed_event`)
/// instead of `feed_key`/`step`. Use when the test needs the buffer-enter
/// disk check to run on the command's own dispatch, not just its keystrokes.
fn type_cmd_event(ed: &mut Editor, cmd: &str) {
    press(ed, cmd);
    ed.feed_event(key_enter());
}

/// Run `:set <cmd>` as the `:` line runs it, returning its error. Use when
/// a test only needs the setting write's own success/error result, not the
/// end-to-end minibuffer path `type_cmd` exercises.
fn run_set(ed: &mut Editor, cmd: &str) -> Result<(), crate::editor::error::CommandError> {
    ed.execute_typed("set", Some(cmd))
}

/// Enters Insert mode, types `text` (translating `\n` to Enter, same as a
/// user pressing it), and returns to Normal mode.
fn type_text(ed: &mut Editor, text: &str) {
    ed.feed_key(key('i'));
    for ch in text.chars() {
        if ch == '\n' {
            ed.feed_key(key_enter());
        } else {
            ed.feed_key(key(ch));
        }
    }
    ed.feed_key(key_esc());
}

/// The gutter sign map synced onto pane `pid`: the read side every
/// `set-signs!`/`register-sign-source!` test asserts against.
fn pane_signs(
    ed: &Editor,
    pid: PaneId,
) -> rustc_hash::FxHashMap<
    hume_rope::line::ContentLine,
    Vec<hume_engine::builtins::sign_column::Sign>,
> {
    ed.state.panes.entries[pid].render.signs()
}

/// The highlight spans synced onto pane `pid`'s given tier (bracket, search,
/// diagnostics, or extra): the read side every highlight test asserts
/// against.
fn pane_highlights(
    ed: &Editor,
    pid: PaneId,
    tier: hume_engine::providers::HighlightTier,
) -> Vec<LineHighlight> {
    ed.state.panes.entries[pid].render.highlights(tier)
}

/// [`pane_highlights`] without their scopes, as `(line, start byte, end
/// byte)`.
fn pane_highlight_bytes(
    ed: &Editor,
    pid: PaneId,
    tier: hume_engine::providers::HighlightTier,
) -> Vec<(usize, usize, usize)> {
    pane_highlights(ed, pid, tier)
        .into_iter()
        .map(|LineHighlight { line, bytes, .. }| {
            (line.index(), bytes.start.index(), bytes.end.index())
        })
        .collect()
}

/// The highlight of bytes `start..end` of `line` in `scope`.
fn line_highlight(line: usize, start: usize, end: usize, scope: ScopeId) -> LineHighlight {
    LineHighlight {
        line: hume_rope::line::ContentLine::new(line),
        bytes: hume_rope::offset::ExclusiveRange::new(bc(start), bc(end)),
        scope,
    }
}

/// Pane `pid`'s layout key by its mirrors as the last sync left them and its
/// gutter as the models have it now.
fn mirrored_key(ed: &Editor, pid: PaneId) -> crate::editor::geometry::LayoutKey {
    let gutter = ed.state.gutter_inputs(&ed.view, pid);
    ed.state
        .drawn_layout_key(&ed.view, pid, ed.pane_size(pid), gutter)
}

/// The sign column's gutter width for pane `pid`.
fn sign_column_width(ed: &Editor, pid: PaneId) -> u8 {
    ed.state.gutter_inputs(&ed.view, pid).sign_width
}

/// Draw a frame at the terminal size `ed` last recorded, as the run loop
/// does before it reads each event: a mouse event hit-tests against the
/// layout a frame drew.
fn draw(ed: &mut Editor) {
    let area = ed.view.terminal_area();
    ed.render_to_buf(area);
}

/// Runs the write-side pipeline (`prepare_frame`) at a given terminal size,
/// needed before any test that depends on the synced view of a frame
/// (paging, scroll clamping), or on a decoration store
/// write reaching its pane-side `Arc` (signs, highlights, virtual lines):
/// `settle` runs any queued hook (e.g. `on-diagnostics-changed`) that writes
/// the store, `prepare_frame` is what syncs it into the pane's own view.
/// Returns the `RenderContext` `prepare_frame` filled. Most callers drop it,
/// but a test that needs `cursor_content_pos` back reads it off the result
/// instead of re-driving the same three calls by hand.
fn frame(ed: &mut Editor, width: u16, height: u16) -> hume_engine::pipeline::RenderContext {
    let mut ctx = hume_engine::pipeline::RenderContext::new();
    ed.resize_terminal(width, height);
    ed.settle();
    ed.prepare_frame(&mut ctx);
    ctx
}

/// The cursor's row on the next frame, `None` when it is off screen.
fn cursor_row(ed: &mut Editor, width: u16, height: u16) -> Option<u16> {
    frame(ed, width, height)
        .cursor_content_pos
        .map(|(_, row)| row)
}

/// The `hide_on_insert_line` flag of every eol-text entry stored for `bid`.
fn eol_hide_flags(ed: &Editor, bid: BufferId) -> Vec<bool> {
    ed.state
        .config
        .decorations
        .eol_text_for_buffer(bid)
        .map(|(_, e)| e.hide_on_insert_line)
        .collect()
}

/// `frame` at a fixed 80x25 default: every sign test's own frame-drive
/// step.
fn render(ed: &mut Editor) {
    frame(ed, 80, 25);
}

/// Settles until no timer is scheduled or queued and no `spawn-async!` job
/// is outstanding: every pending timer has fired and its thunk has run,
/// including timers those thunks schedule, and every job they started has
/// reported. A fixed sleep before `settle()` is too short under load and too
/// long otherwise.
///
/// The first `settle` is what schedules a timer an earlier event queued. A
/// scripted LSP reply lands one `settle` after the request that provoked it,
/// so the editor must be idle after two in a row. A request left unanswered
/// does not hold the wait, and work that never finishes fails the test after
/// 5s.
fn settle_until_idle(ed: &mut Editor) {
    let idle = |ed: &Editor| ed.timers.is_empty() && ed.state.config.async_jobs.is_empty();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        ed.settle();
        if idle(ed) {
            ed.settle();
            if idle(ed) {
                return;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "a timer or job was still pending after 5s"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A `frame` that leaves no viewport-debounce timer pending afterward, for
/// a test that seeds baseline state, then registers a real
/// `on-viewport-changed` hook and does something slow (`eval_with_real_host`
/// builds a whole interpreter from disk) before observing the *next* viewport
/// change. Plain `frame` leaves a real timer armed (`viewport_debounce_ms`,
/// default 80ms); if enough wall-clock time passes before the next drain, it
/// fires for real, reading the pane's *current* (by then transitioned)
/// state per `timer_bridge.rs`'s documented fire-site contract, and
/// double-counts whatever the test goes on to observe. Zeroing the debounce
/// and fully settling (not just draining: an unprocessed-but-queued event
/// resurfaces the same problem one layer up, in `pending_work`) retires this
/// frame's timer while nothing is registered to observe it, regardless of
/// how slow the caller's next step is.
///
/// The zeroed debounce is a permanent pin, not a save/restore: every caller
/// wants immediate-fire semantics for the rest of its body too.
fn seed_frame(ed: &mut Editor, width: u16, height: u16) {
    ed.state.settings.hook_viewport_debounce_ms = 0;
    frame(ed, width, height);
    ed.settle();
}

/// The text drawn at one grid cell. A wide glyph's continuation cell holds
/// no text of its own, so this reads it as the blank it visually is.
fn cell(buf: &hume_grid::Grid, x: u16, y: u16) -> String {
    buf.cell(x, y).unwrap().text().to_string()
}

/// Move the focused pane's primary cursor to char offset `head`.
fn set_cursor(ed: &mut Editor, head: usize) {
    select(ed, &[(head, head)], 0);
}

/// Every logged message as `(severity, text)`, oldest first.
fn log_entries(ed: &Editor) -> Vec<(Severity, &str)> {
    ed.state
        .message_log
        .entries()
        .map(|entry| (entry.severity, entry.text.as_str()))
        .collect()
}

/// The lines pane `pid` showed on the last frame.
fn visible_lines(ed: &Editor, pid: PaneId) -> std::ops::Range<usize> {
    let range = ed.last_shown_lines[&pid].1.visible;
    range.start.index()..range.end.index()
}

/// Move the focused pane's primary cursor to the start of buffer line `line`.
/// Avoids depending on a specific motion command.
fn seek_to_line(ed: &mut Editor, line: usize) {
    let head = hume_rope::lines::line_start_char(
        ed.doc().text().rope(),
        hume_rope::line::RopeyLine::new(line),
    )
    .index();
    set_cursor(ed, head);
}

/// Moves the focused pane's view to line 0 without moving the cursor, as
/// no scroll command does: each one carries the cursor along. The pane is
/// parked when that leaves its cursor outside the scroll-margin band, as
/// after a view move.
fn park_view_at_top(ed: &mut Editor) {
    let pid = ed.view.focused_pane();
    ed.pane_viewport_mut(pid)
        .seed_top_for_test(hume_engine::display_lines::DisplayLinePos::new(
            hume_rope::line::ContentLine::new(0),
            0,
        ));
    let size = ed.pane_size(pid);
    crate::editor::settle::sync_after_move(&mut ed.state, &mut ed.view, pid, size);
}

/// `name`'s already-interned `ScopeId`. Panics if a setter hasn't interned
/// it yet, so a test asserting against the wrong scope name fails loudly
/// here rather than passing on a coincidental default.
fn scope(ed: &Editor, name: &str) -> ScopeId {
    ed.view
        .registry
        .get(name)
        .unwrap_or_else(|| panic!("scope '{name}' must already be interned"))
}

/// Inverse of `scope`: the name a `ScopeId` a decoration entry carries was
/// interned under.
fn scope_name(ed: &Editor, id: ScopeId) -> &str {
    ed.view.registry.name_of(id)
}

/// `values` as text from outside the selection model: linewise when it ends
/// with a `\n`.
fn ps(values: &[&str]) -> Pieces {
    Pieces::of(values.iter().copied())
}

fn reg(ed: &Editor, name: char) -> Vec<String> {
    ed.state
        .registers
        .read(name)
        .map(|pieces| pieces.iter().map(|piece| piece.text().to_owned()).collect())
        .unwrap_or_default()
}

/// Put `text` on the clipboard as another program would: a virtual
/// clipboard holds it, and HUME has not seen it.
fn seed_clipboard(ed: &mut Editor, text: &str) {
    ed.state.clipboard.set_mock_content(text);
}

/// Push each of `entries` onto the kill ring as a one-piece entry, in order,
/// so the last one is the head.
fn seed_ring(ed: &mut Editor, entries: &[&str]) {
    for &entry in entries {
        ed.state.kill_ring.push(Pieces::of([entry]));
    }
}

/// Build a 20-line buffer with the cursor on a given line for jump list tests.
fn jump_editor(cursor_line: usize) -> Editor {
    let content: String = (0..20).map(|i| format!("line {i}\n")).collect();
    let text = BufferText::from(content.as_str());
    let pos = text.line_to_char(hume_rope::line::RopeyLine::new(cursor_line));
    let sels = sels_at(&text, &[(pos.index(), pos.index())], 0);
    let doc = test_fixtures::testing::state(text, sels);
    Editor::for_testing_with(doc)
}

/// Write `file_content` to a temp file, return an editor pointing at it.
///
/// The buffer's typed path is the raw tempfile path, its resolved path the
/// canonical one.
fn editor_with_file(initial_state: &str, file_content: &str) -> (Editor, tempfile::TempPath) {
    let (path, tmp_path) = temp_file(file_content);
    let (text, sels) = parse_state(initial_state);
    let ed = Editor::for_testing_file(
        test_fixtures::testing::state(text, sels),
        crate::editor::buffer::BufferFile::on_disk_at(path),
    );
    (ed, tmp_path)
}

/// Build a live `EditorHostImpl` borrowing `$ed`'s state/view, for direct
/// command dispatch, bypassing the keymap entirely. Calls `EditorHostImpl::
/// full`, the same constructor production dispatch uses, so the host has the
/// same shape as in production.
macro_rules! live_host {
    ($ed:ident) => {{
        crate::editor::host_impl::EditorHostImpl::full(
            &mut $ed.state,
            &mut $ed.view,
            &mut $ed.timers,
            $ed.tui.clone(),
        )
    }};
}
// Used via `live_host!()` through submodules' `use super::*;`. The
// unused_imports lint doesn't track macro re-exports used only that way.
#[allow(unused_imports)]
pub(in crate::editor) use live_host;

/// Splits the focused pane with `pane-vsplit` and returns the new pane,
/// which the split focuses. Both panes show the same buffer.
fn vsplit_focused(ed: &mut Editor) -> PaneId {
    let pane = focused_pane(ed);
    live_host!(ed)
        .run_command_sync(
            "pane-vsplit",
            pane,
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("pane-vsplit succeeds");
    ed.view.focused_pane()
}

/// Split the focused pane so B (a sibling on the same buffer) survives, then
/// close the original pane A while it's focused, leaving A's slot vacant
/// with no new pane reusing it. Returns `(pid_a, bid)`, the closed pane's own
/// id (now stale) and the buffer both panes viewed.
///
/// Shared setup for `pane_state`'s trusted-mint (`ensure`) and
/// liveness-checked (`try_ensure`) tests against a closed pane whose slot was
/// never reused, as opposed to the reused-slot case, which needs its own,
/// different setup.
pub(super) fn close_pane_leaving_slot_vacant(ed: &mut Editor) -> (PaneId, BufferId) {
    use hume_core::PaneRef;

    let pid_a = ed.view.focused_pane();
    let bid = ed.focused_buffer_id();

    vsplit_focused(ed);

    ed.state.focus.set_for_test(&mut ed.view, pid_a);
    live_host!(ed)
        .run_command_sync(
            "pane-close",
            PaneRef::new(bid, pid_a),
            NativeCall {
                count: Count::typed(1),
                ..NativeCall::default()
            },
            hume_scripting::Standing::for_test(None),
        )
        .expect("pane-close must succeed");
    assert_ne!(
        ed.view.focused_pane(),
        pid_a,
        "setup: closing A must move focus off it"
    );

    (pid_a, bid)
}

/// [`live_host!`]'s twin for the three init/activation call sites
/// (`EditorHostImpl::init`, no LSP/timer access): the test-harness mirror
/// of `init_scripting`'s own construction, so a test driving `eval_init`
/// directly gets the same `tui` shape production init does.
macro_rules! init_host {
    ($ed:ident) => {{
        crate::editor::host_impl::EditorHostImpl::init(
            &mut $ed.state,
            &mut $ed.view,
            $ed.tui.clone(),
        )
    }};
}
#[allow(unused_imports)]
pub(in crate::editor) use init_host;

// ── Test constructors ─────────────────────────────────────────────────────────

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

    fn seeded(mut self, sels: SelectionSet) -> Self {
        let bid = self.focused_buffer_id();
        self.seed_selections(bid, sels);
        self
    }

    /// Start the focused pane on `sels` for `bid`, as though it had first
    /// shown `bid` on them.
    pub(crate) fn seed_selections(&mut self, bid: BufferId, sels: SelectionSet) {
        let pid = self.view.focused_pane();
        super::pane_state::ensure(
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
        let (mut engine_view, focus_key) = EngineView::new(theme, super::run::HEADLESS_TERMINAL);
        let (views, tabline_view) = super::run::register_chrome(&mut engine_view);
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
        let focus = super::focus::Focus::new(&mut engine_view, focus_key, unattached);
        let (wake, detached) = super::pipe_run::Detached::pair();

        Self {
            state: EditorState {
                wake,
                buffers,
                clock,
                lsp: super::lsp::LspState::new_inline(),
                trust: super::trust::FolderTrust::of_everything(),
                settings,
                panes,
                history: super::minibuf::history::HistoryStore::new(history_capacity),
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
            timers: super::timer_bridge::Timers::new(),
            viewport_debounce: rustc_hash::FxHashMap::default(),
            diagnostic_pull_debounce: rustc_hash::FxHashMap::default(),
            last_shown_lines: rustc_hash::FxHashMap::default(),
            tui: super::tui::Tui::Off,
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

/// Whether the focused buffer has unsaved changes, an open Insert session's
/// included.
pub(crate) fn focused_unsaved(ed: &Editor) -> bool {
    ed.state.has_unsaved_changes(ed.focused_buffer_id())
}

/// Insert one char in the focused buffer, leaving it unsaved.
pub(crate) fn dirty_focused(ed: &mut Editor) {
    ed.handle_key(key('i'));
    ed.handle_key(key('x'));
    ed.handle_key(key_esc());
    assert!(focused_unsaved(ed), "setup: focused buffer is dirty");
}

/// A temp dir holding `foo.txt` (`disk`) and its crash dump (`dump`), each
/// only when given. Returns the dir and the path of `foo.txt`.
pub(crate) fn file_with_dump(
    disk: Option<&str>,
    dump: Option<&str>,
) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("foo.txt");
    if let Some(disk) = disk {
        std::fs::write(&path, disk).unwrap();
    }
    if let Some(dump) = dump {
        std::fs::write(crate::editor::buffer::dump_path_for(&path), dump).unwrap();
    }
    (dir, path)
}

/// A worker-thread panic as `hume-lsp`'s reader thread would raise it.
pub(crate) fn lsp_reader_panic() -> hume_platform::worker_panic::WorkerPanic {
    hume_platform::worker_panic::WorkerPanic {
        thread: "hume-lsp-reader".into(),
        location: Some("hume-lsp/src/transport.rs:150:9".into()),
        message: "bad frame".into(),
        backtrace: None,
    }
}

/// The repo's real on-disk `runtime/` directory.
fn repo_runtime_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("runtime")
}

/// A host for `ed` with the repo's `(hume prelude)` loaded as HUME loads it
/// at startup, its effects applied to `ed`.
fn prelude_host(ed: &mut Editor) -> hume_scripting::SchemeHost {
    let dirs = Dirs {
        runtime: Some(repo_runtime_dir()),
        ..ed.state.dirs.clone()
    };
    let mut host =
        hume_scripting::SchemeHost::new(ed.state.clock.clone(), &dirs, &ed.state.library_wait);
    let effects = {
        let mut ih = init_host!(ed);
        host.eval_runtime(
            hume_scripting::RuntimeFile::Library("prelude"),
            10_000,
            &mut ih,
        )
    }
    .expect("the prelude loads");
    ed.apply_script_effects(effects);
    host
}

/// No directory resolved, and the test process's own `PATH`: what a session
/// started from the test process runs programs with.
fn process_dirs() -> Dirs {
    Dirs {
        search_path: std::env::var_os("PATH"),
        ..Dirs::none()
    }
}

/// A session whose only directory is the repo's real `runtime/`, enough for
/// a read-only load of a bundled theme.
fn repo_runtime_dirs() -> Dirs {
    Dirs {
        runtime: Some(repo_runtime_dir()),
        ..Dirs::none()
    }
}

pub(crate) use hume_scripting::script_path_literal as script_path;

/// Load `init_src` into `ed`, pointing its runtime directory at the repo's
/// real `runtime/` dir (so the real shipped plugin sources and catalogs are
/// used) and its data directory at `<data_dir>/hume`.
fn load_with_init(ed: &mut Editor, data_dir: &std::path::Path, init_src: &str) {
    load_with_init_in_runtime(ed, &repo_runtime_dir(), data_dir, init_src);
}

/// [`load_with_init`] against an explicit runtime directory, for a test
/// that fabricates part of the runtime (e.g. the `core:lsp-install` source catalog).
fn load_with_init_in_runtime(
    ed: &mut Editor,
    runtime_dir: &std::path::Path,
    data_dir: &std::path::Path,
    init_src: &str,
) {
    let config_tmp = tempfile::tempdir().unwrap();
    let hume_config = config_tmp.path().join("hume");
    std::fs::create_dir_all(&hume_config).unwrap();
    std::fs::write(
        hume_config.join("init.scm"),
        format!("{TEST_PRELUDE} {init_src}"),
    )
    .unwrap();
    // `(data-dir)` is canonicalized only when the directory exists, and the
    // tests compare against `canonical_data_dir`.
    std::fs::create_dir_all(data_dir.join("hume")).unwrap();

    ed.state.dirs = Dirs {
        config: Some(hume_config),
        data: Some(data_dir.join("hume")),
        state: None,
        runtime: Some(runtime_dir.to_path_buf()),
        tmp: None,
        home: None,
        search_path: ed.state.dirs.search_path.clone(),
    };
    ed.init_scripting(ed.read_config(), &mut Default::default());
    activate_asked(ed);
    // `config_tmp` is deleted on return, so a later `:reload-config` has to
    // find no config directory rather than a dangling one.
    ed.state.dirs.config = None;
}

/// Load the real `core:plum` plugin and its `core:stdlib` dependency, with
/// `init_src` evaluated first, e.g. the `load-plugin!` lines of the plugins
/// PLUM is to manage, and `config` as `core:plum`'s `#:config`.
fn load_plum_with(
    ed: &mut Editor,
    data_dir: &std::path::Path,
    init_src: &str,
    config: Option<&str>,
) {
    load_with_init(ed, data_dir, &plum_init_source(init_src, config));
}

/// The `init.scm` [`load_plum_with`] loads.
fn plum_init_source(init_src: &str, config: Option<&str>) -> String {
    format!(
        "{init_src}\n(load-plugin! \"core:stdlib\")\n{}\n\
         (activate-after-init! \"core:plum\" \"grammars.scm\")\n\
         (activate-after-init! \"core:plum\" \"themes.scm\")",
        eager_load_source("core:plum", config)
    )
}

/// The source that loads `plugin`, with `config` as the source of its
/// `#:config` value, and asks for its main entry to be activated once the
/// source has been evaluated.
fn eager_load_source(plugin: &str, config: Option<&str>) -> String {
    let config = config.map(|c| format!(" #:config {c}")).unwrap_or_default();
    format!("(load-plugin! \"{plugin}\"{config})\n(activate-after-init! \"{plugin}\" #f)")
}

/// Activates on `host` the entry `file` of `plugin`, its main entry for
/// `None`, as the entry's first trigger would, and applies the effects its
/// body queued. Panics when the run itself fails; a body that raises is
/// left as a message of `host`, as in a session.
fn activate_entry_on(
    ed: &mut Editor,
    host: &mut hume_scripting::SchemeHost,
    plugin: &str,
    file: Option<&str>,
) {
    use hume_scripting::attribution::{EntryFile, EntryId, PluginId};
    let plugin = PluginId::parse(plugin).expect("a valid plugin id");
    let id = match file {
        Some(file) => EntryId::new(plugin, EntryFile::parse(file).expect("a valid entry file")),
        None => EntryId::main(plugin),
    };
    let effects = {
        let mut ih = init_host!(ed);
        host.activate_plugin_inline(&id, 10_000, &mut ih)
    }
    .expect("the activation runs");
    ed.apply_script_effects(effects);
}

/// Activates on `host` each entry the source just evaluated asked for with
/// `activate-after-init!`, in the order asked.
fn activate_asked_on(ed: &mut Editor, host: &mut hume_scripting::SchemeHost) {
    use hume_scripting::ScriptValue;
    let asked = {
        let mut ih = init_host!(ed);
        let asked = host
            .eval_source_for_value(
                "(let ((asked (reverse test-activations))) (set! test-activations '()) asked)",
                &mut ih,
            )
            .expect("the prelude defines test-activations");
        host.read_for_test(&asked)
    };
    let ScriptValue::List(asked) = asked else {
        panic!("test-activations is a list");
    };
    for entry in asked {
        match entry {
            ScriptValue::List(entry) => match entry.as_slice() {
                [ScriptValue::String(plugin), ScriptValue::String(file)] => {
                    activate_entry_on(ed, host, plugin, Some(file));
                }
                [ScriptValue::String(plugin), ScriptValue::Bool(false)] => {
                    activate_entry_on(ed, host, plugin, None);
                }
                other => panic!("activate-after-init! takes a plugin and an entry: {other:?}"),
            },
            other => panic!("activate-after-init! takes a plugin and an entry: {other:?}"),
        }
    }
}

/// [`activate_asked_on`] the host `ed` holds, then reports the messages the
/// activations left.
fn activate_asked(ed: &mut Editor) {
    let mut host = ed
        .scripting
        .take()
        .expect("the editor has a scripting host");
    activate_asked_on(ed, &mut host);
    ed.scripting = Some(host);
    ed.flush_script_messages();
}

/// What every test source [`attach_script`], [`eval_with_real_host`] or
/// [`load_with_init`] evaluates can use, defined on one line so prepending
/// it moves no line of the source after it:
///
/// - `(test-picker-keys on-select)` builds a picker keymap: `enter` closes
///   the picker and calls `on-select` with the selected item, `esc` closes
///   it and calls `on-select` with `#f`, and `down`/`up` move the selection
///   one row.
/// - `(text-of value ...)` is the text of its values with a space between
///   two: a string as it is, any other value as `write` prints it.
/// - `(activate-after-init! plugin entry)` asks the harness to activate the
///   entry `entry` of `plugin`, its main entry for `#f`, once the source has
///   been evaluated ([`activate_asked`]). A plugin with a `manifest.scm`
///   stays lazy under `load-plugin!` alone, so a test that needs the body to
///   have run asks for it.
const TEST_PRELUDE: &str = r#"(define (test-picker-keys on-select) (hashmap (make-default-comparator) "enter" (lambda (item token) (picker-close! token) (on-select item)) "esc" (lambda (token) (picker-close! token) (on-select #f)) "down" (lambda (token) (picker-move! token 1)) "up" (lambda (token) (picker-move! token -1)))) (define (text-of . values) (let ((port (open-output-string))) (let loop ((rest values) (first #t)) (unless (null? rest) (unless first (write-char #\space port)) (if (string? (car rest)) (write-string (car rest) port) (write (car rest) port)) (loop (cdr rest) #f))) (get-output-string port))) (define test-activations '()) (define (activate-after-init! plugin entry) (set! test-activations (cons (list plugin entry) test-activations)))"#;

/// `s` as a Scheme string literal.
fn scheme_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Write `source` as `<tmp>/init.scm`, evaluate it against the real
/// `EditorHostImpl`, and apply the effects it queued: the harness mirror of
/// `Editor::init_scripting`'s eval/apply pair. [`TEST_PRELUDE`] is
/// defined first, on the source's first line.
///
/// Applying is not optional: effects an eval queues (`bind-key!`,
/// `register-lsp-server!`, …) only take hold once `apply_script_effects` runs,
/// so skipping it silently drops every one of them.
fn eval_with_real_host(
    ed: &mut Editor,
    host: &mut hume_scripting::SchemeHost,
    source: &str,
    tmp: &std::path::Path,
) {
    let init_path = tmp.join("init.scm");
    std::fs::write(&init_path, format!("{TEST_PRELUDE} {source}")).unwrap();
    let effects = {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init");
    ed.apply_script_effects(effects);
    activate_asked_on(ed, host);
}

/// `eval_with_real_host` + installing the host on `ed` and draining the
/// language detection that waited for it: the eval-and-install
/// core `run` and `run_probe` both need, factored out so a probe body
/// (layered onto a caller-supplied host) and a plain command definition
/// (always a fresh host) don't duplicate it.
fn install_source(
    ed: &mut Editor,
    mut host: hume_scripting::SchemeHost,
    source: &str,
    tmp: &std::path::Path,
) {
    assert!(
        ed.scripting.is_none(),
        "the editor already has a host: evaluate into it (`run`), since replacing it \
         orphans the procedures the editor holds from it"
    );
    eval_with_real_host(ed, &mut host, source, tmp);
    ed.scripting = Some(host);
    ed.detect_pending_languages();
}

/// Runs the command `name`, as a key bound to it would.
fn call(ed: &mut Editor, name: &str) {
    call_counted(ed, name, Count::UNTYPED);
}

/// [`call`] with the count prefix `count`.
fn call_counted(ed: &mut Editor, name: &str, count: Count) {
    ed.execute_keymap_command(name, count, false);
}

/// Evaluates `source` against the editor's `SchemeHost`, or a fresh one
/// installed on `ed` when it has none, for a test that only needs a
/// command/plugin defined, not a probe wrapped around one. An editor keeps
/// one host, as outside tests: procedures it holds from a host run only
/// on that host's interpreter.
fn run(ed: &mut Editor, tmp: &std::path::Path, source: &str) {
    let host = editor_host(ed);
    install_source(ed, host, source, tmp);
}

/// The editor's `SchemeHost`, taken out to evaluate into, or a fresh one
/// when it has none: how a test layers more source onto an editor that may
/// already hold procedures from its host.
fn editor_host(ed: &mut Editor) -> hume_scripting::SchemeHost {
    ed.scripting.take().unwrap_or_else(|| new_host(ed))
}

/// Defines a one-arg script command whose body is `body` and binds it to
/// `key` in Insert mode, for a test that presses `key` and expects `body`
/// (typically an `insert-key!` call) to run instead of any built-in Insert
/// binding for that key.
fn bind_insert_key(ed: &mut Editor, tmp: &std::path::Path, key: &str, body: &str) {
    let source = format!(
        r#"(define-command! "insert-key-probe" "" (lambda (pane) {body}))
           (bind-key! 'insert "{key}" "insert-key-probe")"#
    );
    run(ed, tmp, &source);
}

/// Runs `body` as a script command; the command moves the cursor iff `body`'s
/// own assertion (embedded in the Scheme source) held. `body` may reference
/// `pane`, the pane the probe command was dispatched through.
fn run_probe(
    ed: &mut Editor,
    host: hume_scripting::SchemeHost,
    tmp: &std::path::Path,
    body: &str,
) -> bool {
    let source = format!(
        r#"(define-typed-command! "probe" "" (lambda (pane) (when (begin {body}) (call! "move-right" pane))))"#
    );
    install_source(ed, host, &source, tmp);
    let before = state(ed);
    type_cmd(ed, ":probe");
    state(ed) != before
}

/// [`run_probe`]'s "log a value" sibling: defines a `:check` command that
/// logs `expr`'s value via `log! 'info`, dispatches it, and returns the
/// resulting status message, for a test that wants one Scheme
/// expression's value read back, not a boolean signal. `expr` may
/// reference `pane`, the pane the check command was dispatched through.
fn log_probe(ed: &mut Editor, tmp: &std::path::Path, expr: &str) -> String {
    let source =
        format!(r#"(define-typed-command! "check" "" (lambda (pane) (log! 'info {expr})))"#);
    run(ed, tmp, &source);
    type_cmd(ed, ":check");
    ed.state.status_msg.text().unwrap().to_owned()
}

/// Write `content` to a temp file and return its path (kept alive by the
/// returned `TempPath`).
///
/// Returns `TempPath` rather than keeping the `NamedTempFile` open: on
/// Windows an open handle on the destination blocks the `MoveFileEx` replace
/// behind `write_file_atomic`, so any temp file the editor might write to
/// must not keep one held.
fn temp_file(content: &str) -> (std::path::PathBuf, tempfile::TempPath) {
    let f = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(f.path(), content).unwrap();
    let path = f.path().to_path_buf();
    (path, f.into_temp_path())
}

/// Fixture: 200 short lines, well past a 24-row terminal and each far under
/// 80 columns, so nothing soft-wraps whatever the buffer's wrap-mode default
/// and buffer lines map 1:1 to display lines.
fn tall_file() -> (std::path::PathBuf, tempfile::TempPath) {
    temp_file(&numbered_lines(200))
}

/// `n` popup lines, `line0` to `line{n-1}`, joined by a `\n` escape for a
/// Scheme string literal.
fn popup_lines(n: usize) -> String {
    (0..n)
        .map(|i| format!("line{i}"))
        .collect::<Vec<_>>()
        .join("\\n")
}

/// A file-backed buffer holding `content`, written to a temp file. Its typed
/// path is the raw tempfile path, its resolved path the canonical one.
fn file_buffer(content: &str) -> (NewBuffer, tempfile::TempPath) {
    let (path, tmp_path) = temp_file(content);
    let new = NewBuffer::File {
        text: BufferText::from(content),
        file: crate::editor::buffer::BufferFile::on_disk_at(path),
        pending_dump: None,
    };
    (new, tmp_path)
}

// ── Event-loop faithful helpers ───────────────────────────────────────────────

impl Editor {
    /// Feed one key through `Editor::step`: dispatch it, refresh the search
    /// cache, drain any macro-replay keys it enqueued, then refresh again.
    /// Prefer this over `handle_key` in tests whose correctness depends on
    /// the per-key ordering, such as the idle replay drain that runs between
    /// two keys. `feed_paste` below is the paste-event sibling; `feed_event`
    /// is the one that also runs `settle()`.
    fn feed_key(&mut self, key: CanonicalKey) {
        self.step(key);
    }

    fn feed_keys(&mut self, keys: impl IntoIterator<Item = CanonicalKey>) {
        for k in keys {
            self.feed_key(k);
        }
    }

    /// Feed one key through `handle_input`, the interactive input boundary
    /// (unlike `feed_key`/`step`, which bypass it; see
    /// `Editor::handle_input`'s doc), then `settle()`, mirroring
    /// `Editor::run`'s loop (dispatch at the bottom of one iteration, settle
    /// at the top of the next). Needed by tests covering the buffer-enter
    /// disk check on focus change: that check is `OnBufferEnter`'s Rust
    /// reaction, observed by `settle`'s own diff, not by
    /// `handle_input` itself.
    fn feed_event(&mut self, key: CanonicalKey) {
        self.handle_input(terminal_key(key));
        self.settle();
    }

    /// [`Self::feed_event`] for each of `keys`, so each key's queued work
    /// runs before the next.
    fn feed_events(&mut self, keys: impl IntoIterator<Item = CanonicalKey>) {
        for k in keys {
            self.feed_event(k);
        }
    }

    /// Feed a whole pasted string through `handle_input`, the same terminal
    /// boundary a real bracketed paste arrives at. No `settle()`, mirroring
    /// `feed_key`/`step`'s own choice not to settle after every input.
    fn feed_paste(&mut self, text: &str) {
        self.handle_input(TerminalEvent::Paste(text.to_string()));
    }
}

// ── Bookkeeping snapshot ──────────────────────────────────────────────────────

/// Captures the entire funnel-owned side-effect cluster in one shot so a test
/// can assert all bookkeeping in one `assert_eq!` without missing a field.
///
/// Scope: six of the seven effects that `commands::run` is exclusively
/// responsible for. Register routing (caller-armed) and handle_key-tail concerns
/// (replay_dot, hooks, search-cache) are intentionally excluded: the former is
/// seeding-dependent, the latter has dedicated tests.
///
/// Deliberate exclusion, `selection_recipe`: an inner `call!` dispatch inside
/// a script body sets it via its own `update_recipe` decision, and the
/// Scheme `dispatch` branch only overrides that when the body dispatched
/// nothing natively at all or the outer command is repeatable. Divergence
/// from the native path is intentional per command, not a parity bug, so it
/// legitimately diverges and cannot be a parity field.
///
/// Deliberate exclusion, the seventh effect: `step_align_view`'s viewport
/// write: parity holds trivially (`aligns_view` is hardcoded `false` for
/// `ScriptBacked`/`Lazy`, so the script branch never runs it at all), and this
/// snapshot has no viewport field to compare it against.
#[derive(Debug, PartialEq)]
pub(super) struct BookkeepingSnapshot {
    /// The settled change's (command, count, operand char) if set. The
    /// operand is the change's first answer, when it is a character (what
    /// `r`/`replace` read).
    pub last_repeatable: Option<(String, Count, Option<char>)>,
    /// Total jump entries in the focused pane (not filtered by buffer) after dispatch.
    pub jump_len: usize,
    /// Whether `EditorState::paste_session` is open with a Paste kind.
    pub paste_session_open: bool,
    /// `ed.state.mode()`, derived from the input stack. `step_clear_extend`
    /// clears `Base`'s Extend flag for selection-consuming edits.
    pub mode: Mode,
    /// Whether any (pane, buffer) pair has a pinned Insert-mode typed run
    /// (`typed_run.is_some()`), cleared by `with_jump` for any
    /// cursor-motion command reached while still in Insert mode, regardless
    /// of route (keypress, Scheme `call!`, `run_command_sync`).
    pub typed_run_open: bool,
}

/// Capture the current bookkeeping state of an editor.
///
/// Call once before dispatch and once after; `assert_eq!` the two snapshots on
/// a path-parity test or diff them for targeted assertions.
pub(super) fn snapshot_bookkeeping(ed: &Editor) -> BookkeepingSnapshot {
    let pane_id = ed.view.focused_pane();
    BookkeepingSnapshot {
        last_repeatable: ed.state.last_action().map(|a| {
            let operand = a.answers.first().and_then(|answer| match answer {
                crate::editor::replay::Answer::Char(c) => *c,
                _ => None,
            });
            (a.command.to_string(), a.count, operand)
        }),
        // JumpList::len() is cfg(test)-only; safe to call here.
        jump_len: ed.state.panes.entries[pane_id].jumps.len(),
        paste_session_open: ed.state.paste_session.is_some(),
        mode: ed.state.mode(),
        typed_run_open: ed
            .state
            .input
            .insert_session()
            .is_some_and(|insert| insert.typed_run.is_some()),
    }
}

mod alternate;
mod async_job_script;
mod async_source;
mod auto_pairs;
mod band_relayout;
mod before_save;
mod box_paging;
mod bracket_match_highlight;
mod bracketed_paste;
mod buffer;
mod buffer_search_script;
mod buffer_store;
mod buffer_text_script;
mod buffer_write;
mod builtin_pane_needs;
mod busy_buffer;
mod callback_arity;
mod command_arg;
mod command_keymap;
mod command_mode;
mod commands;
mod comment;
mod completion;
mod conceal_bridge;
mod copy_selection;
mod count_prefix;
mod crash_dump;
mod ctrl_groups;
mod cursor_line_numbers;
mod cwd_report;
mod diff_script;
mod disk_change;
mod doc_ops;
mod dump_restore;
// `pub(in crate::editor)`, unlike its siblings: the sibling `editor::{cursor,scroll,mouse}
// ::tests` subtrees register the same doubles and reach them through here.
mod dot_repeat;
pub(in crate::editor) mod doubles;
mod edit_config;
mod edit_text;
mod editor_cwd;
mod events;
mod find;
mod folds;
mod frame_pacing;
mod gc_rooting;
mod geometry_replaces_caret;
mod goto_revision;
mod goto_word;
mod horizontal_scroll_follow;
mod increment;
mod incremental_parse;
mod init_budget;
mod injections_editor;
mod inline_output;
mod insert_key;
mod insert_line_end;
mod insert_register;
mod insert_session_buffer_switch;
mod jump_list;
mod key_commands;
mod key_hints;
mod kitty;
mod language;
mod language_scripts;
mod lazy_drawer;
mod line_store;
mod list_buffers_drawer;
mod local_keymaps;
mod lsp;
mod macros;
mod messages;
mod mouse;
mod multi_pane;
mod name_exists;
mod native_call_targeting;
mod object_jump_align;
mod on_paste;
mod page_scroll;
mod painted_highlights;
mod pane_focus;
mod pane_script;
mod pane_selections;
mod pane_sync;
mod paste;
mod paste_text;
mod per_pane_jumps;
mod picker;
mod picker_render;
mod picker_script;
mod picker_source_script;
mod pipe;
mod plugins;
mod plum_git;
mod plum_helpers;
mod popup_format;
mod position_stores;
mod quote_strings;
mod read_only_buffer;
mod read_only_lock;
mod read_only_view;
mod registers;
mod registers_script;
mod reload_config;
mod reload_scroll;
mod render_snapshot;
mod restricted;
mod run_as_key;
mod scope_headers;
mod scope_limit;
mod scripting_effects;
mod scripting_grammar;
mod search;
mod select_all;
mod selection_history;
mod session;
mod settings_effects;
mod shells;
mod shift_punctuation;
mod smart_indent;
mod statusline_layout;
mod statusline_script;
mod structural;
mod surround;
mod sync_dispatch;
mod syntax_captures;
mod tab;
mod tabs;
mod terminator;
mod theme_loading;
mod timers;
mod triggers;
mod typed_characters;
mod typed_settings;
mod undo_levels;
mod undo_persist;
#[cfg(unix)]
mod unix;
mod unsaved;
mod view_scroll;
mod vim_keybind;
mod virtual_line_scroll;
mod visible_range;
mod visual_move;
#[cfg(windows)]
mod windows;
mod word_chars;
mod word_motion_settings;
mod worker_panic;
mod wrap;
