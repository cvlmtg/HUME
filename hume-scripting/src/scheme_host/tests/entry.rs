//! The entry points the editor drives a [`SchemeHost`] through.

use hume_core::{BlockCommentTokens, HostToken, LanguageFields, LineCommentTokens, OsWait};

use super::plugins::{load_failure, plugin_host};
use super::*;
use crate::host::{
    BufferHost, BufferOptionReads, BufferOptionWrites, CommandHost, CommandReads, CursorHost,
    EventHost, EventReads, EventShape, EventWrites, LanguageHost, SettingsHost, SettingsReads,
    SettingsWrites, WorkspaceHost,
};
use crate::lazy::PluginStatus;
use crate::scheme_host::{RuntimeFile, runtime_files};
use crate::testing::null_host::{CommandStoreHost, HELD_EVENT};
use crate::testing::recording_host::RecordingHost;
use crate::types::ConcealOverlaps;
use crate::visibility::Audience;

/// A host with HUME's libraries and none of the tests'.
fn plain_host(dirs: &Dirs) -> SchemeHost {
    SchemeHost::new(TestClock::new(), dirs, &OsWait::default())
}

/// A directory holding `files`, each a path under it and its text.
pub(super) fn dir_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temp dir");
    for (path, text) in files {
        let file = dir.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a file has a directory"))
            .expect("the directory is made");
        std::fs::write(file, text).expect("the file is written");
    }
    dir
}

/// The directories of an editor whose runtime directory is `runtime`.
fn runtime_dirs(runtime: &tempfile::TempDir) -> Dirs {
    Dirs {
        runtime: Some(runtime.path().to_path_buf()),
        ..Dirs::none()
    }
}

/// The names of the grammars the sweeps of `effects` name, in order.
fn swept(effects: &[Effect]) -> Vec<&str> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::GrammarSweep(name) => name.as_str(),
            other => panic!("{other:?} is no grammar sweep"),
        })
        .collect()
}

/// The messages the host holds, as text with their severity.
pub(super) fn messages(host: &mut SchemeHost) -> Vec<(Severity, String)> {
    host.take_pending_messages()
}

/// The declarations of a `prelude` runtime library that defines every name
/// its row exports.
const PRELUDE: &str = r#"(import (scheme base) (hume editor))
(export bind-keys! unbind-keys! configure-statusline!)
(begin
  (define-syntax bind-keys!
    (syntax-rules ()
      ((_ mode (key cmd) ...) (begin (bind-key! mode key cmd) ...))))
  (define-syntax unbind-keys!
    (syntax-rules () ((_ mode key ...) #t)))
  (define (configure-statusline! left center right) (list left center right))
  (bind-key! 'normal "g p" "move-left"))
"#;

#[test]
fn the_users_code_finds_every_layer_imported() {
    let mut host = plain_host(&Dirs::none());
    host.eval_source(
        r#"(unless (and (procedure? call!)
                        (procedure? path-join)
                        (procedure? run-capture!)
                        (procedure? platform-os)
                        (procedure? string-width)
                        (procedure? fold)
                        (procedure? list-sort)
                        (procedure? string-index)
                        (box? (box 1))
                        (set? (set (make-default-comparator)))
                        (hashmap? (hashmap (make-default-comparator) 'a 1)))
             (error "a layer is missing"))"#,
        &mut NullHost,
    )
    .expect("every layer is imported");
}

#[test]
fn a_definition_of_the_users_code_stays_for_its_later_sources() {
    let mut host = plain_host(&Dirs::none());
    host.eval_source("(define kept 41)", &mut NullHost)
        .expect("the definition evaluates");
    host.eval_source(
        r#"(unless (= (+ kept 1) 42) (error "lost"))"#,
        &mut NullHost,
    )
    .expect("a later source sees it");
}

#[test]
fn an_init_file_that_is_absent_answers_no_effects() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let mut host = plain_host(&Dirs::none());
    let effects = host
        .eval_init(&dir.path().join("init.scm"), None, 1000, &mut NullHost)
        .expect("a missing file is no error");
    assert!(effects.is_empty(), "{effects:?}");
}

#[test]
fn an_init_file_returns_its_effects_and_includes_a_file_beside_it() {
    let dir = dir_with(&[
        (
            "init.scm",
            "(include \"more.scm\")\n(bind-key! 'normal \"g a\" from-more)",
        ),
        ("more.scm", "(define from-more \"move-left\")"),
    ]);
    let mut host = plain_host(&Dirs::none());
    let effects = host
        .eval_init_file(&dir.path().join("init.scm"), 1000, &mut NullHost)
        .expect("the file evaluates");
    assert!(
        matches!(&effects[..], [Effect::BindKey { cmd, .. }] if cmd == "move-left"),
        "{effects:?}"
    );
}

#[test]
fn a_failed_init_file_reports_under_its_file_name_with_the_position() {
    let dir = dir_with(&[(
        "init.scm",
        "(bind-key! 'normal \"g a\" \"move-left\")\n(error \"boom\" 7)",
    )]);
    let init = dir.path().join("init.scm");
    let mut host = plain_host(&Dirs::none());
    let error = host
        .eval_init_file(&init, 1000, &mut NullHost)
        .expect_err("the file raises");
    let mut lines = error.message.lines();
    assert_eq!(lines.next(), Some("init.scm: boom 7"));
    let position = lines.next().expect("the report has a position");
    assert!(position.ends_with("init.scm:2:1"), "{position}");
    assert!(error.effects.is_empty(), "{:?}", error.effects);
}

#[test]
fn an_init_file_resolves_a_local_plugin_beside_it() {
    let dir = dir_with(&[
        (
            "init.scm",
            r#"(declare-plugin! "./local.scm" #:commands '("local-run"))"#,
        ),
        (
            "local.scm",
            r#"(define-command! "local-run" "doc" (lambda () 1))"#,
        ),
    ]);
    let mut host = plain_host(&Dirs::none());
    let mut store = CommandStoreHost::default();
    host.eval_init_file(&dir.path().join("init.scm"), 1000, &mut store)
        .expect("the file evaluates");
    assert!(store.command_holder("local-run").is_some());
    assert!(messages(&mut host).is_empty());
}

#[test]
fn an_exit_in_an_init_file_keeps_what_ran_before_it_and_reports_nothing() {
    let dir = dir_with(&[(
        "init.scm",
        r#"(define-command! "before" "doc" (lambda () 1))
           (bind-key! 'normal "g a" "before")
           (exit)
           (define-command! "after" "doc" (lambda () 1))
           (bind-key! 'normal "g b" "after")"#,
    )]);
    let mut host = plain_host(&Dirs::none());
    let mut store = CommandStoreHost::default();
    let effects = host
        .eval_init_file(&dir.path().join("init.scm"), 1000, &mut store)
        .expect("a successful exit is no error");
    assert!(
        matches!(&effects[..], [Effect::BindKey { cmd, .. }] if cmd == "before"),
        "{effects:?}"
    );
    assert!(store.command_holder("before").is_some());
    assert!(store.command_holder("after").is_none());
    assert!(messages(&mut host).is_empty());
}

#[test]
fn a_failing_exit_in_an_init_file_is_an_error_naming_the_status_and_drops_its_effects() {
    let dir = dir_with(&[(
        "init.scm",
        "(bind-key! 'normal \"g a\" \"move-left\")\n(exit 2)",
    )]);
    let mut host = plain_host(&Dirs::none());
    let error = host
        .eval_init_file(&dir.path().join("init.scm"), 1000, &mut NullHost)
        .expect_err("a failing exit is an error");
    assert_eq!(
        error.message,
        "init.scm: exit: the script ended with status 2"
    );
    assert!(error.effects.is_empty(), "{:?}", error.effects);
}

#[test]
fn a_command_that_exits_ends_by_its_status() {
    let (mut host, _) = host();
    let mut store = CommandStoreHost::default();
    host.eval_source(
        r#"(define-command! "leave" "doc"
             (lambda (status) (queue-effect! "queued") (exit status) (queue-effect! "unreached")))"#,
        &mut store,
    )
    .expect("the command is defined");
    let effects = host
        .call_script_cmd_by_name("leave", vec![ScriptValue::Bool(true)], &mut store)
        .expect("a successful exit is no error");
    assert_eq!(swept(&effects), ["queued"]);
    let error = host
        .call_script_cmd_by_name("leave", vec![ScriptValue::Int(2)], &mut store)
        .expect_err("a failing exit is an error");
    assert_eq!(error.message, "exit: the script ended with status 2");
    assert!(error.effects.is_empty(), "{:?}", error.effects);
    assert!(messages(&mut host).is_empty());
}

#[test]
fn the_runtime_files_are_each_runtime_library_and_the_languages_before_the_grammars() {
    assert_eq!(
        runtime_files().collect::<Vec<_>>(),
        [
            RuntimeFile::Library("prelude"),
            RuntimeFile::Library("shells"),
            RuntimeFile::Script("languages"),
            RuntimeFile::Library("grammars"),
        ]
    );
}

#[test]
fn every_shipped_runtime_file_loads_and_each_library_imports_what_it_declares() {
    let mut host = shipped_host();
    let mut editor = RecordingHost::new();
    for library in LIBRARIES {
        if library.runtime_file().is_none() {
            continue;
        }
        let names: Vec<&str> = host.layers.exported_names(library).collect();
        assert!(!names.is_empty(), "{:?} exports nothing", library.name());
        let source = format!(
            "(import (only ({}) {}))",
            library.name().join(" "),
            names.join(" ")
        );
        host.eval_source(&source, &mut editor)
            .unwrap_or_else(|error| panic!("{source}: {error}"));
    }
    assert_eq!(messages(&mut host), []);
}

#[test]
fn a_runtime_file_is_nothing_with_no_runtime_directory_or_no_file() {
    let mut host = plain_host(&Dirs::none());
    let runtime = tempfile::tempdir().expect("a temp dir");
    let mut in_empty = plain_host(&runtime_dirs(&runtime));
    let mut store = CommandStoreHost::default();
    for file in runtime_files() {
        for host in [&mut host, &mut in_empty] {
            let effects = host
                .eval_runtime(file, 1000, &mut store)
                .expect("a missing file is no error");
            assert!(effects.is_empty(), "{file:?}");
        }
    }
    in_empty
        .eval_source(
            r#"(when (name-exists? "configure-statusline!")
                 (error "a library that did not load is no layer"))"#,
            &mut store,
        )
        .expect("no runtime library is a layer");
}

#[test]
fn a_runtime_script_runs_as_hume_in_an_environment_the_user_does_not_see() {
    let runtime = dir_with(&[(
        "scheme/languages.scm",
        "(import (test host))\n(define leaked (owner-code))\n(queue-effect! (number->string leaked))",
    )]);
    let (mut host, _) = host_in(&runtime_dirs(&runtime));
    let effects = host
        .eval_runtime(RuntimeFile::Script("languages"), 1000, &mut NullHost)
        .expect("the script evaluates");
    assert_eq!(swept(&effects), ["1"]);
    let Halted::Error(report) = halted(&mut host, "leaked") else {
        panic!("the user's environment lacks the script's definition");
    };
    assert!(report.starts_with("unbound variable"), "{report}");
}

#[test]
fn a_failed_runtime_script_reports_under_its_runtime_path() {
    let runtime = dir_with(&[("scheme/languages.scm", "(define a 1)\n(error \"boom\")")]);
    let mut host = plain_host(&runtime_dirs(&runtime));
    let error = host
        .eval_runtime(RuntimeFile::Script("languages"), 1000, &mut NullHost)
        .expect_err("the script raises");
    let mut lines = error.message.lines();
    assert_eq!(lines.next(), Some("runtime/scheme/languages.scm: boom"));
    let position = lines.next().expect("the report has a position");
    assert!(position.ends_with("languages.scm:2:1"), "{position}");
}

#[test]
fn a_runtime_library_that_loads_is_a_layer_of_every_environment() {
    let runtime = dir_with(&[("scheme/prelude.scm", PRELUDE)]);
    let data = dir_with(&[(
        "plugins/acme/demo/plugin.scm",
        r#"(bind-keys! 'normal ("g d" "move-right"))
           (define-command! "demo-run" "doc"
             (lambda () (car (configure-statusline! 1 2 3))))"#,
    )]);
    let dirs = Dirs {
        data: Some(data.path().to_path_buf()),
        ..runtime_dirs(&runtime)
    };
    let mut host = plain_host(&dirs);
    let mut store = CommandStoreHost::default();
    host.eval_source(
        r#"(when (name-exists? "configure-statusline!") (error "exported before it loaded"))"#,
        &mut store,
    )
    .expect("the library is no layer yet");

    let loaded = host
        .eval_runtime(RuntimeFile::Library("prelude"), 1000, &mut store)
        .expect("the library loads");
    assert!(
        matches!(&loaded[..], [Effect::BindKey { cmd, origin, .. }]
            if cmd == "move-left" && *origin == hume_core::ConfigOrigin::Bundled),
        "{loaded:?}"
    );

    let effects = host
        .eval_source(
            r#"(unless (name-exists? "configure-statusline!") (error "not exported"))
               (unless (equal? (configure-statusline! 1 2 3) '(1 2 3)) (error "not the library's"))
               (bind-keys! 'normal ("g a" "move-left") ("g b" "move-down"))
               (load-plugin! "acme/demo")
               (unless (= (call! "demo-run") 1) (error "the plugin lacks the layer"))"#,
            &mut store,
        )
        .expect("the user's code and the plugin find the library imported");
    assert_eq!(effects.len(), 3, "{effects:?}");
    assert!(messages(&mut host).is_empty());
}

#[test]
fn a_failed_runtime_library_reports_its_file_and_is_no_layer() {
    let runtime = dir_with(&[(
        "scheme/prelude.scm",
        "(import (scheme base))\n(begin\n  (define configure-statusline! 1)\n  (car 5))",
    )]);
    let data = dir_with(&[("plugins/acme/demo/plugin.scm", "(define loaded 1)")]);
    let dirs = Dirs {
        data: Some(data.path().to_path_buf()),
        ..runtime_dirs(&runtime)
    };
    let mut host = plain_host(&dirs);
    let mut store = CommandStoreHost::default();
    let error = host
        .eval_runtime(RuntimeFile::Library("prelude"), 1000, &mut store)
        .expect_err("the library raises");
    let mut lines = error.message.lines();
    let first = lines.next().expect("the report has a line");
    assert!(first.starts_with("runtime/scheme/prelude.scm: "), "{first}");
    let position = lines.next().expect("the report has a position");
    assert!(position.ends_with("prelude.scm:4:3"), "{position}");

    host.eval_source(
        r#"(when (name-exists? "configure-statusline!") (error "a failed library is a layer"))
           (load-plugin! "acme/demo")"#,
        &mut store,
    )
    .expect("the user's code and a plugin run without the library");
    assert!(messages(&mut host).is_empty());
    assert!(host.has_any_loaded_plugin());
}

#[test]
fn an_entry_activates_through_the_host_and_hands_back_its_effects() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/demo/manifest.scm",
            r#"(declare-plugin! "acme/demo" #:commands '("demo-run"))"#,
        ),
        (
            "acme/demo/plugin.scm",
            r#"(import (test host))
               (define mode (mode-code))
               (bind-key! 'normal "g d" "demo-run")
               (define-command! "demo-run" "doc" (lambda () mode))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    host.eval_source(r#"(load-plugin! "acme/demo")"#, &mut store)
        .expect("the manifest loads");
    let id = EntryId::main(PluginId::parse("acme/demo").expect("a valid plugin id"));
    assert_eq!(host.plugin_status(&id), Some(PluginStatus::Declared));

    let effects = host
        .activate_plugin_inline(&id, 1000, &mut store)
        .expect("the entry activates");
    assert!(
        matches!(&effects[..], [Effect::BindKey { cmd, origin, .. }]
            if cmd == "demo-run" && *origin == hume_core::ConfigOrigin::Plugin),
        "{effects:?}"
    );
    assert_eq!(host.plugin_status(&id), Some(PluginStatus::Loaded));
    // The body ran as a lazy activation: mode 3.
    holds_on(&mut host, &mut store, r#"(= (call! "demo-run") 3)"#);
    let again = host
        .activate_plugin_inline(&id, 1000, &mut store)
        .expect("a loaded entry activates to nothing");
    assert!(again.is_empty());
}

#[test]
fn an_entry_that_raises_is_contained_and_reported() {
    let (mut host, dir) = plugin_host(&[
        (
            "acme/bad/manifest.scm",
            r#"(declare-plugin! "acme/bad" #:commands '("bad-run"))"#,
        ),
        ("acme/bad/plugin.scm", r#"(error "boom")"#),
    ]);
    let mut store = CommandStoreHost::default();
    host.eval_source(r#"(load-plugin! "acme/bad")"#, &mut store)
        .expect("the manifest loads");
    let id = EntryId::main(PluginId::parse("acme/bad").expect("a valid plugin id"));
    let effects = host
        .activate_plugin_inline(&id, 1000, &mut store)
        .expect("a failed body does not fail the run");
    assert!(effects.is_empty());
    assert_eq!(host.plugin_status(&id), Some(PluginStatus::Failed));
    assert_eq!(
        messages(&mut host),
        [(
            Severity::Error,
            load_failure(
                &dir,
                "acme/bad",
                "boom",
                "acme/bad/plugin.scm",
                (1, 1),
                "(error \"boom\")"
            )
        )]
    );
}

#[test]
fn a_command_runs_with_its_arguments_and_hands_back_its_effects() {
    let (mut host, _) = host();
    let mut store = CommandStoreHost::default();
    host.eval_source(
        r#"(define-command! "sweep" "doc"
             (lambda (name count) (queue-effect! (string-append name (number->string count)))))
           (define-command! "fail" "doc" (lambda () (queue-effect! "lost") (error "boom")))"#,
        &mut store,
    )
    .expect("the commands are defined");
    let effects = host
        .call_script_cmd_by_name(
            "sweep",
            vec![ScriptValue::String("g".to_owned()), ScriptValue::Int(2)],
            &mut store,
        )
        .expect("the command runs");
    assert_eq!(swept(&effects), ["g2"]);
    let error = host
        .call_script_cmd_by_name("fail", Vec::new(), &mut store)
        .expect_err("the command raises");
    assert_eq!(error.message.lines().next(), Some("boom"));
    assert!(error.effects.is_empty(), "{:?}", error.effects);
}

/// The event `NullHost` knows that takes one argument and holds nothing.
const QUEUED_EVENT: &str = "on-buffer-open";

/// A handler of [`QUEUED_EVENT`] that sweeps `name`.
fn sweeping_handler(name: &str) -> String {
    format!("(register-hook! '{QUEUED_EVENT} (lambda (p) (queue-effect! \"{name}\")))")
}

#[test]
fn an_event_with_no_handler_runs_nothing() {
    let (mut host, _) = host();
    assert!(!host.has_hook_handlers(QUEUED_EVENT, None, Audience::Everyone));
    let effects = host
        .fire_hook(
            QUEUED_EVENT,
            None,
            Audience::Everyone,
            vec![ScriptValue::Int(1)],
            None,
            &mut NullHost,
        )
        .expect("no handler is no error");
    assert!(effects.is_empty());
}

#[test]
fn every_handler_of_an_event_runs_in_registration_order() {
    let (mut host, _) = host();
    host.eval_source(
        &format!(
            "{} {}",
            sweeping_handler("first"),
            sweeping_handler("second")
        ),
        &mut NullHost,
    )
    .expect("the handlers register");
    assert!(host.has_hook_handlers(QUEUED_EVENT, None, Audience::Everyone));
    let effects = host
        .fire_hook(
            QUEUED_EVENT,
            None,
            Audience::Everyone,
            vec![ScriptValue::Int(1)],
            None,
            &mut NullHost,
        )
        .expect("the handlers run");
    assert_eq!(swept(&effects), ["first", "second"]);
}

/// A pane argument converts to a new value each time it is converted, so
/// `eq?` tells that every handler got the one conversion.
#[test]
fn an_event_converts_its_arguments_once_for_all_its_handlers() {
    let (mut host, _) = host();
    let handler =
        format!("(register-hook! '{QUEUED_EVENT} (lambda (p) (set! seen (cons p seen))))");
    host.eval_source(
        &format!("(define seen '()) {handler} {handler} {handler}"),
        &mut NullHost,
    )
    .expect("the handlers register");
    host.fire_hook(
        QUEUED_EVENT,
        None,
        Audience::Everyone,
        vec![ScriptValue::Pane(
            crate::testing::test_support::default_pane(),
        )],
        None,
        &mut NullHost,
    )
    .expect("the handlers run");
    holds(
        &mut host,
        "(and (= (length seen) 3) (eq? (car seen) (cadr seen)) (eq? (cadr seen) (caddr seen)))",
    );
}

#[test]
fn a_failed_handler_is_a_hook_error_and_the_handlers_after_it_run() {
    let (mut host, _) = host();
    host.eval_source(
        &format!(
            r#"(register-hook! '{QUEUED_EVENT} (lambda (p) (error "boom" p)))
               (register-hook! '{QUEUED_EVENT} (lambda (p) (queue-effect! "lost") (log! 'info "ran")))
               (register-hook! '{QUEUED_EVENT} (lambda (p) (error "again")))"#
        ),
        &mut NullHost,
    )
    .expect("the handlers register");
    let error = host
        .fire_hook(
            QUEUED_EVENT,
            None,
            Audience::Everyone,
            vec![ScriptValue::Int(7)],
            None,
            &mut NullHost,
        )
        .expect_err("the first handler raises");
    assert_eq!(error.message.lines().next(), Some("hook error: boom 7"));
    assert!(error.effects.is_empty(), "{:?}", error.effects);
    let logged = messages(&mut host);
    assert_eq!(logged[0], (Severity::Info, "ran".to_owned()));
    assert_eq!(logged[1].0, Severity::Error);
    assert_eq!(logged[1].1.lines().next(), Some("hook error: again"));
    assert_eq!(logged.len(), 2, "{logged:?}");
}

/// An editor that records the holds its events finish.
#[derive(Default)]
struct HoldingHost {
    null: NullHost,
    finished: Vec<HostToken>,
}

impl EditorHost for HoldingHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        &mut self.null
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        &mut self.null
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        &mut self.null
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        &mut self.null
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        &mut self.null
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        &mut self.null
    }
    fn events(&mut self) -> &mut dyn EventHost {
        self
    }
}

impl EventReads for HoldingHost {
    fn known_event_names(&self) -> &'static [&'static str] {
        self.null.known_event_names()
    }
    fn event_shape(&self, name: &str) -> Option<EventShape> {
        self.null.event_shape(name)
    }
}

impl EventWrites for HoldingHost {
    fn finish_hold(&mut self, hold: HostToken) {
        self.finished.push(hold);
    }
}

#[test]
fn a_held_event_gives_done_to_the_handlers_that_take_it() {
    let (mut host, _) = host();
    let mut editor = HoldingHost::default();
    host.eval_source(
        &format!(
            r#"(define kept #f)
               (register-hook! '{HELD_EVENT} (lambda (p) (queue-effect! "plain")))
               (register-hook! '{HELD_EVENT} (lambda (p done) (queue-effect! (number->string p)) (done)))
               (register-hook! '{HELD_EVENT} (lambda (p done) (set! kept done)))"#
        ),
        &mut editor,
    )
    .expect("the handlers register");
    let handlers = host.held_handlers(HELD_EVENT, Audience::Everyone);
    assert_eq!(handlers.holds_needed(), 2);
    let (released, waiting) = (HostToken::from_script(11), HostToken::from_script(12));
    let effects = host
        .fire_held_hook(
            handlers,
            vec![ScriptValue::Int(5)],
            vec![released, waiting],
            hume_core::BufferId::default(),
            &mut editor,
        )
        .expect("the handlers run");
    assert_eq!(swept(&effects), ["plain", "5"]);
    assert_eq!(editor.finished, [released]);

    // The handler that kept `done` releases its hold when it calls it.
    host.eval_source_for_value("(kept)", &mut editor)
        .expect("done runs");
    assert_eq!(editor.finished, [released, waiting]);
}

#[test]
fn a_held_event_converts_its_arguments_once_for_all_its_handlers() {
    let (mut host, _) = host();
    let mut editor = HoldingHost::default();
    host.eval_source(
        &format!(
            r#"(define seen '())
               (register-hook! '{HELD_EVENT} (lambda (p) (set! seen (cons p seen))))
               (register-hook! '{HELD_EVENT} (lambda (p done) (set! seen (cons p seen)) (done)))
               (register-hook! '{HELD_EVENT} (lambda (p) (set! seen (cons p seen))))"#
        ),
        &mut editor,
    )
    .expect("the handlers register");
    let handlers = host.held_handlers(HELD_EVENT, Audience::Everyone);
    host.fire_held_hook(
        handlers,
        vec![ScriptValue::Pane(
            crate::testing::test_support::default_pane(),
        )],
        vec![HostToken::from_script(11)],
        hume_core::BufferId::default(),
        &mut editor,
    )
    .expect("the handlers run");
    holds(
        &mut host,
        "(and (= (length seen) 3) (eq? (car seen) (cadr seen)) (eq? (cadr seen) (caddr seen)))",
    );
}

#[test]
fn a_held_handler_that_raises_has_its_hold_released_for_it() {
    let (mut host, _) = host();
    let mut editor = HoldingHost::default();
    host.eval_source(
        &format!(
            r#"(register-hook! '{HELD_EVENT} (lambda (p done) (error "boom")))
               (register-hook! '{HELD_EVENT} (lambda (p done) 1))"#
        ),
        &mut editor,
    )
    .expect("the handlers register");
    let handlers = host.held_handlers(HELD_EVENT, Audience::Everyone);
    let (raised, holding) = (HostToken::from_script(21), HostToken::from_script(22));
    let error = host
        .fire_held_hook(
            handlers,
            vec![ScriptValue::Int(5)],
            vec![raised, holding],
            hume_core::BufferId::default(),
            &mut editor,
        )
        .expect_err("the first handler raises");
    assert_eq!(error.message.lines().next(), Some("hook error: boom"));
    assert_eq!(editor.finished, [raised]);
}

/// `done` takes no argument: a handler that gives it one raises, and its
/// hold is released for it.
#[test]
fn done_given_an_argument_raises_and_the_hold_is_released() {
    let (mut host, _) = host();
    let mut editor = HoldingHost::default();
    host.eval_source(
        &format!("(register-hook! '{HELD_EVENT} (lambda (p done) (done 'bogus)))"),
        &mut editor,
    )
    .expect("the handler registers");
    let handlers = host.held_handlers(HELD_EVENT, Audience::Everyone);
    let hold = HostToken::from_script(31);
    let error = host
        .fire_held_hook(
            handlers,
            vec![ScriptValue::Int(5)],
            vec![hold],
            hume_core::BufferId::default(),
            &mut editor,
        )
        .expect_err("done takes no argument");
    assert!(
        error.message.starts_with("hook error: "),
        "{}",
        error.message
    );
    assert_eq!(editor.finished, [hold]);
}

#[test]
#[should_panic(expected = "fire_held_hook")]
fn a_handler_taking_done_is_never_fired_as_a_queued_hook() {
    let (mut host, _) = host();
    host.eval_source(
        &format!("(register-hook! '{HELD_EVENT} (lambda (p done) 0))"),
        &mut NullHost,
    )
    .expect("the handler registers");
    let _ = host.fire_hook(
        HELD_EVENT,
        None,
        Audience::Everyone,
        vec![ScriptValue::Int(0)],
        None,
        &mut NullHost,
    );
}

#[test]
fn a_batch_returns_its_first_failure_logs_the_later_ones_and_runs_every_call() {
    let (mut host, _) = host();
    let fails = captured(&mut host, 1, r#"(lambda (n) (error "boom" n))"#);
    let runs = captured(&mut host, 1, r#"(lambda (n) (queue-effect! "lost"))"#);
    let calls = vec![
        ScriptCall::new(fails.clone(), vec![ScriptValue::Int(1)]),
        ScriptCall::new(runs, vec![ScriptValue::Int(2)]),
        ScriptCall::new(fails, vec![ScriptValue::Int(3)]),
    ];
    let error = host
        .run_script_calls(calls, &mut NullHost)
        .expect_err("the first call raises");
    assert_eq!(error.message.lines().next(), Some("callback error: boom 1"));
    // A batch with a failure keeps no uncommitted effect, the ones of the
    // calls that returned included.
    assert!(error.effects.is_empty(), "{:?}", error.effects);
    let logged = messages(&mut host);
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0].0, Severity::Error);
    assert_eq!(logged[0].1.lines().next(), Some("callback error: boom 3"));
}

#[test]
fn a_batch_that_returns_hands_back_the_effects_of_every_call() {
    let (mut host, _) = host();
    let sweeps = captured(&mut host, 1, "(lambda (name) (queue-effect! name))");
    let calls = ["a", "b"]
        .into_iter()
        .map(|name| ScriptCall::new(sweeps.clone(), vec![ScriptValue::String(name.to_owned())]))
        .collect();
    let effects = host
        .run_script_calls(calls, &mut NullHost)
        .expect("the calls run");
    assert_eq!(swept(&effects), ["a", "b"]);
    assert!(
        host.run_script_calls(Vec::new(), &mut NullHost)
            .expect("an empty batch runs")
            .is_empty()
    );
}

/// An editor whose commands have a budget of 100 milliseconds.
#[derive(Default)]
pub(super) struct HurriedHost {
    null: NullHost,
}

impl EditorHost for HurriedHost {
    fn cursor(&mut self) -> &mut dyn CursorHost {
        &mut self.null
    }
    fn commands(&mut self) -> &mut dyn CommandHost {
        &mut self.null
    }
    fn language(&mut self) -> &mut dyn LanguageHost {
        &mut self.null
    }
    fn settings(&mut self) -> &mut dyn SettingsHost {
        self
    }
    fn buffers(&mut self) -> &mut dyn BufferHost {
        &mut self.null
    }
    fn workspace(&mut self) -> &mut dyn WorkspaceHost {
        &mut self.null
    }
    fn events(&mut self) -> &mut dyn EventHost {
        &mut self.null
    }
}

impl SettingsReads for HurriedHost {
    fn get_global_option(&self, key: &str) -> Result<hume_core::OptionValue, String> {
        self.null.get_global_option(key)
    }
    fn script_command_budget_ms(&self) -> u64 {
        100
    }
}

impl SettingsWrites for HurriedHost {
    fn set_global_option(
        &mut self,
        permit: &crate::OutsidePermit,
        key: &str,
        value: hume_core::OptionInput,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String> {
        self.null.set_global_option(permit, key, value, origin)
    }
    fn set_scope_styles(
        &mut self,
        styles: Vec<hume_core::ScopeStyleInput>,
        origin: hume_core::ConfigOrigin,
    ) -> Result<(), String> {
        self.null.set_scope_styles(styles, origin)
    }
}

impl BufferOptionReads for HurriedHost {
    fn get_buffer_option(
        &self,
        key: &str,
        bid: BufferId,
    ) -> Result<hume_core::OptionValue, String> {
        self.null.get_buffer_option(key, bid)
    }
}

impl BufferOptionWrites for HurriedHost {
    fn set_buffer_option(
        &mut self,
        key: &str,
        value: hume_core::OptionInput,
        bid: BufferId,
        behalf: hume_core::Behalf,
    ) -> Result<hume_core::BufferOptionWrite, String> {
        self.null.set_buffer_option(key, value, bid, behalf)
    }
}

#[test]
fn a_call_its_budget_stopped_ends_the_batch() {
    let (mut host, _) = host();
    let spins = captured(&mut host, 0, "(lambda () (let loop () (loop)))");
    let logs = captured(&mut host, 0, r#"(lambda () (queue-effect! "unreached"))"#);
    let error = host
        .run_script_calls(
            vec![
                ScriptCall::new(spins, Vec::new()),
                ScriptCall::new(logs, Vec::new()),
            ],
            &mut HurriedHost::default(),
        )
        .expect_err("the first call is stopped");
    assert_eq!(
        error.message,
        "callback error: interrupted: ran past its 100 ms budget"
    );
    assert!(error.effects.is_empty(), "{:?}", error.effects);
    assert!(messages(&mut host).is_empty());
}

#[test]
fn a_paste_finish_with_no_paste_parked_does_nothing() {
    let mut host = plain_host(&Dirs::none());
    let effects = host
        .finish_paste(None, &mut NullHost)
        .expect("no parked paste is no error");
    assert!(effects.is_empty());
}

#[test]
fn rows_render_read_only_and_decode_with_their_places() {
    let (mut host, _) = host();
    let render = captured(
        &mut host,
        2,
        r#"(lambda (rows budget)
             (map (lambda (row) (string-append row ":" (number->string budget))) rows))"#,
    );
    let rows = host
        .render_rows(
            &render,
            vec![
                (4, ScriptValue::String("a".to_owned())),
                (9, ScriptValue::String("b".to_owned())),
            ],
            12,
            None,
            &mut NullHost,
        )
        .expect("the rows render");
    let shown: Vec<(usize, &str)> = rows
        .iter()
        .map(|(place, display)| (*place, display.content.text()))
        .collect();
    assert_eq!(shown, [(4, "a:12"), (9, "b:12")]);

    let with_query = captured(
        &mut host,
        3,
        "(lambda (rows budget query) (map (lambda (row) query) rows))",
    );
    let rows = host
        .render_rows(
            &with_query,
            vec![(0, ScriptValue::Int(1))],
            5,
            Some("q"),
            &mut NullHost,
        )
        .expect("the rows render");
    assert_eq!(rows[0].1.content.text(), "q");
}

#[test]
fn a_render_that_answers_the_wrong_rows_or_writes_is_an_error() {
    let (mut host, _) = host();
    let one_row = vec![(0, ScriptValue::Int(1))];
    let short = captured(&mut host, 2, "(lambda (rows budget) '())");
    assert_eq!(
        host.render_rows(&short, one_row.clone(), 5, None, &mut NullHost)
            .expect_err("no row for one item"),
        "expected a list of 1 rows, got ()"
    );
    let bad_row = captured(&mut host, 2, "(lambda (rows budget) (list 5))");
    let error = host
        .render_rows(&bad_row, one_row.clone(), 5, None, &mut NullHost)
        .expect_err("a row that is no display");
    assert!(error.starts_with("row 0"), "{error}");
    // The write is refused even though the script caught the error.
    let writes = captured(
        &mut host,
        2,
        r#"(lambda (rows budget)
             (guard (e (#t #t)) (queue-effect! "refused"))
             (list "row"))"#,
    );
    let error = host
        .render_rows(&writes, one_row, 5, None, &mut NullHost)
        .expect_err("a render changes nothing");
    assert!(error.contains("render"), "{error}");
}

#[test]
fn a_text_format_decodes_the_lists_the_decoration_setters_take() {
    let (mut host, _) = host();
    let mut store = CommandStoreHost::default();
    host.eval_source(
        r#"(define (entry . fields) (apply hashmap (make-default-comparator) fields))
           (register-text-formatter! "test" (lambda (text parsed)
               (entry 'conceals (list (entry 'start-char 0 'end-char 2 'text "*"))
                      'overlaps 'drop
                      'line-backgrounds (list (entry 'line 1 'scope "markup.raw"))
                      'highlights (list (entry 'start-char 0 'end-char (string-length text)
                                               'scope "markup.bold")))))
           (register-text-formatter! "empty" (lambda (text parsed) (entry)))
           (register-text-formatter! "bad" (lambda (text parsed) (entry 'conceals 5)))"#,
        &mut store,
    )
    .expect("the formatters register");
    let text = hume_editing::text::BufferText::from("ab cd\nef\n");
    let parsed = HostToken::from_script(3);
    let spec = host
        .format_text("test", &text, parsed, &mut store)
        .expect("the language has a formatter")
        .expect("the format decodes");
    assert_eq!(spec.conceals.len(), 1);
    assert_eq!(spec.overlaps, ConcealOverlaps::DropLater);
    assert_eq!(spec.line_backgrounds.len(), 1);
    assert_eq!(spec.highlights.scopes, ["markup.bold"]);
    assert_eq!(spec.highlights.spans, [(0, 9, 0)]);

    let empty = host
        .format_text("empty", &text, parsed, &mut store)
        .expect("the language has a formatter")
        .expect("an empty format decodes");
    assert!(empty.conceals.is_empty() && empty.line_backgrounds.is_empty());
    assert_eq!(empty.overlaps, ConcealOverlaps::Refuse);

    let error = host
        .format_text("bad", &text, parsed, &mut store)
        .expect("the language has a formatter")
        .expect_err("a malformed format is an error");
    assert!(error.starts_with("result 'conceals"), "{error}");

    assert!(
        host.format_text("none", &text, parsed, &mut store)
            .is_none()
    );
}

#[test]
fn a_text_formatter_registered_later_replaces_the_languages_one() {
    let (mut host, _) = host();
    let mut store = CommandStoreHost::default();
    host.eval_source(
        r#"(define (entry . fields) (apply hashmap (make-default-comparator) fields))
           (register-text-formatter! "test" (lambda (text parsed) (entry 'overlaps 'error)))
           (register-text-formatter! "test" (lambda (text parsed) (entry 'overlaps 'drop)))"#,
        &mut store,
    )
    .expect("the formatters register");
    let text = hume_editing::text::BufferText::from("ab\n");
    let spec = host
        .format_text("test", &text, HostToken::from_script(3), &mut store)
        .expect("the language has a formatter")
        .expect("the format decodes");
    assert_eq!(spec.overlaps, ConcealOverlaps::DropLater);
}

/// A plugin registers a formatter for a language the user's `init.scm`
/// already gave one: the user's stays, and the plugin's write is traced.
#[test]
fn a_text_formatter_a_higher_origin_registered_stays_and_the_lower_write_is_traced() {
    let (mut host, _dir) = plugin_host(&[(
        "acme/fmt/plugin.scm",
        r#"(register-text-formatter! "test" (lambda (text parsed)
             (hashmap (make-default-comparator) 'overlaps 'error)))"#,
    )]);
    let mut store = CommandStoreHost::default();
    host.eval_source(
        r#"(register-text-formatter! "test" (lambda (text parsed)
             (hashmap (make-default-comparator) 'overlaps 'drop)))
           (load-plugin! "acme/fmt")"#,
        &mut store,
    )
    .expect("both registrations run");

    assert_eq!(
        messages(&mut host),
        [(
            Severity::Trace,
            "register-text-formatter!: a higher-ranked 'test' formatter applies".to_owned()
        )]
    );
    let text = hume_editing::text::BufferText::from("ab\n");
    let spec = host
        .format_text("test", &text, HostToken::from_script(3), &mut store)
        .expect("the language has a formatter")
        .expect("the format decodes");
    assert_eq!(spec.overlaps, ConcealOverlaps::DropLater);
}

#[test]
fn a_text_formatter_of_another_arity_is_refused_where_it_is_registered() {
    let (mut host, _) = host();
    let mut store = CommandStoreHost::default();
    let error = host
        .eval_source(
            r#"(register-text-formatter! "test" (lambda (text) text))"#,
            &mut store,
        )
        .expect_err("a one-argument procedure is no formatter");
    assert!(
        error.starts_with("proc: expected a procedure that accepts 2 arguments "),
        "{error}"
    );
}

const HEADER: &str = ";;; generated header\n\n";

/// A runtime directory holding `scheme/languages/<name>.scm` for each
/// `(name, body)`.
fn runtime_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let runtime = tempfile::tempdir().expect("a temp dir");
    let dir = runtime.path().join("scheme").join("languages");
    std::fs::create_dir_all(&dir).expect("the languages directory is made");
    for (name, body) in files {
        std::fs::write(dir.join(format!("{name}.scm")), format!("{HEADER}{body}\n"))
            .expect("the language file is written");
    }
    runtime
}

fn read_language(files: &[(&str, &str)], name: &str) -> Result<Option<LanguageFields>, String> {
    let runtime = runtime_with(files);
    plain_host(&runtime_dirs(&runtime)).bundled_language(name, &mut NullHost)
}

fn read_ok(body: &str) -> LanguageFields {
    read_language(&[("lang", body)], "lang")
        .expect("a well-formed file reads")
        .expect("the file exists")
}

/// Reads a malformed `lang.scm`, returning its error, which names the file.
fn read_err(body: &str) -> String {
    let err = read_language(&[("lang", body)], "lang").expect_err("a malformed file is an error");
    assert!(err.contains("lang.scm"), "{err}");
    err
}

fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_config_carries_every_field() {
    let lang = read_ok(
        r#"((comment-tokens "//" "///")
 (block-comment-tokens ("/*" . "*/") ("/**" . "*/"))
 (language-id . "typescriptreact")
 (roots "package.json" "tsconfig.json"))"#,
    );
    assert_eq!(
        lang,
        LanguageFields {
            roots: Some(owned(&["package.json", "tsconfig.json"])),
            lsp_language_id: Some("typescriptreact".to_owned()),
            comment_tokens: Some(LineCommentTokens::from_strs(&["//", "///"])),
            block_comment_tokens: Some(BlockCommentTokens::from_pairs(&[
                ("/*", "*/"),
                ("/**", "*/")
            ])),
        }
    );
}

#[test]
fn absent_keys_and_the_empty_list_read_as_empty() {
    assert_eq!(read_ok("()"), LanguageFields::default());
}

#[test]
fn a_comment_token_the_decoder_rejects_is_an_error_naming_the_file() {
    for (body, problem) in [
        (r#"((comment-tokens ""))"#, "empty"),
        (r#"((comment-tokens))"#, "at least one"),
        (r#"((block-comment-tokens ("/*" . " */")))"#, "blank"),
    ] {
        let err = read_err(body);
        assert!(err.contains(problem), "{body}: {err}");
    }
}

#[test]
fn every_shipped_language_file_decodes() {
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime");
    let mut host = plain_host(&Dirs {
        runtime: Some(runtime.clone()),
        ..Dirs::none()
    });
    let dir = runtime.join("scheme").join("languages");
    let mut read = 0;
    for entry in std::fs::read_dir(&dir).expect("the shipped languages are listed") {
        let path = entry.expect("a directory entry").path();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("a UTF-8 file stem");
        host.bundled_language(name, &mut NullHost)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .unwrap_or_else(|| panic!("{name}: listed but not read"));
        read += 1;
    }
    assert!(read > 300, "only {read} files read from {}", dir.display());
}

#[test]
fn a_dotted_language_name_reads_its_own_file() {
    let lang = read_language(
        &[("markdown.inline", r#"((roots "x"))"#)],
        "markdown.inline",
    )
    .expect("the file reads")
    .expect("the file exists");
    assert_eq!(lang.roots, Some(owned(&["x"])));
}

#[test]
fn a_missing_file_and_no_runtime_directory_are_no_data() {
    assert_eq!(
        read_language(&[], "nope").expect("a missing file is not an error"),
        None
    );
    assert_eq!(
        plain_host(&Dirs::none())
            .bundled_language("rust", &mut NullHost)
            .expect("no runtime directory is not an error"),
        None
    );
}

#[test]
fn a_malformed_file_is_an_error_naming_the_file_and_the_problem() {
    for (body, problem) in [
        (r#"((indent "  "))"#, "indent"),
        (r#"((roots "a") (roots "b"))"#, "roots"),
        (r#"(("roots" "a"))"#, "key symbol"),
        ("((comment-tokens 3))", "comment-tokens"),
        (
            r#"((block-comment-tokens ("/*" "*/")))"#,
            "block-comment-tokens",
        ),
        ("((roots 1))", "roots"),
        (r#"((grammar "url" "rev" "sym" ""))"#, "unknown key grammar"),
        (r#"((language-id "tsx"))"#, "language-id"),
        (r#"((roots "a""#, "lang.scm"),
        ("() ()", "top-level form"),
    ] {
        let err = read_err(body);
        assert!(err.contains(problem), "{body}: {err}");
    }
}

#[test]
fn a_name_that_is_not_a_listed_file_is_no_data() {
    let runtime = runtime_with(&[("rust", r#"((roots "Cargo.toml"))"#)]);
    std::fs::write(
        runtime.path().join("scheme").join("init.scm"),
        r#"((roots "outside"))"#,
    )
    .expect("a file outside the languages directory is written");
    let mut host = plain_host(&runtime_dirs(&runtime));
    for name in [
        "../init", "a/b", "a\\b", "..", ".", "", "C:x", "Rust", "rust.scm", "a b",
    ] {
        assert_eq!(
            host.bundled_language(name, &mut NullHost),
            Ok(None),
            "{name:?}"
        );
    }
}

#[test]
fn a_language_read_changes_nothing_and_a_later_read_is_unaffected_by_a_failed_one() {
    let runtime = runtime_with(&[("bad", r#"((roots "a""#), ("good", r#"((roots "b"))"#)]);
    let mut host = plain_host(&runtime_dirs(&runtime));
    host.bundled_language("bad", &mut NullHost)
        .expect_err("an unreadable file is an error");
    let good = host
        .bundled_language("good", &mut NullHost)
        .expect("the next read succeeds")
        .expect("the file exists");
    assert_eq!(good.roots, Some(owned(&["b"])));
}

#[test]
fn a_value_is_read_only_from_a_source_that_queued_no_effect() {
    let (mut host, _) = host();
    let value = host
        .eval_source_for_value("(+ 1 2)", &mut NullHost)
        .expect("the source evaluates");
    assert!(read_rooted(&host, &value, |_, value| matches!(
        value,
        Value::Fixnum(3)
    )));
    assert_eq!(
        host.eval_source_for_value("(queue-effect! \"x\")", &mut NullHost)
            .expect_err("an effect nothing applies is an error"),
        "the source queued 1 effects"
    );
}

#[test]
fn a_source_past_its_budget_is_interrupted() {
    let mut host = plain_host(&Dirs::none());
    let error = host
        .eval_source_watchdog(
            "(let loop () (loop))",
            Duration::from_millis(50),
            &mut NullHost,
        )
        .expect_err("the budget stops the source");
    assert_eq!(error, "interrupted: ran past its 50 ms budget");
}

#[test]
fn the_pending_messages_are_peeked_without_draining_them() {
    let mut host = plain_host(&Dirs::none());
    host.eval_source(r#"(log! 'info "kept")"#, &mut NullHost)
        .expect("the message logs");
    let expected = [(Severity::Info, "kept".to_owned())];
    assert_eq!(host.peek_pending_messages(), expected);
    assert_eq!(host.take_pending_messages(), expected);
    assert!(host.peek_pending_messages().is_empty());
}

#[test]
fn a_plugin_includes_its_lib_files_once_into_an_environment_nothing_else_sees() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/demo/plugin.scm",
            r#"(import (test host))
               (include "lib/shared.scm")
               (include "lib/left.scm")
               (include "lib/right.scm")
               (define-command! "demo-run" "doc"
                 (lambda () (list (left) (right) shared-loads)))"#,
        ),
        (
            "acme/demo/lib/shared.scm",
            r#"(queue-effect! "shared")
               (define shared-loads 0)
               (set! shared-loads (+ shared-loads 1))
               (define (shared n) (* n 10))"#,
        ),
        ("acme/demo/lib/left.scm", "(define (left) (shared 1))"),
        ("acme/demo/lib/right.scm", "(define (right) (shared 2))"),
        (
            "acme/other/plugin.scm",
            r#"(define-command! "other-run" "doc"
                 (lambda ()
                   (guard (e (#t (error-text e)))
                     (eval 'shared (interaction-environment)))))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    let effects = host
        .eval_source(
            r#"(load-plugin! "acme/demo") (load-plugin! "acme/other")"#,
            &mut store,
        )
        .expect("both plugins load");
    assert_eq!(messages(&mut host), []);
    assert_eq!(swept(&effects), ["shared"]);
    holds_on(
        &mut host,
        &mut store,
        r#"(equal? (call! "demo-run") '(10 20 1))"#,
    );
    // Neither another plugin nor the user's code sees a lib definition.
    holds_on(
        &mut host,
        &mut store,
        r#"(equal? (call! "other-run") "unbound variable shared")"#,
    );
    let Halted::Error(report) = halted(&mut host, "(shared 1)") else {
        panic!("the user's environment lacks the plugin's definitions");
    };
    assert_eq!(report.lines().next(), Some("unbound variable shared"));
}

#[test]
fn a_report_names_the_scripts_own_call_for_an_error_inside_a_hume_library() {
    let mut host = plain_host(&Dirs::none());
    let mut store = CommandStoreHost::default();
    let error = host
        .eval_source("(define a 1)\n  (call! \"no-such-command\")", &mut store)
        .expect_err("an unknown command is an error");
    assert_eq!(
        error,
        "unknown command 'no-such-command'\nsource:2:3\n  (call! \"no-such-command\")"
    );
    // An error with no entry outside the library keeps the library's place.
    let (mut host, _) = host_in(&Dirs::none());
    let library_procedure = captured(&mut host, 1, "call!");
    let ran = host.call(
        ScriptCall::new(library_procedure, vec![ScriptValue::Int(5)]),
        1000,
        &mut store,
    );
    let Err(Halted::Error(report)) = ran.outcome else {
        panic!("a name that is no string is an error");
    };
    let place = report.lines().nth(1).expect("the report has a position");
    assert!(place.starts_with("(hume editor):"), "{report}");
}
