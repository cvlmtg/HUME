//! Lazy plugin loading: event activations, and load-plugin! /
//! declare-plugin! interaction (editor-level).

use super::*;
use crate::editor::registry::MappableCommand;
use hume_platform::dirs::Dirs;
use hume_scripting::{Audience, PluginStatus};

// ── Lazy plugin loading — event activations ──────────────────────────

/// `#:events` plugin activates on first matching hook fire; its handler
/// runs in the same fire that caused activation.
#[test]
fn event_trigger_activates_on_first_fire() {
    use hume_scripting::attribution::PluginId;

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-buffer-save))"#,
        r#"(register-hook! 'on-buffer-save (lambda (buffer) (call! "move-right" (focused-pane))))"#,
    );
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
            Some(PluginStatus::Declared)
        ),
        "plugin must be Declared before first fire"
    );
    assert!(
        !ed.scripting
            .as_ref()
            .unwrap()
            .activation_event_plugins("on-buffer-save")
            .is_empty(),
        "the declared plugin must activate on its event before first fire"
    );

    let before = state(&ed);
    let bid = ed.focused_buffer_id();
    ed.queue_buffer_save(bid);
    ed.settle();

    assert_ne!(
        state(&ed),
        before,
        "hook handler must run and move the cursor on first fire"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin must be Loaded after first fire"
    );
    assert!(
        ed.scripting
            .as_ref()
            .unwrap()
            .activation_event_plugins("on-buffer-save")
            .is_empty(),
        "a loaded plugin must not activate on its event again"
    );
}

/// Second fire: handler still runs (plugin already `Loaded`); no re-activation.
///
/// `activate_plugin`'s `Loaded` guard makes a repeat activation harmless
/// anyway; this test covers the fast path, where the second fire makes no
/// activation attempt at all.
#[test]
fn event_trigger_idempotent_on_second_fire() {
    use hume_scripting::attribution::PluginId;

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-buffer-save))"#,
        r#"(register-hook! 'on-buffer-save (lambda (buffer) (call! "move-right" (focused-pane))))"#,
    );
    let id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };
    let bid = ed.focused_buffer_id();

    ed.queue_buffer_save(bid); // first fire: activates
    ed.settle();
    assert!(
        ed.scripting
            .as_ref()
            .unwrap()
            .activation_event_plugins("on-buffer-save")
            .is_empty(),
        "a loaded plugin must not activate on its event again"
    );

    let after_first = state(&ed);
    ed.queue_buffer_save(bid); // second fire: handler runs, no re-activation
    ed.settle();

    assert_ne!(
        state(&ed),
        after_first,
        "handler must run again on second fire"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin must remain Loaded after second fire (not re-enter Declared)"
    );
}

/// A body activated by its event schedules a timer, and the timer fires.
#[test]
fn event_activated_body_schedules_a_timer() {
    use hume_scripting::attribution::{EntryId, PluginId};

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-buffer-save))"#,
        r#"(after! 0 (lambda () (call! "move-right" (focused-pane))))"#,
    );
    let id = EntryId::main(PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    });

    let bid = ed.focused_buffer_id();
    ed.queue_buffer_save(bid);
    ed.settle();
    let status = ed.scripting.as_ref().unwrap().plugin_status(&id);
    assert!(
        matches!(status, Some(PluginStatus::Loaded)),
        "the body must load, got {status:?}: {:?}",
        ed.state
            .message_log
            .entries()
            .map(|e| &e.text)
            .collect::<Vec<_>>()
    );

    ed.drain_async_sources();
    ed.settle();
    assert_eq!(state(&ed), "a-[b]>\n", "the body's timer must fire");
}

/// 1:many: two plugins both declare `#:events '(on-buffer-save)`; a single
/// fire activates both.
#[test]
fn event_trigger_one_to_many_activates_all() {
    use hume_scripting::attribution::PluginId;

    let dir = tempfile::tempdir().unwrap();
    let dir_a = dir.path().join("plugins").join("user").join("tp");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(
        dir_a.join("plugin.scm"),
        r#"(register-hook! 'on-buffer-save (lambda (buffer) (call! "move-right" (focused-pane))))"#,
    )
    .unwrap();
    let dir_b = dir.path().join("plugins").join("user").join("tp2");
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::write(
        dir_b.join("plugin.scm"),
        r#"(register-hook! 'on-buffer-save (lambda (buffer) (call! "move-right" (focused-pane))))"#,
    )
    .unwrap();
    let init_path = dir.path().join("init.scm");
    std::fs::write(
        &init_path,
        "(declare-plugin! \"user/tp\"  #:events '(on-buffer-save))\n\
         (declare-plugin! \"user/tp2\" #:events '(on-buffer-save))",
    )
    .unwrap();

    let mut ed = editor_from("-[a]>b c d\n");
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init must succeed");
    ed.scripting = Some(host);

    let id_a = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };
    let id_b = PluginId::User {
        user: "user".to_string(),
        repo: "tp2".to_string(),
    };
    let bid = ed.focused_buffer_id();
    ed.queue_buffer_save(bid);
    ed.settle();

    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_a.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin A must be Loaded after fire"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_b.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin B must be Loaded after fire"
    );
    assert!(
        ed.scripting
            .as_ref()
            .unwrap()
            .activation_event_plugins("on-buffer-save")
            .is_empty(),
        "neither loaded plugin may activate on the event again"
    );
}

/// Body error: plugin raises at load time → `Failed`, error reported, activation
/// entry cleared, with no retry on a second fire.
#[test]
fn event_plugin_failure_marks_failed_no_retry() {
    use hume_scripting::attribution::PluginId;

    use hume_core::Severity;

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-buffer-save))"#,
        r#"(error "intentional plugin failure")"#,
    );
    let id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };
    let bid = ed.focused_buffer_id();

    ed.queue_buffer_save(bid); // first fire: activates → body fails
    ed.settle();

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
    assert!(
        ed.scripting
            .as_ref()
            .unwrap()
            .activation_event_plugins("on-buffer-save")
            .is_empty(),
        "a failed plugin must not activate on its event again"
    );
    assert!(
        ed.state
            .message_log
            .entries()
            .any(|e| e.severity == Severity::Error),
        "Severity::Error must be logged after body failure"
    );

    let msg_count = ed.state.message_log.entries().count();
    ed.queue_buffer_save(bid); // second fire: no retry
    ed.settle();

    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Failed)
        ),
        "plugin must remain Failed after second fire (no retry)"
    );
    assert_eq!(
        ed.state.message_log.entries().count(),
        msg_count,
        "no new error must be logged on second fire (no retry)"
    );
}

#[test]
fn an_event_whose_buffer_the_activated_body_closes_is_dropped() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-buffer-save))"#,
        r#"(close-buffer! (focused-pane))
           (register-hook! 'on-buffer-save (lambda (p) (log! 'trace "tp save")))"#,
    );
    let bid = open_other_buffer(&mut ed, "a\n");
    ed.settle();
    ed.queue_buffer_save(bid);
    ed.settle();
    assert!(ed.state.buffers.try_get(bid).is_none());
    assert!(tp_log(&ed).is_empty(), "{:?}", tp_log(&ed));
}

#[test]
fn a_save_whose_buffer_the_activated_body_closes_is_dropped() {
    let (mut ed, dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-before-buffer-save))"#,
        r#"(close-buffer! (focused-pane) #:discard-unsaved #t)
           (register-hook! 'on-before-buffer-save
             (lambda (p done) (log! 'trace "tp held") (done)))"#,
    );
    let (bid, path) = edited_notes(&mut ed, dir.path());
    type_cmd(&mut ed, ":w");
    ed.settle();
    assert!(ed.state.buffers.try_get(bid).is_none());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "old\n");
    assert!(tp_log(&ed).is_empty(), "{:?}", tp_log(&ed));
}

// ── load-plugin! / declare-plugin! interaction (editor-level) ────────

/// `(declare-plugin! "name")` with no activation entries is a hard error: the plugin
/// could never activate at runtime.
#[test]
fn declare_plugin_no_triggers_is_hard_error() {
    let dir = tempfile::tempdir().unwrap();
    let plugin_dir = dir.path().join("plugins").join("user").join("tp");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.scm"),
        r#"(define-command! "tp-cmd" "doc" (lambda () (+ 1 0)))"#,
    )
    .unwrap();
    let init_path = dir.path().join("init.scm");
    std::fs::write(&init_path, "(declare-plugin! \"user/tp\")").unwrap();

    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    let mut ed = editor_from("-[a]>b\n");
    let result = {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    };
    assert!(
        result.is_err(),
        "declare-plugin! with no activation entries must abort init with an error"
    );
}

/// Top-level `(load-plugin! "user/tp")` with the plugin absent on disk → silent
/// skip (PLUM-friendly bootstrap), no error, and the plugin is recorded in
/// `declared-plugins` but not loaded.
///
/// An error here would stop users from declaring third-party plugins before
/// running `:plum-install-plugins` on a fresh setup.
#[test]
fn load_plugin_absent_top_level_silently_skips() {
    let dir = tempfile::tempdir().unwrap();
    // No plugin directory created: plugin is absent on disk.
    let init_path = dir.path().join("init.scm");
    std::fs::write(&init_path, r#"(load-plugin! "user/tp")"#).unwrap();

    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    let mut ed = editor_from("-[a]>b\n");
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("absent top-level load-plugin! must not error");

    // Plugin was not inserted into lazy_registry (absent on disk).
    assert!(
        !host.has_any_loaded_plugin(),
        "no plugin must be Loaded when absent on disk"
    );
}

/// A lazy plugin B can call another lazy plugin A's command via `(call! "a-cmd")`.
/// The inline lazy-miss retry in `call!` activates A on the fly and runs the
/// command, with no `(load-plugin!)` needed.
#[test]
fn plugin_calls_cross_plugin_cmd_auto_activates_dep() {
    use hume_scripting::attribution::PluginId;

    let dir = tempfile::tempdir().unwrap();
    // Plugin A: defines "a-cmd" (move-right wrapper).
    let dir_a = dir.path().join("plugins").join("user").join("tpa");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(
        dir_a.join("plugin.scm"),
        r#"(define-command! "a-cmd" "doc" (lambda () (call! "move-right" (focused-pane))))"#,
    )
    .unwrap();
    // Plugin B: command activation entry; b-cmd's body calls "a-cmd" inline
    // (no load-plugin!), reached only once a keypress dispatches b-cmd itself.
    let dir_b = dir.path().join("plugins").join("user").join("tp");
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::write(
        dir_b.join("plugin.scm"),
        "(define-typed-command! \"b-cmd\" \"doc\" (lambda () (call! \"a-cmd\")))",
    )
    .unwrap();
    let init_path = dir.path().join("init.scm");
    std::fs::write(
        &init_path,
        "(declare-plugin! \"user/tpa\" #:commands '(\"a-cmd\"))\n\
         (declare-plugin! \"user/tp\"  #:typed-commands '(\"b-cmd\"))",
    )
    .unwrap();

    let mut ed = editor_from("-[a]>b\n");
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init must succeed");
    ed.scripting = Some(host);

    let id_a = PluginId::User {
        user: "user".to_string(),
        repo: "tpa".to_string(),
    };
    let id_b = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };

    // After init: both Declared.
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_a.clone())),
            Some(PluginStatus::Declared)
        ),
        "dep A must be Declared after init"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_b.clone())),
            Some(PluginStatus::Declared)
        ),
        "plugin B must be Declared after init"
    );

    // Dispatch b-cmd → B activates → B body calls (call! "a-cmd") → lazy-miss
    // retry activates A → a-cmd runs → cursor moves.
    let before = state(&ed);
    type_cmd(&mut ed, ":b-cmd");

    assert_ne!(
        state(&ed),
        before,
        "b-cmd via (call! \"a-cmd\") must have moved the cursor"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_b.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin B must be Loaded after dispatch"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_a.clone())),
            Some(PluginStatus::Loaded)
        ),
        "dep A must be Loaded after B calls (call! \"a-cmd\")"
    );
}

/// Nested inline activation reached from a plugin's own top-level body (not
/// a command a keypress later dispatches), with both plugins
/// multi-file: B's `plugin.scm` includes a sibling file, then top-level
/// `(call! "a-cmd")`s a second, also multi-file, plugin A, whose body loads
/// while B's own is still on the script call stack. This is the shape
/// `core:git-diff` and `core:lsp` have: both include several sibling files
/// before their first `core:stdlib` call.
///
/// `hume-scripting`'s own tests cover the nested-activation machinery
/// against `NullHost` with single-file plugins. This pins the same contract
/// through the real editor host with multi-file plugins.
#[test]
fn nested_activation_multi_file_via_real_editor_host() {
    use hume_scripting::attribution::PluginId;

    let dir = tempfile::tempdir().unwrap();

    // Each plugin's top-level body checks its own helper.scm binding twice
    // (once right after its `include`, once after the nested call!) and raises on
    // a wrong value, which surfaces as an eval_init error.
    let dir_a = dir.path().join("plugins").join("user").join("tpa");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(dir_a.join("helper.scm"), "(define a-helper-marker 9)\n").unwrap();
    std::fs::write(
        dir_a.join("plugin.scm"),
        "(include \"helper.scm\")\n\
         (unless (equal? a-helper-marker 9)\n\
         \x20 (error \"A's own helper.scm binding must be visible in A's body\"))\n\
         (define-command! \"a-cmd\" \"doc\" (lambda () (+ 1 0)))",
    )
    .unwrap();

    let dir_b = dir.path().join("plugins").join("user").join("tpb");
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::write(dir_b.join("helper.scm"), "(define b-helper-marker 7)\n").unwrap();
    std::fs::write(
        dir_b.join("plugin.scm"),
        "(include \"helper.scm\")\n\
         (call! \"a-cmd\")\n\
         (unless (equal? b-helper-marker 7)\n\
         \x20 (error \"B's own helper.scm binding must survive nested activation of A\"))\n\
         (define-command! \"b-cmd\" \"doc\" (lambda () (+ 1 0)))",
    )
    .unwrap();

    // A is merely declared: its activation must come from B's nested call!,
    // not from its own top-level load. B loads eagerly, running its body
    // (and the nested call! into A) during this eval_init.
    let init_path = dir.path().join("init.scm");
    std::fs::write(
        &init_path,
        "(declare-plugin! \"user/tpa\" #:commands '(\"a-cmd\"))\n\
         (load-plugin! \"user/tpb\")",
    )
    .unwrap();

    let mut ed = editor_from("-[a]>b\n");
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init must succeed: B's top-level call! must inline-activate multi-file A");
    ed.scripting = Some(host);

    let id_a = PluginId::User {
        user: "user".to_string(),
        repo: "tpa".to_string(),
    };
    let id_b = PluginId::User {
        user: "user".to_string(),
        repo: "tpb".to_string(),
    };
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_a.clone())),
            Some(PluginStatus::Loaded)
        ),
        "A must be Loaded: its multi-file require completed under nested activation"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id_b.clone())),
            Some(PluginStatus::Loaded)
        ),
        "B must be Loaded: its own multi-file require completed despite nesting a call! mid-body"
    );
}

/// A plugin body's `(plugin-config)` read must resolve to its own `#:config`
/// even after nested-activating a dependency in between: `plugin-config`
/// resolves off the innermost frame of the attribution stack, which
/// `%finish-lazy-activation!` pops back to the enclosing plugin once the
/// nested activation completes.
#[test]
fn plugin_config_scoped_correctly_after_nested_activation() {
    let dir = tempfile::tempdir().unwrap();

    let dir_a = dir.path().join("plugins").join("user").join("tpa");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::write(
        dir_a.join("plugin.scm"),
        "(define-command! \"a-cmd\" \"doc\" (lambda () (call! \"move-right\")))",
    )
    .unwrap();

    let dir_b = dir.path().join("plugins").join("user").join("tpb");
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::write(
        dir_b.join("plugin.scm"),
        "(call! \"a-cmd\")\n\
         (unless (equal? (hashmap-ref (plugin-config) 'y) 2)\n\
         \x20 (error \"B's plugin-config must be B's own after A's nested activation\"))\n\
         (define-command! \"b-cmd\" \"doc\" (lambda () (call! \"move-right\")))",
    )
    .unwrap();

    let init_path = dir.path().join("init.scm");
    std::fs::write(
        &init_path,
        "(declare-plugin! \"user/tpa\" #:commands '(\"a-cmd\"))\n\
         (declare-plugin! \"user/tpb\" #:commands '(\"b-cmd\"))\n\
         (load-plugin! \"user/tpa\" #:config (hashmap (make-default-comparator) 'x 1))\n\
         (load-plugin! \"user/tpb\" #:config (hashmap (make-default-comparator) 'y 2))",
    )
    .unwrap();

    let mut ed = editor_from("-[a]>b\n");
    let mut host = bare_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    {
        let mut ih = init_host!(ed);
        host.eval_init_file(&init_path, 10_000, &mut ih)
    }
    .expect("eval_init must succeed: B must see its own #:config after nested-activating A");
}

/// A plugin's command lambda, and a timer callback that lambda schedules,
/// run as that plugin: `(plugin-config)` reads its `#:config` in both.
#[test]
fn a_plugins_command_and_its_callbacks_read_its_own_config() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(load-plugin! "user/tp" #:config (hashmap (make-default-comparator) 'k "v"))"#,
        r#"(define (tp/key)
             (let ((config (plugin-config)))
               (if (hashmap-contains? config 'k) (hashmap-ref config 'k) "none")))
           (define-typed-command! "cfg-cmd" "doc" (lambda ()
             (log! 'warning (string-append "cmd:" (tp/key)))
             (after! 0 (lambda () (log! 'warning (string-append "cb:" (tp/key)))))))"#,
    );

    type_cmd(&mut ed, ":cfg-cmd");
    ed.drain_async_sources();
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("cmd:v"),
        "the command reads its config: {log:?}"
    );
    assert!(
        log.contains("cb:v"),
        "the callback reads its config: {log:?}"
    );
}

/// A plugin's command reached by `call!` from the user's own command runs as
/// the plugin: `(plugin-config)` reads its `#:config`, and raises in the
/// user's command once the call returns.
#[test]
fn a_plugins_command_called_from_the_users_runs_as_the_plugin() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(load-plugin! "user/tp" #:config (hashmap (make-default-comparator) 'k "v"))
           (define-typed-command! "user-cmd" "doc" (lambda ()
             (call! "tp-cmd")
             (log! 'warning (guard (err (#t "user:raised"))
                                          (begin (plugin-config) "user:read")))))"#,
        r#"(define-command! "tp-cmd" "doc" (lambda ()
             (let ((config (plugin-config)))
               (log! 'warning (string-append "plugin:"
                 (if (hashmap-contains? config 'k) (hashmap-ref config 'k) "none"))))))"#,
    );

    type_cmd(&mut ed, ":user-cmd");
    ed.settle();

    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("plugin:v"),
        "the plugin's command reads its config: {log:?}"
    );
    assert!(
        log.contains("user:raised"),
        "the user's command is not a plugin's code: {log:?}"
    );
}

/// A lazy plugin activated via the in-script `call!` path whose body tries to
/// shadow a native command fails with the built-in refusal, and the native
/// command survives: the rejected define leaves no proc behind, and the
/// rollback removes only Scheme-defined commands.
#[test]
fn native_command_survives_failed_shadowing_plugin() {
    use hume_scripting::attribution::PluginId;

    let (mut ed, _dir) = setup_lazy_editor(
        // Eager command whose body triggers the lazy plugin via call!.
        r#"(declare-plugin! "user/tp" #:commands '("bar"))
           (define-typed-command! "trigger" "doc" (lambda () (call! "bar")))"#,
        // Plugin body shadows a native command.
        r#"(define-command! "move-left" "doc" (lambda () (+ 1 0)))"#,
    );

    type_cmd(&mut ed, ":trigger");

    // Plugin must be Failed (its body errored on the shadow conflict).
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
        "plugin must be Failed after shadowing attempt"
    );
    let errors = error_log(&ed);
    assert!(
        errors
            .iter()
            .any(|e| e
                .contains("'move-left' conflicts with a built-in command and cannot be redefined")),
        "got: {errors:?}"
    );
    // The native command must survive in the registry.
    assert!(
        ed.state
            .config
            .registry
            .get_mappable("move-left")
            .is_some_and(|cmd| matches!(cmd, MappableCommand::Native(_))),
        "native move-left must survive the failed plugin rollback"
    );
    assert!(
        matches!(
            ed.state.config.registry.holder("move-left"),
            Some(hume_scripting::host::CommandHolder::Native)
        ),
        "the rejected shadow proc must not be retained"
    );
}

/// A lazy plugin activated via `call!` whose body binds a key and then errors:
/// the binding must never be applied. A `Failed` plugin leaves no dangling
/// keybinding pointing at a command that (if it was also rolled back, or was
/// never valid) can no longer be dispatched.
///
/// `bind-key!` only queues an `Effect::BindKey`, and two independent layers
/// drop it: `RunState::settle` discards the failed body's uncommitted
/// entries, and `take_effects` hands the dispatcher's `Err` arm only the
/// *committed* ones. `Q` never reaches the keymap.
///
/// Either layer alone keeps the bind out of `apply_script_effects`, so a bind
/// is never applied unless the body that queued it committed.
#[test]
fn plugin_keybinding_rolled_back_on_failed_activation() {
    use hume_core::BindMode;
    use hume_scripting::attribution::PluginId;

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))
           (define-typed-command! "trigger" "doc" (lambda () (call! "bar")))"#,
        r#"(bind-key! 'normal "Q" "some-cmd") (error "boom")"#,
    );

    type_cmd(&mut ed, ":trigger");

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
        "plugin must be Failed after intentional error"
    );
    assert!(
        ed.state
            .config
            .keymap
            .lookup_command(BindMode::Normal, &[key('Q')])
            .is_none(),
        "the failed plugin's bind-key! must be unbound, not left dangling"
    );
}

/// A lazy plugin activated via `call!` whose body registers a hook and then
/// errors: the hook must not survive, since a `Failed` plugin's hooks must stop
/// firing.
#[test]
fn plugin_hook_rolled_back_on_failed_activation() {
    use hume_scripting::attribution::PluginId;

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))
           (define-typed-command! "trigger" "doc" (lambda () (call! "bar")))"#,
        r#"(register-hook! 'on-buffer-save (lambda (buffer) 0)) (error "boom")"#,
    );

    type_cmd(&mut ed, ":trigger");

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
        "plugin must be Failed after intentional error"
    );
    assert!(
        !ed.scripting.as_ref().unwrap().has_hook_handlers(
            "on-buffer-save",
            None,
            Audience::Everyone
        ),
        "the failed plugin's register-hook! must not survive rollback"
    );
}

/// Same rollback for a method-filtered handler: a failed plugin's
/// `register-lsp-notification-hook!` stops claiming its method, so that
/// method is traced as unhandled again.
#[test]
fn plugin_lsp_notification_hook_rolled_back_on_failed_activation() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("bar"))
           (define-typed-command! "trigger" "doc" (lambda () (call! "bar")))"#,
        r#"(register-lsp-notification-hook! "m/a" (lambda (server method params) 0))
           (error "boom")"#,
    );

    type_cmd(&mut ed, ":trigger");

    assert!(
        !ed.scripting.as_ref().unwrap().has_hook_handlers(
            "on-lsp-notification",
            Some("m/a"),
            Audience::Everyone
        ),
        "the failed plugin's method-filtered handler must not survive rollback"
    );
}

/// `#:events '(on-lsp-notification)` plugin activates on the first
/// notification, same as any other lazy event trigger.
///
/// The plugin registers no hook until it activates, so the event must
/// reach `fire_one_event` regardless of what is registered at drain time.
#[test]
fn on_lsp_notification_event_trigger_activates_on_first_fire() {
    use hume_scripting::attribution::PluginId;

    let (mut lazy, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-lsp-notification))"#,
        r#"(register-hook! 'on-lsp-notification (lambda (server method params)
             (when (equal? method "custom/event")
               (call! "move-right" (focused-pane)))))"#,
    );
    let id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };

    let tmp = tempfile::tempdir().unwrap();
    let mut rig = crate::editor::tests::lsp::bridge::setup_with(tmp.path(), "-[a]>b\n", |_, _| {});
    rig.ed.scripting = lazy.scripting.take();
    let sid = rig.sid("rust-analyzer");

    let before = state(&rig.ed);
    rig.push(
        sid,
        hume_lsp::codec::Message::Notification {
            method: "custom/event".to_string(),
            params: serde_json::Value::Null,
        },
    );
    rig.ed.settle();
    let ed = rig.ed;

    assert_ne!(
        state(&ed),
        before,
        "on-lsp-notification hook must fire and move the cursor on first activation"
    );
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin must be Loaded after first fire"
    );
}

/// A lazy `#:events '(on-lsp-notification)` plugin that activates on a
/// method it registers no handler for leaves that notification traced as
/// unhandled.
#[test]
fn lazy_plugin_activated_by_unlisted_method_traces_unhandled() {
    use hume_scripting::attribution::PluginId;

    let (mut lazy, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-lsp-notification))"#,
        r#"(register-lsp-notification-hook! "m/y"
             (lambda (server method params) (call! "move-right" (focused-pane))))"#,
    );
    let id = PluginId::User {
        user: "user".to_string(),
        repo: "tp".to_string(),
    };

    let tmp = tempfile::tempdir().unwrap();
    let mut rig = crate::editor::tests::lsp::bridge::setup_with(tmp.path(), "-[a]>b\n", |_, _| {});
    rig.ed.scripting = lazy.scripting.take();
    let sid = rig.sid("rust-analyzer");

    let before = state(&rig.ed);
    rig.push(
        sid,
        hume_lsp::codec::Message::Notification {
            method: "m/x".to_string(),
            params: serde_json::Value::Null,
        },
    );
    rig.ed.settle();
    let ed = rig.ed;

    assert_eq!(state(&ed), before, "the m/y handler must not run for m/x");
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&hume_scripting::attribution::EntryId::main(id.clone())),
            Some(PluginStatus::Loaded)
        ),
        "plugin must be Loaded after the activating notification"
    );
    let log = ed.state.message_log.format_for_display();
    assert!(
        log.contains("unhandled notification m/x"),
        "m/x has no handler after activation; it must be traced: {log:?}"
    );
}

/// A plugin declared on `on-paste` activates on the first paste, and its
/// handler rewrites that same paste.
#[test]
fn a_paste_activates_a_plugin_declared_on_on_paste() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(""),
    );
    ed.feed_paste("X");
    assert_eq!(text(&ed), "X!ab\n");
}

/// A paste a script asks for activates a plugin declared on `on-paste`
/// too, before the script goes on.
#[test]
fn a_scripted_paste_activates_a_plugin_declared_on_on_paste() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))
           (define-command! "probe" "" (lambda (pane) (paste-text! pane "X")))"#,
        &on_paste_plugin(""),
    );
    ed.execute_keymap_command("probe", Count::typed(1), false);
    assert_eq!(text(&ed), "X!ab\n");
}

/// The plugin body that registers the handler answering `pasted` + "!",
/// after running `body`.
fn on_paste_plugin(body: &str) -> String {
    format!(
        r#"{body}
           (register-hook! 'on-paste (lambda (pane pasted previous) (string-append pasted "!")))"#
    )
}

/// A plugin a paste activates runs before the handlers, and may change
/// the editor.
#[test]
fn a_plugin_activated_by_a_paste_can_run_an_editor_command() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(
            r#"(log! 'warning (if (call! "move-right" (focused-pane)) "ran" "refused"))"#,
        ),
    );
    ed.feed_paste("X");
    assert_eq!(text(&ed), "X!ab\n");
    assert!(
        log_entries(&ed).contains(&(Severity::Warning, "ran")),
        "{:?}",
        log_entries(&ed)
    );
    assert_eq!(error_log(&ed), Vec::<String>::new());
}

#[test]
fn a_paste_lands_at_the_cursor_it_was_planned_for_after_its_plugin_moves_it() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(
            "(goto-location! (focused-pane) (hashmap (make-default-comparator) 'target (focused-pane) 'char-offset 1))",
        ),
    );
    ed.feed_key(key('i'));
    ed.feed_paste("X");
    assert_eq!(text(&ed), "X!ab\n");
}

#[test]
fn a_paste_lands_in_its_buffer_after_its_plugin_leaves_it() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(
            r#"(let ((other (car (filter (lambda (b) (equal? (buffer-text b) "xyz\n"))
                                        (buffers)))))
                 (goto-location! (focused-pane) (hashmap (make-default-comparator) 'target other 'char-offset 0)))"#,
        ),
    );
    let planned = ed.focused_buffer_id();
    let other = ed.open_scratch(BufferText::from("xyz\n"));
    ed.feed_key(key('i'));
    ed.feed_paste("X");
    assert_eq!(ed.focused_buffer_id(), other);
    assert_eq!(ed.state.buffers.get(planned).text().to_string(), "X!ab\n");
    assert_eq!(ed.state.buffers.get(other).text().to_string(), "xyz\n");
}

#[test]
fn a_plugin_activated_by_a_paste_cannot_paste() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(r#"(paste-text! (focused-pane) "Z")"#),
    );
    ed.feed_paste("X");
    assert_eq!(text(&ed), "Xab\n");
    assert!(
        has_error(
            &ed,
            "cannot paste while another paste waits for its on-paste handlers"
        ),
        "{:?}",
        error_log(&ed)
    );
}

#[test]
fn a_p_lands_after_its_plugin_runs_an_editor_command() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(r#"(call! "move-right" (focused-pane))"#),
    );
    seed_ring(&mut ed, &["X"]);
    ed.feed_key(key('p'));
    assert_eq!(text(&ed), "aX!b\n");
    assert_eq!(error_log(&ed), Vec::<String>::new());
    ed.feed_key(key('u'));
    assert_eq!(text(&ed), "ab\n");
}

#[test]
fn a_p_lands_in_its_buffer_after_its_plugin_leaves_it() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(
            r#"(let ((other (car (filter (lambda (b) (equal? (buffer-text b) "xyz\n"))
                                        (buffers)))))
                 (goto-location! (focused-pane) (hashmap (make-default-comparator) 'target other 'char-offset 0)))"#,
        ),
    );
    let planned = ed.focused_buffer_id();
    let other = ed.open_scratch(BufferText::from("xyz\n"));
    seed_ring(&mut ed, &["X"]);
    ed.feed_key(key('p'));
    assert_eq!(ed.focused_buffer_id(), other);
    assert_eq!(ed.state.buffers.get(planned).text().to_string(), "aX!b\n");
    assert_eq!(ed.state.buffers.get(other).text().to_string(), "xyz\n");
    assert!(ed.state.paste_session.is_none());
    assert_eq!(error_log(&ed), Vec::<String>::new());
}

#[test]
fn dot_repeats_a_p_whose_plugin_tried_to_paste() {
    let (mut ed, _dir) = setup_lazy_editor_on(
        "-[a]> b\n",
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(r#"(call! "paste-after" (focused-pane))"#),
    );
    seed_ring(&mut ed, &["X"]);
    ed.feed_key(key('P'));
    assert_eq!(text(&ed), "Xa b\n");
    assert!(
        has_error(
            &ed,
            "cannot paste while another paste waits for its on-paste handlers"
        ),
        "{:?}",
        error_log(&ed)
    );
    select_marked(&mut ed, "Xa -[b]>\n");
    ed.feed_key(key('.'));
    assert_eq!(text(&ed), "Xa Xb\n");
}

#[test]
fn a_ring_cycle_a_plugin_tries_during_a_p_leaves_the_ring_alone() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(r#"(call! "paste-ring-older" (focused-pane))"#),
    );
    seed_ring(&mut ed, &["old", "new"]);
    ed.feed_key(key('p'));
    assert_eq!(text(&ed), "anewb\n");
    ed.feed_key(key('['));
    assert_eq!(text(&ed), "aoldb\n");
}

#[test]
fn dot_repeats_an_insert_paste_whose_plugin_tried_to_paste() {
    let (mut ed, _dir) = setup_lazy_editor_on(
        "-[a]> b\n",
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(r#"(paste-text! (focused-pane) "Z")"#),
    );
    ed.feed_key(key('i'));
    ed.feed_paste("X");
    ed.feed_key(key_esc());
    assert_eq!(text(&ed), "Xa b\n");
    select_marked(&mut ed, "Xa -[b]>\n");
    ed.feed_key(key('.'));
    assert_eq!(text(&ed), "Xa Xb\n");
}

/// Splits the pane, then pastes with `paste` on a plugin whose load closes
/// the pane the paste was planned for.
fn pasted_into_a_pane_its_plugin_closes(paste: impl FnOnce(&mut Editor)) -> Editor {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))"#,
        &on_paste_plugin(r#"(call! "pane-close" (focused-pane))"#),
    );
    ed.execute_keymap_command("pane-split", Count::typed(1), false);
    seed_ring(&mut ed, &["X"]);
    paste(&mut ed);
    ed
}

#[test]
fn a_terminal_paste_into_a_pane_its_plugin_closes_is_dropped() {
    let ed = pasted_into_a_pane_its_plugin_closes(|ed| ed.feed_paste("X"));
    assert_eq!(text(&ed), "ab\n");
    assert!(
        has_error(&ed, "paste dropped: its pane closed"),
        "{:?}",
        error_log(&ed)
    );
}

#[test]
fn a_p_into_a_pane_its_plugin_closes_is_dropped() {
    let ed = pasted_into_a_pane_its_plugin_closes(|ed| ed.feed_key(key('p')));
    assert_eq!(text(&ed), "ab\n");
    assert!(
        has_error(&ed, "paste dropped: its pane closed"),
        "{:?}",
        error_log(&ed)
    );
}

/// A script's paste whose plugin edits the buffer as it activates is
/// dropped, and `paste-text!` raises for it.
#[test]
fn a_scripted_paste_whose_plugin_edits_its_buffer_raises() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:events '(on-paste))
           (define-command! "probe" ""
             (lambda (pane)
               (guard (e (#t (log! 'warning (error-text e))))
                 (paste-text! pane "X"))))"#,
        &on_paste_plugin(
            r#"(edit-text! (focused-pane) (list (hashmap (make-default-comparator) 'start-char 0 'end-char 0 'text "E")))"#,
        ),
    );
    ed.execute_keymap_command("probe", Count::typed(1), false);
    assert_eq!(text(&ed), "Eab\n");
    assert!(
        log_entries(&ed)
            .iter()
            .any(|(severity, text)| *severity == Severity::Warning
                && text.contains("paste dropped: its buffer changed")),
        "{:?}",
        log_entries(&ed)
    );
}

/// A plugin body may register hooks, but the handlers of a paste it asks
/// for may not.
#[test]
fn a_handler_of_a_paste_a_plugin_body_asks_for_cannot_register_a_hook() {
    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("tp-go"))
           (register-hook! 'on-paste
             (lambda (pane pasted previous)
               (register-hook! 'on-buffer-save (lambda (buffer) #t))
               "Y"))
           (define-command! "probe" "" (lambda (pane) (call! "tp-go" pane)))"#,
        r#"(paste-text! (focused-pane) "X")
           (define-command! "tp-go" "" (lambda (pane) #t))"#,
    );
    ed.execute_keymap_command("probe", Count::typed(1), false);
    assert!(
        !ed.scripting.as_ref().unwrap().has_hook_handlers(
            "on-buffer-save",
            None,
            Audience::Seeing(None)
        ),
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(text(&ed), "Xab\n");
    assert!(
        has_error(
            &ed,
            "the editor cannot be changed while an on-paste handler runs"
        ),
        "{:?}",
        error_log(&ed)
    );
}

#[test]
fn a_handler_cannot_run_a_command_whose_plugin_has_not_loaded() {
    use hume_scripting::attribution::{EntryId, PluginId};

    let (mut ed, _dir) = setup_lazy_editor(
        r#"(declare-plugin! "user/tp" #:commands '("tp-go"))
           (register-hook! 'on-paste
             (lambda (pane pasted previous) (call! "tp-go" pane) "Y"))"#,
        r#"(define-command! "tp-go" "" (lambda (pane) #t))"#,
    );
    ed.feed_paste("X");
    assert!(
        matches!(
            ed.scripting
                .as_ref()
                .unwrap()
                .plugin_status(&EntryId::main(PluginId::User {
                    user: "user".to_string(),
                    repo: "tp".to_string(),
                })),
            Some(PluginStatus::Declared)
        ),
        "{:?}",
        error_log(&ed)
    );
    assert_eq!(text(&ed), "Xab\n");
    assert!(
        has_error(&ed, "a plugin cannot load while an on-paste handler runs"),
        "{:?}",
        error_log(&ed)
    );
}
