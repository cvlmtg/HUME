use super::*;

use crate::editor::keymap::Keymap;
use hume_treesitter::textobjects::ObjectKind;

/// `STRUCTURAL_OBJECTS` is the only link between `ObjectKind` and the four
/// commands (plus the `m i`/`m a` key) each kind ships. Nothing in the type
/// system ties the two together: a variant added to `ObjectKind` but not to
/// the table still compiles, still collects spans, and silently ships zero
/// commands and zero keybindings, a quieter failure than the out-of-bounds
/// panic `object_enum!`'s own generated `ALL` exists to prevent.
///
/// A missing row makes this fail with the orphaned kind's name, where
/// `registry_has_expected_count` alone would only report a number.
#[test]
fn structural_objects_cover_every_object_kind() {
    for kind in ObjectKind::ALL {
        let rows = STRUCTURAL_OBJECTS
            .iter()
            .filter(|o| o.kind == *kind)
            .count();
        assert_eq!(
            rows, 1,
            "ObjectKind::{kind:?} must have exactly one STRUCTURAL_OBJECTS row, found {rows}"
        );
    }

    // The `m i`/`m a` third-level keys are bound from this same table, so a
    // duplicate key would silently shadow one kind's text objects.
    let mut keys: Vec<char> = STRUCTURAL_OBJECTS.iter().map(|o| o.key).collect();
    keys.sort_unstable();
    let unique = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), unique, "duplicate `m i`/`m a` key in {keys:?}");
}

#[test]
fn every_default_key_names_a_registered_command() {
    let reg = CommandRegistry::with_defaults();
    let mut keymap = Keymap::default();
    keymap.apply_kitty_defaults();
    let unknown = keymap.unknown_command_names(&reg);
    assert!(
        unknown.is_empty(),
        "default keys bound to unregistered commands: {unknown:?}"
    );
}

#[test]
fn mappable_lookup_by_name_works() {
    let reg = CommandRegistry::with_defaults();

    // Motion
    let cmd = reg
        .get_mappable("move-right")
        .expect("move-right should be registered");
    assert_eq!(cmd.name().as_ref(), "move-right");
    assert!(matches!(
        cmd,
        MappableCommand::Native(NativeCommand::Motion { .. })
    ));

    // Selection
    let cmd = reg
        .get_mappable("collapse-selection")
        .expect("collapse-selection should be registered");
    assert_eq!(cmd.name().as_ref(), "collapse-selection");
    assert!(matches!(
        cmd,
        MappableCommand::Native(NativeCommand::Selection { .. })
    ));

    // Edit
    let cmd = reg
        .get_mappable("delete-char-forward")
        .expect("delete-char-forward should be registered");
    assert_eq!(cmd.name().as_ref(), "delete-char-forward");
    assert!(matches!(
        cmd,
        MappableCommand::Native(NativeCommand::Edit { .. })
    ));

    // EditorCmd
    let cmd = reg.get_mappable("undo").expect("undo should be registered");
    assert_eq!(cmd.name().as_ref(), "undo");
    assert!(matches!(
        cmd,
        MappableCommand::Native(NativeCommand::EditorCmd { .. })
    ));

    let cmd = reg
        .get_mappable("find-forward")
        .expect("find-forward should be registered");
    assert!(matches!(
        cmd,
        MappableCommand::Native(NativeCommand::EditorCmd { .. })
    ));

    let cmd = reg
        .get_mappable("delete")
        .expect("delete should be registered");
    assert!(matches!(
        cmd,
        MappableCommand::Native(NativeCommand::EditorCmd { .. })
    ));
}

#[test]
fn typed_lookup_by_canonical_name() {
    let reg = CommandRegistry::with_defaults();
    let tc = reg
        .get_typed("write")
        .expect("write should be a typed command");
    assert_eq!(tc.name, "write");
    assert!(!tc.doc.is_empty());
}

#[test]
fn typed_lookup_by_alias() {
    let reg = CommandRegistry::with_defaults();
    assert_eq!(reg.get_typed("w").expect("w alias").name, "write");
    assert_eq!(reg.get_typed("q").expect("q alias").name, "quit");
    assert_eq!(reg.get_typed("wq").expect("wq alias").name, "write-quit");
    assert_eq!(
        reg.get_typed("wrap").expect("wrap alias").name,
        "toggle-soft-wrap"
    );
}

#[test]
fn typed_lookup_does_not_return_mappable() {
    let reg = CommandRegistry::with_defaults();
    // Mappable commands are not accessible via get_typed.
    assert!(reg.get_typed("move-right").is_none());
    assert!(reg.get_typed("clear-search").is_none());
    assert!(reg.get_typed("select-all-matches").is_none());
}

#[test]
fn mappable_lookup_does_not_return_typed() {
    let reg = CommandRegistry::with_defaults();
    // Typed commands are not accessible via get_mappable.
    assert!(reg.get_mappable("write").is_none());
    assert!(reg.get_mappable("quit").is_none());
    assert!(reg.get_mappable("write-quit").is_none());
}

#[test]
fn unknown_name_returns_none() {
    let reg = CommandRegistry::with_defaults();
    assert!(reg.get_mappable("does-not-exist").is_none());
    assert!(reg.get_typed("does-not-exist").is_none());
}

#[test]
fn doc_strings_are_stored_and_accessible() {
    let reg = CommandRegistry::with_defaults();
    let cmd = reg.get_mappable("move-right").unwrap();
    assert!(
        !cmd.shown_doc().is_empty(),
        "move-right should have a non-empty doc string"
    );
    let cmd = reg.get_mappable("delete-char-forward").unwrap();
    assert!(
        !cmd.shown_doc().is_empty(),
        "delete-char-forward should have a non-empty doc string"
    );
    let tc = reg.get_typed("write").unwrap();
    assert!(
        !tc.doc.is_empty(),
        "write should have a non-empty doc string"
    );
}

#[test]
fn is_extendable_motion_and_selection_always_true() {
    let reg = CommandRegistry::with_defaults();
    // All Motion commands are extendable.
    for name in [
        "move-right",
        "move-left",
        "move-down",
        "move-up",
        "goto-buffer-start",
        "goto-buffer-end",
        "goto-line-start",
        "goto-line-end",
        "goto-first-nonblank",
        "goto-matching-pair",
        "select-next-word",
        "select-prev-word",
        "goto-next-paragraph",
        "goto-prev-paragraph",
    ] {
        let cmd = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("{name} not found"));
        assert!(cmd.is_extendable(), "Motion '{name}' should be extendable");
    }
    // All Selection commands are extendable.
    for name in [
        "select-line",
        "select-line-backward",
        "collapse-selection",
        "flip-selections",
        "inner-word",
        "around-word",
        "inner-paren",
        "around-paren",
    ] {
        let cmd = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("{name} not found"));
        assert!(
            cmd.is_extendable(),
            "Selection '{name}' should be extendable"
        );
    }
}

#[test]
fn is_extendable_editor_cmd_true_for_extendable() {
    let reg = CommandRegistry::with_defaults();
    // EditorCmds marked extendable: true.
    for name in [
        "find-forward",
        "find-backward",
        "till-forward",
        "till-backward",
        "repeat-find-forward",
        "repeat-find-backward",
        "page-down",
        "page-up",
        "half-page-down",
        "half-page-up",
        "search-next",
        "search-prev",
        "search-forward",
        "search-backward",
        "move-down",
        "move-up",
    ] {
        let cmd = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("{name} not found"));
        assert!(
            cmd.is_extendable(),
            "EditorCmd '{name}' should be extendable"
        );
    }
}

#[test]
fn is_extendable_false_for_edits_and_non_extendable_editor_cmds() {
    let reg = CommandRegistry::with_defaults();
    // Edit commands are never extendable.
    for name in ["delete-char-forward", "delete-char-backward"] {
        let cmd = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("{name} not found"));
        assert!(
            !cmd.is_extendable(),
            "Edit '{name}' should not be extendable"
        );
    }
    // Non-extendable EditorCmds.
    for name in [
        "undo",
        "redo",
        "insert-at-selection-start",
        "insert-at-selection-end",
        "open-line-below",
        "open-line-above",
        "exit-insert",
    ] {
        let cmd = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("{name} not found"));
        assert!(
            !cmd.is_extendable(),
            "EditorCmd '{name}' should not be extendable"
        );
    }
}

#[test]
fn is_extendable_script_backed_always_true() {
    // All script commands participate in Ctrl-key one-shot extend; the
    // body receives `extend` as a lambda arg and decides what to do.
    let cmd = MappableCommand::ScriptBacked(ScriptCommand {
        name: "x".into(),
        doc: "".into(),
        body: hume_scripting::ScriptCmdBody {
            params: hume_scripting::LeadingParams::for_test(0),
            inline_output: false,
            repeatable: false,
            proc: hume_scripting::CallableProc::for_test(),
        },
    });
    assert!(cmd.is_extendable());
}

#[test]
fn is_extendable_lazy_stub_true() {
    use hume_scripting::attribution::PluginId;
    // Lazy stubs resolve to ScriptBacked; the keymap must treat them as
    // extendable on first Ctrl-key press so extend=true is forwarded even
    // before the plugin is activated.
    let cmd = MappableCommand::Lazy {
        name: "lazy-cmd".into(),
        plugin: hume_scripting::attribution::EntryId::main(PluginId::User {
            user: "u".to_string(),
            repo: "r".to_string(),
        }),
    };
    assert!(cmd.is_extendable());
}

#[test]
fn runtime_register_and_lookup() {
    let mut reg = CommandRegistry::with_defaults();
    let before = reg.len();

    fn dummy_fn(
        _state: &mut crate::editor::EditorState,
        _view: &mut hume_engine::pipeline::EngineView,
        _t: crate::editor::commands::CommandPane,
        _count: hume_core::Count,
        _mode: hume_ops::MotionMode,
    ) -> Result<(), crate::editor::error::CommandError> {
        Ok(())
    }
    let cmd = MappableCommand::Native(NativeCommand::EditorCmd {
        name: "script-test-cmd".into(),
        doc: Cow::Borrowed("A dummy script command for testing."),
        fun: crate::editor::commands::NativeBody::new(EditorCmdBody::Pane(dummy_fn)),
        defers_paste_commit: false,
        repeatable: false,
        jump: None,
        visual_move: false,
        extendable: false,
        clears_extend: false,
        selection: None,
        key_only: false,
        insert_only: false,
    });
    reg.register(cmd).expect("a lowercase editor command name");

    assert_eq!(reg.len(), before + 1);
    assert!(reg.get_mappable("script-test-cmd").is_some());
    assert_eq!(
        reg.get_mappable("script-test-cmd").unwrap().name().as_ref(),
        "script-test-cmd"
    );
}

#[test]
fn mappable_commands_not_shadowed_by_typed() {
    // Mappable commands like clear-search and select-all-matches must remain
    // accessible as mappable so keybinds continue to work, and, since `:`
    // resolves only typed commands, neither is reachable from the command
    // line at all (see registry/mod.rs's module doc).
    let reg = CommandRegistry::with_defaults();
    assert!(reg.get_mappable("clear-search").is_some());
    assert!(reg.get_mappable("select-all-matches").is_some());
    assert!(reg.get_typed("clear-search").is_none());
    assert!(reg.get_typed("select-all-matches").is_none());
}

fn dummy_typed(
    _ed: &mut crate::editor::Editor,
    _fp: crate::editor::commands::FocusedPane,
) -> Result<(), crate::editor::error::CommandError> {
    Ok(())
}

fn typed_cmd(name: &str, aliases: &'static [&'static str], body: TypedBody) -> TypedCommand {
    TypedCommand {
        name: Cow::Owned(name.to_string()),
        doc: Cow::Borrowed(""),
        aliases: aliases.iter().copied().map(Cow::Borrowed).collect(),
        body,
    }
}

fn test_plugin() -> hume_scripting::attribution::EntryId {
    hume_scripting::attribution::EntryId::main(
        hume_scripting::attribution::PluginId::parse("core:test").expect("a plugin id"),
    )
}

#[test]
fn runtime_register_typed_and_lookup() {
    let mut reg = CommandRegistry::with_defaults();
    let before = reg.len();

    reg.register_typed(TypedCommand {
        name: Cow::Owned("script-typed-cmd".to_string()),
        doc: Cow::Borrowed("A dummy script typed command for testing."),
        aliases: vec!["stc".into()],
        body: TypedBody::Native {
            native: NativeTyped::Bare(dummy_typed),
            jump: None,
        },
    })
    .expect("a valid typed command name");

    assert_eq!(reg.len(), before + 1);
    // Reachable by canonical name.
    assert_eq!(
        reg.get_typed("script-typed-cmd").unwrap().name,
        "script-typed-cmd"
    );
    // Reachable by alias.
    assert_eq!(reg.get_typed("stc").unwrap().name, "script-typed-cmd");
    // Not reachable as a mappable command.
    assert!(reg.get_mappable("script-typed-cmd").is_none());
}

/// Replacing a command drops the aliases only the old one had, and keeps an
/// alias another command has taken.
#[test]
fn replacing_a_typed_command_frees_its_aliases() {
    let cmd = |name, aliases| typed_cmd(name, aliases, TypedBody::Lazy(test_plugin()));
    let mut reg = CommandRegistry::with_defaults();
    reg.register_typed(cmd("greet", &["g", "gr", "hi"]))
        .expect("valid names");
    reg.register_typed(cmd("other", &["hi"]))
        .expect("valid names");
    reg.register_typed(cmd("greet", &["GR"]))
        .expect("valid names");

    let named = |name| reg.get_typed(name).map(|cmd| cmd.name.as_ref());
    assert_eq!(named("g"), None);
    assert_eq!(named("gr"), Some("greet"));
    assert_eq!(named("hi"), Some("other"));
}

/// Removing a plugin's stubs frees their aliases and no other command's.
#[test]
fn removing_a_typed_stub_frees_its_aliases() {
    let mut reg = CommandRegistry::with_defaults();
    reg.register_typed(typed_cmd("greet", &["g"], TypedBody::Lazy(test_plugin())))
        .expect("valid names");

    reg.unregister_lazy_stubs_of(&test_plugin());

    assert!(!reg.contains("greet"));
    assert!(!reg.contains("g"));
    assert_eq!(
        reg.get_typed("w").map(|cmd| cmd.name.as_ref()),
        Some("write")
    );
}

/// A typed command whose name or alias the `:` line can't read back whole
/// is refused and leaves the registry unchanged.
#[test]
fn register_typed_rejects_a_name_or_alias_the_colon_line_cannot_reach() {
    let cases: [(&str, &'static [&'static str]); 2] = [("b7", &[]), ("unreachable-alias", &["b7"])];
    for (name, aliases) in cases {
        let mut reg = CommandRegistry::with_defaults();
        let before = reg.len();
        let err = reg
            .register_typed(typed_cmd(
                name,
                aliases,
                TypedBody::Native {
                    native: NativeTyped::Bare(dummy_typed),
                    jump: None,
                },
            ))
            .expect_err(name);
        assert!(err.contains("'b7'"), "unexpected message: {err}");
        assert_eq!(reg.len(), before, "{name}: nothing may be registered");
        assert!(
            reg.get_typed("b7").is_none(),
            "{name}: 'b7' must not resolve"
        );
    }
}

/// An editor command's name is lowercase; any other is refused and leaves
/// the registry unchanged.
#[test]
fn register_refuses_an_editor_command_name_that_is_not_lowercase() {
    let mut reg = CommandRegistry::with_defaults();
    let before = reg.len();
    let err = reg
        .register(MappableCommand::Lazy {
            name: "Probe".into(),
            plugin: test_plugin(),
        })
        .expect_err("an uppercase editor command name must be refused");
    assert!(
        err.contains("'Probe'") && err.contains("lowercase"),
        "unexpected message: {err}"
    );
    assert_eq!(reg.len(), before);
}

/// Every lookup ignores case, and a typed command keeps the spelling it was
/// registered with.
#[test]
fn lookups_ignore_case() {
    let plugin = test_plugin();
    let mut reg = CommandRegistry::with_defaults();
    reg.register_typed(typed_cmd("probe", &[], TypedBody::Lazy(plugin.clone())))
        .expect("a valid typed command name");

    assert_eq!(
        reg.get_typed("WRITE").map(|tc| tc.name.as_ref()),
        Some("write")
    );
    assert_eq!(reg.get_typed("W").map(|tc| tc.name.as_ref()), Some("write"));
    assert!(reg.get_mappable("MOVE-RIGHT").is_some());
    assert!(reg.contains("MOVE-RIGHT"));
    assert!(reg.other_kind_hint("MOVE-RIGHT").is_some());
    assert!(matches!(
        reg.holder("PROBE"),
        Some(hume_scripting::host::CommandHolder::Lazy { entry, .. }) if entry == plugin
    ));

    let before = reg.len();
    reg.register_typed(typed_cmd(
        "Probe",
        &[],
        TypedBody::Native {
            native: NativeTyped::Bare(dummy_typed),
            jump: None,
        },
    ))
    .expect("a valid typed command name");

    assert_eq!(reg.len(), before, "`Probe` replaces the `probe` stub");
    assert_eq!(
        reg.get_typed("probe").map(|tc| tc.name.as_ref()),
        Some("Probe")
    );
    assert!(matches!(
        reg.holder("probe"),
        Some(hume_scripting::host::CommandHolder::Native)
    ));
}

#[test]
fn script_backed_names_filters_by_variant() {
    let mut reg = CommandRegistry::with_defaults();
    // Defaults contain no ScriptBacked commands: every built-in is
    // Motion / Selection / Edit / EditorCmd / Typed.
    assert!(reg.script_backed_names().is_empty());

    // Register two ScriptBacked commands alongside a non-ScriptBacked one.
    reg.register(MappableCommand::ScriptBacked(ScriptCommand {
        name: "my-script-cmd".into(),
        doc: "doc".into(),
        body: hume_scripting::ScriptCmdBody {
            params: hume_scripting::LeadingParams::for_test(0),
            inline_output: false,
            repeatable: false,
            proc: hume_scripting::CallableProc::for_test(),
        },
    }))
    .expect("a lowercase editor command name");
    reg.register(MappableCommand::ScriptBacked(ScriptCommand {
        name: "another-script-cmd".into(),
        doc: "doc".into(),
        body: hume_scripting::ScriptCmdBody {
            params: hume_scripting::LeadingParams::for_test(0),
            inline_output: false,
            repeatable: false,
            proc: hume_scripting::CallableProc::for_test(),
        },
    }))
    .expect("a lowercase editor command name");
    // An EditorCmd with a name that could be mistaken for a Scheme proc:
    // the helper must still filter it out by variant, not by name shape.
    fn noop(
        _state: &mut crate::editor::EditorState,
        _view: &mut hume_engine::pipeline::EngineView,
        _t: crate::editor::commands::CommandPane,
        _count: hume_core::Count,
        _mode: hume_ops::MotionMode,
    ) -> Result<(), crate::editor::error::CommandError> {
        Ok(())
    }
    reg.register(MappableCommand::Native(NativeCommand::EditorCmd {
        name: "%hume-cmd-decoy".into(),
        doc: Cow::Borrowed("doc"),
        fun: crate::editor::commands::NativeBody::new(EditorCmdBody::Pane(noop)),
        defers_paste_commit: false,
        repeatable: false,
        jump: None,
        visual_move: false,
        extendable: false,
        clears_extend: false,
        selection: None,
        key_only: false,
        insert_only: false,
    }))
    .expect("a lowercase editor command name");

    let mut names = reg.script_backed_names();
    names.sort();
    assert_eq!(
        names,
        vec![
            "another-script-cmd".to_string(),
            "my-script-cmd".to_string()
        ]
    );
}

/// A failed entry's rollback removes the script commands, mappable and typed,
/// defined while this entry's body ran. It leaves alone the commands of another entry of
/// the same plugin, of another plugin and of the user, and also the entry's
/// own `Lazy` stub and native commands.
#[test]
fn unregister_registered_in_removes_only_the_entrys_script_commands() {
    use hume_scripting::attribution::{EntryFile, EntryId, PluginId};
    use hume_scripting::{CallableProc, ScriptCmdBody, ScriptTypedCmdBody, TypedProc};

    fn mappable(name: &str, proc: CallableProc) -> MappableCommand {
        MappableCommand::ScriptBacked(ScriptCommand {
            name: name.into(),
            doc: "".into(),
            body: ScriptCmdBody {
                params: hume_scripting::LeadingParams::for_test(0),
                inline_output: false,
                repeatable: false,
                proc,
            },
        })
    }
    fn typed(name: &str, proc: TypedProc) -> TypedCommand {
        typed_cmd(
            name,
            &[],
            TypedBody::Script(ScriptTypedCmdBody {
                params: hume_scripting::LeadingParams::for_test(0),
                inline_output: false,
                usage: None,
                completer: None,
                proc,
            }),
        )
    }
    let plugin = |repo: &str| PluginId::User {
        user: "u".to_string(),
        repo: repo.to_string(),
    };
    let failed = EntryId::main(plugin("tp"));
    let sibling = EntryId::new(
        plugin("tp"),
        EntryFile::parse("extra.scm").expect("a valid entry file"),
    );
    let other = EntryId::main(plugin("other"));

    let mut reg = CommandRegistry::with_defaults();
    reg.register(mappable(
        "failed-map",
        CallableProc::for_test_registered_in(failed.clone()),
    ))
    .expect("a lowercase editor command name");
    reg.register_typed(typed(
        "failed-typed",
        TypedProc::for_test_registered_in(failed.clone()),
    ))
    .expect("a valid typed command name");
    reg.register(MappableCommand::Lazy {
        name: "failed-stub".into(),
        plugin: failed.clone(),
    })
    .expect("a lowercase editor command name");
    reg.register(mappable(
        "sibling-map",
        CallableProc::for_test_registered_in(sibling),
    ))
    .expect("a lowercase editor command name");
    reg.register_typed(typed(
        "other-typed",
        TypedProc::for_test_registered_in(other),
    ))
    .expect("a valid typed command name");
    reg.register(mappable("user-map", CallableProc::for_test()))
        .expect("a lowercase editor command name");
    let before = reg.len();

    reg.unregister_registered_in(&failed);

    assert!(!reg.contains("failed-map"));
    assert!(!reg.contains("failed-typed"));
    assert_eq!(
        reg.len(),
        before - 2,
        "only the two commands `failed` defined go"
    );
    for kept in ["failed-stub", "sibling-map", "other-typed", "user-map"] {
        assert!(reg.contains(kept), "'{kept}' must survive the rollback");
    }
    assert!(
        reg.get_mappable("move-left")
            .is_some_and(|cmd| matches!(cmd, MappableCommand::Native(_)))
    );
}

#[test]
fn clears_extend_flag_matches_expected_commands() {
    let reg = CommandRegistry::with_defaults();

    // Selection-consuming edits: must be true.
    for name in &[
        "delete",
        "paste-after",
        "paste-before",
        "smart-paste-after",
        "smart-paste-before",
        "paste-ring-older",
        "paste-ring-newer",
        "replace",
        "surround-add",
    ] {
        let meta = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("command '{name}' not found"))
            .meta();
        assert!(
            meta.clears_extend,
            "'{name}' should have clears_extend = true"
        );
    }

    // Intentionally excluded: yank (non-destructive), change (enters Insert),
    // undo/redo (history navigation), flip-selections (selection builder).
    for name in &["yank", "change", "undo", "redo", "flip-selections"] {
        let meta = reg
            .get_mappable(name)
            .unwrap_or_else(|| panic!("command '{name}' not found"))
            .meta();
        assert!(
            !meta.clears_extend,
            "'{name}' should have clears_extend = false"
        );
    }
}

#[test]
fn selection_effect_and_recipe_step_match_expected_commands() {
    use SelectionEffect::{Composes, Establishes, Extends};
    let reg = CommandRegistry::with_defaults();
    let meta = |name: &str| {
        reg.get_mappable(name)
            .unwrap_or_else(|| panic!("command '{name}' not found"))
            .meta()
    };

    let cases: &[(&str, SelectionEffect, bool)] = &[
        // `Composes`: transforms or reduces whatever extent is already
        // staged rather than establishing one of its own.
        ("collapse-selection", Composes, true),
        ("flip-selections", Composes, true),
        ("keep-primary-selection", Composes, true),
        ("remove-primary-selection", Composes, true),
        ("cycle-primary-forward", Composes, true),
        ("cycle-primary-backward", Composes, true),
        ("split-selection-on-newlines", Composes, true),
        ("trim-selection-whitespace", Composes, true),
        ("copy-selection-on-next-line", Composes, true),
        ("copy-selection-on-prev-line", Composes, true),
        ("sift-within", Composes, true),
        // `Establishes`, replayable on its own from a fresh cursor.
        // `select-all` is whole-buffer and position-independent, unlike its
        // `Composes` siblings despite sharing their `Selection` variant.
        // `select-word-nearest-on-line` and `select-all-matches` are
        // `EditorCmd`s that opt in via `.selection_step`.
        ("select-line", Establishes, true),
        ("select-all", Establishes, true),
        ("select-all-matches", Establishes, true),
        ("surround-select", Establishes, true),
        ("select-word-nearest-on-line", Establishes, true),
        ("inner-function", Establishes, true),
        // `Establishes`, but reading editor state a replay from a fresh
        // cursor would not reproduce.
        ("select-last-insertion", Establishes, false),
        ("search-word-under-cursor", Establishes, false),
        // `Extends`: every `Motion`.
        ("move-left", Extends, true),
        ("select-next-word", Extends, true),
        ("goto-next-function", Extends, true),
        // `Extends`, replayed with the character it first ran with.
        ("find-forward", Extends, true),
        ("find-backward", Extends, true),
        ("till-forward", Extends, true),
        ("till-backward", Extends, true),
        // `Extends`, replayed with the find it first repeated.
        ("repeat-find-forward", Extends, true),
        ("repeat-find-backward", Extends, true),
        // `Extends`, replayed with the search pattern current at `.`.
        ("search-next", Extends, true),
        ("search-prev", Extends, true),
        // `Extends`, but a replay would not rebuild the same extent.
        ("page-down", Extends, false),
        ("half-page-up", Extends, false),
        ("move-down", Extends, false),
        // `Extends`, but writing the search pattern, which replay does not
        // put back.
        ("search-forward", Extends, false),
    ];
    for &(name, effect, recipe_step) in cases {
        assert_eq!(
            meta(name).selection,
            Some(SelectionRole {
                effect,
                recipe_step
            }),
            "'{name}'"
        );
    }
    for name in ["delete", "undo", "jump-backward"] {
        assert_eq!(meta(name).selection, None, "'{name}' builds no selections");
    }
}

/// A command cannot be both repeatable (an edit that modifies the buffer)
/// and a selection-builder (a pure cursor movement): the fresh-recording begin
/// and `update_recipe` (`replay/recipe.rs`) both fire on the same
/// dispatch and would conflict. This property is fixed at registration
/// time, so it is checked once here for every registered command rather than
/// re-probed on every dispatch.
#[test]
fn no_command_is_both_repeatable_and_a_selection_builder() {
    let reg = CommandRegistry::with_defaults();

    for name in reg.names() {
        let Some(cmd) = reg.get_mappable(name) else {
            continue; // typed (`:`) commands carry no CmdMeta
        };
        let meta = cmd.meta();
        assert!(
            !(meta.repeatable && meta.selection.is_some()),
            "command '{name}' is both repeatable and a selection builder"
        );
    }
}

/// Guard: every jump command declares its rule in the registry, and every
/// goto and buffer switch restores the whole selection set.
///
/// The registry is the single source of truth: there is no separate
/// `JUMP_COMMANDS` list to keep in sync.
#[test]
fn jump_and_visual_move_flags_are_correct() {
    use crate::editor::jump_list::JumpRule;

    let reg = CommandRegistry::with_defaults();

    let primary = ["search-next", "search-prev", "select-all"];
    for name in primary {
        assert_eq!(
            reg.get_mappable(name).expect(name).meta().jump,
            Some(JumpRule::Primary),
            "'{name}'"
        );
    }

    let gotos_and_buffer_switches = [
        "goto-buffer-start",
        "goto-buffer-end",
        "goto-matching-pair",
        "goto-next-paragraph",
        "goto-prev-paragraph",
        "buffer-goto-alternate",
        "buffer-goto-next",
        "buffer-goto-prev",
        "buffer-new",
    ]
    .into_iter()
    .chain(STRUCTURAL_OBJECTS.iter().flat_map(|o| [o.next, o.prev]));
    for name in gotos_and_buffer_switches {
        assert_eq!(
            reg.get_mappable(name).expect(name).meta().jump,
            Some(JumpRule::Selections),
            "'{name}'"
        );
    }

    let typed_gotos_and_buffer_switches = [
        "buffer", "bnext", "bprev", "new", "edit", "tutor", "quit-all", "goto",
    ];
    for name in typed_gotos_and_buffer_switches {
        let jump = match reg.get_typed(name).expect(name).body {
            TypedBody::Native { jump, .. } => jump,
            _ => panic!("'{name}' is a native typed command"),
        };
        assert_eq!(jump, Some(JumpRule::Selections), "':{name}'");
    }

    let must_be_visual_move = ["move-down", "move-up"];
    for name in must_be_visual_move {
        assert!(
            reg.get_mappable(name).expect(name).meta().is_visual_move,
            "'{name}' should have visual_move: true"
        );
    }

    // Spot-check non-jump commands, the scroll commands among them.
    for name in [
        "move-left",
        "move-right",
        "delete",
        "undo",
        "insert-at-selection-start",
        "page-down",
        "page-up",
        "half-page-down",
        "half-page-up",
    ] {
        assert_eq!(
            reg.get_mappable(name).expect(name).meta().jump,
            None,
            "'{name}'"
        );
        assert!(
            !reg.get_mappable(name).expect(name).meta().is_visual_move,
            "'{name}' should have visual_move: false"
        );
    }
}
