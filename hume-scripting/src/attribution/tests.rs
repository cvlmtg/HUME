use super::*;

/// Convenience: parse a known-valid plugin name in tests.
fn pid(s: &str) -> PluginId {
    PluginId::parse(s).expect("valid plugin id in test")
}

// ── PluginId::parse ───────────────────────────────────────────────────────

#[test]
fn parse_core_plugin() {
    let id = PluginId::parse("core:plum").unwrap();
    assert!(matches!(id, PluginId::Core(ref n) if n == "plum"));
    assert_eq!(id.to_string(), "core:plum");
}

#[test]
fn parse_user_plugin() {
    let id = PluginId::parse("alice/bar").unwrap();
    assert!(matches!(&id, PluginId::User { user, repo } if user == "alice" && repo == "bar"));
    assert_eq!(id.to_string(), "alice/bar");
}

#[test]
fn parse_just_a_name_errors() {
    assert!(PluginId::parse("just-a-name").is_err());
}

#[test]
fn parse_dotdot_segment_errors() {
    assert!(PluginId::parse("../evil").is_err());
    assert!(PluginId::parse("core:../evil").is_err()); // dotdot core name
    assert!(PluginId::parse("core:..").is_err());
    assert!(PluginId::parse("../evil").is_err());
}

#[test]
fn parse_empty_segment_errors() {
    assert!(PluginId::parse("core:").is_err());
    assert!(PluginId::parse("/repo").is_err());
    assert!(PluginId::parse("user/").is_err());
}

#[test]
fn parse_too_many_slashes_errors() {
    assert!(PluginId::parse("a/b/c").is_err());
}

#[test]
fn parse_quote_in_segment_errors() {
    assert!(PluginId::parse("core:a\"b").is_err());
    assert!(PluginId::parse("a\"b/repo").is_err());
    assert!(PluginId::parse("user/a\"b").is_err());
}

// ── PluginId equality and hashing ─────────────────────────────────────────

#[test]
fn plugin_id_case_insensitive_equality() {
    assert_eq!(pid("foo/bar"), pid("FOO/BAR"));
    assert_eq!(pid("core:plum"), pid("core:PLUM"));
    assert_ne!(pid("foo/bar"), pid("foo/baz"));
    // Different variants are never equal.
    assert_ne!(pid("core:bar"), pid("foo/bar"));
}

#[test]
fn plugin_id_preserves_case_in_display() {
    assert_eq!(
        pid("SomeUser/CoolPlugin").to_string(),
        "SomeUser/CoolPlugin"
    );
    assert_eq!(pid("core:vim-keybind").to_string(), "core:vim-keybind");
}

#[test]
fn plugin_id_equal_ids_have_equal_hashes() {
    use std::collections::hash_map::DefaultHasher;
    let hash_of = |id: &PluginId| {
        let mut h = DefaultHasher::new();
        id.hash(&mut h);
        h.finish()
    };
    assert_eq!(hash_of(&pid("Foo/Bar")), hash_of(&pid("foo/bar")));
    assert_eq!(hash_of(&pid("core:PLUM")), hash_of(&pid("core:plum")));
}

// ── AttributionStack ─────────────────────────────────────────────────────

fn top(stack: &AttributionStack) -> Option<Owner> {
    stack.top_owner().map(|owner| Owner::clone(owner))
}

#[test]
fn an_empty_stack_names_no_owner() {
    assert_eq!(top(&AttributionStack::default()), None);
}

#[test]
fn a_body_runs_as_its_plugin() {
    let mut stack = AttributionStack::default();
    let x = pid("user/x");
    stack.push_body(EntryId::main(x.clone()), EffectMark::for_test());
    assert_eq!(top(&stack), Some(Owner::Plugin(EntryId::main(x))));
    assert!(stack.in_body());
}

#[test]
fn popping_a_body_returns_its_entry() {
    let mut stack = AttributionStack::default();
    stack.push_body(EntryId::main(pid("user/x")), EffectMark::for_test());
    assert_eq!(
        stack.pop_body().map(|(id, _)| id),
        Some(EntryId::main(pid("user/x")))
    );
    assert_eq!(top(&stack), None);
    assert!(!stack.in_body());
}

#[test]
fn nested_bodies_run_innermost_first() {
    let mut stack = AttributionStack::default();
    stack.push_body(EntryId::main(pid("user/x")), EffectMark::for_test());
    stack.push_body(EntryId::main(pid("user/y")), EffectMark::for_test());
    assert_eq!(
        top(&stack),
        Some(Owner::Plugin(EntryId::main(pid("user/y"))))
    );
    assert_eq!(stack.body_depth(), 2);
    stack.pop_body();
    assert_eq!(
        top(&stack),
        Some(Owner::Plugin(EntryId::main(pid("user/x"))))
    );
}

#[test]
fn pop_body_on_empty_returns_none() {
    assert!(AttributionStack::default().pop_body().is_none());
}

/// A `call!` frame runs as the command's definer, and is not a body: it
/// neither opens a plugin body's gates nor counts toward the body depth.
#[test]
fn a_call_frame_runs_as_its_owner_and_is_not_a_body() {
    let mut stack = AttributionStack::default();
    stack.push_body(EntryId::main(pid("user/x")), EffectMark::for_test());
    let depth = stack.enter_call(std::rc::Rc::new(Owner::User), false);
    assert_eq!(top(&stack), Some(Owner::User));
    assert_eq!(stack.body_depth(), 1);
    assert!(
        stack.pop_body().is_none(),
        "the innermost frame is the call"
    );
    assert_eq!(
        stack.innermost_body().map(Rc::as_ref),
        Some(&EntryId::main(pid("user/x")))
    );
    assert!(stack.drain_above(depth).opened.is_empty());
    assert_eq!(
        top(&stack),
        Some(Owner::Plugin(EntryId::main(pid("user/x"))))
    );
}

/// A manifest frame attributes nothing: its code runs as the code that
/// loaded the plugin, at the top level. Leaving it hands back its plugin.
#[test]
fn a_manifest_frame_attributes_nothing_and_is_handed_back_when_left() {
    let mut stack = AttributionStack::default();
    stack.push_manifest(pid("user/x"), EffectMark::for_test());
    assert_eq!(top(&stack), None);
    assert!(!stack.in_body());
    assert_eq!(stack.resolving_manifest(), Some(&pid("user/x")));
    assert!(
        stack.pop_body().is_none(),
        "the innermost frame is the manifest"
    );
    let left = stack.drain_above(0);
    assert!(!left.read_only_ended);
    assert!(matches!(
        left.opened.as_slice(),
        [Opened::Manifest(plugin, _)] if *plugin == pid("user/x")
    ));
    assert_eq!(stack.resolving_manifest(), None);
}

/// Leaving a call frame that made the session read-only says so, and only
/// that frame does.
#[test]
fn leaving_the_call_frame_that_made_the_session_read_only_ends_it() {
    let mut stack = AttributionStack::default();
    let outer = stack.enter_call(Rc::new(Owner::User), true);
    let inner = stack.enter_call(Rc::new(Owner::User), false);
    assert!(!stack.drain_above(inner).read_only_ended);
    assert!(stack.drain_above(outer).read_only_ended);
}

/// A session's end drops its call frames and hands back its bodies,
/// innermost first.
#[test]
fn drain_above_returns_the_bodies_innermost_first() {
    let mut stack = AttributionStack::default();
    stack.push_body(EntryId::main(pid("user/x")), EffectMark::for_test());
    stack.enter_call(std::rc::Rc::new(Owner::User), false);
    stack.push_body(EntryId::main(pid("user/y")), EffectMark::for_test());
    let bodies: Vec<EntryId> = stack
        .drain_above(0)
        .opened
        .into_iter()
        .map(|opened| match opened {
            Opened::Body(id, _) => id,
            Opened::Manifest(plugin, _) => panic!("no manifest opened, got {plugin}"),
        })
        .collect();
    assert_eq!(
        bodies,
        vec![EntryId::main(pid("user/y")), EntryId::main(pid("user/x"))]
    );
    assert_eq!(stack.len(), 0);
}

// ── EntryFile / EntryId ───────────────────────────────────────────────────

#[test]
fn entry_file_main_is_plugin_scm() {
    assert_eq!(EntryFile::main().as_str(), "plugin.scm");
}

#[test]
fn entry_file_accepts_a_scm_segment() {
    assert_eq!(
        EntryFile::parse("commands.scm").unwrap().as_str(),
        "commands.scm"
    );
}

#[test]
fn entry_file_rejects_non_segments_and_non_scm() {
    for bad in [
        "", ".scm", "../x.scm", "a/b.scm", "a\\b.scm", "x.txt", "x", "x\".scm",
    ] {
        assert!(EntryFile::parse(bad).is_err(), "{bad:?} must be rejected");
    }
}

#[test]
fn entry_file_equality_is_case_sensitive() {
    let a = EntryFile::parse("Install.scm").unwrap();
    let b = EntryFile::parse("install.scm").unwrap();
    assert_ne!(a, b);
    let mut set = std::collections::HashSet::new();
    set.insert(a);
    assert!(!set.contains(&b));
}

#[test]
fn entry_id_distinguishes_entries_of_one_plugin() {
    let main = EntryId::main(pid("core:p"));
    let other = EntryId::new(pid("core:p"), EntryFile::parse("x.scm").unwrap());
    assert_ne!(main, other);
    assert_eq!(main.plugin, other.plugin);
}

#[test]
fn entry_id_display_names_the_file_only_for_secondary_entries() {
    let main = EntryId::main(pid("core:p"));
    let other = EntryId::new(pid("core:p"), EntryFile::parse("x.scm").unwrap());
    assert_eq!(main.to_string(), "core:p");
    assert_eq!(other.to_string(), "core:p (x.scm)");
}

// ── PluginId::Local ───────────────────────────────────────────────────────

#[test]
fn parse_local_accepts_files_beside_init() {
    for name in ["./a.scm", "./sub/a.scm", "./Sub/My-File.scm"] {
        let id = PluginId::parse(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(id.is_local(), "{name}");
        assert_eq!(
            id.to_string(),
            name,
            "Display must round-trip through parse"
        );
    }
}

#[test]
fn parse_local_rejects_unsafe_or_non_scm_paths() {
    for name in [
        "a.scm",
        "/a.scm",
        "./../a.scm",
        "./sub/../a.scm",
        "././a.scm",
        ".//a.scm",
        "./.scm",
        "./a",
        "./a.txt",
        ".\\a.scm",
        "./a\"b.scm",
        "../a.scm",
    ] {
        assert!(PluginId::parse(name).is_err(), "{name} must be rejected");
    }
}

#[test]
fn local_ids_compare_case_insensitively_and_never_equal_installed_ids() {
    assert_eq!(pid("./Foo.scm"), pid("./foo.scm"));
    assert_ne!(pid("./a.scm"), pid("core:a"));
    let hash = |id: &PluginId| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut h);
        h.finish()
    };
    assert_eq!(hash(&pid("./Foo.scm")), hash(&pid("./foo.scm")));
}

#[test]
fn parse_installed_rejects_local_ids() {
    assert!(PluginId::parse_installed("./a.scm").is_err());
    assert!(PluginId::parse_installed("core:a").is_ok());
    assert!(PluginId::parse_installed("alice/bar").is_ok());
}

#[test]
fn parse_core_plugin_name() {
    let id = PluginId::parse("core:vim-keybind").unwrap();
    assert!(matches!(id, PluginId::Core(n) if n == "vim-keybind"));
}

#[test]
fn parse_user_plugin_name() {
    let id = PluginId::parse("user/repo").unwrap();
    assert!(
        matches!(id, PluginId::User { ref user, ref repo } if user == "user" && repo == "repo")
    );
}

#[test]
fn parse_invalid_names() {
    assert!(PluginId::parse("bad").is_err());
    assert!(PluginId::parse("core:").is_err());
    assert!(PluginId::parse("a/b/c").is_err());
    assert!(PluginId::parse("/repo").is_err());
    assert!(PluginId::parse("user/").is_err());
    assert!(PluginId::parse("core:..").is_err());
    assert!(PluginId::parse("../evil").is_err());
}

#[test]
fn valid_core_segment() {
    // Segments that should pass through PluginId::parse successfully.
    assert!(PluginId::parse("core:vim-keybind").is_ok());
    assert!(PluginId::parse("core:plum").is_ok());
    assert!(PluginId::parse("core:v1.2.3").is_ok());
}

#[test]
fn invalid_segments() {
    // Segment validation exercised via PluginId::parse.
    assert!(PluginId::parse("core:").is_err()); // empty
    assert!(PluginId::parse("core:.").is_err()); // dot
    assert!(PluginId::parse("core:..").is_err()); // dotdot
    assert!(PluginId::parse("./b").is_err()); // slash without user
    assert!(PluginId::parse("a\0b/repo").is_err()); // NUL in user
}
