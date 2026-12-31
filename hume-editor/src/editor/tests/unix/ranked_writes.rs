//! Every store that ranks a write, driven through the editor's own apply
//! paths: by its `ConfigOrigin`, or by its `Behalf` for a buffer's own
//! options. The expected winner comes from the rule alone: the higher rank
//! is in force whichever write came first, and a tie goes to the later
//! write.

use super::*;

use super::language_config::boot;
use hume_core::{
    Behalf, BindMode, ConfigOrigin, FeatureFilter, LanguageFields, ListEntry, ListTier,
    LspServerConfig, OptionInput, OptionValue, ScopeStyleInput, ServerName,
};
use hume_editing::text::LineEnding;
use hume_scripting::host::KeymapTarget;
use hume_scripting::{Effect, PendingLanguageReg, PendingLspServerOp, PendingLspServerReg};
use test_fixtures::require_grammars;

use crate::editor::settings::{self, BufferKey, BufferTarget, TableKey, ops};

const ORIGINS: [ConfigOrigin; 3] = [
    ConfigOrigin::Bundled,
    ConfigOrigin::Plugin,
    ConfigOrigin::User,
];

fn level(origin: ConfigOrigin) -> u8 {
    match origin {
        ConfigOrigin::Bundled => 0,
        ConfigOrigin::Plugin => 1,
        ConfigOrigin::User => 2,
    }
}

/// Which of two writes, in arrival order, is in force: `1` or `2`.
fn winner(first: ConfigOrigin, second: ConfigOrigin) -> u8 {
    if level(first) > level(second) { 1 } else { 2 }
}

const BEHALVES: [Behalf; 4] = [
    Behalf::Own(ConfigOrigin::Bundled),
    Behalf::Own(ConfigOrigin::Plugin),
    Behalf::Own(ConfigOrigin::User),
    Behalf::Hand,
];

fn behalf_level(behalf: Behalf) -> u8 {
    match behalf {
        Behalf::Own(origin) => level(origin),
        Behalf::Hand => 3,
    }
}

/// One ranked store: a write of label `1` or `2` ranked as an `R`, and a
/// read of the label in force.
struct Store<R> {
    name: &'static str,
    prepare: fn(&mut Editor),
    write: fn(&mut Editor, R, u8),
    read: fn(&Editor) -> Option<u8>,
}

fn nothing(_: &mut Editor) {}

/// A fresh editor with a scripting host attached.
fn with_host(ed: &mut Editor) {
    let tmp = tempfile::tempdir().unwrap();
    run(ed, tmp.path(), "");
}

fn label_of(texts: [&str; 2], now: &str) -> Option<u8> {
    texts
        .iter()
        .position(|text| *text == now)
        .map(|index| index as u8 + 1)
}

// ── Option writes ────────────────────────────────────────────────────────

const INDENT_WIDTHS: [&str; 2] = ["2", "3"];

fn indent_width_label(value: OptionValue) -> Option<u8> {
    match value {
        OptionValue::Int(width) => label_of(INDENT_WIDTHS, &width.to_string()),
        _ => None,
    }
}

fn write_global_option(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    let value = OptionInput::Text(INDENT_WIDTHS[label as usize - 1].to_string());
    let key = TableKey::Buffer(BufferKey::indent_width);
    ops::apply_global(&mut ed.state, &mut ed.view, key, &value, by).unwrap();
}

fn read_global_option(ed: &Editor) -> Option<u8> {
    let key = TableKey::Buffer(BufferKey::indent_width);
    indent_width_label(settings::read_global(key, &ed.state.settings).value())
}

fn write_buffer_option(ed: &mut Editor, by: Behalf, label: u8) {
    let value = OptionInput::Text(INDENT_WIDTHS[label as usize - 1].to_string());
    let bid = ed.focused_buffer_id();
    let target = BufferTarget::Override(BufferKey::indent_width);
    ops::apply_buffer_target(&mut ed.state, bid, target, &value, by).unwrap();
}

fn read_buffer_option(ed: &Editor) -> Option<u8> {
    let overrides = &ed.state.buffers.get(ed.focused_buffer_id()).overrides;
    indent_width_label(
        settings::read_buffer(BufferKey::indent_width, &ed.state.settings, overrides).value(),
    )
}

// ── Buffer line ending and language ──────────────────────────────────────

const LINE_ENDINGS: [&str; 2] = ["crlf", "lf"];

fn write_line_ending(ed: &mut Editor, by: Behalf, label: u8) {
    let bid = ed.focused_buffer_id();
    let value = OptionInput::Text(LINE_ENDINGS[label as usize - 1].to_string());
    let target = BufferTarget::Intrinsic(hume_core::BufferIntrinsicOption::LineEnding);
    ops::apply_buffer_target(&mut ed.state, bid, target, &value, by).unwrap();
}

fn read_line_ending(ed: &Editor) -> Option<u8> {
    match ed.doc().text().line_ending() {
        LineEnding::CrLf => Some(1),
        LineEnding::Lf => Some(2),
    }
}

const READ_ONLY: [&str; 2] = ["true", "false"];

fn write_read_only(ed: &mut Editor, by: Behalf, label: u8) {
    let bid = ed.focused_buffer_id();
    let value = OptionInput::Text(READ_ONLY[label as usize - 1].to_string());
    let target = BufferTarget::Intrinsic(hume_core::BufferIntrinsicOption::ReadOnly);
    ops::apply_buffer_target(&mut ed.state, bid, target, &value, by).unwrap();
}

fn read_read_only(ed: &Editor) -> Option<u8> {
    label_of(READ_ONLY, &ed.doc().is_read_only().to_string())
}

const LANGUAGES: [&str; 2] = ["la", "lb"];

fn write_buffer_language(ed: &mut Editor, by: Behalf, label: u8) {
    let bid = ed.focused_buffer_id();
    ed.set_buffer_language_by_name(bid, Some(LANGUAGES[label as usize - 1]), by)
        .expect_open();
}

fn read_buffer_language(ed: &Editor) -> Option<u8> {
    let id = ed.doc().language?;
    label_of(LANGUAGES, ed.state.config.languages.name_of(id))
}

// ── Key bindings ─────────────────────────────────────────────────────────

fn bound_key() -> CanonicalKey {
    key('ø')
}

fn bind_effect(by: ConfigOrigin, command: &str) -> Effect {
    Effect::BindKey {
        mode: BindMode::Normal,
        keys: vec![bound_key()],
        cmd: command.to_string(),
        keymap: KeymapTarget::Global,
        origin: by,
    }
}

fn write_binding(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    ed.apply_script_effects(vec![bind_effect(by, &format!("cmd-{label}"))]);
}

/// Label `2` unbinds the key.
fn write_binding_or_unbinding(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    let effect = if label == 1 {
        bind_effect(by, "cmd-1")
    } else {
        Effect::UnbindKey {
            mode: BindMode::Normal,
            keys: vec![bound_key()],
            keymap: KeymapTarget::Global,
            origin: by,
        }
    };
    ed.apply_script_effects(vec![effect]);
}

fn read_binding(ed: &Editor) -> Option<u8> {
    let command = ed
        .state
        .config
        .keymap
        .lookup_command(BindMode::Normal, &[bound_key()])?;
    label_of(["cmd-1", "cmd-2"], &command)
}

fn read_binding_or_unbinding(ed: &Editor) -> Option<u8> {
    Some(read_binding(ed).unwrap_or(2))
}

// ── Language server registrations and lists ──────────────────────────────

fn server(name: &str) -> ServerName {
    ServerName::parse(name).unwrap()
}

fn registration(by: ConfigOrigin, name: &str, command: String) -> PendingLspServerReg {
    PendingLspServerReg {
        name: server(name),
        config: LspServerConfig {
            command,
            args: Vec::new(),
            init_options: None,
            settings: None,
            env: Vec::new(),
        },
        origin: by,
        permit: hume_scripting::OutsidePermit::for_test(),
    }
}

fn write_registration(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    let reg = registration(by, "srv", format!("cmd-{label}"));
    ed.apply_script_effects(vec![Effect::LspServerOp(PendingLspServerOp::Register(reg))]);
}

/// Label `2` unregisters the server.
fn write_registration_or_unregistration(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    let op = if label == 1 {
        PendingLspServerOp::Register(registration(by, "srv", "cmd-1".to_string()))
    } else {
        PendingLspServerOp::Unregister {
            name: server("srv"),
            origin: by,
        }
    };
    ed.apply_script_effects(vec![Effect::LspServerOp(op)]);
}

fn read_registration(ed: &Editor) -> Option<u8> {
    let command = ed.state.lsp.registered_command_for_test("srv")?;
    label_of(["cmd-1", "cmd-2"], &command)
}

fn read_registration_or_unregistration(ed: &Editor) -> Option<u8> {
    Some(read_registration(ed).unwrap_or(2))
}

fn register_list_servers(ed: &mut Editor) {
    let regs = ["s1", "s2"].map(|name| {
        Effect::LspServerOp(PendingLspServerOp::Register(registration(
            ConfigOrigin::User,
            name,
            name.to_string(),
        )))
    });
    ed.apply_script_effects(regs.into());
}

fn write_server_list(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    let entry = ListEntry {
        name: server(&format!("s{label}")),
        filter: FeatureFilter::All,
    };
    ed.apply_script_effects(vec![Effect::LspServerOp(
        PendingLspServerOp::SetLanguageServers {
            language: "mx".to_string(),
            tier: ListTier::Explicit,
            origin: by,
            entries: Some(vec![entry]),
            permit: hume_scripting::OutsidePermit::for_test(),
        },
    )]);
}

fn read_server_list(ed: &Editor) -> Option<u8> {
    let first = crate::editor::lsp::introspect::language_servers(&ed.state.lsp, "mx")
        .into_iter()
        .next()?;
    label_of(["s1", "s2"], &first.name.to_string())
}

// ── Per-language configuration ───────────────────────────────────────────

const LANGUAGE_IDS: [&str; 2] = ["id-1", "id-2"];

fn define_matrix_language(ed: &mut Editor) {
    ed.apply_script_effects(vec![Effect::LanguageReg(PendingLanguageReg::Identity {
        name: "mx".to_string(),
        identity: hume_core::LanguageIdentity::default(),
        origin: ConfigOrigin::Bundled,
    })]);
}

fn write_language_field(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    ed.apply_script_effects(vec![Effect::LanguageReg(PendingLanguageReg::Configure {
        name: "mx".to_string(),
        fields: LanguageFields {
            lsp_language_id: Some(LANGUAGE_IDS[label as usize - 1].to_string()),
            ..Default::default()
        },
        origin: by,
    })]);
}

fn read_language_field(ed: &Editor) -> Option<u8> {
    let languages = &ed.state.config.languages;
    let id = languages.defined_id("mx")?;
    label_of(LANGUAGE_IDS, languages.lsp_language_id_of(id))
}

const SCOPE_STYLE_FGS: [&str; 2] = ["#000001", "#000002"];

/// The theme the session starts on once `init.scm` would have run, so a
/// script style applies to it at once.
fn settle_theme(ed: &mut Editor) {
    ops::apply_pending_theme(&mut ed.state, &mut ed.view);
}

fn write_scope_style(ed: &mut Editor, by: ConfigOrigin, label: u8) {
    let style = ScopeStyleInput {
        scope: "matrix.scope".to_string(),
        fg: Some(SCOPE_STYLE_FGS[label as usize - 1].to_string()),
        ..Default::default()
    };
    crate::editor::theme::set_scope_styles(&mut ed.state, &mut ed.view, &[style], by)
        .expect("a well-formed style");
}

fn read_scope_style(ed: &Editor) -> Option<u8> {
    let fg = ed
        .view
        .theme
        .resolve_by_name(hume_engine::types::Scope("matrix.scope"))
        .fg?;
    label_of(
        SCOPE_STYLE_FGS,
        &format!("#{:02x}{:02x}{:02x}", fg.0, fg.1, fg.2),
    )
}

const STORES: &[Store<ConfigOrigin>] = &[
    Store {
        name: "global option",
        prepare: nothing,
        write: write_global_option,
        read: read_global_option,
    },
    Store {
        name: "key binding",
        prepare: nothing,
        write: write_binding,
        read: read_binding,
    },
    Store {
        name: "key binding against unbinding",
        prepare: nothing,
        write: write_binding_or_unbinding,
        read: read_binding_or_unbinding,
    },
    Store {
        name: "server registration",
        prepare: nothing,
        write: write_registration,
        read: read_registration,
    },
    Store {
        name: "server registration against unregistration",
        prepare: nothing,
        write: write_registration_or_unregistration,
        read: read_registration_or_unregistration,
    },
    Store {
        name: "language server list",
        prepare: register_list_servers,
        write: write_server_list,
        read: read_server_list,
    },
    Store {
        name: "language field",
        prepare: define_matrix_language,
        write: write_language_field,
        read: read_language_field,
    },
    Store {
        name: "scope style",
        prepare: settle_theme,
        write: write_scope_style,
        read: read_scope_style,
    },
];

/// The stores of a buffer's own options, which rank by `Behalf`.
const BUFFER_STORES: &[Store<Behalf>] = &[
    Store {
        name: "buffer option",
        prepare: nothing,
        write: write_buffer_option,
        read: read_buffer_option,
    },
    Store {
        name: "line ending",
        prepare: nothing,
        write: write_line_ending,
        read: read_line_ending,
    },
    Store {
        name: "read-only lock",
        prepare: nothing,
        write: write_read_only,
        read: read_read_only,
    },
    Store {
        name: "buffer language",
        prepare: with_host,
        write: write_buffer_language,
        read: read_buffer_language,
    },
];

fn traced_as_shadowed(ed: &Editor) -> bool {
    ed.state
        .message_log
        .entries()
        .any(|e| e.severity == Severity::Trace && e.text.contains("a higher-ranked"))
}

/// Runs `check` on every store of `stores` after a write of label 1 ranked
/// `first` and one of label 2 ranked `second`, for every pair of `ranks`.
/// `check` gets the store, the editor, whether the second write ranks below
/// the first, and the name of the case.
fn for_every_pair_of_writes<R: Copy + std::fmt::Debug>(
    stores: &[Store<R>],
    ranks: &[R],
    level: fn(R) -> u8,
    check: impl Fn(&Store<R>, &Editor, bool, &str),
) {
    for store in stores {
        for &first in ranks {
            for &second in ranks {
                let mut ed = editor_from("-[a]>b\n");
                (store.prepare)(&mut ed);

                (store.write)(&mut ed, first, 1);
                (store.write)(&mut ed, second, 2);

                let case = format!("{}: {first:?} then {second:?}", store.name);
                check(store, &ed, level(second) < level(first), &case);
            }
        }
    }
}

/// The first write stays in force only when the second ranks below it.
fn assert_the_higher_rank_wins<R: Copy + std::fmt::Debug>(
    stores: &[Store<R>],
    ranks: &[R],
    level: fn(R) -> u8,
) {
    for_every_pair_of_writes(stores, ranks, level, |store, ed, second_is_lower, case| {
        let expected = if second_is_lower { 1 } else { 2 };
        assert_eq!((store.read)(ed), Some(expected), "{case}");
    });
}

fn assert_a_shadowed_write_is_traced<R: Copy + std::fmt::Debug>(
    stores: &[Store<R>],
    ranks: &[R],
    level: fn(R) -> u8,
) {
    for_every_pair_of_writes(stores, ranks, level, |_, ed, second_is_lower, case| {
        if second_is_lower {
            assert!(traced_as_shadowed(ed), "{case} left no trace");
        }
    });
}

#[test]
fn every_ranked_store_keeps_the_higher_origin_whichever_write_came_first() {
    assert_the_higher_rank_wins(STORES, &ORIGINS, level);
}

#[test]
fn a_buffers_own_options_keep_the_higher_behalf_whichever_write_came_first() {
    assert_the_higher_rank_wins(BUFFER_STORES, &BEHALVES, behalf_level);
}

#[test]
fn a_write_a_higher_origin_shadows_is_traced() {
    assert_a_shadowed_write_is_traced(STORES, &ORIGINS, level);
}

#[test]
fn a_buffer_write_a_higher_behalf_shadows_is_traced() {
    assert_a_shadowed_write_is_traced(BUFFER_STORES, &BEHALVES, behalf_level);
}

// ── Reads a script makes before its own writes apply ─────────────────────

fn language_name(ed: &Editor) -> Option<String> {
    let id = ed.doc().language?;
    Some(ed.state.config.languages.name_of(id).to_owned())
}

/// The user asserts the language a plugin already asserted: the assertion
/// still records the user's origin, so a later plugin write does not apply.
#[test]
fn a_users_equal_language_write_records_its_origin() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = editor_from("-[a]>b\n");
    run(
        &mut ed,
        tmp.path(),
        r#"(define-command! "assert-la" ""
             (lambda (pane) (set-buffer-option! pane "language" "la")))"#,
    );
    let bid = ed.focused_buffer_id();
    ed.set_buffer_language_by_name(bid, Some("la"), Behalf::Own(ConfigOrigin::Plugin))
        .expect_open();

    call(&mut ed, "assert-la");
    ed.set_buffer_language_by_name(bid, Some("lb"), Behalf::Own(ConfigOrigin::Plugin))
        .expect_open();

    assert_eq!(language_name(&ed).as_deref(), Some("la"));
}

const PROBING_HOOK: &str = r#"(register-hook! 'on-language-set
  (lambda (pane lang)
    (when (equal? lang "la")
      (set-buffer-option! pane "language" "lb")
      (log! 'warning (string-append "probe:" (get-buffer-option pane "language"))))))"#;

/// A plugin hook writes a language the user's assertion shadows, then reads
/// the buffer's language back: the read agrees with what the editor applies.
#[test]
fn a_hooks_language_read_back_ignores_a_write_the_editor_will_shadow() {
    let (mut ed, _fixture) = boot("", &[], r#"(load-plugin! "user/tp")"#, PROBING_HOOK);
    let bid = ed.focused_buffer_id();

    ed.set_buffer_language_by_name(bid, Some("la"), Behalf::Own(ConfigOrigin::User))
        .expect_open();
    ed.settle();

    assert_eq!(language_name(&ed).as_deref(), Some("la"));
    let warnings: Vec<&str> = ed
        .state
        .message_log
        .entries()
        .filter(|e| e.severity == Severity::Warning)
        .map(|e| e.text.as_str())
        .collect();
    assert_eq!(warnings, ["probe:la"]);
}

const PROBING_UNREGISTER: &str = r#"(register-hook! 'on-language-set
  (lambda (pane lang)
    (unregister-lsp-server! "srv")
    (log! 'warning (if (lsp-server-registered? "srv") "probe:registered" "probe:gone"))))"#;

/// A registration from one origin, then a hook from another unregisters it
/// and asks whether it is registered in the same eval: the answer agrees
/// with the rule and with what the registry holds once the eval applies.
#[test]
fn a_registration_read_back_agrees_with_the_registry_for_every_origin_pair() {
    for held_by in ORIGINS {
        for hook_by in [ConfigOrigin::Plugin, ConfigOrigin::User] {
            let (init, plugin) = match hook_by {
                ConfigOrigin::User => (PROBING_UNREGISTER, ""),
                _ => (r#"(load-plugin! "user/tp")"#, PROBING_UNREGISTER),
            };
            let (mut ed, _fixture) = boot("", &[], init, plugin);
            write_registration(&mut ed, held_by, 1);
            let bid = ed.focused_buffer_id();

            ed.set_buffer_language_by_name(bid, Some("la"), Behalf::Own(ConfigOrigin::User))
                .expect_open();
            ed.settle();

            let stays = winner(held_by, hook_by) == 1;
            let case = format!("held by {held_by:?}, unregistered by {hook_by:?}");
            let warnings: Vec<&str> = ed
                .state
                .message_log
                .entries()
                .filter(|e| e.severity == Severity::Warning)
                .map(|e| e.text.as_str())
                .collect();
            let probe = if stays {
                "probe:registered"
            } else {
                "probe:gone"
            };
            assert_eq!(warnings, [probe], "{case}");
            assert_eq!(read_registration(&ed).is_some(), stays, "{case}");
        }
    }
}

const PROBING_LIST: &str = r#"(register-hook! 'on-language-set
  (lambda (pane lang)
    (set-language-servers! "mx" '("s2"))
    (log! 'warning (string-append "probe:"
      (string-join (map (lambda (e) (hashmap-ref e 'name)) (lsp-language-servers "mx")) ",")))))"#;

/// A list from one origin, then a hook from another sets its own and reads
/// the servers back in the same eval: the answer agrees with the rule and
/// with what the registry plans once the eval applies.
#[test]
fn a_server_list_read_back_agrees_with_the_registry_for_every_origin_pair() {
    for held_by in ORIGINS {
        for hook_by in [ConfigOrigin::Plugin, ConfigOrigin::User] {
            let (init, plugin) = match hook_by {
                ConfigOrigin::User => (PROBING_LIST, ""),
                _ => (r#"(load-plugin! "user/tp")"#, PROBING_LIST),
            };
            let (mut ed, _fixture) = boot("", &[], init, plugin);
            register_list_servers(&mut ed);
            write_server_list(&mut ed, held_by, 1);
            let bid = ed.focused_buffer_id();

            ed.set_buffer_language_by_name(bid, Some("la"), Behalf::Own(ConfigOrigin::User))
                .expect_open();
            ed.settle();

            let kept = winner(held_by, hook_by);
            let case = format!("held by {held_by:?}, set by {hook_by:?}");
            let warnings: Vec<&str> = ed
                .state
                .message_log
                .entries()
                .filter(|e| e.severity == Severity::Warning)
                .map(|e| e.text.as_str())
                .collect();
            assert_eq!(warnings, [format!("probe:s{kept}")], "{case}");
            assert_eq!(read_server_list(&ed), Some(kept), "{case}");
        }
    }
}

// ── A default list ranks below every explicit list ───────────────────────

const EXPLICIT: &str = r#"(set-language-servers! "mx" '("sa"))"#;
const DEFAULT: &str = r#"(set-default-language-servers! "mx" '("sb"))"#;
const REGISTER_SERVERS: &str = r#"(register-lsp-server! "sa" #:command "sa")
                                  (register-lsp-server! "sb" #:command "sb")"#;

/// The files of a session: `languages.scm`, which runs as HUME's own,
/// `init.scm`, and the source of the plugin `init.scm` loads.
#[derive(Default)]
struct Sources {
    bundled: String,
    init: String,
    plugin: String,
}

/// The files that run `writes` in order, each write in the file of the
/// origin it names. `None` for an order no session runs: the runtime files
/// are evaluated before `init.scm`, so HUME's own write never follows
/// another origin's.
fn sources_for(writes: [(ConfigOrigin, &str); 2]) -> Option<Sources> {
    let load = r#"(load-plugin! "user/tp")"#;
    let [(first_by, first), (second_by, second)] = writes;
    let sources = match (first_by, second_by) {
        (ConfigOrigin::Bundled, ConfigOrigin::Bundled) => Sources {
            bundled: format!("{first}\n{second}"),
            ..Default::default()
        },
        (ConfigOrigin::Bundled, ConfigOrigin::User) => Sources {
            bundled: first.to_string(),
            init: second.to_string(),
            ..Default::default()
        },
        (ConfigOrigin::Bundled, ConfigOrigin::Plugin) => Sources {
            bundled: first.to_string(),
            init: load.to_string(),
            plugin: second.to_string(),
        },
        (ConfigOrigin::User, ConfigOrigin::User) => Sources {
            init: format!("{first}\n{second}"),
            ..Default::default()
        },
        (ConfigOrigin::Plugin, ConfigOrigin::Plugin) => Sources {
            init: load.to_string(),
            plugin: format!("{first}\n{second}"),
            ..Default::default()
        },
        (ConfigOrigin::User, ConfigOrigin::Plugin) => Sources {
            init: format!("{first}\n{load}"),
            plugin: second.to_string(),
            ..Default::default()
        },
        (ConfigOrigin::Plugin, ConfigOrigin::User) => Sources {
            init: format!("{load}\n{second}"),
            plugin: first.to_string(),
            ..Default::default()
        },
        (ConfigOrigin::Plugin | ConfigOrigin::User, ConfigOrigin::Bundled) => return None,
    };
    Some(sources)
}

#[test]
fn an_explicit_server_list_beats_a_default_from_any_origin_in_any_order() {
    let file_origins = [ConfigOrigin::Plugin, ConfigOrigin::User];
    for explicit_by in file_origins {
        for default_by in file_origins {
            for explicit_first in [true, false] {
                let (explicit, default) = ((explicit_by, EXPLICIT), (default_by, DEFAULT));
                let writes = if explicit_first {
                    [explicit, default]
                } else {
                    [default, explicit]
                };
                let sources = sources_for(writes).expect("init.scm and a plugin run in any order");
                let init = format!("{REGISTER_SERVERS}\n{}", sources.init);

                let (ed, _fixture) = boot("", &[], &init, &sources.plugin);

                let servers: Vec<String> =
                    crate::editor::lsp::introspect::language_servers(&ed.state.lsp, "mx")
                        .into_iter()
                        .map(|entry| entry.name.to_string())
                        .collect();
                assert_eq!(
                    servers,
                    ["sa"],
                    "explicit from {explicit_by:?}, default from {default_by:?}, explicit first: {explicit_first}"
                );
            }
        }
    }
}

// ── Text formatters ──────────────────────────────────────────────────────

const SHOW_MARKDOWN: &str =
    r#"(define-typed-command! "go" "" (lambda (pane) (popup-show! pane "ab" #:lang "markdown")))"#;

/// What `:go`'s popup reads once the formatter of label `1` or `2` drew it.
const FORMATTED: [&str; 2] = ["1b", "2b"];

/// The source registering the markdown formatter of `label`, which draws the
/// label in place of a text's first char.
fn formatter_registration(label: u8) -> String {
    format!(
        r#"(register-text-formatter! "markdown" (lambda (text parsed)
             (hashmap (make-default-comparator) 'conceals
               (list (hashmap (make-default-comparator)
                       'start-char 0 'end-char 1 'text "{label}")))))"#
    )
}

/// The label of the formatter that drew the popup `:go` shows.
fn formatter_in_force(ed: &mut Editor) -> Option<u8> {
    type_cmd(ed, ":go");
    frame(ed, 80, 24);
    let popup = ed.state.views.popup.read();
    let row = popup.as_ref()?.rows.lines.styled()?.first()?;
    let text: String = row.runs.iter().map(|(text, _)| text.as_str()).collect();
    label_of(FORMATTED, &text)
}

/// A language's formatter is registered where the code runs, so the two
/// writes are the files of a session, in every order a session runs them.
#[test]
fn the_higher_origins_text_formatter_formats_whichever_registered_first() {
    require_grammars(&["markdown"]);
    let registrations = [1, 2].map(formatter_registration);
    for first in ORIGINS {
        for second in ORIGINS {
            let case = format!("{first:?} then {second:?}");
            let writes = [(first, &*registrations[0]), (second, &*registrations[1])];
            let Some(sources) = sources_for(writes) else {
                assert!(
                    second == ConfigOrigin::Bundled && first != ConfigOrigin::Bundled,
                    "{case} is an order a session runs"
                );
                continue;
            };
            let init = format!("{SHOW_MARKDOWN}\n{}", sources.init);
            let (mut ed, _fixture) = boot(&sources.bundled, &[], &init, &sources.plugin);
            register_markdown(&mut ed);

            let expected = winner(first, second);
            assert_eq!(formatter_in_force(&mut ed), Some(expected), "{case}");
            assert_eq!(error_log(&ed), Vec::<String>::new(), "{case}");

            let shadowed: Vec<String> = log_at(&ed, Severity::Trace)
                .into_iter()
                .filter(|text| text.contains("a higher-ranked"))
                .collect();
            let traced: &[&str] = if level(second) < level(first) {
                &["register-text-formatter!: a higher-ranked 'markdown' formatter applies"]
            } else {
                &[]
            };
            assert_eq!(shadowed, traced, "{case}");
        }
    }
}
