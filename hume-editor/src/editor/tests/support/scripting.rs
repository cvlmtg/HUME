//! Scripting hosts, and running Scheme on an editor.

use hume_core::Count;
use hume_platform::dirs::Dirs;

use super::{activate_asked, activate_asked_on, editor_from, repo_runtime_dir, state, type_cmd};
use crate::editor::Editor;

/// A scripting host on the clock, the directories and the grammar-library
/// wait of `ed`, as `Editor::load_config` builds one.
pub(in crate::editor::tests) fn new_host(ed: &Editor) -> hume_scripting::SchemeHost {
    hume_scripting::SchemeHost::new(
        ed.state.clock.clone(),
        &ed.state.dirs,
        &ed.state.library_wait,
    )
}

pub(in crate::editor::tests) use crate::testing::script_host as bare_host;

/// The editor's `SchemeHost`, taken out to evaluate into, or a fresh one
/// when it has none: how a test layers more source onto an editor that may
/// already hold procedures from its host.
pub(in crate::editor::tests) fn editor_host(ed: &mut Editor) -> hume_scripting::SchemeHost {
    ed.scripting.take().unwrap_or_else(|| new_host(ed))
}

/// A host for `ed` with the repo's `(hume prelude)` loaded as HUME loads it
/// at startup, its effects applied to `ed`.
pub(in crate::editor::tests) fn prelude_host(ed: &mut Editor) -> hume_scripting::SchemeHost {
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

/// Evaluates `src` on `ed`'s scripting host, or a new one when it has none,
/// and installs the host as `ed.scripting`. [`TEST_PRELUDE`] is defined
/// first, on the source's first line.
///
/// Not a fit for a test that needs `live_host!`'s LSP/timer access instead of
/// a bare `EditorHostImpl`, or one that inspects `eval_source`'s `Result`
/// itself rather than treating a failed eval as a test-harness bug.
pub(in crate::editor::tests) fn attach_script(ed: &mut Editor, src: &str) {
    let mut host = editor_host(ed);
    let mut init_host = crate::editor::host_impl::EditorHostImpl::new(&mut ed.state, &mut ed.view);
    host.eval_source(&format!("{TEST_PRELUDE} {src}"), &mut init_host)
        .expect("the test's script source must evaluate");
    ed.scripting = Some(host);
    activate_asked(ed);
}

/// An editor over `initial_state` with the script commands `source` defines.
pub(in crate::editor::tests) fn editor_with_script(initial_state: &str, source: &str) -> Editor {
    let mut ed = editor_from(initial_state);
    attach_script(&mut ed, source);
    ed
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

/// What every test source [`attach_script`], [`eval_with_real_host`] or
/// [`load_with_init`](super::load_with_init) evaluates can use, defined on
/// one line so prepending it moves no line of the source after it:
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
pub(in crate::editor::tests) const TEST_PRELUDE: &str = r#"(define (test-picker-keys on-select) (hashmap (make-default-comparator) "enter" (lambda (item token) (picker-close! token) (on-select item)) "esc" (lambda (token) (picker-close! token) (on-select #f)) "down" (lambda (token) (picker-move! token 1)) "up" (lambda (token) (picker-move! token -1)))) (define (text-of . values) (let ((port (open-output-string))) (let loop ((rest values) (first #t)) (unless (null? rest) (unless first (write-char #\space port)) (if (string? (car rest)) (write-string (car rest) port) (write (car rest) port)) (loop (cdr rest) #f))) (get-output-string port))) (define test-activations '()) (define (activate-after-init! plugin entry) (set! test-activations (cons (list plugin entry) test-activations)))"#;

/// `s` as a Scheme string literal.
pub(in crate::editor::tests) fn scheme_str(s: &str) -> String {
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

pub(crate) use hume_scripting::script_path_literal as script_path;

/// Write `source` as `<tmp>/init.scm`, evaluate it against the real
/// `EditorHostImpl`, and apply the effects it queued: the harness mirror of
/// `Editor::init_scripting`'s eval/apply pair. [`TEST_PRELUDE`] is
/// defined first, on the source's first line.
///
/// Applying is not optional: effects an eval queues (`bind-key!`,
/// `register-lsp-server!`, …) only take hold once `apply_script_effects` runs,
/// so skipping it silently drops every one of them.
pub(in crate::editor::tests) fn eval_with_real_host(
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
pub(in crate::editor::tests) fn install_source(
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

/// Evaluates `source` against the editor's `SchemeHost`, or a fresh one
/// installed on `ed` when it has none, for a test that only needs a
/// command/plugin defined, not a probe wrapped around one. An editor keeps
/// one host, as outside tests: procedures it holds from a host run only
/// on that host's interpreter.
pub(in crate::editor::tests) fn run(ed: &mut Editor, tmp: &std::path::Path, source: &str) {
    let host = editor_host(ed);
    install_source(ed, host, source, tmp);
}

/// Runs the command `name`, as a key bound to it would.
pub(in crate::editor::tests) fn call(ed: &mut Editor, name: &str) {
    call_counted(ed, name, Count::UNTYPED);
}

/// [`call`] with the count prefix `count`.
pub(in crate::editor::tests) fn call_counted(ed: &mut Editor, name: &str, count: Count) {
    ed.execute_keymap_command(name, count, false);
}

/// Defines a one-arg script command whose body is `body` and binds it to
/// `key` in Insert mode, for a test that presses `key` and expects `body`
/// (typically an `insert-key!` call) to run instead of any built-in Insert
/// binding for that key.
pub(in crate::editor::tests) fn bind_insert_key(
    ed: &mut Editor,
    tmp: &std::path::Path,
    key: &str,
    body: &str,
) {
    let source = format!(
        r#"(define-command! "insert-key-probe" "" (lambda (pane) {body}))
           (bind-key! 'insert "{key}" "insert-key-probe")"#
    );
    run(ed, tmp, &source);
}

/// Runs `body` as a script command; the command moves the cursor iff `body`'s
/// own assertion (embedded in the Scheme source) held. `body` may reference
/// `pane`, the pane the probe command was dispatched through.
pub(in crate::editor::tests) fn run_probe(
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
pub(in crate::editor::tests) fn log_probe(
    ed: &mut Editor,
    tmp: &std::path::Path,
    expr: &str,
) -> String {
    let source =
        format!(r#"(define-typed-command! "check" "" (lambda (pane) (log! 'info {expr})))"#);
    run(ed, tmp, &source);
    type_cmd(ed, ":check");
    ed.state.status_msg.text().unwrap().to_owned()
}

/// The events queued so far, in order.
pub(in crate::editor::tests) fn queued_events(
    ed: &Editor,
) -> Vec<&crate::editor::event::EditorEvent> {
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

/// Every queued `PendingWork::Call` in `pending_work`, in FIFO order,
/// ignoring the other items, for tests that assert on
/// specific queued callbacks (an `lsp-request!`/timer/prompt/menu/drawer/
/// picker callback). The proc and each held argument read back as the
/// editor's host reads them, and as the stand-ins they are in an editor
/// with no host.
pub(in crate::editor::tests) fn pending_calls(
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
