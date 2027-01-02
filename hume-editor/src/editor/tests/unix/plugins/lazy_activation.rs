//! Lazy plugin loading: editor-level tests.

use super::*;
use crate::editor::event::EditorEvent;
use crate::editor::registry::{MappableCommand, TypedBody};
use crate::editor::syntax::BufferFate;
use hume_platform::dirs::Dirs;
use hume_scripting::PluginStatus;

/// After `eval_init`, a `Lazy` stub is present for the declared command name:
/// `declare-plugin!` registers it directly via `CommandHost::register_lazy_commands`
/// as the manifest is processed, with no separate post-init pass.
#[test]
fn lazy_stub_present_after_init() {
    let (ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))"#,
        r#"(define-command! "bar" "doc" (lambda () (+ 1 0)))"#,
    );
    assert!(
        matches!(
            ed.state.config.registry.get_mappable("bar"),
            Some(MappableCommand::Lazy { .. })
        ),
        "Lazy stub must be present after init; got: {:?}",
        ed.state
            .config
            .registry
            .get_mappable("bar")
            .map(|c| c.name())
    );
}

/// Dispatching a lazy command the first time activates the plugin, replaces the
/// stub with `ScriptBacked`, and executes the real command (cursor moves).
#[test]
fn first_dispatch_activates_plugin_and_runs() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-typed-command! "bar" "doc" (lambda () (call! "move-right" (focused-pane))))"#,
    );
    let before = state(&ed);

    // Dispatch "bar" through the command line.
    type_cmd(&mut ed, ":bar");

    // Cursor must have moved.
    assert_ne!(
        state(&ed),
        before,
        "dispatching lazy 'bar' must move the cursor"
    );
    // Stub must be replaced by a real script typed command.
    assert!(
        matches!(
            ed.state.config.registry.get_typed("bar").map(|tc| &tc.body),
            Some(TypedBody::Script(_))
        ),
        "stub must be replaced by a script typed command after first dispatch"
    );
}

/// `register_lazy_commands` hardcodes `completer: None` on a typed stub;
/// `#:complete` only reaches the registry once the plugin body actually
/// runs `define-typed-command!`. Tab on the command's *first* use must
/// still resolve it: `trigger_minibuf_completion`'s `Editor`-level callers
/// activate the owning plugin before resolving, same as dispatch already
/// does on Enter.
#[test]
fn a_lazily_activated_typed_commands_declared_completer_works_on_first_use() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("myfetch"))"#,
        r#"(define-typed-command! "myfetch" "doc" (lambda (pane arg) (log! 'info arg)) #:complete "path")"#,
    );
    let files_dir = tempfile::tempdir().unwrap();
    std::fs::write(files_dir.path().join("hello.txt"), b"").unwrap();

    ed.handle_key(key(':'));
    for ch in format!("myfetch {}/hel", files_dir.path().display()).chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_tab());

    assert_eq!(
        ed.state
            .minibuf()
            .map(|mb| mb.line().text().to_owned())
            .unwrap_or_default(),
        format!("myfetch {}/hello.txt", files_dir.path().display()),
        "the lazy stub's real #:complete completer must resolve on the \
         command's very first use, not only after it has already run once"
    );
}

/// Tab after a differently cased name of a lazy typed command activates its
/// plugin too, so the declared completer works on first use.
#[test]
fn a_lazy_typed_commands_completer_works_under_a_differently_cased_name() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("myfetch"))"#,
        r#"(define-typed-command! "myfetch" "doc" (lambda (pane arg) (log! 'info arg)) #:complete "path")"#,
    );
    let files_dir = tempfile::tempdir().unwrap();
    std::fs::write(files_dir.path().join("hello.txt"), b"").unwrap();

    ed.handle_key(key(':'));
    for ch in format!("MYFETCH {}/hel", files_dir.path().display()).chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_tab());

    assert_eq!(
        ed.state
            .minibuf()
            .map(|mb| mb.line().text().to_owned())
            .unwrap_or_default(),
        format!("MYFETCH {}/hello.txt", files_dir.path().display()),
        "`MYFETCH`'s Tab must activate `myfetch`'s plugin and use its completer"
    );
}

/// Typing past a lazy typed command's name loads its plugin, so its help
/// shows the doc and usage the plugin defines.
#[test]
fn typing_past_a_lazy_typed_commands_name_loads_its_plugin_for_its_help() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("barx"))"#,
        r#"(define-typed-command! "barx" "Do the bar thing." (lambda (pane arg) #t) #:usage "<x>")"#,
    );
    ed.handle_key(key(':'));
    for ch in "barx ".chars() {
        ed.handle_key(key(ch));
    }
    ed.settle();

    assert!(
        matches!(
            ed.state
                .config
                .registry
                .get_typed("barx")
                .map(|tc| &tc.body),
            Some(TypedBody::Script(_))
        ),
        "the plugin must be loaded"
    );
    match ed.state.command_line_help() {
        Some(CommandLineHelp::Command { usage, doc, .. }) => {
            insta::assert_snapshot!(usage, @":barx <x>");
            assert_eq!(doc, "Do the bar thing.");
        }
        _ => panic!("the line must show `:barx`'s help"),
    }
}

/// A command declared under another entry than `plugin.scm` names its
/// plugin alone: which file defines it is no concern of the `:` line.
#[test]
fn a_lazy_typed_commands_row_names_its_plugin_without_its_entry_file() {
    let runtime_dir = repo_runtime_dir();
    let (mut ed, _dirs) = setup_editor_with_init_scripting(
        r#"(load-plugin! "core:stdlib")
           (load-plugin! "core:lsp-install")"#,
        Some(&runtime_dir),
    );
    keys(&mut ed, ":lsp-insta");
    insta::assert_snapshot!(command_menu_text(&ed), @"lsp-install | (core:lsp-install, not loaded)");
}

/// A lazy typed command's doc is not known until its plugin loads, so its
/// row names the plugin instead, and completing the name loads nothing.
#[test]
fn a_lazy_typed_commands_row_names_its_plugin() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("barx" "bary"))"#,
        r#"(define-typed-command! "barx" "doc" (lambda () #t))
           (define-typed-command! "bary" "doc" (lambda () #t))"#,
    );
    ed.handle_key(key(':'));
    for ch in "bar".chars() {
        ed.handle_key(key(ch));
    }
    ed.handle_key(key_tab());

    insta::assert_snapshot!(rows_text(minibuf_rows(&ed)), @r"
    barx | (user/tp, not loaded)
    bary | (user/tp, not loaded)
    ");
    assert!(
        matches!(
            ed.state
                .config
                .registry
                .get_typed("barx")
                .map(|tc| &tc.body),
            Some(TypedBody::Lazy(_))
        ),
        "completing a name must not load its plugin"
    );
}

/// The alias a lazy plugin declares loads it and runs the command, with the
/// argument and `!` it was typed with.
#[test]
fn a_lazy_typed_commands_alias_loads_its_plugin_and_runs_it() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx")))"#,
        r#"(define-typed-command! "barx" "doc" (lambda (pane arg force)
             (log! 'info (string-append arg (if force "!" "")))) #:aliases '("bx"))"#,
    );

    type_cmd(&mut ed, ":BX! hi");

    assert_eq!(ed.state.status_msg.text(), Some("hi!"));
}

/// The menu shows a command and its aliases in one row, before and after its
/// plugin loads.
#[test]
fn a_lazy_typed_commands_row_shows_its_aliases() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "zx")))"#,
        r#"(define-typed-command! "barx" "doc" (lambda () #t) #:aliases '("zx"))"#,
    );

    keys(&mut ed, ":zx");
    insta::assert_snapshot!(command_menu_text(&ed), @"barx (zx) | (user/tp, not loaded)");
    ed.feed_key(key_enter());

    keys(&mut ed, ":zx");
    insta::assert_snapshot!(command_menu_text(&ed), @"barx (zx) | doc");
}

/// The plugin's definition decides its aliases: one that only the
/// declaration lists loads the plugin and is unknown, and one only the
/// definition lists works from then on.
#[test]
fn an_alias_the_plugin_does_not_define_is_unknown() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx")))"#,
        r#"(define-typed-command! "barx" "doc" (lambda () (log! 'info "ran")) #:aliases '("other"))"#,
    );

    type_cmd(&mut ed, ":bx");
    assert_eq!(ed.state.status_msg.text(), Some("unknown command: bx"));

    type_cmd(&mut ed, ":other");
    assert_eq!(ed.state.status_msg.text(), Some("ran"));
}

/// A plugin may define as a command of its own what it declared as another's
/// alias.
#[test]
fn a_declared_alias_may_be_defined_as_a_command() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx")))"#,
        r#"(define-typed-command! "bx" "doc" (lambda () (log! 'info "bx ran")))
           (define-typed-command! "barx" "doc" (lambda () (log! 'info "barx ran")))"#,
    );

    type_cmd(&mut ed, ":barx");
    assert_eq!(ed.state.status_msg.text(), Some("barx ran"));
    type_cmd(&mut ed, ":bx");
    assert_eq!(ed.state.status_msg.text(), Some("bx ran"));
}

/// A declared alias the plugin defines as a command of its own is refused
/// under its own name on the line that loads the plugin.
#[test]
fn a_declared_alias_defined_as_a_command_is_refused_by_its_own_name() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx")))"#,
        r#"(define-typed-command! "bx" "doc" (lambda () #t))"#,
    );

    type_cmd(&mut ed, ":bx!");

    assert_eq!(ed.state.status_msg.text(), Some("`:bx` takes no `!`"));
}

/// The space after a declared alias loads the plugin, and an alias the plugin
/// defines as its only command is a known one.
#[test]
fn a_space_after_an_alias_defined_as_the_only_command_reports_nothing() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx")))"#,
        r#"(define-typed-command! "bx" "doc" (lambda () (log! 'info "bx ran")))"#,
    );

    press(&mut ed, ":bx ");
    assert!(matches!(
        ed.state.config.registry.get_typed("bx").map(|tc| &tc.body),
        Some(TypedBody::Script(_))
    ));
    assert_eq!(ed.state.status_msg.text(), None);

    ed.feed_event(key_enter());
    assert_eq!(ed.state.status_msg.text(), Some("bx ran"));
}

/// The space after a declared alias the plugin does not define reports the
/// alias as unknown.
#[test]
fn a_space_after_an_alias_the_plugin_does_not_define_reports_it() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx")))"#,
        r#"(define-typed-command! "barx" "doc" (lambda () #t))"#,
    );

    press(&mut ed, ":bx ");
    assert_eq!(ed.state.status_msg.text(), Some("unknown command: bx"));
}

/// A plugin whose body fails frees the aliases it declared and those it
/// defined.
#[test]
fn a_plugin_that_fails_to_load_frees_its_aliases() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '(("barx" "bx") ("bary" "by")))"#,
        r#"(define-typed-command! "barx" "doc" (lambda () #t) #:aliases '("bx" "bz"))
           (error "broken")"#,
    );

    type_cmd(&mut ed, ":bx");

    for name in ["barx", "bx", "bz", "bary", "by"] {
        assert!(
            ed.state.config.registry.holder(name).is_none(),
            "'{name}' must be free"
        );
    }
}

/// `call!` resolves a name among the mappable commands only, so a typed-only
/// lazy stub must not be activatable through `call!`: activating a plugin for
/// a lookup that will miss again right after is a permanent side effect for a
/// call that could never succeed.
#[test]
fn call_bang_does_not_activate_a_typed_only_lazy_stub() {
    use hume_scripting::attribution::PluginId;

    let (ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))
           (guard (err (#t (log! 'info (error-text err)))) (call! "bar"))"#,
        r#"(define-typed-command! "bar" "doc" (lambda () (+ 1 0)))"#,
    );

    let tp_id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(tp_id.clone())),
            Some(PluginStatus::Declared)
        ),
        "call! on a typed-only name must not activate the plugin"
    );
    assert!(
        matches!(
            ed.state.config.registry.get_typed("bar").map(|tc| &tc.body),
            Some(TypedBody::Lazy(_))
        ),
        "bar's typed stub must remain unresolved"
    );
}

/// A lazy typed stub reached through a differently cased name activates its
/// plugin and runs the command the plugin defined under the declared name.
#[test]
fn first_dispatch_under_a_differently_cased_name_activates_and_runs() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-typed-command! "bar" "doc" (lambda () (call! "move-right" (focused-pane))))"#,
    );
    let before = state(&ed);

    type_cmd(&mut ed, ":BAR");

    assert_ne!(state(&ed), before, "`:BAR` must run `bar`'s body");
    assert!(
        matches!(
            ed.state.config.registry.get_typed("bar").map(|tc| &tc.body),
            Some(TypedBody::Script(_))
        ),
        "the stub must be replaced by the plugin's script typed command"
    );
}

/// A drawer render proc that `call!`s a declared plugin's command is refused
/// the activation: the render fails, and the plugin stays `Declared` and
/// still activates through a normal dispatch.
#[test]
fn a_drawer_render_cannot_activate_a_plugin_and_leaves_it_declared() {
    use hume_scripting::attribution::{EntryId, PluginId};

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("fmt-row"))
           (define-typed-command! "go" "" (lambda (pane)
             (drawer-show-list! pane (list 1 2 3) (lambda (i tok) (if #f #f))
               #:render (lambda (rows budget) (map (lambda (k) (call! "fmt-row")) rows)))))"#,
        r#"(define-command! "fmt-row" "" (lambda () "row"))"#,
    );
    let tp = EntryId::main(PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    });

    type_cmd(&mut ed, ":go");
    frame(&mut ed, 40, 12);

    assert!(
        matches!(
            ed.scripting.as_ref().unwrap().plugin_status(&tp),
            Some(PluginStatus::Declared)
        ),
        "a refused activation must leave the plugin Declared"
    );
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.text.contains("drawer render error")
                && e.text.contains("a plugin cannot load while rendering")),
        "the render must fail on the refused activation; messages: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| e.text.clone())
            .collect::<Vec<_>>()
    );

    ed.execute_keymap_command("fmt-row", Count::typed(1), false);

    assert!(
        matches!(
            ed.state.config.registry.get_mappable("fmt-row"),
            Some(MappableCommand::ScriptBacked(_))
        ),
        "a normal dispatch must still activate the plugin"
    );
}

/// A `#:typed-commands` stub names its plugin before activation. The real
/// registry tells the two stub kinds apart, unlike `MockHost`, so the test
/// reads the stub from it.
#[test]
fn a_typed_stub_names_its_plugin_before_activation() {
    let (ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-typed-command! "bar" "doc" (lambda () (+ 1 0)))"#,
    );

    let holder = ed.state.config.registry.holder("bar");
    assert!(
        matches!(
            &holder,
            Some(hume_scripting::host::CommandHolder::Lazy { entry, .. })
                if entry.to_string() == "user/tp"
        ),
        "the typed stub must name its plugin; held by {holder:?}"
    );
}

/// A declared command the plugin body never defines is gone once the first
/// dispatch activates the plugin, so a later dispatch does not retry it.
#[test]
fn activation_drops_a_stub_the_body_never_defined() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        // Plugin body exists but never defines "bar".
        r#"(define-command! "other-cmd" "doc" (lambda () (+ 1 0)))"#,
    );

    // Stub must be present before dispatch.
    assert!(
        matches!(
            ed.state.config.registry.get_typed("bar").map(|tc| &tc.body),
            Some(TypedBody::Lazy(_))
        ),
        "Lazy stub must be present before dispatch"
    );

    type_cmd(&mut ed, ":bar");

    assert!(
        ed.state.config.registry.get_typed("bar").is_none(),
        "activation must drop the stub the body never defined"
    );
}

/// `:` on a declared command the plugin body never defines warns, as `:` on
/// any other unknown name does.
#[test]
fn a_declared_command_the_body_never_defined_warns() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-command! "other-cmd" "doc" (lambda () (+ 1 0)))"#,
    );

    let e = ed
        .execute_typed("bar", None)
        .expect_err("`:bar` is unknown");

    assert_eq!(e.severity(), hume_core::Severity::Warning);
}

/// A lazy plugin body that logs and then raises: its log line is reported
/// before its activation error, during the same dispatch.
#[test]
fn a_failing_activations_log_lands_before_its_error() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(log! 'warning "step 1") (error "boom")"#,
    );

    ed.execute_typed("bar", None)
        .expect_err("activation raises before defining `:bar`");

    let texts: Vec<&str> = ed
        .state
        .message_log
        .entries()
        .map(|e| e.text.as_str())
        .collect();
    let step = texts.iter().position(|t| t.contains("step 1"));
    let boom = texts.iter().position(|t| t.contains("boom"));
    assert!(
        matches!((step, boom), (Some(s), Some(b)) if s < b),
        "the log line must be reported before the error; log: {texts:?}"
    );
}

/// A lazy command dispatched with no scripting host fails the way an
/// activated script command does.
#[test]
fn a_lazy_command_with_no_scripting_host_reports_scripting_unavailable() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-typed-command! "bar" "doc" (lambda () (+ 1 0)))"#,
    );
    ed.scripting = None;

    let e = ed
        .execute_typed("bar", None)
        .expect_err("no host runs `:bar`");

    assert_eq!(
        (e.message(), e.severity()),
        (
            "bar: scripting is not available",
            hume_core::Severity::Error
        )
    );
}

/// A lazy plugin body that queues a `register-lsp-server!` and then errors
/// before defining its activation command: the queued registration must not
/// survive the failed activation: it must not be picked up by
/// `apply_script_effects`'s own inline application, nor leak into some later
/// unrelated drain.
///
/// The rollback in `RunState::settle` is what keeps
/// `registered_command_for_test("rust-analyzer")` at `None`.
#[test]
fn failed_activation_does_not_leave_a_queued_lsp_registration() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(register-lsp-server! "rust-analyzer" #:command "rust-analyzer")
           (error "intentional mid-body error")"#,
    );

    type_cmd(&mut ed, ":bar");

    assert!(
        ed.state
            .lsp
            .registered_command_for_test("rust-analyzer")
            .is_none(),
        "a failed activation must not leave its queued register-lsp-server! applied"
    );
}

/// A lazy plugin body that calls `define-language!` is applied in the very
/// same activation call:
/// `apply_script_effects` drains `pending_language_regs` at runtime, not
/// only at the `eval_init` boundary.
#[test]
fn lazy_plugin_defined_language_is_registered_on_activation() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-language! "foo" '() '() '())
           (define-typed-command! "bar" "doc" (lambda () (+ 1 0)))"#,
    );

    assert!(
        ed.state.config.languages.defined_id("foo").is_none(),
        "precondition: 'foo' must not be registered before activation"
    );

    type_cmd(&mut ed, ":bar");

    assert!(
        ed.state.config.languages.defined_id("foo").is_some(),
        "a define-language! from a lazily-activated plugin body must be applied \
         in the same activation call, not stranded until :reload-config"
    );
}

/// A `#:languages` plugin that sets the language of the buffer whose
/// language activated it: both languages are announced, in the order the
/// buffer took them, and the buffer ends on the plugin's.
#[test]
fn a_plugin_that_changes_the_language_while_activating_announces_both_in_order() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:languages '("rust"))"#,
        r#"(set-buffer-option! (car (buffers)) "language" "python")"#,
    );
    let bid = ed.focused_buffer_id();

    let lang = ed.state.config.languages.intern("rust");
    assert_eq!(ed.set_buffer_language(bid, Some(lang)), BufferFate::Open);

    assert_eq!(
        ed.state.buffers.get(bid).language,
        ed.state.config.languages.id_of("python"),
    );
    let announced: Vec<_> = queued_events(&ed)
        .into_iter()
        .map(|e| match e {
            EditorEvent::OnLanguageSet { language, .. } => language.clone(),
            other => panic!("only language changes were queued, got {other:?}"),
        })
        .collect();
    assert_eq!(announced, [Some("rust".into()), Some("python".into())]);
}

/// A `#:languages` plugin may close the buffer whose language activated it.
#[test]
fn a_plugin_may_close_the_buffer_whose_language_activated_it() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:languages '("rust"))"#,
        "(close-buffer! (focused-pane))",
    );
    let bid = ed.focused_buffer_id();

    let lang = ed.state.config.languages.intern("rust");
    assert_eq!(ed.set_buffer_language(bid, Some(lang)), BufferFate::Closed);
    assert!(ed.state.buffers.try_get(bid).is_none());
}

/// A buffer whose open is announced after its language is detected, and
/// which the plugin that language activates closes, announces neither its
/// open nor its close.
#[test]
fn a_buffer_closed_by_the_plugin_its_language_activates_announces_nothing() {
    let (mut ed, dir) = setup_lazy_editor(
        r#"(define-language! "rust" '("rs") '() '())
           (declare-plugin! "user/tp" #:languages '("rust"))"#,
        "(close-buffer! (focused-pane))",
    );
    let file = dir.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    let bid = open_path(&mut ed, &file);
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    ed.state.config.pending_work.clear();

    ed.detect_pending_languages();

    assert!(ed.state.buffers.try_get(bid).is_none());
    let announced: Vec<_> = queued_events(&ed)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                EditorEvent::OnBufferOpen { buffer } | EditorEvent::OnBufferClose { buffer, .. }
                    if *buffer == bid
            )
        })
        .collect();
    assert!(announced.is_empty(), "{announced:?}");
}

/// `:e!` that gives a buffer the language of a plugin that closes it ends
/// without reporting a reload, since the buffer is gone.
#[test]
fn a_reload_whose_language_activates_a_plugin_that_closes_the_buffer() {
    let (mut ed, dir) = setup_lazy_editor(
        r#"(define-language! "python" '() '() '("python3"))
           (declare-plugin! "user/tp" #:languages '("python"))"#,
        "(close-buffer! (focused-pane))",
    );
    let file = dir.path().join("script");
    std::fs::write(&file, "hello\n").unwrap();
    let bid = open_path(&mut ed, &file);
    ed.enter_buffer(FocusedPane::current(&ed.view), bid);
    ed.detect_pending_languages();
    assert!(ed.state.buffers.get(bid).language.is_none());
    std::fs::write(&file, "#!/usr/bin/env python3\n").unwrap();
    ed.state.status_msg.clear();

    ed.execute_typed("e!", None).expect(":e! reloads the file");

    assert!(ed.state.buffers.try_get(bid).is_none());
    assert!(!status(&ed).contains("Reloaded"), "{}", status(&ed));
}

/// Body-error path: if the plugin body raises an error, the state becomes
/// `Failed`, the stub is removed, and a Warning/Error is reported.
#[test]
fn body_error_removes_stub_and_marks_failed() {
    use hume_scripting::attribution::PluginId;

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(error "intentional plugin failure")"#,
    );
    assert!(
        matches!(
            ed.state.config.registry.get_typed("bar").map(|tc| &tc.body),
            Some(TypedBody::Lazy(_))
        ),
        "stub must be present before dispatch"
    );

    type_cmd(&mut ed, ":bar");

    // Stub removed.
    assert!(
        ed.state.config.registry.get_typed("bar").is_none(),
        "stub must be removed after body error"
    );
    // Plugin state is Failed.
    let id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Failed)
        ),
        "plugin must be Failed after body error"
    );
}

/// `:bar arg` on a lazy command: the arg is correctly passed to a
/// `(pane arg)`-arity command on first call (after activation).
#[test]
fn lazy_cmd_arg_passed_on_first_call() {
    use hume_scripting::attribution::PluginId;

    // The plugin defines a `(pane x)`-arity "bar" that does nothing visible;
    // we just verify that after activation the command is ScriptBacked (i.e.
    // arg was accepted, no arity error), and the plugin is Loaded.
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-typed-command! "bar" "doc" (lambda (pane x) (+ 1 0)))"#,
    );

    type_cmd(&mut ed, ":bar hello");

    let id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin must be Loaded after first dispatch with arg"
    );
    assert!(
        matches!(
            ed.state.config.registry.get_typed("bar").map(|tc| &tc.body),
            Some(TypedBody::Script(_))
        ),
        "stub must be replaced by a script typed command after first dispatch with arg"
    );
}

/// A key bound to a lazy command name activates the plugin on first press,
/// exercising the `execute_keymap_command` Lazy arm, the path the
/// implementation claims keys use "for free".
#[test]
fn key_press_activates_lazy_plugin_via_keymap() {
    use hume_core::BindMode;
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))"#,
        r#"(define-command! "bar" "doc" (lambda () (call! "move-right" (focused-pane))))"#,
    );
    // setup_lazy_editor passes a throwaway Keymap to eval_init; bind here so
    // the key lands in the editor's actual keymap.
    ed.state.config.keymap.bind(
        BindMode::Normal,
        &[key('z')],
        "bar".into(),
        hume_core::ConfigOrigin::User,
    );
    let before = state(&ed);

    ed.handle_key(key('z'));

    assert_ne!(
        state(&ed),
        before,
        "pressing 'z' must activate 'bar' and move the cursor"
    );
    assert!(
        matches!(
            ed.state.config.registry.get_mappable("bar"),
            Some(MappableCommand::ScriptBacked { .. })
        ),
        "stub must be replaced by ScriptBacked after command-activated; got: {:?}",
        ed.state
            .config
            .registry
            .get_mappable("bar")
            .map(|c| c.name())
    );
}

/// Eager-plugin-command collision: an eager plugin defines "foo", then a lazy
/// plugin declares `#:commands '("foo")`. The declaration raises with
/// `define-command!`'s message, the eager ScriptBacked command survives, and
/// no `Lazy` stub is ever registered for "foo".
#[test]
fn lazy_stub_rejected_when_name_taken_by_eager_plugin() {
    let dir = tempfile::tempdir().unwrap();
    // Eager plugin: loaded inline (no activation entries), defines "foo".
    let eager_dir = dir.path().join("plugins").join("user").join("eager");
    std::fs::create_dir_all(&eager_dir).unwrap();
    std::fs::write(
        eager_dir.join("plugin.scm"),
        r#"(define-command! "foo" "doc" (lambda () (+ 1 0)))"#,
    )
    .unwrap();
    // Lazy plugin: declares "foo" as its sole activation command, which
    // conflicts with the eager plugin.  The declare hard-errors at init time.
    let lazy_dir = dir.path().join("plugins").join("user").join("lz");
    std::fs::create_dir_all(&lazy_dir).unwrap();
    std::fs::write(lazy_dir.join("plugin.scm"), r#"(+ 1 0)"#).unwrap();

    let init_path = dir.path().join("init.scm");
    std::fs::write(
        &init_path,
        "(load-plugin! \"user/eager\")\n(declare-plugin! \"user/lz\" #:commands '(\"foo\"))",
    )
    .unwrap();

    let mut ed = editor_from("-[a]>b\n");
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    // Mirror real init_scripting order: eager command is defined before
    // declare-plugin! runs, so the filter loop rejects "foo".
    let init_err = {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    };
    let err =
        init_err.expect_err("eval_init must fail: declare-plugin! rejects 'foo' at declare time");
    assert!(
        err.message.contains("command 'foo' is already defined by"),
        "error must name the collision; got: {err:?}"
    );

    ed.scripting = Some(host);

    // The eager command still registered correctly before the error.
    assert!(
        matches!(
            ed.state.config.registry.get_mappable("foo"),
            Some(MappableCommand::ScriptBacked { .. })
        ),
        "eager 'foo' must survive as ScriptBacked; got: {:?}",
        ed.state
            .config
            .registry
            .get_mappable("foo")
            .map(|c| c.name())
    );
}

/// Two plugins both declare `#:commands '("bar")`: the second declaration
/// raises, so the first plugin keeps "bar" and the second gets no entry and
/// no stub, "pb-only" included.
///
/// Runs against a real `Editor` + `EditorHostImpl`, not a hand-rolled
/// `MockHost`: collision detection is `CommandRegistry`'s decision, and a
/// `MockHost` copy of the same rules could drift from the real behavior it's
/// meant to prove.
#[test]
fn lazy_stub_collision_lazy_vs_lazy_raises_for_the_second() {
    let dir = tempfile::tempdir().unwrap();
    let pa_dir = dir.path().join("plugins").join("user").join("pa");
    let pb_dir = dir.path().join("plugins").join("user").join("pb");
    std::fs::create_dir_all(&pa_dir).unwrap();
    std::fs::create_dir_all(&pb_dir).unwrap();
    std::fs::write(
        pa_dir.join("plugin.scm"),
        r#"(define-command! "tp-a" "doc" (lambda () (+ 1 0)))"#,
    )
    .unwrap();
    std::fs::write(
        pb_dir.join("plugin.scm"),
        r#"(define-command! "tp-b" "doc" (lambda () (+ 1 0)))"#,
    )
    .unwrap();
    let init_path = dir.path().join("init.scm");
    std::fs::write(
        &init_path,
        "(declare-plugin! \"user/pa\" #:commands '(\"bar\"))\n\
         (declare-plugin! \"user/pb\" #:commands '(\"bar\" \"pb-only\"))",
    )
    .unwrap();

    let mut ed = editor_from("-[a]>b\n");
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    let err = {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect_err("the second claim of 'bar' raises");
    assert!(
        err.message
            .contains("command 'bar' is already claimed by lazy plugin 'user/pa' in #:commands"),
        "got: {err:?}"
    );
    ed.scripting = Some(host);

    use hume_scripting::attribution::{EntryId, PluginId};
    let pa = EntryId::main(PluginId::User {
        user: "user".to_string(),
        repo: "pa".to_string(),
    });
    let pb = EntryId::main(PluginId::User {
        user: "user".to_string(),
        repo: "pb".to_string(),
    });
    assert!(
        matches!(
            ed.state.config.registry.get_mappable("bar"),
            Some(MappableCommand::Lazy { plugin, .. }) if *plugin == pa
        ),
        "bar's Lazy stub must stay owned by pa"
    );
    assert!(ed.state.config.registry.get_mappable("pb-only").is_none());
    let scripting = ed.scripting.as_ref().unwrap();
    assert!(matches!(
        scripting.plugin_status(&pa),
        Some(PluginStatus::Declared)
    ));
    assert!(scripting.plugin_status(&pb).is_none());
}

/// A plugin body defines its activation command as the kind it declared.
#[test]
fn an_activation_cannot_define_its_command_as_the_other_kind() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:typed-commands '("bar"))"#,
        r#"(define-command! "bar" "doc" (lambda () #t))"#,
    );

    ed.execute_typed("bar", None)
        .expect_err("the activation raises");
    let errors = error_log(&ed);
    assert!(
        errors.iter().any(|e| e
            .contains("command 'bar' is declared by lazy plugin 'user/tp' in #:typed-commands")),
        "got: {errors:?}"
    );
}

/// A plugin body defines a name its manifest lists in `#:commands` as an
/// editor command, never as a script function.
#[test]
fn an_activation_cannot_define_its_command_as_a_function() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))"#,
        r#"(define-function! "bar" "doc" (lambda () #t))"#,
    );

    ed.execute_keymap_command("bar", Count::typed(1), false);
    let errors = error_log(&ed);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("command 'bar' is declared by lazy plugin 'user/tp' in #:commands")),
        "got: {errors:?}"
    );
}

/// A key bound to a command whose plugin has not loaded names the plugin in
/// the key-hint box, and listing it loads nothing.
#[test]
fn a_key_bound_to_a_lazy_command_names_its_plugin_in_the_key_hints() {
    let runtime_dir = repo_runtime_dir();
    let (mut ed, _dirs) = setup_editor_with_init_scripting(
        r#"(load-plugin! "core:undotree")
           (bind-key! 'normal "z u" "undotree/toggle")"#,
        Some(&runtime_dir),
    );
    ed.handle_key(key('z'));
    frame(&mut ed, 120, 24);
    let row = ed
        .state
        .views
        .key_hints
        .read()
        .as_ref()
        .and_then(|view| view.rows.iter().find(|row| row.starts_with("u ")).cloned());
    insta::assert_snapshot!(row.unwrap_or_default(), @"u  (core:undotree, not loaded)");
    assert!(
        matches!(
            ed.state.config.registry.holder("undotree/toggle"),
            Some(hume_scripting::host::CommandHolder::Lazy { .. })
        ),
        "listing the key must not load the plugin"
    );
}

/// `run-command-as-key!` on a lazy command activates its plugin and runs the
/// command the plugin defined, as a key bound to the stub does.
#[test]
fn a_lazy_command_run_as_its_key_activates_its_plugin_and_runs() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))
           (define-command! "test/run-bar" "" (lambda (pane) (run-command-as-key! pane "bar")))
           (bind-key! 'normal "M q" "test/run-bar")"#,
        r#"(define-command! "bar" "doc" (lambda (pane) (call! "move-right" pane)))"#,
    );
    assert!(matches!(
        ed.state.config.registry.get_mappable("bar"),
        Some(MappableCommand::Lazy { .. })
    ));

    ed.feed_events([key('M'), key('q')]);

    assert_eq!(state(&ed), "a-[b]>\n");
    assert!(matches!(
        ed.state.config.registry.get_mappable("bar"),
        Some(MappableCommand::ScriptBacked(_))
    ));
    assert_eq!(error_log(&ed), Vec::<String>::new());
}
