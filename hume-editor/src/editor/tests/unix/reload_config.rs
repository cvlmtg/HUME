//! End-to-end wiring test for `:reload-config`.
//!
//! `Editor::reset_config_state`'s per-surface contract (each config-owned
//! piece of state reverting to its compiled-in default) is tested in the
//! portable `tests/reload_config.rs`, which never resolves a config
//! directory and so needs no OS-path isolation. This file has the
//! one test that proves the actual `:reload-config` typed command wires
//! that reset to a real `init.scm` reload on disk.

use super::*;

use crate::cli::ConfigSource;
use crate::editor::keymap::Keymap;
use crate::editor::minibuf::history::HistoryKind;
use hume_core::BindMode;

/// `:reload-config`, dispatched through the real minibuffer path against a
/// real `init.scm` on disk: a bound key and a global option revert to their
/// compiled-in defaults, the reloaded file's own `define-command!` for the
/// same name registers cleanly (the builtin-conflict guard `reset_config_state`'s
/// doc warns about), and no error is logged.
#[test]
fn reload_config_command_resets_state_from_a_real_init_scm() {
    let fixture = ReloadFixture::new(
        r#"(bind-key! 'normal "Q" "move-down")
           (set-option! "scroll-margin" 9)
           (define-command! "bar" "doc" (lambda () (+ 1 0)))"#,
    );
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());

    assert_eq!(
        ed.state
            .config
            .keymap
            .lookup_command(BindMode::Normal, &[key('Q')]),
        Some("move-down".to_string()),
        "sanity: the initial init.scm must have applied"
    );
    assert_eq!(
        ed.state.settings.scroll_margin, 9,
        "sanity: the initial init.scm must have applied"
    );
    assert!(
        ed.state.config.registry.contains("bar"),
        "sanity: the initial init.scm must have applied"
    );

    fixture.write_init(r#"(define-command! "bar" "doc" (lambda () (+ 1 0)))"#);
    type_cmd(&mut ed, ":reload-config");

    assert_eq!(
        ed.state
            .config
            .keymap
            .lookup_command(BindMode::Normal, &[key('Q')]),
        Keymap::default().lookup_command(BindMode::Normal, &[key('Q')]),
        "bind-key! from the old init.scm must not survive the reload"
    );
    assert_eq!(
        ed.state.settings.scroll_margin,
        default_settings().scroll_margin,
        "set-option! from the old init.scm must not survive the reload"
    );
    assert!(
        ed.state.config.registry.contains("bar"),
        "the reloaded init.scm's own define-command! must register cleanly, \
         not trip the builtin-conflict check against the dropped command"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Trace),
        "sanity: init_scripting's routine 'runtime dir = …'/'data dir = …' \
         Trace lines must actually have logged something here, or the \
         assertion below (success despite non-empty Trace-only output) \
         proves nothing"
    );
    assert_eq!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "a reload whose only new log output is Trace-level must still \
         report success (regression test for MessageLog::totals \
         deliberately excluding Trace/Info from the before/after \
         comparison typed_reload_config gates on)"
    );
}

/// `:reload-config` must not leave an `on-buffer-enter`-driven `custom:<name>`
/// statusline element blank until the next buffer switch or save:
/// regression test for the real bug `resync_refires_buffer_enter_for_the_
/// focused_buffer` (`tests/reload_config.rs`) pins at the `resync_config_
/// state` level: `set-statusline-text!`'s target, `ConfigState::
/// statusline_text`, is correctly wiped by the reset (it's config-owned
/// state; the plugin that pushed it may not even be loaded by the new
/// config), but nothing repopulated it because `on-buffer-enter` (the only
/// hook `core:git-diff`'s `custom:git-branch` element (and this test's own
/// stand-in) refreshes from) was never in the resync replay.
///
/// `ed.settle()` runs once before the reload to set the buffer-enter diff's
/// baseline (`EditorState::last_entered_buffer`, which `editor_from` starts
/// `None`) to the focused buffer, so on reload the hook fires only through the
/// resync replay.
#[test]
fn reload_config_repopulates_statusline_text_pushed_from_on_buffer_enter() {
    // This test reloads the same `init.scm` unchanged, unlike every other
    // fixture user, which rewrites it via `write_init` before reloading.
    let fixture = ReloadFixture::new(
        r#"(register-hook! 'on-buffer-enter (lambda (pane)
             (set-statusline-text! pane "greeting" "hello")))"#,
    );
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    ed.settle();
    assert_eq!(
        custom_text(&ed, "greeting"),
        "hello",
        "sanity: the initial init.scm's hook must have fired at startup"
    );

    type_cmd(&mut ed, ":reload-config");

    assert_eq!(
        custom_text(&ed, "greeting"),
        "hello",
        "on-buffer-enter must re-fire for the focused buffer on reload, not \
         leave the element blank until the next switch or save"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
}

// --config override

/// `set_config_source` (the `--config` flag's editor-side setter) must make
/// `init_scripting` evaluate the override file instead of the default
/// `<config_dir>/init.scm`, even though a real, different `init.scm` exists
/// on disk right where the session's config dir would otherwise find it.
#[test]
fn config_override_is_evaluated_instead_of_default_init_scm() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);
    let override_path =
        fixture.write_override("override.scm", r#"(set-option! "scroll-margin" 42)"#);

    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.set_config_source(ConfigSource::File(override_path));
    ed.init_scripting(ed.read_config(), &mut Default::default());

    assert_eq!(
        ed.state.settings.scroll_margin, 42,
        "the --config override must be evaluated, not the default init.scm \
         (which would have set scroll-margin to 9)"
    );
}

/// `:reload-config` must re-run the *override* file, not fall back to the
/// default `init.scm` once scripting resets. The override has to survive
/// as session state across the reload, not just the initial `init_scripting`.
#[test]
fn config_override_survives_reload_config() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);
    let override_path =
        fixture.write_override("override.scm", r#"(set-option! "scroll-margin" 42)"#);

    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.set_config_source(ConfigSource::File(override_path.clone()));
    ed.init_scripting(ed.read_config(), &mut Default::default());
    assert_eq!(
        ed.state.settings.scroll_margin, 42,
        "sanity: the override must have applied at startup"
    );

    std::fs::write(&override_path, r#"(set-option! "scroll-margin" 7)"#).unwrap();
    type_cmd(&mut ed, ":reload-config");

    assert_eq!(
        ed.state.settings.scroll_margin, 7,
        "reload must re-evaluate the override file's new contents"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload of a valid override must not log any error; \
         messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
}

/// A way a config file read at startup stops being text this process can
/// read.
#[derive(Clone, Copy, Debug)]
enum Spoiled {
    Removed,
    Directory,
    NotText,
}

impl Spoiled {
    fn apply(self, path: &std::path::Path) {
        match self {
            Spoiled::Removed => std::fs::remove_file(path).unwrap(),
            Spoiled::Directory => {
                std::fs::remove_file(path).unwrap();
                std::fs::create_dir(path).unwrap();
            }
            Spoiled::NotText => std::fs::write(path, [0xff, 0xfe]).unwrap(),
        }
    }
}

/// An editor started on `source` in `fixture`'s directories, after a
/// `:reload-config` that found the config file at `path` `spoiled`.
fn reloaded_over(
    fixture: &ReloadFixture,
    source: ConfigSource,
    path: &std::path::Path,
    spoiled: Spoiled,
) -> Editor {
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.set_config_source(source);
    ed.init_scripting(ed.read_config(), &mut Default::default());
    spoiled.apply(path);
    type_cmd(&mut ed, ":reload-config");
    ed
}

/// Asserts `ed` refused its reload: the scroll margin its config set at
/// startup, `margin`, is in force, and the error names `path`.
fn assert_reload_refused(ed: &Editor, margin: usize, path: &std::path::Path, spoiled: Spoiled) {
    assert_eq!(
        ed.state.settings.scroll_margin, margin,
        "{spoiled:?}: a refused reload leaves the loaded config in force"
    );
    assert!(
        has_error(ed, &path.display().to_string()),
        "{spoiled:?}: the refusal must name the path; messages: {:?}",
        log_entries(ed)
    );
    assert_ne!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "{spoiled:?}: a reload that just errored must not also report success"
    );
}

/// `:reload-config` against an override that was read at startup and cannot
/// be read by reload time refuses before it resets anything. An explicit
/// `--config` path is an assertion, so a missing one refuses too.
#[test]
fn config_override_unreadable_at_reload_refuses_and_keeps_the_loaded_config() {
    for spoiled in [Spoiled::Removed, Spoiled::Directory, Spoiled::NotText] {
        let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);
        let override_path =
            fixture.write_override("override.scm", r#"(set-option! "scroll-margin" 42)"#);
        let ed = reloaded_over(
            &fixture,
            ConfigSource::File(override_path.clone()),
            &override_path,
            spoiled,
        );
        assert_reload_refused(&ed, 42, &override_path, spoiled);
    }
}

/// `:reload-config` against a default `init.scm` that is there and cannot
/// be read refuses before it resets anything.
#[test]
fn default_init_unreadable_at_reload_refuses_and_keeps_the_loaded_config() {
    for spoiled in [Spoiled::Directory, Spoiled::NotText] {
        let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);
        let init_path = fixture.config_dir.join("init.scm");
        let ed = reloaded_over(&fixture, ConfigSource::Default, &init_path, spoiled);
        assert_reload_refused(&ed, 9, &init_path, spoiled);
    }
}

/// A default `init.scm` that is gone by reload time is no error: the reload
/// resets to the compiled-in defaults and evaluates nothing.
#[test]
fn default_init_removed_at_reload_resets_to_the_defaults() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);
    let init_path = fixture.config_dir.join("init.scm");
    let ed = reloaded_over(
        &fixture,
        ConfigSource::Default,
        &init_path,
        Spoiled::Removed,
    );

    let default_margin = editor_from("-[a]>b\n").state.settings.scroll_margin;
    assert_ne!(default_margin, 9, "the config must set another margin");
    assert_eq!(ed.state.settings.scroll_margin, default_margin);
    assert_eq!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "messages: {:?}",
        log_entries(&ed)
    );
}

/// A `--config` override must work even with no resolvable config directory
/// at all: the whole point of an
/// explicit override is that it doesn't depend on the standard directories.
/// Both `init_scripting` and the `:reload-config` fail-fast pre-check must
/// treat the override as a valid config path.
#[test]
fn config_override_works_with_no_config_dir() {
    let scm_tmp = tempfile::tempdir().unwrap();
    let override_path = scm_tmp.path().join("override.scm");
    std::fs::write(&override_path, r#"(set-option! "scroll-margin" 42)"#).unwrap();
    // Isolate the scenario under test (no *config* dir) from data-dir and
    // runtime-dir resolution: missing ones would add warnings that are
    // indistinguishable from a real reload failure below.
    let data_tmp = tempfile::tempdir().unwrap();
    let runtime_tmp = tempfile::tempdir().unwrap();

    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = Dirs {
        data: Some(data_tmp.path().join("hume")),
        runtime: Some(runtime_tmp.path().to_path_buf()),
        ..Dirs::none()
    };
    ed.set_config_source(ConfigSource::File(override_path));
    ed.init_scripting(ed.read_config(), &mut Default::default());

    assert!(
        ed.scripting.is_some(),
        "a --config override must initialize scripting even with no \
         resolvable config directory"
    );
    assert_eq!(ed.state.settings.scroll_margin, 42);

    type_cmd(&mut ed, ":reload-config");

    assert_eq!(
        ed.state.settings.scroll_margin, 42,
        "reload must succeed (not fail-fast) when a --config override is set, \
         even with no config directory"
    );
    assert_eq!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "reload must report success, not the no-config-dir failure"
    );
}

// --no-config

/// `ConfigSource::Skip` (`--no-config`) must skip the user's `init.scm`:
/// `scroll-margin` stays at its compiled-in default despite the fixture's
/// `init.scm` setting it to 9, while still initialising the scripting host
/// itself (the bundled runtime Scheme load is a silent no-op here since
/// runtime directory is an empty tempdir, not exercised by this test).
#[test]
fn no_config_skips_init_scm_but_keeps_bundled_runtime() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);

    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.set_config_source(ConfigSource::Skip);
    ed.init_scripting(ed.read_config(), &mut Default::default());

    assert_eq!(
        ed.state.settings.scroll_margin,
        default_settings().scroll_margin,
        "--no-config must skip the fixture's init.scm entirely"
    );
    assert!(
        ed.scripting.is_some(),
        "--no-config must still initialize the scripting host"
    );
}

/// `:reload-config` must refuse outright under `--no-config`; see
/// `typed_reload_config`'s doc for why.
#[test]
fn reload_config_under_no_config_errors() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);

    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.set_config_source(ConfigSource::Skip);
    ed.init_scripting(ed.read_config(), &mut Default::default());

    type_cmd(&mut ed, ":reload-config");

    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error && e.text.contains("--no-config")),
        "reload-config under --no-config must log an error naming the flag; \
         messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
    assert_ne!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "a reload that just errored must not also report success"
    );
}

/// A `set-buffer-option!` written from an `on-language-set` hook (the
/// pattern `user-manual/docs/configuration.md` documents) must still be in
/// effect after `:reload-config`, not silently revert: `reset_config_state`
/// clears the buffer's language identity (see `clear_languages_all`)
/// precisely so `init_scripting`'s post-reload re-detect sweep is a real
/// `None -> Some` transition and the hook fires again, instead of hitting
/// `set_buffer_language`'s unchanged-value early return.
///
/// The fixture's runtime directory is an empty tempdir, so the real
/// `runtime/scheme/languages.scm` does not load. The test's own registration
/// is what makes `"rust"` detectable at all.
#[test]
fn reload_config_reapplies_on_language_set_buffer_overrides() {
    let init_scm = r#"(define-language! "rust" '("rs") '() '())
        (register-hook! 'on-language-set (lambda (buffer lang)
          (when (equal? lang "rust") (set-buffer-option! buffer "indent-width" 7))))"#;
    let fixture = ReloadFixture::new(init_scm);

    let file_tmp = tempfile::tempdir().unwrap();
    let file = file_tmp.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();

    let mut ed = start_headless(
        &[file],
        &test_cwd(),
        fixture.dirs(),
        crate::cli::ConfigSource::Default,
    );
    ed.settle();

    let bid = ed.focused_buffer_id();
    assert_eq!(
        ed.state.buffers.get(bid).overrides.indent_width,
        Some(7),
        "sanity: the initial init.scm's on-language-set hook must apply"
    );

    fixture.write_init(init_scm);
    type_cmd(&mut ed, ":reload-config");
    ed.settle();

    assert_eq!(
        ed.state.buffers.get(bid).overrides.indent_width,
        Some(7),
        "on-language-set's set-buffer-option! must reapply after reload: the \
         language didn't 'change' in the sense the buffer notices, but the \
         config that set it was just re-run"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
}

/// A buffer opened by a lazy `#:languages` plugin's activation body during
/// `:reload-config`'s own `init_scripting()` call must not get
/// `OnBufferOpen` fired twice; see the portable `tests/reload_config.rs`'s
/// `resync_does_not_refire_buffer_open_for_a_buffer_opened_by_this_reload`
/// for why `open-buffer!` is callable here at all (`EvalMode::Init` normally
/// rejects it). Here the double-fire risk is the ordinary open path
/// (`activate_and_register`'s own `apply_script_effects` →
/// `detect_pending_languages`, nested inside the same `detect_and_set_language`
/// call that activated the plugin, so it runs before `init_scripting` even
/// returns) against `resync_config_state`'s blanket re-fire loop, which runs
/// after.
///
/// `:reload-config` is dispatched as the *first* `init_scripting()` call (no
/// prior one) so the plugin's `open-buffer!` opens a new buffer
/// here rather than deduping against one from an earlier init.
///
/// Counts via a `indent-width` override incremented once per fire: a plain
/// "did it fire at all" check can't distinguish once from twice.
#[test]
fn reload_config_does_not_double_fire_buffer_open_for_a_plugin_opened_buffer() {
    let file_tmp = tempfile::tempdir().unwrap();
    let companion = file_tmp.path().join("companion.rs");
    std::fs::write(&companion, "fn companion() {}\n").unwrap();
    let companion_str = script_path(&companion);

    let init_scm = r#"(define-language! "rust" '("rs") '() '())
        (declare-plugin! "user/opener" #:languages '("rust"))"#;
    let fixture = ReloadFixture::new(init_scm);

    let plugin_dir = fixture
        ._data_tmp
        .path()
        .join("hume")
        .join("plugins")
        .join("user")
        .join("opener");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.scm"),
        format!(
            r#"(register-hook! 'on-buffer-open (lambda (buffer)
                 (set-buffer-option! buffer "indent-width" (+ 1 (get-buffer-option buffer "indent-width")))))
               (open-buffer! {companion_str})"#
        ),
    )
    .unwrap();

    let file = file_tmp.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();

    let mut ed = Editor::open(
        Some(hume_platform::path::AbsolutePath::rooted(file)),
        crate::editor::run::HEADLESS_TERMINAL,
        no_op_wake(),
        fixture.dirs(),
        test_cwd(),
    )
    .unwrap();
    type_cmd(&mut ed, ":reload-config");
    ed.settle();

    let companion_bid = ed
        .state
        .buffers
        .find_by_path(&AbsolutePath::canonicalize(&companion).unwrap())
        .expect("the plugin-opened buffer must be open");
    assert_eq!(
        ed.state.buffers.get(companion_bid).overrides.indent_width,
        Some(default_settings().indent_width + 1),
        "on-buffer-open must fire exactly once for the buffer this reload's own plugin \
         opened, not twice"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
}

/// A `:reload-config` whose new `init.scm` fails to evaluate must not claim
/// success: regression test for `typed_reload_config` unconditionally
/// reporting `Severity::Info, "Config reloaded"` after `init_scripting()`,
/// which overwrote the `status_msg` that `init_scripting`'s own
/// `Severity::Error` report had just set.
#[test]
fn reload_config_does_not_report_success_when_init_scm_errors() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 9)"#);
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    assert_eq!(
        ed.state.settings.scroll_margin, 9,
        "sanity: the initial init.scm must have applied"
    );

    fixture.write_init("(this-function-does-not-exist)");
    type_cmd(&mut ed, ":reload-config");

    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a broken init.scm must log an error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
    assert_ne!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "the reload must not report success when init.scm failed to evaluate"
    );
}

/// A `:set buffer language=` assertion on a buffer whose language can never
/// be auto-detected (no matching extension, glob, or shebang) must survive
/// `:reload-config`: regression test for `reset_config_state` clearing
/// `Buffer.language` and letting the post-reload re-detect sweep's plain
/// detection be the only thing that repopulates it, silently dropping an
/// explicit assertion detection could never have produced in the first place.
#[test]
fn reload_config_restores_an_explicit_buffer_language_detection_cannot_recover() {
    let init_scm = r#"(define-language! "notes" '() '() '())"#;
    let fixture = ReloadFixture::new(init_scm);

    let file_tmp = tempfile::tempdir().unwrap();
    let file = file_tmp.path().join("README"); // no extension: never auto-detected
    std::fs::write(&file, "hello\n").unwrap();

    let mut ed = start_headless(
        &[file],
        &test_cwd(),
        fixture.dirs(),
        crate::cli::ConfigSource::Default,
    );

    let bid = ed.focused_buffer_id();
    type_cmd(&mut ed, ":set buffer language=notes");
    assert_eq!(
        ed.state
            .buffers
            .get(bid)
            .language
            .map(|id| ed.state.config.languages.name_of(id)),
        Some("notes"),
        "sanity: the explicit :set must have applied"
    );

    fixture.write_init(init_scm);
    type_cmd(&mut ed, ":reload-config");

    assert_eq!(
        ed.state
            .buffers
            .get(bid)
            .language
            .map(|id| ed.state.config.languages.name_of(id)),
        Some("notes"),
        "an explicit :set buffer language= assertion must survive :reload-config even \
         though detection alone can never recover it for this file"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
}

// :reload-config must not drop a startup-registered grammar

/// `init_scripting`'s unconditional `scheme/grammars.scm` eval is the only
/// place a grammar gets registered, and `:reload-config` re-enters it after
/// `reset_config_state` tears down the previous `LanguageRegistry`
/// (`clear_languages_all`). `clear_languages_all` clears `Buffer.syntax` too,
/// so a buffer whose language fails to re-detect after reload holds no
/// `Arc<GrammarBundle>` from the discarded registry.
///
/// Uses the JSON grammar fixture installed by `StagedGrammarFixture`
/// (real runtime directory, so the real language data and
/// `grammars.scm` registrar run both times) with no `core:plum` in
/// `init.scm` at all, so the survival is core's doing, not a reload
/// re-running an install command.
#[test]
fn reload_config_keeps_a_startup_grammar_registered() {
    test_fixtures::require_grammars(&["json"]);
    let fixture = StagedGrammarFixture::new("json", "");

    let file_tmp = tempfile::tempdir().unwrap();
    let file = file_tmp.path().join("data.json");
    std::fs::write(&file, "{\"x\": 1}\n").unwrap();

    let mut ed = start_headless(
        &[file],
        &test_cwd(),
        fixture.dirs(),
        crate::cli::ConfigSource::Default,
    );

    let bid = ed.focused_buffer_id();
    assert!(
        ed.state.config.languages.has_grammar("json"),
        "sanity: the initial init_scripting must have registered the grammar"
    );
    ed.reparse_stale_buffers();
    assert!(
        ed.state.buffers.get(bid).syntax.is_some(),
        "sanity: the buffer must be highlighted before reload"
    );

    fixture.write_init("");
    type_cmd(&mut ed, ":reload-config");
    drop(fixture);

    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
    assert!(
        ed.state.config.languages.has_grammar("json"),
        "the grammar must still be registered after :reload-config re-enters init_scripting"
    );
    ed.reparse_stale_buffers();
    assert!(
        ed.state.buffers.get(bid).syntax.is_some(),
        "the buffer must still be highlighted after :reload-config"
    );
}

// :reload-config with no resolvable config directory fails fast

/// `typed_reload_config` reads the config *before* touching anything:
/// past `reset_config_state`, which wipes languages/keymap/theme/highlighting,
/// `init_scripting`'s own `None`-directory early return leaves the editor
/// permanently degraded, with `scripting` left `None`. This asserts nothing
/// was touched at all:
/// the error is reported, and a live config override (a bound key) survives
/// untouched.
#[test]
fn reload_config_with_no_config_dir_fails_fast_and_resets_nothing() {
    let mut ed = editor_from("-[a]>b\n");
    // No scripting host at all, mirroring what a real editor looks like when
    // `Editor::start`'s caller never resolved a config dir either. Still has
    // a live keymap override from `Editor::bootstrap`'s own `ConfigState::new`,
    // which the failed reload must leave untouched.
    ed.state.config.keymap.bind(
        BindMode::Normal,
        &[key('Q')],
        "move-down".into(),
        hume_core::ConfigOrigin::User,
    );
    assert_eq!(
        ed.state
            .config
            .keymap
            .lookup_command(BindMode::Normal, &[key('Q')]),
        Some("move-down".to_string()),
        "sanity: the override must be live before the failed reload"
    );

    type_cmd(&mut ed, ":reload-config");

    assert_eq!(
        ed.state
            .config
            .keymap
            .lookup_command(BindMode::Normal, &[key('Q')]),
        Some("move-down".to_string()),
        "a reload that fails before touching anything must leave the live \
         keymap override in place, not reset it and then fail to reload"
    );
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "the failure must be reported, not silent"
    );
    assert_ne!(
        ed.state.status_msg.text(),
        Some("Config reloaded"),
        "a failed reload must not report success"
    );
}

// :reload-config twice in a row

/// Two reloads back to back must both fully apply the (changing) config on
/// disk. Each reload captures its own `ReloadSnapshot` (`pre_reload_bids`, and
/// the explicit languages `take_explicit_languages` empties once), so the
/// second reload reads nothing the first one left behind.
#[test]
fn reload_config_twice_in_a_row_both_apply_cleanly() {
    let fixture = ReloadFixture::new(r#"(set-option! "scroll-margin" 3)"#);
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    assert_eq!(
        ed.state.settings.scroll_margin, 3,
        "sanity: first init must apply"
    );

    fixture.write_init(r#"(set-option! "scroll-margin" 5)"#);
    type_cmd(&mut ed, ":reload-config");
    assert_eq!(
        ed.state.settings.scroll_margin, 5,
        "first reload must apply the updated value"
    );

    fixture.write_init(r#"(set-option! "scroll-margin" 9)"#);
    type_cmd(&mut ed, ":reload-config");
    assert_eq!(
        ed.state.settings.scroll_margin, 9,
        "second reload must apply the value again, not reuse stale state \
         from the first reload"
    );
    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "neither reload may log an error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );
}

// :reload-config's explicit-language restore skips a closed buffer

/// A bid whose buffer closed between the snapshot and the resync sweep must
/// not have its pre-reload explicit language restored. `ReloadSnapshot::
/// survives` reads `bid`'s current liveness, not a stale stamp, so a closed
/// bid (its slot freed; see `close_buffer`, which allocates a
/// fresh `BufferId` for its last-buffer scratch replacement rather than
/// reusing the closed one) never passes.
///
/// Drives `reset_config_state`/`init_scripting` directly (not the full
/// `:reload-config` command) so the close can land deterministically between
/// the snapshot and the sweep, rather than depending on exact Scheme
/// plugin-activation reentrancy timing to land a real `close-buffer!` inside
/// the sweep's window.
#[test]
fn reload_config_explicit_language_restore_skips_a_bid_that_closed_after_the_snapshot() {
    let init_scm = r#"(define-language! "notes" '() '() '())"#;
    let fixture = ReloadFixture::new(init_scm);

    let file_tmp = tempfile::tempdir().unwrap();
    let file = file_tmp.path().join("README"); // no extension: never auto-detected
    std::fs::write(&file, "hello\n").unwrap();

    let mut ed = start_headless(
        &[file],
        &test_cwd(),
        fixture.dirs(),
        crate::cli::ConfigSource::Default,
    );
    let bid = ed.focused_buffer_id();
    type_cmd(&mut ed, ":set buffer language=notes");
    assert_eq!(
        ed.state
            .buffers
            .get(bid)
            .language
            .map(|id| ed.state.config.languages.name_of(id)),
        Some("notes"),
        "sanity: the explicit :set must have applied"
    );
    // A second buffer so `bid`'s close below frees its slot outright instead
    // of hitting the last-buffer scratch-replacement branch.
    use hume_editing::text::BufferText;
    ed.open_scratch(BufferText::from("x\n"));

    let mut snapshot = ed.reset_config_state();
    ed.scripting = None;

    // The close lands between the snapshot and the sweep that would
    // otherwise restore onto `bid`: `bid`'s slot is now freed.
    ed.close_buffer(bid)
        .expect("the buffer has no unsaved changes and runs no pipe");
    assert!(
        ed.state.buffers.try_get(bid).is_none(),
        "setup: bid's slot must actually be freed"
    );

    ed.init_scripting(ed.read_config(), &mut snapshot);

    assert!(
        ed.state.buffers.try_get(bid).is_none(),
        "bid must still be gone; nothing should have resurrected it"
    );

    drop(fixture);
}

// :reload-config preserves editing state: undo, jump list, minibuf
// history, registers, mode/selection, and pane focus

/// A real `:reload-config` dispatch must leave every piece of *editing*
/// state exactly as `typed_reload_config`'s doc comment promises: "buffers,
/// panes, undo history, registers, and running LSP server processes are
/// untouched; only config resets". Drives each piece of state through the
/// same key/command DSL a user would (not direct field pokes), then
/// verifies each one still *works* after the reload, not just that a
/// field happens to hold the same value, but that undo actually undoes,
/// jump-backward actually navigates, and the recalled history entry is the
/// one that was typed.
#[test]
fn reload_config_preserves_undo_jumplist_history_registers_mode_and_focus() {
    let fixture = ReloadFixture::new("");
    let mut ed = editor_from("-[o]>ne\ntwo\nthree\nfour\nfive\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());

    let pre_reload_bid = ed.focused_buffer_id();
    let pre_reload_pid = ed.view.focused_pane();
    let text_before_edit = ed.doc().text().to_string();

    // Jump list: a large motion (goto-buffer-end) records the pre-jump
    // position (line 0). `ge`'s own binding is verified in defaults.rs;
    // see `goto_buffer_end_records_jump` for the same pattern.
    ed.feed_key(key('g'));
    ed.feed_key(key('e'));

    // Undo history: one real edit.
    ed.feed_key(key('i'));
    ed.feed_key(key('X'));
    ed.feed_key(key_esc());
    assert!(
        ed.doc().text().to_string().contains('X'),
        "sanity: the edit must have landed"
    );

    // Registers: written directly (not via a yank keybinding) so this test
    // doesn't also depend on knowing which register a plain `yy` targets.
    ed.state
        .registers
        .write_text('5', ps(&["preserved-register-text"]));

    // Minibuf command history: a real command dispatch, not a buffer- or
    // focus-changing one (`:messages`/`:ls` would open a new view and
    // confuse the focused-buffer assertion below).
    type_cmd(&mut ed, ":set global scroll-margin=5");

    let mode_before = ed.state.mode();
    let selections_before = ed.current_selections().clone();

    fixture.write_init("");
    type_cmd(&mut ed, ":reload-config");

    assert!(
        !ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "a real reload must not log any error; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| format!("{:?}: {}", e.severity, e.text))
            .collect::<Vec<_>>()
    );

    // Pane/buffer focus, mode, and selection: unchanged by a config reset.
    assert_eq!(
        ed.focused_buffer_id(),
        pre_reload_bid,
        "the focused buffer must not change"
    );
    assert_eq!(
        ed.view.focused_pane(),
        pre_reload_pid,
        "the focused pane must not change"
    );
    assert_eq!(
        ed.state.mode(),
        mode_before,
        "the editing mode must not change"
    );
    assert_eq!(
        ed.current_selections(),
        &selections_before,
        "the cursor/selection must not move"
    );

    // Registers: still readable.
    assert_eq!(
        reg(&ed, '5'),
        vec!["preserved-register-text".to_string()],
        "a written register must survive the reload"
    );

    // Minibuf command history: the pre-reload command is still there:
    // `:reload-config` itself is pushed onto the same ring right before it
    // dispatches (`handle_command` records raw input before `execute_command_line`
    // runs), so it's expected as the newest entry alongside it.
    assert_eq!(
        ed.state
            .history
            .get(HistoryKind::Command)
            .entries()
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            "set global scroll-margin=5".to_string(),
            "reload-config".to_string(),
        ],
        "command history must survive the reload"
    );

    // Undo history: the pre-reload edit must still be undoable.
    ed.feed_key(key('u'));
    assert_eq!(
        ed.doc().text().to_string(),
        text_before_edit,
        "undo must still be able to reach the pre-edit, pre-reload text"
    );

    // Jump list: jump-backward must still reach the pre-jump position.
    ed.feed_key(key_ctrl('o'));
    assert_eq!(
        ed.current_view().primary().head().offset(),
        co(0),
        "jump-backward must still return to the position recorded before \
         the reload (start of the buffer, before the goto-buffer-end jump)"
    );
}

/// Every value the outgoing engine left with the editor is dropped before
/// `:reload-config` drops that engine: a collection in the new one then
/// traces no root into the old heap. One store of each kind holds a value
/// over a box: a command, a hook, a pending timer, an async job's callback,
/// an open picker's binding and payload.
#[test]
fn a_collection_after_reload_traces_nothing_from_the_old_engine() {
    let fixture = ReloadFixture::new(
        r#"(define-typed-command! "count" ""
             (let ((n 0)) (lambda () (set! n (+ n 1)))))
           (register-hook! 'on-buffer-save
             (let ((cell (box 1))) (lambda (pane) (unbox cell))))
           (define-typed-command! "fill" ""
             (lambda (pane)
               (after! 100000 (let ((cell (box 1))) (lambda () (unbox cell))))
               (spawn-async! "sleep" '("10")
                 (let ((cell (box 1))) (lambda (result) (unbox cell))))
               (picker-show! pane (list (cons "one" (hashmap (make-default-comparator) 'cell (box 1))))
                 (hashmap (make-default-comparator) "enter" (let ((cell (box 1))) (lambda (choice token) (unbox cell)))))))"#,
    );
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    type_cmd(&mut ed, ":count");
    type_cmd(&mut ed, ":fill");
    assert!(
        ed.state.input.picker().is_some(),
        "sanity: :fill opened its picker"
    );

    fixture.write_init(super::super::gc_rooting::CHURN);
    ed.execute_typed("reload-config", None)
        .expect(":reload-config runs");
    type_cmd(&mut ed, ":churn");

    let errors = error_log(&ed);
    assert!(errors.is_empty(), "{errors:?}");
}

/// `:reload-config` runs `init.scm` while the editor's screen is up: a
/// top-level `run-inline-output!` raises instead of running its program
/// over the screen.
#[test]
fn reload_config_keeps_init_scm_programs_off_the_live_screen() {
    let fixture = ReloadFixture::new("");
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    ed.tui = crate::editor::tui::Tui::OnHeadless;

    let record = fixture.config_dir.join("ran.txt");
    fixture.write_init(&format!(
        r#"(set-option! "scroll-margin" 9)
           (run-inline-output! "sh" (list "-c" ": > \"$1\"" "sh" {}))"#,
        script_path(&record)
    ));
    type_cmd(&mut ed, ":reload-config");

    assert!(has_error(
        &ed,
        "runs only inside an #:inline-output command"
    ));
    assert!(!record.exists(), "the program must not run");
    assert_eq!(ed.inline_output_enter_count(), 0);
    assert_eq!(
        ed.state.settings.scroll_margin, 9,
        "the forms before it apply"
    );
}

/// The servers a lazy `#:languages` plugin registers keep running across
/// `:reload-config`: the reload's re-detect activates the plugin again,
/// which registers them before `resync_config_state` reconciles, so the
/// buffer stays attached to the same instance without a `didClose`.
#[test]
fn reload_keeps_the_servers_a_language_plugin_registers() {
    let fixture = ReloadFixture::new(
        r#"(define-language! "rust" '("rs") '() '())
           (declare-plugin! "user/ra" #:languages '("rust"))"#,
    );
    let plugin_dir = fixture.data_dir.join("plugins/user/ra");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.scm"),
        r#"(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")
           (set-language-servers! "rust" '("rust-analyzer"))"#,
    )
    .unwrap();
    let file_tmp = tempfile::tempdir().unwrap();
    let file = file_tmp.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();

    let backend = crate::editor::tests::lsp::rig::answering(2);
    let notifications = backend.server_notification_log();
    let mut ed = editor_from("-[a]>\n");
    ed.state.lsp = crate::editor::lsp::LspState::with_backend(Box::new(backend));
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    ed.settle();
    ed.drain_lsp();
    let bid = ed.focused_buffer_id();
    let started = ed.state.lsp.instances_named_for_test("rust-analyzer");
    assert_eq!(started.len(), 1, "sanity: the plugin's server must start");

    type_cmd(&mut ed, ":reload-config");
    ed.settle();

    assert_eq!(
        ed.state.lsp.instances_named_for_test("rust-analyzer"),
        started
    );
    assert_eq!(
        ed.state
            .buffer_positions
            .lsp
            .servers(bid)
            .collect::<Vec<_>>(),
        started
    );
    let methods: Vec<String> = notifications
        .borrow()
        .iter()
        .map(|(_, method, _)| method.clone())
        .collect();
    assert_eq!(methods, ["initialized", "textDocument/didOpen"]);
}

/// After `:reload-config`, a plugin scoped to a buffer's language hears of
/// that buffer the way it does at startup: its language set, then one open.
#[test]
fn reload_config_replays_one_open_per_buffer_in_scope() {
    let fixture = ReloadFixture::new(
        r#"(define-language! "rust" '("rs") '() '())
           (declare-plugin! "./scoped.scm" #:languages '("rust"))"#,
    );
    std::fs::write(
        fixture.config_dir.join("scoped.scm"),
        r#"(register-hook! 'on-language-set (lambda (p l) (log! 'trace "tp set")))
           (register-hook! 'on-buffer-open (lambda (p) (log! 'trace "tp open")))
           (register-hook! 'on-buffer-close (lambda (p) (log! 'trace "tp close")))"#,
    )
    .unwrap();
    let mut ed = editor_from("-[a]>b\n");
    ed.state.dirs = fixture.dirs();
    ed.init_scripting(ed.read_config(), &mut Default::default());
    let file = fixture.config_dir.join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    open_path(&mut ed, &file);
    ed.settle();
    assert_eq!(tp_log(&ed), ["set", "open"]);

    type_cmd(&mut ed, ":reload-config");
    ed.settle();

    assert_eq!(tp_log(&ed), ["set", "open", "set", "open"]);
}
