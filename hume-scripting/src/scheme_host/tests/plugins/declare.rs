use super::*;
use crate::attribution::{EntryId, PluginId};

/// Eval `src` against a fresh host and return the error it must produce.
fn eval_err(src: &str) -> String {
    let mut host = activation_host(&Dirs::none());
    let mut editor_host = CommandStoreHost::default();
    host.eval_source(src, &mut editor_host)
        .expect_err("expected the source to error")
}

// ── Decode errors name the keyword ─────────────────────────────────────────

/// `declare-plugin!` names the keyword whose list it cannot read.
#[test]
fn declare_plugin_names_the_keyword_of_a_list_it_cannot_read() {
    for (source, start) in [
        (
            r#"(declare-plugin! "user/tp" #:commands '(1))"#,
            "#:commands: expected a string 1",
        ),
        (
            r#"(declare-plugin! "user/tp" #:typed-commands '(1))"#,
            "#:typed-commands: expected a string or a list of strings 1",
        ),
        (
            r#"(declare-plugin! "user/tp" #:typed-commands '(()))"#,
            "#:typed-commands: expected a name, then its aliases ()",
        ),
        (
            r#"(declare-plugin! "user/tp" #:commands '("c") #:events '(not-a-real-hook))"#,
            "#:events: unknown event 'not-a-real-hook'",
        ),
    ] {
        let err = eval_err(source);
        assert!(err.starts_with(start), "{source}: {err}");
    }
}

/// `#:events` entries are symbols, not strings, the same rule `register-hook!`
/// enforces. A string entry hard-errors instead of being silently accepted.
#[test]
fn declare_plugin_rejects_string_event_names() {
    let err = eval_err(r#"(declare-plugin! "user/tp" #:events '("on-buffer-save"))"#);
    assert!(
        err.starts_with("#:events: expected a symbol \"on-buffer-save\""),
        "error must name the expected form; got: {err}"
    );
}

/// A `#:events` entry rejected for being unknown/malformed must leave no
/// trace in the plugin records: PLUM reads them to decide what to install, and
/// a name that appears there with no matching `LazyRegistry` entry can never
/// be reconciled short of a restart.
///
/// The decode therefore has to run before the plugin is noted.
#[test]
fn declare_plugin_rejected_events_records_nothing() {
    let mut host = activation_host(&Dirs::none());
    let mut editor_host = CommandStoreHost::default();
    host.eval_source(
        r#"(declare-plugin! "user/tp" #:events '(not-a-real-hook))"#,
        &mut editor_host,
    )
    .expect_err("unknown hook name must be rejected");

    assert!(
        !host.declared_plugins().iter().any(|d| d == "user/tp"),
        "a rejected declaration must not be recorded for PLUM: {:?}",
        host.declared_plugins()
    );
    let id = PluginId::parse("user/tp").unwrap();
    assert!(
        host.registries.plugin_records.config(&id).is_none(),
        "a rejected declaration must not leave a stored config behind"
    );
}

/// A `#:languages` that limits the plugin loads it when a buffer of those
/// languages gets its language, before any event about that buffer, so an
/// event about a buffer in `#:events` could never be what loads it.
#[test]
fn declare_plugin_rejects_a_buffer_event_with_limiting_languages() {
    let mut host = activation_host(&Dirs::none());
    let mut editor_host = CommandStoreHost::default();
    let err = host
        .eval_source(
            r#"(declare-plugin! "user/tp"
                 #:events '(on-lsp-notification on-buffer-save on-buffer-open)
                 #:languages '("rust"))"#,
            &mut editor_host,
        )
        .expect_err("a buffer event beside a limiting #:languages must be rejected");
    assert!(
        err.contains("on-buffer-save, on-buffer-open") && !err.contains("on-lsp-notification"),
        "the error must name the buffer events only; got: {err}"
    );
    assert!(
        !host.declared_plugins().iter().any(|d| d == "user/tp"),
        "a rejected declaration must not be recorded: {:?}",
        host.declared_plugins()
    );
}

/// An event about no buffer can load a plugin `#:languages` limits, and a
/// list naming `"*"` limits nothing.
#[test]
fn declare_plugin_accepts_events_its_languages_do_not_preempt() {
    for src in [
        r#"(declare-plugin! "user/one" #:events '(on-lsp-notification) #:languages '("rust"))"#,
        r#"(declare-plugin! "user/two" #:events '(on-buffer-save) #:languages '("rust" "*"))"#,
    ] {
        let mut host = activation_host(&Dirs::none());
        let mut editor_host = CommandStoreHost::default();
        let result = host.eval_source(src, &mut editor_host);
        assert!(result.is_ok(), "{src}: {result:?}");
    }
}

// ── Command-name character validation ─────────────────────────────────────

/// `declare-plugin!` hard-errors on a malformed name, under the rules
/// `define-command!`/`define-typed-command!` enforce, before looking for the
/// plugin on disk (`user/tp` is absent here).
#[test]
fn declare_plugin_malformed_command_name_errors() {
    use crate::host::EditorHost;
    use crate::testing::null_host::CommandStoreHost;
    for (keyword, literal, name, rule) in [
        (
            "#:commands",
            r#""bad\"name""#,
            "bad\"name",
            "must not contain",
        ),
        ("#:typed-commands", r#""b1""#, "b1", "typed command name"),
        (
            "#:typed-commands",
            r#"("fine" "b1")"#,
            "b1",
            "typed command name",
        ),
        ("#:commands", r#""Probe""#, "Probe", "lowercase"),
    ] {
        let mut host = activation_host(&Dirs::none());
        let mut editor_host = CommandStoreHost::default();
        let err = host
            .eval_source(
                &format!(r#"(declare-plugin! "user/tp" {keyword} '({literal}))"#),
                &mut editor_host,
            )
            .expect_err("a malformed command name must be rejected");
        assert!(
            err.contains(rule),
            "{name}: error must name the '{rule}' rule; got: {err}"
        );
        assert!(
            lazy_stub_owner(editor_host.commands(), name).is_none(),
            "{name}: no activation entry may be recorded for a malformed name"
        );
    }
}

// ── Absent-path plugins attribute nothing ──────────────────────────────────

/// A plugin absent on disk claims no lazy stub for a command it declared.
#[test]
fn declare_plugin_absent_on_disk_attributes_nothing() {
    let mut host = activation_host(&Dirs::none());
    let mut editor_host = CommandStoreHost::default();
    // `core:nonexistent-plugin` cannot exist on disk in any test environment.
    let result = host.eval_source(
        r#"(declare-plugin! "core:nonexistent-plugin" #:commands '("my-cmd"))"#,
        &mut editor_host,
    );
    assert!(
        result.is_ok(),
        "absent-path declare-plugin! must not error; got: {result:?}"
    );
    assert!(editor_host.command_holder("my-cmd").is_none());
}

// ── Absent plugin logging ──────────────────────────────────────────────────

/// `declare-plugin! "core:X"` absent on disk → `Error` log (typo / broken
/// HUME_RUNTIME; PLUM never installs core: plugins so it can't catch this).
#[test]
fn declare_plugin_core_absent_logs_error() {
    let mut host = activation_host(&Dirs::none());
    let result = host.eval_source(
        r#"(declare-plugin! "core:nonexistent-plugin" #:commands '("my-cmd"))"#,
        &mut NullHost,
    );
    assert!(
        result.is_ok(),
        "absent core: declare must be non-fatal; got: {result:?}"
    );
    let messages = host.peek_pending_messages();
    assert!(
        messages.iter().any(|(level, msg)| {
            matches!(level, hume_core::Severity::Error)
                && msg.contains("unknown core plugin")
                && msg.contains("core:nonexistent-plugin")
        }),
        "must log Error for absent core: plugin; messages: {messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|(_, msg)| msg.contains("install and reload")),
        "must not suggest install for core: plugin; messages: {messages:?}"
    );
}

/// `declare-plugin! "user/X"` absent on disk → `Info` log (not yet installed;
/// PLUM will surface it on :plum-install-plugins; no change needed in HUME).
#[test]
fn declare_plugin_user_absent_logs_info() {
    let mut host = activation_host(&Dirs::none());
    let result = host.eval_source(
        r#"(declare-plugin! "user/definitely-absent-99" #:commands '("my-cmd-2"))"#,
        &mut NullHost,
    );
    assert!(
        result.is_ok(),
        "absent user/ declare must be non-fatal; got: {result:?}"
    );
    let messages = host.peek_pending_messages();
    assert!(
        messages.iter().any(|(level, msg)| {
            matches!(level, hume_core::Severity::Info) && msg.contains("not found on disk")
        }),
        "must log Info for absent user/ plugin; messages: {messages:?}"
    );
}

/// `load-plugin! "core:X"` absent on disk → `Error` log.
#[test]
fn load_plugin_core_absent_logs_error() {
    let mut host = activation_host(&Dirs::none());
    let result = host.eval_source(r#"(load-plugin! "core:nonexistent-plugin")"#, &mut NullHost);
    assert!(
        result.is_ok(),
        "absent core: load must be non-fatal; got: {result:?}"
    );
    let messages = host.peek_pending_messages();
    assert!(
        messages.iter().any(|(level, msg)| {
            matches!(level, hume_core::Severity::Error)
                && msg.contains("unknown core plugin")
                && msg.contains("core:nonexistent-plugin")
        }),
        "must log Error for absent core: load-plugin!; messages: {messages:?}"
    );
}

// ── Activation command name collision (symmetric checks) ─────────────────

/// `define-command!` rejects a name already claimed as a lazy plugin's `Lazy`
/// stub, even when the eager `define-command!` runs first.
///
/// An eager define that took the name would orphan the stub and leave the
/// plugin stuck `Declared`, never able to load.
#[test]
fn define_command_rejects_name_claimed_by_lazy_plugin() {
    use crate::host::EditorHost;
    use crate::testing::null_host::CommandStoreHost;

    let id = EntryId::main(PluginId::parse("core:my-plugin").unwrap());
    let mut host = activation_host(&Dirs::none());
    // Simulate declare-plugin! having claimed the name as a `Lazy` stub.
    let mut editor_host = CommandStoreHost::default();
    editor_host
        .commands()
        .register_lazy_commands(
            &id,
            &crate::host::DeclaredNames {
                commands: vec!["my-lazy-cmd".into()],
                ..Default::default()
            },
        )
        .expect("stub claim must succeed on a fresh host");

    let result = host.eval_source(
        r#"(define-command! "my-lazy-cmd" "doc" (lambda () 0))"#,
        &mut editor_host,
    );

    assert!(
        result.is_err(),
        "define-command! must reject a name claimed by a lazy plugin; got Ok"
    );
    let err = result.unwrap_err();
    assert!(
        err.contains("is already claimed by lazy plugin 'core:my-plugin'"),
        "error must name the collision; got: {err}"
    );
    // The stub must survive: only unregister_lazy_stubs_of removes it (on load/fail).
    assert_eq!(
        lazy_stub_owner(editor_host.commands(), "my-lazy-cmd"),
        Some(id),
        "Lazy stub must not be removed by the failed define-command!"
    );
}

/// The typed twin of [`define_command_rejects_name_claimed_by_lazy_plugin`].
/// `define-typed-command!` must reject a name already claimed as a lazy
/// plugin's typed `Lazy` stub, even when the eager define runs first.
#[test]
fn define_typed_command_rejects_name_claimed_by_lazy_plugin() {
    use crate::host::EditorHost;
    use crate::testing::null_host::CommandStoreHost;

    let id = EntryId::main(PluginId::parse("core:my-plugin").unwrap());
    let mut host = activation_host(&Dirs::none());
    // Simulate declare-plugin! having claimed the name as a typed `Lazy` stub.
    let mut editor_host = CommandStoreHost::default();
    editor_host
        .commands()
        .register_lazy_commands(
            &id,
            &crate::host::DeclaredNames {
                typed_commands: vec![crate::host::TypedNames {
                    name: "my-lazy-cmd".into(),
                    aliases: Vec::new(),
                }],
                ..Default::default()
            },
        )
        .expect("stub claim must succeed on a fresh host");

    let result = host.eval_source(
        r#"(define-typed-command! "my-lazy-cmd" "doc" (lambda () 0))"#,
        &mut editor_host,
    );

    assert!(
        result.is_err(),
        "define-typed-command! must reject a name claimed by a lazy plugin; got Ok"
    );
    let err = result.unwrap_err();
    assert!(
        err.contains("is already claimed by lazy plugin 'core:my-plugin'"),
        "error must name the collision; got: {err}"
    );
    // The stub must survive: only unregister_lazy_stubs_of removes it (on load/fail).
    assert_eq!(
        lazy_stub_owner(editor_host.commands(), "my-lazy-cmd"),
        Some(id),
        "Lazy stub must not be removed by the failed define-typed-command!"
    );
}

// ── #:config / (plugin-config) ────────────────────────────────────────────

/// `(plugin-config)` outside any plugin's code (top-level init.scm) raises:
/// an empty hashmap would read as "no config passed".
#[test]
fn plugin_config_outside_plugin_code_raises() {
    let mut host = activation_host(&Dirs::none());
    let err = host
        .eval_source("(plugin-config)", &mut NullHost)
        .expect_err("plugin-config outside a plugin's code must raise");
    assert!(err.contains("outside a plugin's code"), "got: {err}");
}

/// `#:config` is a hashmap with symbol keys, checked where the user passes it.
#[test]
fn load_plugin_refuses_a_string_config_key() {
    let mut host = activation_host(&Dirs::none());
    let err = host
        .eval_source(
            r#"(load-plugin! "core:none" #:config (hashmap (make-default-comparator) 'ok #t "signs" #f))"#,
            &mut NullHost,
        )
        .expect_err("a string key must be refused");
    assert!(
        err.starts_with(r#"#:config: hashmap key must be a symbol "signs""#),
        "got: {err}"
    );
}

#[test]
fn load_plugin_refuses_a_config_that_is_not_a_hashmap() {
    let mut host = activation_host(&Dirs::none());
    let err = host
        .eval_source(
            r#"(load-plugin! "core:none" #:config '(signs #t))"#,
            &mut NullHost,
        )
        .expect_err("a list must be refused");
    assert!(
        err.starts_with("#:config: expected a hashmap with symbol keys (signs #t)"),
        "got: {err}"
    );
}

// ── (plugin-dir) ──────────────────────────────────────────────────────────

/// `(plugin-dir)` outside any plugin's code raises, as `(plugin-config)` does.
#[test]
fn plugin_dir_outside_plugin_code_raises() {
    let mut host = activation_host(&Dirs::none());
    let err = host
        .eval_source("(plugin-dir)", &mut NullHost)
        .expect_err("plugin-dir outside a plugin's code must raise");
    assert!(err.contains("outside a plugin's code"), "got: {err}");
}

/// Inside a plugin body `(plugin-dir)` is the directory holding that plugin's
/// own `plugin.scm`.
#[test]
fn plugin_dir_inside_plugin_body_is_the_plugins_own_directory() {
    let dir = tempfile::TempDir::new().unwrap();
    let plugin_dir = dir.path().join("plugins").join("me").join("probe");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let out = plugin_dir.join("seen-dir.txt");
    std::fs::write(
        plugin_dir.join("plugin.scm"),
        format!(
            "(let ((port (open-output-file {out:?})))\n\
             (write-string (plugin-dir) port)\n\
             (close-output-port port))",
            out = out.to_str().unwrap()
        ),
    )
    .unwrap();

    let mut host = activation_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    let mut editor_host = CommandStoreHost::default();
    host.eval_source(r#"(load-plugin! "me/probe")"#, &mut editor_host)
        .expect("the probe plugin must load");

    let seen = std::fs::read_to_string(&out).unwrap();
    assert_eq!(std::path::Path::new(&seen), plugin_dir.as_path());
}

/// `load-plugin!` of a plugin whose directory doesn't exist at all is a soft
/// no-op: Info log, the plugin recorded for PLUM, no entry state.
///
/// Treating "not installed yet" like "installed but empty" would break the
/// load-then-:plum-install-plugins flow for every plugin that isn't installed
/// yet.
#[test]
fn load_plugin_absent_dir_soft_logs_and_records_declared_plugins() {
    use tempfile::TempDir;

    let dir = TempDir::new().unwrap();
    let mut host = activation_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });

    let result = host.eval_source(
        r#"(load-plugin! "user/definitely-absent-mf")"#,
        &mut NullHost,
    );
    assert!(
        result.is_ok(),
        "load-plugin! of an absent directory must not error; got {result:?}"
    );

    let messages = host.peek_pending_messages();
    assert!(
        messages.iter().any(|(level, msg)| {
            matches!(level, hume_core::Severity::Info) && msg.contains("not found on disk")
        }),
        "must log Info for an absent user/ plugin directory; messages: {messages:?}"
    );
    assert!(
        host.declared_plugins()
            .iter()
            .any(|d| d == "user/definitely-absent-mf"),
        "the plugin must be recorded for PLUM even though nothing was declared"
    );
    let id = EntryId::main(PluginId::parse("user/definitely-absent-mf").unwrap());
    assert!(
        !host.registries.lazy_registry.plugins.contains_key(&id),
        "no plugin state should be recorded when the directory is absent"
    );
}

/// `(declared-plugin-ref name)` after evaluating `src`, with an empty data dir.
fn declared_ref_after(src: &str, name: &str) -> ScriptValue {
    let dir = tempfile::TempDir::new().unwrap();
    let mut host = activation_host(&Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    });
    host.eval_source(src, &mut NullHost)
        .unwrap_or_else(|e| panic!("{src} failed: {e}"));
    let value = host
        .eval_source_for_value(&format!("(declared-plugin-ref \"{name}\")"), &mut NullHost)
        .unwrap_or_else(|e| panic!("declared-plugin-ref failed: {e}"));
    host.read_for_test(&value)
}

#[test]
fn declared_plugin_ref_is_the_last_load_plugin_calls_ref() {
    assert_eq!(
        declared_ref_after(r#"(load-plugin! "user/p" #:ref "v1.0")"#, "user/p"),
        ScriptValue::String("v1.0".to_owned())
    );
    assert_eq!(
        declared_ref_after(
            r#"(load-plugin! "user/p" #:ref "v1.0") (load-plugin! "user/p" #:ref "stable")"#,
            "user/p"
        ),
        ScriptValue::String("stable".to_owned())
    );
    assert_eq!(
        declared_ref_after(r#"(load-plugin! "user/p" #:ref "release/1.x")"#, "user/p"),
        ScriptValue::String("release/1.x".to_owned())
    );
    assert_eq!(
        declared_ref_after(
            r#"(load-plugin! "user/p" #:ref "v1.0") (load-plugin! "user/p")"#,
            "user/p"
        ),
        ScriptValue::Bool(false)
    );
    assert_eq!(
        declared_ref_after(r#"(load-plugin! "user/p" #:ref "v1.0")"#, "user/other"),
        ScriptValue::Bool(false)
    );
}

#[test]
fn load_plugin_rejects_a_ref_git_cannot_take_or_a_core_plugin_cannot_use() {
    for src in [
        r#"(load-plugin! "user/p" #:ref 1)"#,
        r#"(load-plugin! "user/p" #:ref "")"#,
        r#"(load-plugin! "user/p" #:ref "-c")"#,
        r#"(load-plugin! "user/p" #:ref "v1 ")"#,
        r#"(load-plugin! "user/p" #:ref "a..b")"#,
        r#"(load-plugin! "user/p" #:ref "x:y")"#,
        r#"(load-plugin! "user/p" #:ref "v1^")"#,
        r#"(load-plugin! "user/p" #:ref "a\\b")"#,
        r#"(load-plugin! "user/p" #:ref "a@{1}")"#,
        r#"(load-plugin! "user/p" #:ref "@")"#,
        r#"(load-plugin! "user/p" #:ref "a.lock")"#,
        r#"(load-plugin! "user/p" #:ref "a/.b")"#,
        r#"(load-plugin! "user/p" #:ref "a//b")"#,
        r#"(load-plugin! "user/p" #:ref "a/")"#,
        r#"(load-plugin! "user/p" #:ref "a.")"#,
        r#"(load-plugin! "core:stdlib" #:ref "v1.0")"#,
    ] {
        let err = eval_err(src);
        assert!(
            err.starts_with("#:ref"),
            "{src} must be rejected for its #:ref; got: {err}"
        );
    }
}
