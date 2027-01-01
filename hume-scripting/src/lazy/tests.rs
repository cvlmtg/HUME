use super::*;
use crate::attribution::Owner;

fn fake_path() -> PathBuf {
    PathBuf::from("/fake/plugin.scm")
}

fn id_core(name: &str) -> EntryId {
    EntryId::main(PluginId::Core(name.to_string()))
}

fn id_user(user: &str, repo: &str) -> EntryId {
    EntryId::main(PluginId::User {
        user: user.to_string(),
        repo: repo.to_string(),
    })
}

// ── PluginState inserted for resolved plugins ─────────────────────────

#[test]
fn declare_resolved_path_inserts_declared_state() {
    let mut reg = LazyRegistry::default();
    let id = id_core("plum");
    reg.declare(id.clone(), fake_path(), vec![], None, vec![]);
    assert!(
        matches!(reg.plugins[&id], PluginState::Declared { .. }),
        "resolved plugin must be Declared"
    );
}

// ── One declaration per entry ─────────────────────────────────────────

#[test]
fn an_entry_is_found_whatever_its_casing() {
    let mut reg = LazyRegistry::default();
    reg.declare(id_user("Alice", "Foo"), fake_path(), vec![], None, vec![]);
    assert!(reg.plugins.contains_key(&id_user("alice", "foo")));
}

/// `declare_plugin` raises for a second declaration, so one reaching the
/// registry is a broken caller.
#[test]
#[should_panic(expected = "declared twice")]
fn declaring_an_entry_twice_panics() {
    let mut reg = LazyRegistry::default();
    reg.declare(id_user("Alice", "Foo"), fake_path(), vec![], None, vec![]);
    reg.declare(id_user("alice", "foo"), fake_path(), vec![], None, vec![]);
}

// ── Activation map recording ───────────────────────────────────────────

#[test]
fn event_plugins_lists_the_entries_declared_for_that_event_only() {
    let mut reg = LazyRegistry::default();
    let a = id_user("a", "x");
    reg.declare(
        a.clone(),
        fake_path(),
        vec!["on-buffer-save".to_string()],
        None,
        vec![],
    );

    assert_eq!(reg.event_plugins("on-buffer-save"), [a]);
    assert!(reg.event_plugins("on-buffer-open").is_empty());
}

#[test]
fn activation_events_are_one_to_many() {
    let mut reg = LazyRegistry::default();
    let a = id_user("a", "x");
    let b = id_user("b", "y");
    reg.declare(
        a.clone(),
        fake_path(),
        vec!["on-buffer-save".to_string()],
        None,
        vec![],
    );
    reg.declare(
        b.clone(),
        fake_path(),
        vec!["on-buffer-save".to_string()],
        None,
        vec![],
    );
    let handlers = &reg.activation_events["on-buffer-save"];
    assert_eq!(
        handlers.len(),
        2,
        "two plugins must both register for the hook"
    );
    assert!(handlers.contains(&a));
    assert!(handlers.contains(&b));
}

#[test]
fn language_plugins_are_one_to_many() {
    let mut reg = LazyRegistry::default();
    let a = id_user("a", "x");
    let b = id_user("b", "y");
    reg.declare(
        a.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string()]),
        vec![],
    );
    reg.declare(
        b.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string()]),
        vec![],
    );
    assert_eq!(reg.language_plugins("rust"), [a, b]);
}

#[test]
fn language_plugins_skips_an_entry_that_is_not_declared() {
    let mut reg = LazyRegistry::default();
    let (loaded, failed, waiting) = (id_core("loaded"), id_core("failed"), id_core("waiting"));
    for id in [&loaded, &failed, &waiting] {
        reg.declare(
            id.clone(),
            fake_path(),
            vec![],
            BufferVisibility::declared(vec!["rust".to_string()]),
            vec![],
        );
    }
    reg.plugins.insert(loaded, PluginState::Loaded);
    reg.plugins.insert(failed, PluginState::Failed);
    assert_eq!(reg.language_plugins("rust"), [waiting]);
}

#[test]
fn event_plugins_skips_an_entry_that_is_not_declared() {
    let mut reg = LazyRegistry::default();
    let (loaded, failed, waiting) = (id_core("loaded"), id_core("failed"), id_core("waiting"));
    for id in [&loaded, &failed, &waiting] {
        reg.declare(
            id.clone(),
            fake_path(),
            vec!["on-buffer-save".to_string()],
            None,
            vec![],
        );
    }
    reg.plugins.insert(loaded, PluginState::Loaded);
    reg.plugins.insert(failed, PluginState::Failed);
    assert_eq!(reg.event_plugins("on-buffer-save"), [waiting]);
}

#[test]
fn declared_languages_are_kept_once_the_entry_loads() {
    let mut reg = LazyRegistry::default();
    let id = id_core("p");
    reg.declare(
        id.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string(), "toml".to_string()]),
        vec![],
    );
    reg.plugins.insert(id.clone(), PluginState::Loaded);
    assert_eq!(
        reg.declared_scope(&id).cloned(),
        BufferVisibility::declared(vec!["rust".to_string(), "toml".to_string()])
    );
}

#[test]
fn an_entry_declared_without_languages_has_none() {
    let mut reg = LazyRegistry::default();
    let id = id_core("p");
    reg.declare(
        id.clone(),
        fake_path(),
        vec!["on-buffer-open".to_string()],
        None,
        vec![],
    );
    assert_eq!(reg.declared_scope(&id), None);
}

#[test]
fn multiple_events_for_one_plugin() {
    let mut reg = LazyRegistry::default();
    let id = id_user("user", "repo");
    reg.declare(
        id.clone(),
        fake_path(),
        vec!["on-buffer-open".to_string(), "on-buffer-save".to_string()],
        None,
        vec![],
    );
    assert!(reg.activation_events["on-buffer-open"].contains(&id));
    assert!(reg.activation_events["on-buffer-save"].contains(&id));
}

// ── Loaded-plugins derivation (used by (loaded-plugins) builtin) ──────

#[test]
fn loaded_plugins_derived_from_state() {
    let mut reg = LazyRegistry::default();
    let loaded_id = id_user("loaded", "one");
    let declared_id = id_user("pending", "two");

    reg.declare(loaded_id.clone(), fake_path(), vec![], None, vec![]);
    reg.declare(declared_id.clone(), fake_path(), vec![], None, vec![]);

    // Manually advance one to Loaded to simulate finish_lazy_activation.
    *reg.plugins.get_mut(&loaded_id).unwrap() = PluginState::Loaded;

    let loaded: Vec<_> = reg
        .plugins
        .iter()
        .filter(|(_, s)| matches!(s, PluginState::Loaded))
        .map(|(id, _)| id.to_string())
        .collect();

    assert_eq!(loaded, vec!["loaded/one"]);
}

// ── format_status ─────────────────────────────────────────────────────

#[test]
fn format_status_empty_returns_empty_string() {
    let reg = LazyRegistry::default();
    assert_eq!(
        reg.format_status([], &[]),
        "",
        "empty registry must return empty"
    );
}

#[test]
fn format_status_waiting_with_triggers() {
    let mut reg = LazyRegistry::default();
    let id = id_user("alice", "lazy");
    reg.declare(
        id.clone(),
        fake_path(),
        vec!["on-focus-gained".to_string()],
        BufferVisibility::declared(vec!["rust".to_string()]),
        vec![],
    );
    let lazy_cmds = vec![
        ("my-cmd".to_string(), id.clone(), CommandKind::Mappable),
        ("my/fn".to_string(), id, CommandKind::Function),
    ];
    let out = reg.format_status([], &lazy_cmds);
    assert!(out.contains("alice/lazy"), "plugin id must appear");
    assert!(out.contains("declared"), "state must be 'declared'");
    assert!(
        out.contains("cmd:my-cmd  fn:my/fn"),
        "command and function activation entries must appear: {out}"
    );
    assert!(
        out.contains("event:on-focus-gained"),
        "event activation entry must appear"
    );
    assert!(
        out.contains("lang:rust"),
        "language activation entry must appear"
    );
}

// An entry declared with nothing to wait on, as `load-plugin!` declares the
// main entry of a plugin without a manifest, shows a placeholder. Which
// glyph is used is an appearance detail, not asserted here.
#[test]
fn format_status_zero_trigger_shows_a_placeholder() {
    let mut reg = LazyRegistry::default();
    reg.declare(id_user("bob", "bare"), fake_path(), vec![], None, vec![]);
    let out = reg.format_status([], &[]);
    let row = out
        .lines()
        .find(|l| l.contains("bob/bare"))
        .expect("row for bob/bare must exist");
    let fields: Vec<&str> = row.split_whitespace().collect();
    assert_eq!(
        fields.len(),
        3,
        "zero-trigger plugin must show a placeholder in the activations column, got {row:?}"
    );
    assert_eq!(fields[1], "declared");
    assert!(!row.contains("cmd:"), "no cmd prefix for zero-entry plugin");
}

/// An entry declared with `#:text-formatters` alone waits for a text of one
/// of those languages.
#[test]
fn format_status_shows_the_languages_an_entry_waits_to_format() {
    let mut reg = LazyRegistry::default();
    reg.declare(
        id_user("dave", "fmt"),
        fake_path(),
        vec![],
        None,
        vec!["rust".to_string(), "markdown".to_string()],
    );
    let out = reg.format_status([], &[]);
    let row = out
        .lines()
        .find(|line| line.contains("dave/fmt"))
        .expect("the entry has a row");
    let fields: Vec<&str> = row.split_whitespace().collect();
    assert_eq!(fields, ["dave/fmt", "declared", "formatter:markdown,rust"]);
}

#[test]
fn format_status_lists_formatter_languages_after_the_entrys_own() {
    let mut reg = LazyRegistry::default();
    reg.declare(
        id_user("dave", "both"),
        fake_path(),
        vec!["on-focus-gained".to_string()],
        BufferVisibility::declared(vec!["rust".to_string()]),
        vec!["markdown".to_string()],
    );
    let out = reg.format_status([], &[]);
    let row = out
        .lines()
        .find(|line| line.contains("dave/both"))
        .expect("the entry has a row");
    assert!(
        row.ends_with("event:on-focus-gained  lang:rust  formatter:markdown"),
        "{row}"
    );
}

#[test]
fn format_status_loaded_shows_no_triggers() {
    let mut reg = LazyRegistry::default();
    let id = id_user("carol", "eager");
    reg.declare(id.clone(), fake_path(), vec![], None, vec![]);
    // Simulate finish_lazy_activation: set Loaded. The editor's Lazy stub for
    // "eager-cmd" is gone by now too (unregister_lazy_stubs_of already
    // ran), so the caller passes an empty lazy_cmds, exactly what a real
    // post-activation `:plugin-status` call would see.
    *reg.plugins.get_mut(&id).unwrap() = PluginState::Loaded;

    let out = reg.format_status([], &[]);
    assert!(out.contains("carol/eager"), "plugin id must appear");
    assert!(out.contains("loaded"), "state must be 'loaded'");
    assert!(
        !out.contains("eager-cmd"),
        "loaded plugin must not show its old activation entry"
    );
}

/// A loaded entry's `#:languages` still decide which buffers it acts on.
#[test]
fn format_status_loaded_entry_shows_its_languages() {
    let mut reg = LazyRegistry::default();
    let id = id_user("carol", "scoped");
    reg.declare(
        id.clone(),
        fake_path(),
        vec!["on-focus-gained".to_string()],
        BufferVisibility::declared(vec!["toml".to_string(), "rust".to_string()]),
        vec![],
    );
    *reg.plugins.get_mut(&id).unwrap() = PluginState::Loaded;

    let out = reg.format_status([], &[]);
    let row = out
        .lines()
        .find(|line| line.contains("carol/scoped"))
        .expect("the entry has a row");
    assert!(row.ends_with("lang:rust,toml"), "{row}");
    assert!(!row.contains("event:"), "{row}");
}

/// An entry whose `#:languages` names `"*"` waits for and acts on every
/// language, whatever else the list names.
#[test]
fn format_status_wildcard_entry_shows_every_language() {
    let mut reg = LazyRegistry::default();
    let id = id_user("carol", "wild");
    reg.declare(
        id.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string(), "*".to_string()]),
        vec![],
    );
    let row = |reg: &LazyRegistry| {
        reg.format_status([], &[])
            .lines()
            .find(|line| line.contains("carol/wild"))
            .expect("the entry has a row")
            .to_owned()
    };
    assert!(row(&reg).ends_with("lang:*"), "{}", row(&reg));
    *reg.plugins.get_mut(&id).unwrap() = PluginState::Loaded;
    assert!(row(&reg).ends_with("lang:*"), "{}", row(&reg));
}

#[test]
fn format_status_failed_shows_no_triggers() {
    let mut reg = LazyRegistry::default();
    let id = id_core("broken");
    reg.declare(id.clone(), fake_path(), vec![], None, vec![]);
    *reg.plugins.get_mut(&id).unwrap() = PluginState::Failed;

    let out = reg.format_status([], &[]);
    assert!(out.contains("core:broken"));
    assert!(out.contains("failed"));
    assert!(
        !out.contains("broken-cmd"),
        "failed plugin must not show activation entry"
    );
}

#[test]
fn format_status_sorts_by_id() {
    let mut reg = LazyRegistry::default();
    reg.declare(id_user("z", "last"), fake_path(), vec![], None, vec![]);
    reg.declare(id_user("a", "first"), fake_path(), vec![], None, vec![]);
    let out = reg.format_status([], &[]);
    let z_pos = out.find("z/last").expect("z/last must appear");
    let a_pos = out.find("a/first").expect("a/first must appear");
    assert!(a_pos < z_pos, "rows must be sorted alphabetically by id");
}

#[test]
fn format_status_lists_a_plugin_without_entries_on_its_own_row() {
    let mut reg = LazyRegistry::default();
    reg.declare(id_user("m", "present"), fake_path(), vec![], None, vec![]);
    let gone = PluginId::parse("z/gone").unwrap();
    let broken = PluginId::parse("a/broken").unwrap();
    let has_entries = PluginId::parse("m/present").unwrap();

    let out = reg.format_status(
        [
            (&gone, "absent"),
            (&broken, "failed"),
            (&has_entries, "failed"),
        ],
        &[],
    );
    let rows: Vec<(&str, &str)> = out
        .lines()
        .skip(1)
        .map(|l| {
            let mut cols = l.split_whitespace();
            (cols.next().unwrap(), cols.next().unwrap())
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("a/broken", "failed"),
            ("m/present", "declared"),
            ("z/gone", "absent")
        ]
    );
}

#[test]
fn language_plugins_lists_the_language_then_the_wildcard() {
    let mut reg = LazyRegistry::default();
    let (rust, both, any) = (id_core("rust"), id_core("both"), id_core("any"));
    reg.declare(
        rust.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string()]),
        vec![],
    );
    reg.declare(
        both.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string(), "*".to_string()]),
        vec![],
    );
    reg.declare(
        any.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["*".to_string()]),
        vec![],
    );

    assert_eq!(
        reg.language_plugins("rust"),
        [rust, both.clone(), any.clone()]
    );
    assert_eq!(reg.language_plugins("go"), [both, any]);
}

// ── Language scope ─────────────────────────────────────────────────────

#[test]
fn visibility_of_a_scoped_entry_lists_its_languages() {
    let mut reg = LazyRegistry::default();
    let id = id_core("p");
    reg.declare(
        id.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string()]),
        vec![],
    );
    let v = reg.visibility_of(&Owner::Plugin(id));
    assert!(v.sees(Some("rust")));
    assert!(!v.sees(Some("markdown")));
    assert!(!v.sees(None));
}

#[test]
fn visibility_of_a_wildcard_entry_is_unscoped() {
    let mut reg = LazyRegistry::default();
    let id = id_core("p");
    reg.declare(
        id.clone(),
        fake_path(),
        vec![],
        BufferVisibility::declared(vec!["rust".to_string(), "*".to_string()]),
        vec![],
    );
    let v = reg.visibility_of(&Owner::Plugin(id));
    assert!(v.sees(Some("markdown")));
    assert!(v.sees(None));
}

#[test]
fn visibility_of_an_entry_without_languages_is_unscoped() {
    let mut reg = LazyRegistry::default();
    let id = id_core("p");
    reg.declare(
        id.clone(),
        fake_path(),
        vec!["on-buffer-open".to_string()],
        None,
        vec![],
    );
    assert!(reg.visibility_of(&Owner::Plugin(id)).sees(None));
}

#[test]
fn visibility_of_user_and_core_code_is_unscoped() {
    let reg = LazyRegistry::default();
    assert!(reg.visibility_of(&Owner::User).sees(None));
    assert!(reg.visibility_of(&Owner::Core).sees(None));
}

#[test]
fn formatter_plugins_lists_the_declared_entries_of_that_language_only() {
    let mut reg = LazyRegistry::default();
    let waiting = id_user("alice", "waiting");
    let loaded = id_user("alice", "loaded");
    for id in [&waiting, &loaded] {
        reg.declare(
            id.clone(),
            fake_path(),
            vec![],
            None,
            vec!["markdown".to_string()],
        );
    }
    reg.plugins.insert(loaded, PluginState::Loaded);
    assert_eq!(reg.formatter_plugins("markdown"), [waiting]);
    assert!(reg.formatter_plugins("rust").is_empty());
}
