//! Tests that cannot run on Windows, gated once at the `mod unix;`
//! declaration in the parent: files in here need no `#[cfg]` attributes.
//!
//! Most tests here load Scheme plugins from disk: their sources embed OS
//! paths, and backslashes are not escaped in Scheme string literals.
//! The rest exercise unix-only behavior directly (e.g. `set_cwd` against
//! canonicalized paths).
//!
//! A test file with both portable and unix-only tests is split into a
//! same-named file here holding the unix-only half.

use super::*;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hume_platform::process::test_support::is_alive;
use hume_platform::wake::no_op_wake;

// ── Shared async-drain helpers ────────────────────────────────────────────────
//
// Every unix test that waits on a spawned child or streaming source (a
// picker source, a `spawn-async!` job) polls in a bounded loop instead of a
// single drain call. A background thread's result can land on any frame,
// so CI scheduling jitter would flake a "drain once and assert" test.

/// `dir/a/link`, a symlink to `dir/b/c`, so `a/link/..` names `dir/b`.
fn dir_with_a_link_into_a_sibling() -> tempfile::TempDir {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("a")).unwrap();
    std::fs::create_dir_all(dir.path().join("b/c")).unwrap();
    symlink(dir.path().join("b/c"), dir.path().join("a/link")).unwrap();
    dir
}

/// Runs `step` in a bounded loop until `until` returns true.
fn poll_until(
    ed: &mut Editor,
    mut step: impl FnMut(&mut Editor),
    mut until: impl FnMut(&Editor) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        step(ed);
        if until(ed) {
            return;
        }
        assert!(Instant::now() < deadline, "condition never became true");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Drains async sources and their queued script calls and events in a bounded
/// loop until `until` returns true. `settle()` already covers both (see its
/// doc), so this is a single call, not two.
fn drain_until(ed: &mut Editor, until: impl FnMut(&Editor) -> bool) {
    poll_until(ed, Editor::settle, until);
}

/// [`drain_until`], drawing a frame each pass (`render`, which settles
/// first), for state only a frame produces, such as a lazy drawer's rows.
fn drain_frames_until(ed: &mut Editor, until: impl FnMut(&Editor) -> bool) {
    poll_until(ed, render, until);
}

/// Same loop as [`drain_until`], but calls `drain_async_sources` directly
/// instead of `settle()`, for tests that drive the Rust-level registry
/// directly, with no interpreter in play, where settling the (empty) work queue
/// on top would be pointless.
fn drain_sources_until(ed: &mut Editor, until: impl FnMut(&Editor) -> bool) {
    poll_until(ed, Editor::drain_async_sources, until);
}

/// The open picker's matched rows, in ranked order, as it lists them before
/// a `#:render` or a cut.
fn picker_rows(ed: &Editor) -> Vec<String> {
    let picker = ed.state.input.picker().expect("a picker is open");
    picker
        .window(picker.total_len())
        .map(str::to_string)
        .collect()
}

/// Waits until the open picker's `total_len()` reaches exactly `n`: the
/// row-count wait repeated across every `picker-source-spawn!`/
/// `spawn-async!` picker test. No picker open never satisfies it.
fn drain_until_picker_total(ed: &mut Editor, n: usize) {
    drain_until(ed, |ed| {
        ed.state.input.picker().map(|p| p.total_len()).unwrap_or(0) == n
    });
}

/// Whether the open picker no longer has an attached source: the
/// respawn/stop/natural-exit convergence point every
/// `picker-source-spawn!`/`picker-source-stop!` test polls for. A plain
/// predicate rather than its own `drain_*_until` wrapper since callers pass
/// it to either `drain_until` (Scheme end-to-end) or `drain_sources_until`
/// (Rust-only, no interpreter in play) depending on which they're already
/// using.
fn source_detached(ed: &Editor) -> bool {
    ed.state.input.picker().is_some_and(|p| !p.has_source())
}

// ── Shared unix-only guards and fixtures ─────────────────────────────────────

/// An isolated, initially empty runtime directory, for a test that stages
/// plugin sources into it. [`Self::dirs`] points a session at it.
struct RuntimeDirs {
    runtime: tempfile::TempDir,
}

impl RuntimeDirs {
    fn new() -> Self {
        Self {
            runtime: tempfile::tempdir().unwrap(),
        }
    }

    fn dirs(&self) -> Dirs {
        Dirs {
            runtime: Some(self.runtime.path().to_path_buf()),
            ..process_dirs()
        }
    }
}

/// The real shipped `core:stdlib` plugin source, embedded so tests exercise
/// the actual file rather than a hand-rolled stand-in.
const STDLIB_PLUGIN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../runtime/plugins/core/stdlib/plugin.scm"
));

/// Every core plugin, in an order that loads `stdlib` before the plugins
/// that call it.
const CORE_PLUGINS: &[&str] = &[
    "stdlib",
    "lsp",
    "lsp-install",
    "plum",
    "help",
    "git-diff",
    "paths",
    "markdown",
    "colorizer",
    "undotree",
    "buffer-words",
    "classic-paste",
    "pickers",
    "vim-keybind",
];

/// The `init.scm` lines that load every core plugin HUME ships.
fn core_plugins_init() -> String {
    let mut shipped: Vec<String> = std::fs::read_dir(repo_runtime_dir().join("plugins/core"))
        .expect("the core plugins are readable")
        .map(|entry| entry.expect("a core plugin entry is readable").path())
        .filter(|path| path.is_dir())
        .map(|path| {
            path.file_name()
                .expect("a plugin dir has a name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    shipped.sort();
    let mut listed = CORE_PLUGINS.to_vec();
    listed.sort_unstable();
    assert_eq!(listed, shipped, "CORE_PLUGINS names every core plugin");
    CORE_PLUGINS
        .iter()
        .map(|name| format!("(load-plugin! \"core:{name}\")\n"))
        .collect()
}

/// Stage a real shipped core plugin's source into `dirs`' isolated
/// `<runtime>/plugins/core/<name>/plugin.scm`, so `load-plugin!` resolves it
/// as a core plugin during the test.
fn write_core_plugin(dirs: &RuntimeDirs, name: &str, source: &str) {
    let plugin_dir = dirs.runtime.path().join("plugins").join("core").join(name);
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("plugin.scm"), source).unwrap();
}

/// Copies every `.scm` file of the shipped core plugin `name` into the
/// guard's runtime.
fn copy_core_plugin_files(guard: &RuntimeDirs, name: &str) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../runtime/plugins/core")
        .join(name);
    let to = guard.runtime.path().join("plugins/core").join(name);
    for sub in ["", "lib", "data"] {
        let Ok(entries) = std::fs::read_dir(from.join(sub)) else {
            continue;
        };
        std::fs::create_dir_all(to.join(sub)).unwrap();
        for entry in entries {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "scm") {
                std::fs::copy(&path, to.join(sub).join(path.file_name().unwrap())).unwrap();
            }
        }
    }
}

/// Write `files` (path relative to `dir` -> content) to disk, creating
/// parent directories as needed.
fn write_files(dir: &Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

/// Writes an empty file at each of `files` under `dir`, creating parent
/// directories as needed.
fn write_empty_files(dir: &Path, files: &[&str]) {
    for file in files {
        write_files(dir, &[(file, "")]);
    }
}

/// Opens `text` as `<dir>/<name>` in the focused pane.
fn open_in(ed: &mut Editor, dir: &Path, name: &str, text: &str) -> BufferId {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    ed.execute_typed("e", Some(path.to_str().unwrap())).unwrap();
    ed.focused_buffer_id()
}

/// What the command `name` returned in `ed`, `t` or `f`, or the error it
/// raised. The result is read by a later command, since a warning the call
/// logs keeps the status line.
fn call_result(ed: &mut Editor, tmp: &Path, name: &str) -> String {
    run(
        ed,
        tmp,
        &format!(
            r#"(define probed-result "raised")
               (define-command! "result-probe" "" (lambda (pane) (set! probed-result (if (call! "{name}" pane) "t" "f"))))"#
        ),
    );
    call(ed, "result-probe");
    let raised = status(ed);
    match log_probe(ed, tmp, "probed-result").as_str() {
        "raised" => raised,
        result => result.to_owned(),
    }
}

/// What `stdlib/open-externally!` logs when the system's opener fails.
const OPEN_FAILED: &str = "stdlib/open-externally!: could not open ";

/// A body for [`stub_openers`] that prints its argument and fails, so the
/// warning that failure logs ends with what the opener received, which
/// [`opener_received`] reads.
const PRINT_AND_FAIL: &str = "printf 'got %s' \"$1\" >&2\nexit 1\n";

/// Makes `open` and `xdg-open`, each a script of `body`, the only programs
/// on `ed`'s search path, in the folder returned.
fn stub_openers(ed: &mut Editor, body: &str) -> tempfile::TempDir {
    let bin = tempfile::tempdir().unwrap();
    for name in ["open", "xdg-open"] {
        hume_platform::path::test_support::write_script(bin.path(), name, body, 0o755);
    }
    ed.state.dirs.search_path = Some(bin.path().as_os_str().to_owned());
    bin
}

/// Waits for an opener of body [`PRINT_AND_FAIL`] to end, and returns what
/// it received.
fn opener_received(ed: &mut Editor) -> String {
    drain_until(ed, |ed| {
        warning_log(ed).iter().any(|w| w.contains(OPEN_FAILED))
    });
    let warning = warning_log(ed)
        .into_iter()
        .find(|w| w.contains(OPEN_FAILED))
        .unwrap();
    let (_, received) = warning
        .split_once(": got ")
        .unwrap_or_else(|| panic!("the opener did not run: {warning}"));
    received.to_owned()
}

/// Asserts that `follow` asks for the system's opener and that the opener is
/// refused, for an untrusted file in view.
fn assert_opener_refused(ed: &mut Editor, follow: impl FnOnce(&mut Editor)) {
    let bin = stub_openers(ed, "touch \"$(dirname \"$0\")/ran\"\n");
    follow(ed);
    drain_until(ed, |ed| {
        refusals(ed)
            .iter()
            .any(|w| w.contains(OPEN_FAILED) && w.contains("refused while a file in"))
    });
    assert!(!bin.path().join("ran").exists(), "the opener ran");
}

/// `(start, end, scope)` of each extra highlight `source` holds for `bid`,
/// sorted.
fn extra_highlight_triples(
    ed: &Editor,
    source: &str,
    bid: BufferId,
) -> Vec<(usize, usize, String)> {
    let mut v: Vec<_> = ed
        .state
        .config
        .decorations
        .extra_highlights_for(source, bid)
        .iter()
        .map(|e| {
            (
                e.start.index(),
                e.end.index(),
                scope_name(ed, e.scope).to_owned(),
            )
        })
        .collect();
    v.sort();
    v
}

/// `(line, scope)` of each line background `source` holds for `bid`, sorted.
fn line_background_pairs(ed: &Editor, source: &str, bid: BufferId) -> Vec<(usize, String)> {
    let mut v: Vec<_> = ed
        .state
        .config
        .decorations
        .line_backgrounds_for(source, bid)
        .iter()
        .map(|e| (e.line.index(), scope_name(ed, e.scope).to_owned()))
        .collect();
    v.sort();
    v
}

/// Evaluates `init` as an `init.scm` under `dirs` and asserts the load of
/// `core:<plugin>` is contained: `eval_init` returns `Ok`, the plugin is
/// `Failed`, and an `Error` message names it and contains each of `expected`.
/// `eval_init` queues messages on the host and only `Editor::init_scripting`
/// flushes them, so the host's queue is what this reads.
fn assert_core_plugin_load_fails(dirs: Dirs, init: &str, plugin: &str, expected: &[&str]) {
    use hume_scripting::PluginStatus;
    use hume_scripting::attribution::{EntryId, PluginId};

    let tmp = tempfile::tempdir().unwrap();
    let init_path = tmp.path().join("init.scm");
    std::fs::write(&init_path, format!("{TEST_PRELUDE} {init}")).unwrap();

    let mut ed = editor_from("-[h]>ello\n");
    ed.state.dirs = dirs;
    let mut host = new_host(&ed);
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("a failed plugin load must be contained, not abort eval_init");
    activate_asked_on(&mut ed, &mut host);

    let name = format!("core:{plugin}");
    assert!(
        host.peek_pending_messages().iter().any(|(level, msg)| {
            matches!(level, hume_core::Severity::Error)
                && msg.contains(&name)
                && expected.iter().all(|e| msg.contains(e))
        }),
        "an error must name {name} and contain {expected:?}; got {:?}",
        host.peek_pending_messages()
    );
    assert_eq!(
        host.plugin_status(&EntryId::main(PluginId::Core(plugin.to_string()))),
        Some(PluginStatus::Failed),
        "{name} must be marked Failed"
    );
}

/// The real on-disk `runtime/` directory, so multi-file core plugins
/// (`core:lsp`) are tested against the shipped files instead of hand-copied
/// ones, plus a data directory of its own: loading `core:lsp` scans
/// `<data-dir>/servers/` and would otherwise read the developer's installed
/// servers.
struct RealRuntimeDirs {
    _data_tmp: tempfile::TempDir,
    dirs: Dirs,
}

impl RealRuntimeDirs {
    fn new() -> Self {
        let data_tmp = tempfile::tempdir().unwrap();
        let dirs = Dirs {
            data: Some(data_tmp.path().join("hume")),
            runtime: Some(repo_runtime_dir()),
            ..process_dirs()
        };
        Self {
            _data_tmp: data_tmp,
            dirs,
        }
    }

    fn dirs(&self) -> Dirs {
        self.dirs.clone()
    }
}

/// An editor whose `init.scm` loads `core:stdlib`, then evaluates `source`.
/// It trusts every folder, since a test's files are in a temp dir nobody
/// answered for: a test of trust sets its own store.
fn setup_with_init(tmp: &Path, source: &str) -> (Editor, RealRuntimeDirs) {
    let guard = RealRuntimeDirs::new();
    let mut ed = Editor::open(
        None,
        crate::editor::run::HEADLESS_TERMINAL,
        no_op_wake(),
        guard.dirs(),
        test_cwd(),
    )
    .unwrap();
    ed.state.trust = crate::editor::trust::FolderTrust::of_everything();
    let mut host = new_host(&ed);
    let load = format!("(load-plugin! \"core:stdlib\")\n{source}");
    eval_with_real_host(&mut ed, &mut host, &load, tmp);
    ed.scripting = Some(host);
    (ed, guard)
}

/// Owns three isolated tempdirs (`config`, `data`, `runtime`) that
/// [`Self::dirs`] points a session at. Unlike
/// `unix::plugins::setup_editor_with_init_scripting`, this fixture stays
/// alive across an initial `init_scripting()` and a later `:reload-config`
/// dispatch against the *same* config path.
struct ReloadFixture {
    config_dir: std::path::PathBuf,
    data_dir: std::path::PathBuf,
    runtime_dir: std::path::PathBuf,
    _config_tmp: tempfile::TempDir,
    _data_tmp: tempfile::TempDir,
    _runtime_tmp: tempfile::TempDir,
}

impl ReloadFixture {
    fn new(init_scm: &str) -> Self {
        let config_tmp = tempfile::tempdir().unwrap();
        let data_tmp = tempfile::tempdir().unwrap();
        let runtime_tmp = tempfile::tempdir().unwrap();
        let config_dir = config_tmp.path().join("hume");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(config_dir.join("init.scm"), init_scm).unwrap();
        Self {
            config_dir,
            data_dir: data_tmp.path().join("hume"),
            runtime_dir: runtime_tmp.path().to_path_buf(),
            _config_tmp: config_tmp,
            _data_tmp: data_tmp,
            _runtime_tmp: runtime_tmp,
        }
    }

    fn dirs(&self) -> Dirs {
        Dirs {
            config: Some(self.config_dir.clone()),
            data: Some(self.data_dir.clone()),
            runtime: Some(self.runtime_dir.clone()),
            ..process_dirs()
        }
    }

    fn write_init(&self, init_scm: &str) {
        std::fs::write(self.config_dir.join("init.scm"), init_scm).unwrap();
    }

    /// Write a `--config` override file *outside* `config_dir` (the tmp
    /// root, not the `hume/` subdir), so a test can prove the override (not
    /// the default `init.scm`) is what actually ran.
    fn write_override(&self, name: &str, init_scm: &str) -> std::path::PathBuf {
        let path = self._config_tmp.path().join(name);
        std::fs::write(&path, init_scm).unwrap();
        path
    }
}

// ── Shared LSP fixtures ──────────────────────────────────────────────────────
//
// Every fixture here opens its file through `LspRig`, with the real
// `core:lsp` plugin loaded by the rig's init, before the file opens: the
// plugin's `on-lsp-attach` and `on-diagnostics-changed` handlers are
// installed by the time the attach and the first publish fire them.

use crate::editor::lsp::LspState;
use crate::editor::tests::lsp::rig::{LspRig, RUST_ANALYZER, RigSpec, file_uri};
use hume_lsp::backend::ServerId;
use hume_lsp::test_util::{RecordingLspBackend, RequestLog};

impl RigSpec<'_> {
    pub(in crate::editor) fn with_dirs(self, dirs: Dirs) -> Self {
        Self { dirs, ..self }
    }
}

/// [`RUST_ANALYZER`], then `core:stdlib` and the real `core:lsp` plugin
/// loaded with `config` as its `#:config`: the init of every rig driving
/// `core:lsp`.
fn core_lsp_init(config: Option<&str>) -> String {
    format!(
        "{RUST_ANALYZER}\n(load-plugin! \"core:stdlib\")\n{}",
        eager_load_source("core:lsp", config)
    )
}

/// The canonical rig root for `tmp`, the directory every extra fixture file
/// of a [`core_lsp_rig`] test lives in.
fn rig_root(tmp: &Path) -> PathBuf {
    std::fs::canonicalize(tmp).unwrap()
}

/// The URI of the file a [`RigSpec::rust`] rig rooted at `tmp` opens, for a
/// response scripted before the rig exists.
fn rust_rig_uri(tmp: &Path) -> String {
    file_uri(&rig_root(tmp).join("src/main.rs"))
}

/// A drained [`RigSpec::rust`] rig at `tmp` over the real `core:lsp`
/// plugin, its one `rust-analyzer` answering `initialize` with
/// `initialize_result`. `configure` scripts the backend before anything is
/// sent; the server it is handed is the id the rig's one server spawns as.
fn core_lsp_rig(
    tmp: &Path,
    marked: &str,
    initialize_result: serde_json::Value,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (LspRig, RealRuntimeDirs) {
    core_lsp_rig_configured(tmp, marked, initialize_result, None, configure)
}

/// [`core_lsp_rig`] with `config` passed to `core:lsp` as its `#:config`.
fn core_lsp_rig_configured(
    tmp: &Path,
    marked: &str,
    initialize_result: serde_json::Value,
    config: Option<&str>,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (LspRig, RealRuntimeDirs) {
    core_lsp_rig_from(
        tmp,
        marked,
        initialize_result,
        &core_lsp_init(config),
        configure,
    )
}

/// [`core_lsp_rig_configured`] with `core:lsp` declared for Rust buffers
/// only.
fn rust_only_core_lsp_rig(
    tmp: &Path,
    marked: &str,
    initialize_result: serde_json::Value,
    config: Option<&str>,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (LspRig, RealRuntimeDirs) {
    let init = format!(
        "(declare-plugin! \"core:lsp\" #:languages '(\"rust\"))\n{}",
        core_lsp_init(config)
    );
    core_lsp_rig_from(tmp, marked, initialize_result, &init, configure)
}

/// [`core_lsp_rig`] over the init source `init`.
fn core_lsp_rig_from(
    tmp: &Path,
    marked: &str,
    initialize_result: serde_json::Value,
    init: &str,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (LspRig, RealRuntimeDirs) {
    let guard = RealRuntimeDirs::new();
    let (mut backend, _notifications, _requests) = RecordingLspBackend::new();
    backend.respond_to("initialize", initialize_result);
    configure(&mut backend, ServerId(0));
    let spec = RigSpec::rust(marked)
        .with_init(init)
        .with_dirs(guard.dirs());
    let mut rig = LspRig::drained(tmp, spec, backend);
    rig.ed.settle();
    (rig, guard)
}

/// Focuses a new scratch buffer: it has no file, so no server attaches to it.
fn focus_scratch_buffer(ed: &mut Editor) {
    let scratch = ed.open_scratch(hume_editing::text::BufferText::empty());
    ed.enter_buffer(
        crate::editor::commands::FocusedPane::current(&ed.view),
        scratch,
    );
}

/// Settles, delivers the scripted LSP answers, and settles again: the way
/// the interactive loop drains after every keystroke.
fn pump_lsp(ed: &mut Editor) {
    ed.settle();
    ed.drain_lsp();
    ed.settle();
}

/// An LSP `Range` on `line`, from character `start` to `end`.
fn range(line: u64, start: u64, end: u64) -> serde_json::Value {
    serde_json::json!({
        "start": {"line": line, "character": start},
        "end": {"line": line, "character": end}
    })
}

/// An LSP `Location` at the empty range `line:character` of `uri`.
fn loc(uri: &str, line: u64, character: u64) -> serde_json::Value {
    serde_json::json!({"uri": uri, "range": range(line, character, character)})
}

/// A trigger-char fixture's text: an `Insert` cursor at its newline sits
/// right after "foo", ready to type a trigger char.
const FOO: &str = "foo\n";

/// `content` as `editor_from`-style marked text, the cursor on the cluster
/// that starts at its byte `at`.
fn marked_at(content: &str, at: usize) -> String {
    let end = hume_rope::grapheme::next_str_boundary(content, at);
    format!(
        "{}-[{}]>{}",
        &content[..at],
        &content[at..end],
        &content[end..]
    )
}

/// [`marked_at`] the first cluster of `content`.
fn marked_at_start(content: &str) -> String {
    marked_at(content, 0)
}

/// Makes `work` the editor's working directory and gives it as the editor
/// holds it, with its symlinks resolved.
fn work_in(ed: &mut Editor, work: &Path) -> AbsolutePath {
    ed.state
        .set_cwd(&AbsolutePath::rooted(work))
        .expect("the working directory moves")
}

/// A [`core_lsp_rig`] over `content` with the cursor at its start, answering
/// `initialize` with `capabilities`. A feature driven by server trigger
/// characters (completion, signature help) relies on `on-lsp-attach`'s
/// handler registering them when the rig's drain brings the server to
/// `Running`.
fn setup_cursor_at_start(
    tmp: &Path,
    content: &str,
    capabilities: serde_json::Value,
    configure: impl FnOnce(&mut RecordingLspBackend, ServerId),
) -> (Editor, RealRuntimeDirs, RequestLog) {
    let (rig, guard) = core_lsp_rig(
        tmp,
        &marked_at_start(content),
        serde_json::json!({ "capabilities": capabilities }),
        configure,
    );
    (rig.ed, guard, rig.requests)
}

/// How many requests logged in `requests` were sent for `method`.
fn request_count(requests: &RequestLog, method: &str) -> usize {
    requests
        .borrow()
        .iter()
        .filter(|(_sid, m, _params)| m == method)
        .count()
}

/// `((start_line, start_char), (end_line, end_char), severity, message)`.
type DiagFixture<'a> = ((u32, u32), (u32, u32), i64, &'a str);

fn publish_diagnostics_notification(uri: &str, diags: &[DiagFixture]) -> hume_lsp::codec::Message {
    let diagnostics: Vec<serde_json::Value> = diags
        .iter()
        .map(|((sl, sc), (el, ec), sev, msg)| {
            serde_json::json!({
                "range": {"start": {"line": sl, "character": sc}, "end": {"line": el, "character": ec}},
                "severity": sev,
                "message": msg,
            })
        })
        .collect();
    hume_lsp::codec::Message::Notification {
        method: "textDocument/publishDiagnostics".to_string(),
        params: serde_json::json!({"uri": uri, "diagnostics": diagnostics}),
    }
}

/// Everything [`setup_diagnostics`] builds and keeps alive for the test's
/// duration. A struct pattern's `..` drops any field it doesn't bind at the
/// `let`, not at the end of the caller's scope, so `_root` must always be
/// bound explicitly (`let DiagSetup { mut ed, _guard, _root, .. } =
/// setup_diagnostics(...)`), or the directory holding `ed`'s file and init
/// vanishes out from under it.
struct DiagSetup {
    ed: Editor,
    /// The on-disk path `ed` opened.
    file: std::path::PathBuf,
    /// The rig root, where a later `run`/`eval_with_real_host` writes its
    /// init.
    tmp: hume_platform::path::AbsolutePath,
    /// The one server attached to `file`, the publisher of `diags`.
    sid: ServerId,
    _guard: RealRuntimeDirs,
    _root: tempfile::TempDir,
}

/// A [`core_lsp_rig`] over `content` (cursor at its start) whose server
/// publishes `diags` for the file once it is `Running`, settled so the
/// queued `on-diagnostics-changed` hook has drawn its decorations.
fn setup_diagnostics(content: &str, diags: &[DiagFixture]) -> DiagSetup {
    let root = tempfile::tempdir().unwrap();
    let (mut rig, guard) = core_lsp_rig(
        root.path(),
        &marked_at_start(content),
        serde_json::json!({ "capabilities": {} }),
        |_, _| {},
    );
    let sid = rig.sid("rust-analyzer");
    if !diags.is_empty() {
        let msg = publish_diagnostics_notification(&rig.uri(), diags);
        rig.push(sid, msg);
        rig.ed.settle();
    }
    let file = rig
        .ed
        .state
        .buffers
        .get(rig.bid)
        .path()
        .unwrap()
        .to_path_buf();
    DiagSetup {
        ed: rig.ed,
        file,
        tmp: rig.root,
        sid,
        _guard: guard,
        _root: root,
    }
}

/// A config tempdir (holding a caller-chosen `init.scm`), the real repo
/// `runtime/` dir, and a data tempdir with a real grammar fixture installed
/// under `<data>/grammars/` as PLUM installs one, so `init_scripting`'s
/// unconditional `scheme/grammars.scm` eval (see `scripting/init.rs`)
/// registers it.
///
/// Held for the whole test so a later `:reload-config` dispatch can re-enter
/// `init_scripting` against the same paths after `write_init` swaps in a new
/// `init.scm`.
struct StagedGrammarFixture {
    config_dir: PathBuf,
    data_dir: PathBuf,
    _config_tmp: tempfile::TempDir,
    _data_tmp: tempfile::TempDir,
}

impl StagedGrammarFixture {
    /// `grammar_name`'s fixture installed under a fresh `<data>/grammars/`;
    /// `init_scm` written to a fresh `init.scm`. Callers call
    /// `require_grammars` first.
    fn new(grammar_name: &str, init_scm: &str) -> Self {
        let config_tmp = tempfile::tempdir().unwrap();
        let config_dir = config_tmp.path().join("hume");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::write(config_dir.join("init.scm"), init_scm).unwrap();

        let data_tmp = tempfile::tempdir().unwrap();
        let data_dir = data_tmp.path().join("hume");
        test_fixtures::install_fixture_grammar(&data_dir.join("grammars"), grammar_name, "1");

        Self {
            config_dir,
            data_dir,
            _config_tmp: config_tmp,
            _data_tmp: data_tmp,
        }
    }

    fn dirs(&self) -> Dirs {
        Dirs {
            config: Some(self.config_dir.clone()),
            data: Some(self.data_dir.clone()),
            runtime: Some(repo_runtime_dir()),
            ..process_dirs()
        }
    }

    fn write_init(&self, init_scm: &str) {
        std::fs::write(self.config_dir.join("init.scm"), init_scm).unwrap();
    }
}

// ── Shared plugin-loading helpers ─────────────────────────────────────────────
//
// Shared by every test file that loads a real core plugin from disk into an
// isolated data and runtime directory (`scripting_lsp_install/`,
// `scripting_theme_install.rs`, `injections_editor.rs`).

/// Canonicalizes `root` (mirrors what `hume_scripting`'s `ScriptDirs::new`
/// does internally) and returns `<root>/hume`, the actual directory `(data-dir)`
/// resolves to. macOS temp dirs are symlinks (`/var/folders` ->
/// `/private/var/folders`); comparing against the raw tempdir path would
/// mismatch what a registered command's absolute path actually contains.
fn canonical_data_dir(root: &Path) -> PathBuf {
    root.canonicalize().unwrap().join("hume")
}

/// `members` of `dir` as a gzip tarball at `archive`.
fn tar_gz(dir: &Path, members: &[&str], archive: &Path) {
    let mut tar = std::process::Command::new("tar");
    tar.arg("-czf")
        .arg(archive)
        .arg("-C")
        .arg(dir)
        .args(members);
    assert!(tar.status().unwrap().success(), "{tar:?}");
}

/// `path`'s SHA-256, in lowercase hex.
fn sha256_hex(path: &Path) -> String {
    let out = std::process::Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .expect("spawn shasum");
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

/// Load the real `core:plum` plugin (plus its `core:stdlib` dependency, which
/// its commands reach through `call!`): plugin/grammar/theme management, no
/// LSP awareness at all.
fn load_plum(ed: &mut Editor, data_dir: &Path) {
    load_plum_with(ed, data_dir, "", None);
}

/// Load the real `core:lsp-install` plugin only (plus its documented
/// `core:stdlib` dependency): the entire LSP server lifecycle (install,
/// uninstall, listing, registration of installed servers), each entry
/// activating on first use.
fn load_lsp_install(ed: &mut Editor, data_dir: &Path) {
    load_with_init(
        ed,
        data_dir,
        "(load-plugin! \"core:stdlib\")\n(load-plugin! \"core:lsp-install\")",
    );
}

/// Eagerly load `core:lsp-install`'s `plugin.scm` (plus `core:stdlib`): the
/// startup scan runs during init, and the install commands stay undefined.
fn load_lsp_install_eager(ed: &mut Editor, data_dir: &Path) {
    load_with_init(
        ed,
        data_dir,
        &format!(
            "(load-plugin! \"core:stdlib\")\n{}",
            eager_load_source("core:lsp-install", None)
        ),
    );
}

/// Load the real `core:lsp` plugin only (plus its documented `core:stdlib`
/// dependency): the language-server client, with no install lifecycle.
fn load_lsp(ed: &mut Editor, data_dir: &Path) {
    load_with_init(
        ed,
        data_dir,
        &format!(
            "(load-plugin! \"core:stdlib\")\n{}",
            eager_load_source("core:lsp", None)
        ),
    );
}

/// A tempdir and its canonical path, for tests that point the editor's cwd at it.
struct Sandbox {
    dir: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// Raw tempdir path; build child dirs/files under this.
    fn raw(&self) -> &std::path::Path {
        self.dir.path()
    }

    /// Canonicalized tempdir path (macOS /var → /private/var) for cwd asserts.
    fn path(&self) -> PathBuf {
        std::fs::canonicalize(self.dir.path()).expect("canonicalize")
    }
}

/// A folder holding a `git` that notes each call's subcommand before it
/// runs the real one.
struct RecordedGit {
    bin: tempfile::TempDir,
    calls: PathBuf,
    process_path: String,
}

impl RecordedGit {
    fn new() -> Self {
        let bin = tempfile::tempdir().unwrap();
        let calls = bin.path().join("calls");
        let process_path = std::env::var("PATH").unwrap();
        hume_platform::path::test_support::write_script(
            bin.path(),
            "git",
            &format!(
                "echo \"$1\" >> '{}'\nPATH='{process_path}' exec git \"$@\"\n",
                calls.display()
            ),
            0o755,
        );
        Self {
            bin,
            calls,
            process_path,
        }
    }

    /// The folder the recording `git` is in, for a test that puts another
    /// program beside it.
    fn bin(&self) -> &Path {
        self.bin.path()
    }

    /// A search path that finds the recording `git` before the real one.
    fn search_path(&self) -> std::ffi::OsString {
        format!("{}:{}", self.bin.path().display(), self.process_path).into()
    }

    /// The `git` subcommands run so far.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(&self.calls)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// Create a user plugin at `plugins/user/tp/plugin.scm`, write `init.scm`,
/// evaluate it and apply its effects, as startup does, and wire the host
/// into an editor over `text`. The caller keeps the `TempDir` alive.
fn setup_lazy_editor_on(
    text: &str,
    init_body: &str,
    plugin_body: &str,
) -> (Editor, tempfile::TempDir) {
    setup_plugin_editor_on(text, None, init_body, plugin_body)
}

/// [`setup_lazy_editor_on`], with `manifest` written beside the plugin's
/// `plugin.scm` when given.
fn setup_plugin_editor_on(
    text: &str,
    manifest: Option<&str>,
    init_body: &str,
    plugin_body: &str,
) -> (Editor, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let plugin_dir = dir.path().join("plugins").join("user").join("tp");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("plugin.scm"), plugin_body).unwrap();
    if let Some(manifest) = manifest {
        std::fs::write(plugin_dir.join("manifest.scm"), manifest).unwrap();
    }
    let init_path = dir.path().join("init.scm");
    std::fs::write(&init_path, init_body).unwrap();

    let mut ed = editor_from(text);
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    let effects = {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init must succeed in setup_lazy_editor_on");
    ed.apply_script_effects(effects);
    ed.scripting = Some(host);
    (ed, dir)
}

/// [`setup_lazy_editor_on`] over `-[a]>b`.
fn setup_lazy_editor(init_body: &str, plugin_body: &str) -> (Editor, tempfile::TempDir) {
    setup_lazy_editor_on("-[a]>b\n", init_body, plugin_body)
}

/// Every `tp …` trace line logged, oldest first, without the prefix: what
/// the test plugins and hooks here log.
fn tp_log(ed: &Editor) -> Vec<String> {
    ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == hume_core::Severity::Trace)
        .filter_map(|e| e.text.strip_prefix("tp ").map(str::to_owned))
        .collect()
}

/// Opens `dir/notes`, holding `old`, through the open-notify funnel,
/// focuses it and edits it to `xold`. Returns the buffer and the file.
fn edited_notes(ed: &mut Editor, dir: &Path) -> (BufferId, PathBuf) {
    let path = dir.join("notes");
    std::fs::write(&path, "old\n").unwrap();
    let bid = open_path(ed, &path);
    ed.settle();
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    type_chars(ed, "ix");
    ed.feed_key(key_esc());
    ed.settle();
    (bid, path)
}

mod alternate;
mod async_job;
mod async_job_script;
mod before_save;
mod buffer;
mod buffer_store;
mod buffer_words_plugin;
mod cd;
mod colorizer_plugin;
mod column_display_agreement;
mod command_mode;
mod completion;
mod crash_dump;
mod dot_repeat;
mod dump_restore;
mod editor_cwd;
mod file_io;
mod git_branch_element;
mod git_diff_plugin;
mod git_trust;
mod help_plugin;
mod injections_editor;
mod language_config;
mod lsp;
mod markdown_plugin;
mod multi_pane;
mod paths_plugin;
mod picker_source;
mod picker_source_script;
mod pickers_plugin;
mod pipe;
mod plugins;
mod plum_grammars;
mod ranked_writes;
mod reload_config;
mod restricted;
mod scope_styles;
mod scripting_effects;
mod scripting_grammar;
mod scripting_lsp_install;
mod scripting_theme_install;
mod search_path;
mod session;
mod shells;
mod startup_files;
mod symlinks;
mod sync_dispatch;
mod theme_dirs;
mod tutor;
mod undo_persist;
mod undotree_plugin;
mod vim_keybind;
