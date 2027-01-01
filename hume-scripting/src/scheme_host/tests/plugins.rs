use super::*;
use crate::host::{CommandHolder, CommandKind, CommandReads};
use crate::lazy::PluginStatus;
use crate::testing::null_host::CommandStoreHost;
use crate::testing::{defined_command, lazy_stub_owner};
use crate::types::Effect;

mod activation;
mod declare;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
mod unix_entries;

/// The text `declare-plugin!` refuses a `#:config` with.
const CONFIG_HINT: &str =
    "declare-plugin!: takes no #:config; pass it with (load-plugin! name #:config ...)";

/// The path of `relative`, `/`-separated, under `dir`'s `plugins/`, joined
/// a segment at a time so it carries the platform's separator as the
/// host's own paths do.
fn under_plugins(dir: &tempfile::TempDir, relative: &str) -> std::path::PathBuf {
    relative
        .split('/')
        .fold(dir.path().join("plugins"), |path, segment| {
            path.join(segment)
        })
}

/// A host whose data directory holds `files`, each a path under `plugins/`
/// and its text, and whose interaction environment imports `(hume editor)`.
pub(super) fn plugin_host(files: &[(&str, &str)]) -> (SchemeHost, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a temp dir");
    for (path, text) in files {
        let file = under_plugins(&dir, path);
        std::fs::create_dir_all(file.parent().expect("a plugin file has a directory"))
            .expect("the plugin directory is made");
        std::fs::write(file, text).expect("the plugin file is written");
    }
    let dirs = Dirs {
        data: Some(dir.path().to_path_buf()),
        ..Dirs::none()
    };
    let (mut host, _) = host_in(&dirs);
    host.eval(
        "import",
        "(import (hume editor) (hume fs) (srfi 1) (srfi 128))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the libraries import");
    (host, dir)
}

/// Binds, in the user's environment, the procedure that activates an entry
/// and the natives `(hume editor)` keeps private around it.
const ACTIVATION_NAMES: &str = "(import (only (hume %editor) %begin-lazy-activation! \
     %finish-lazy-activation!)) \
     (define %activate-plugin-inline! (activation-procedure))";

/// A host over `dirs` whose user code can call [`ACTIVATION_NAMES`].
fn activation_host(dirs: &Dirs) -> SchemeHost {
    let (mut host, _) = host_in(dirs);
    host.eval("names", ACTIVATION_NAMES, 1000, &mut NullHost)
        .outcome
        .expect("the activation names are bound");
    host
}

fn main_entry(plugin: &str) -> EntryId {
    EntryId::main(PluginId::parse(plugin).expect("a valid plugin id"))
}

/// Where the lazy registry has the main entry of `plugin`.
fn status(host: &SchemeHost, plugin: &str) -> Option<PluginStatus> {
    host.registries
        .lazy_registry
        .plugins
        .get(&main_entry(plugin))
        .map(crate::lazy::PluginState::status)
}

/// `source` run as `init.scm`'s code on `store`.
fn init(host: &mut SchemeHost, store: &mut CommandStoreHost, source: &str) -> Ran<Rooted> {
    host.eval("test", source, 1000, store)
}

/// The commands the key binds of `effects` name, in order.
fn bound(effects: &[Effect]) -> Vec<&str> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::BindKey { cmd, .. } => cmd.as_str(),
            other => panic!("{other:?} is no key bind"),
        })
        .collect()
}

fn the_command_exists(store: &CommandStoreHost, name: &str) -> bool {
    store.command_holder(name).is_some()
}

#[test]
fn a_manifest_declares_the_lazy_command_and_the_entry_loads_on_call() {
    let data = tempfile::tempdir().expect("a temp dir");
    let note = data.path().join("note.txt");
    std::fs::write(&note, "hello").expect("the note is written");
    let entry = format!(
        r#"(define secret 42)
           (load (path-join (plugin-dir) "helper.scm"))
           (define text-length (string-length (read-file {})))
           (define buffer-text-refusal
             (guard (e (#t (error-text e))) (buffer-text 5)))
           (define-command! "demo-run" "doc"
             (lambda () (list secret from-helper text-length buffer-text-refusal)))"#,
        script_path_literal(&note)
    );
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/demo/manifest.scm",
            r#"(declare-plugin! "acme/demo" #:commands '("demo-run"))"#,
        ),
        ("acme/demo/plugin.scm", &entry),
        ("acme/demo/helper.scm", "(define from-helper (+ secret 1))"),
        (
            "acme/other/manifest.scm",
            r#"(declare-plugin! "acme/other" #:commands '("other-run"))"#,
        ),
        (
            "acme/other/plugin.scm",
            r#"(define sees-secret
                 (guard (e (#t (error-text e)))
                   (eval 'secret (interaction-environment))))
               (define-command! "other-run" "doc" (lambda () sees-secret))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/demo") (load-plugin! "acme/other")"#,
    )
    .outcome
    .expect("both manifests load");
    assert!(errors(&mut host).is_empty());
    assert_eq!(status(&host, "acme/demo"), Some(PluginStatus::Declared));
    assert!(matches!(
        store.command_holder("demo-run"),
        Some(CommandHolder::Lazy {
            kind: CommandKind::Mappable,
            ..
        })
    ));
    holds_on(&mut host, &mut store, "(null? (loaded-plugins))");

    let demo = text_on(
        &mut host,
        &mut store,
        r#"(let ((r (call! "demo-run")))
             (string-append (number->string (car r)) " "
                            (number->string (cadr r)) " "
                            (number->string (caddr r)) " "
                            (cadddr r)))"#,
    )
    .expect("a text");
    assert!(
        demo.starts_with("42 43 5 "),
        "the entry and the file it loads share the definitions: {demo}"
    );
    assert!(
        demo.ends_with("buffer: expected a buffer or a pane 5"),
        "buffer-text is bound and called with no import: {demo}"
    );
    holds_on(
        &mut host,
        &mut store,
        r#"(equal? (loaded-plugins) '("acme/demo"))"#,
    );
    assert!(
        refusal_on(&mut host, &mut store, "secret").starts_with("unbound variable"),
        "the caller does not see the entry's definitions"
    );
    let other = text_on(&mut host, &mut store, r#"(call! "other-run")"#).expect("a text");
    assert!(
        other.starts_with("unbound variable"),
        "a second plugin does not see them either: {other}"
    );
}

/// The message of a load of `plugin` that failed with `error` at `place`,
/// a line and a column of `file`, a path under `dir`'s `plugins/`, whose
/// line reads `line_text`.
pub(super) fn load_failure(
    dir: &tempfile::TempDir,
    plugin: &str,
    error: &str,
    file: &str,
    place: (usize, usize),
    line_text: &str,
) -> String {
    let path = display_form(&under_plugins(dir, file));
    let (line, column) = place;
    format!("plugin '{plugin}' failed to load: {error}\n{path}:{line}:{column}\n{line_text}")
}

#[test]
fn a_contained_failure_names_the_place_in_the_plugins_own_file() {
    let (mut host, dir) = plugin_host(&[
        (
            "acme/body/plugin.scm",
            "(define x 1)\n(call! \"no-such-command\")\n",
        ),
        (
            "acme/manifest/manifest.scm",
            "(define y 2)\n  (error \"boom\" y)\n",
        ),
        ("acme/broken/plugin.scm", "(define z 3)\n(car"),
    ]);
    let mut store = CommandStoreHost::default();
    init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/body") (load-plugin! "acme/manifest") (load-plugin! "acme/broken")"#,
    )
    .outcome
    .expect("the run goes on");
    assert_eq!(
        errors(&mut host),
        [
            // `call!` is written in Scheme: the place is the body's call of it.
            load_failure(
                &dir,
                "acme/body",
                "unknown command 'no-such-command'",
                "acme/body/plugin.scm",
                (2, 1),
                "(call! \"no-such-command\")"
            ),
            load_failure(
                &dir,
                "acme/manifest",
                "boom 2",
                "acme/manifest/manifest.scm",
                (2, 3),
                "  (error \"boom\" y)"
            ),
            load_failure(
                &dir,
                "acme/broken",
                "unterminated list",
                "acme/broken/plugin.scm",
                (2, 1),
                "(car"
            ),
        ]
    );
}

#[test]
fn a_raising_entry_is_contained_and_rolled_back_and_the_run_goes_on() {
    let body = r#"(define-command! "boom-run" "doc" (lambda () 1))
           (bind-key! 'normal "q" "boom-run")
           (error "boom" 1)"#;
    let raising = body.lines().nth(2).expect("the body has three lines");
    let column = raising.len() - raising.trim_start().len() + 1;
    let (mut host, dir) = plugin_host(&[("acme/boom/plugin.scm", body)]);
    let mut store = CommandStoreHost::default();
    let ran = init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/boom") (+ 40 2)"#,
    );
    let value = ran.outcome.expect("the run goes on");
    assert!(read_rooted(&host, &value, |_, v| matches!(
        v,
        Value::Fixnum(42)
    )));
    assert!(ran.effects.is_empty(), "the bind is rolled back");
    assert!(!the_command_exists(&store, "boom-run"));
    assert_eq!(status(&host, "acme/boom"), Some(PluginStatus::Failed));
    assert_eq!(
        errors(&mut host),
        [load_failure(
            &dir,
            "acme/boom",
            "boom 1",
            "acme/boom/plugin.scm",
            (3, column),
            raising
        )]
    );
}

#[test]
fn an_entry_that_does_not_read_and_an_entry_that_is_gone_fail_as_one_that_raises_does() {
    let (mut host, dir) = plugin_host(&[
        ("acme/unread/plugin.scm", "(define x (list 1"),
        (
            "acme/gone/manifest.scm",
            r#"(declare-plugin! "acme/gone" #:commands '("gone-run"))"#,
        ),
        (
            "acme/gone/plugin.scm",
            "(define-command! \"gone-run\" \"d\" (lambda () 1))",
        ),
    ]);
    let mut store = CommandStoreHost::default();
    init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/unread") (load-plugin! "acme/gone")"#,
    )
    .outcome
    .expect("both go on");
    std::fs::remove_file(dir.path().join("plugins/acme/gone/plugin.scm")).expect("removed");
    let unavailable = text_on(
        &mut host,
        &mut store,
        r#"(guard (e (#t (error-text e))) (call! "gone-run"))"#,
    );
    assert_eq!(
        unavailable.as_deref(),
        Some("'gone-run' unavailable: plugin 'acme/gone' failed to load")
    );
    for plugin in ["acme/unread", "acme/gone"] {
        assert_eq!(
            status(&host, plugin),
            Some(PluginStatus::Failed),
            "{plugin}"
        );
    }
    assert!(!the_command_exists(&store, "gone-run"));
    let messages = errors(&mut host);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].starts_with("plugin 'acme/unread' failed to load: "));
    assert!(messages[1].starts_with("plugin 'acme/gone' failed to load: "));
}

#[test]
fn a_manifest_that_declares_a_missing_entry_file_fails_and_the_run_goes_on() {
    let manifest = r#"(declare-plugin! "acme/miss" #:commands '("miss-run"))
               (declare-plugin! "acme/miss" #:entry "other.scm" #:commands '("miss-other"))"#;
    let declaring = manifest.lines().nth(1).expect("the manifest has two lines");
    let column = declaring.len() - declaring.trim_start().len() + 1;
    let (mut host, dir) = plugin_host(&[
        ("acme/miss/manifest.scm", manifest),
        ("acme/miss/plugin.scm", "1"),
    ]);
    let mut store = CommandStoreHost::default();
    let ran = init(&mut host, &mut store, r#"(load-plugin! "acme/miss") 7"#);
    ran.outcome.expect("the run goes on");
    assert_eq!(status(&host, "acme/miss"), Some(PluginStatus::Failed));
    assert!(!the_command_exists(&store, "miss-run"));
    assert_eq!(
        errors(&mut host),
        [load_failure(
            &dir,
            "acme/miss",
            "'acme/miss' has no entry file 'other.scm'",
            "acme/miss/manifest.scm",
            (2, column),
            declaring
        )]
    );
}

#[test]
fn a_manifest_that_never_declares_its_plugin_fails() {
    let (mut host, _dir) = plugin_host(&[("acme/idle/manifest.scm", "(+ 1 1)")]);
    let mut store = CommandStoreHost::default();
    init(&mut host, &mut store, r#"(load-plugin! "acme/idle")"#)
        .outcome
        .expect("the run goes on");
    let messages = errors(&mut host);
    assert_eq!(messages.len(), 1);
    assert!(
        messages[0].starts_with(
            "plugin 'acme/idle' failed to load: manifest.scm for 'acme/idle' did not declare"
        ),
        "{messages:?}"
    );
}

#[test]
fn a_run_that_raises_after_a_nested_activation_hands_back_that_activations_effects_alone() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/binds/plugin.scm",
            r#"(bind-key! 'normal "b" "inner")"#,
        ),
        (
            "acme/second/plugin.scm",
            r#"(bind-key! 'normal "c" "second")"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    let failed = init(
        &mut host,
        &mut store,
        r#"(bind-key! 'normal "a" "outer")
           (load-plugin! "acme/binds")
           (bind-key! 'normal "d" "after")
           (error "boom")"#,
    );
    assert!(matches!(failed.outcome, Err(Halted::Error(_))));
    assert_eq!(bound(&failed.effects), ["inner"]);

    let returned = init(
        &mut host,
        &mut store,
        r#"(bind-key! 'normal "a" "outer")
           (load-plugin! "acme/second")
           (bind-key! 'normal "d" "after")"#,
    );
    returned.outcome.expect("the run returns");
    assert_eq!(bound(&returned.effects), ["outer", "second", "after"]);
}

#[test]
fn a_command_runs_as_its_plugin_and_the_caller_is_outside_a_plugin_before_and_after() {
    let (mut host, dir) = plugin_host(&[(
        "acme/dirs/plugin.scm",
        r#"(define-command! "dir-run" "doc" (lambda () (plugin-dir)))
           (define-command! "raise-run" "doc" (lambda () (plugin-dir) (error "x")))"#,
    )]);
    let mut store = CommandStoreHost::default();
    init(&mut host, &mut store, r#"(load-plugin! "acme/dirs")"#)
        .outcome
        .expect("the plugin loads");
    holds_on(&mut host, &mut store, "(procedure? call!)");
    let outside = "called outside a plugin's code";
    assert_eq!(refusal_on(&mut host, &mut store, "(plugin-dir)"), outside);
    let expected = under_plugins(&dir, "acme/dirs");
    assert_eq!(
        text_on(&mut host, &mut store, r#"(call! "dir-run")"#),
        Some(expected.to_string_lossy().into_owned())
    );
    assert_eq!(refusal_on(&mut host, &mut store, "(plugin-dir)"), outside);
    holds_on(
        &mut host,
        &mut store,
        r#"(guard (e (#t #t)) (call! "raise-run") #f)"#,
    );
    assert_eq!(
        refusal_on(
            &mut host,
            &mut store,
            r#"(guard (e (#t #t)) (call! "raise-run")) (plugin-dir)"#
        ),
        outside
    );
}

#[test]
fn a_run_stopped_by_its_budget_inside_a_body_leaves_the_entry_failed_and_reports_it() {
    let (mut host, _dir) = plugin_host(&[("acme/spin/plugin.scm", "(let loop () (loop))")]);
    let mut store = CommandStoreHost::default();
    let ran = host.eval("test", r#"(load-plugin! "acme/spin")"#, 100, &mut store);
    assert!(matches!(ran.outcome, Err(Halted::Interrupted(_))));
    assert_eq!(status(&host, "acme/spin"), Some(PluginStatus::Failed));
    let messages = errors(&mut host);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].starts_with("plugin 'acme/spin' failed to load: "));
    holds_on(&mut host, &mut store, "(null? (loaded-plugins))");
}

#[test]
fn a_failing_exit_inside_a_body_fails_the_body_with_the_exit_error() {
    let (mut host, _dir) = plugin_host(&[("acme/exits/plugin.scm", "(exit 3)")]);
    let mut store = CommandStoreHost::default();
    let ran = init(&mut host, &mut store, r#"(load-plugin! "acme/exits")"#);
    assert_eq!(
        ran.outcome.err(),
        Some(Halted::Error(
            "exit: the script ended with status 3".to_owned()
        ))
    );
    assert_eq!(status(&host, "acme/exits"), Some(PluginStatus::Failed));
    assert_eq!(
        errors(&mut host),
        ["plugin 'acme/exits' failed to load: exit: the script ended with status 3"]
    );
}

#[test]
fn a_successful_exit_inside_a_body_loads_the_body_and_keeps_its_effects() {
    let (mut host, _dir) = plugin_host(&[(
        "acme/exits/plugin.scm",
        r#"(define-command! "exits-run" "doc" (lambda () 1))
           (bind-key! 'normal "g x" "exits-run")
           (exit)
           (bind-key! 'normal "g y" "exits-run")"#,
    )]);
    let mut store = CommandStoreHost::default();
    let ran = init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/exits") (bind-key! 'normal "g z" "exits-run")"#,
    );
    ran.outcome.expect("the run ends as one that returned");
    assert_eq!(status(&host, "acme/exits"), Some(PluginStatus::Loaded));
    assert_eq!(bound(&ran.effects), ["exits-run"]);
    assert!(the_command_exists(&store, "exits-run"));
    assert!(errors(&mut host).is_empty());
}

#[test]
fn declare_plugin_defaults_each_keyword_and_passes_each_it_is_given() {
    let (mut host, _dir) = plugin_host(&[
        ("acme/plain/plugin.scm", "1"),
        ("acme/full/extra.scm", "1"),
        ("acme/lang/plugin.scm", "1"),
    ]);
    let mut store = CommandStoreHost::default();
    init(
        &mut host,
        &mut store,
        r#"(declare-plugin! "acme/plain" #:commands '("plain-run"))
           (declare-plugin! "acme/full" #:entry "extra.scm"
                            #:commands '("full-run") #:typed-commands '("full-typed")
                            #:events '(on-buffer-open))
           (declare-plugin! "acme/lang" #:languages '("rust"))"#,
    )
    .outcome
    .expect("the declarations hold");
    let registry = &host.registries.lazy_registry;
    let plain = main_entry("acme/plain");
    assert!(registry.plugins.contains_key(&plain));
    assert_eq!(registry.activation_events.len(), 1);
    assert!(registry.declared_scope(&plain).is_none());
    let full = EntryId::new(
        PluginId::parse("acme/full").expect("a valid plugin id"),
        crate::attribution::EntryFile::parse("extra.scm").expect("a valid entry"),
    );
    assert!(registry.plugins.contains_key(&full));
    assert_eq!(
        registry.activation_events["on-buffer-open"],
        std::slice::from_ref(&full)
    );
    let lang = main_entry("acme/lang");
    assert_eq!(
        registry.declared_scope(&lang).cloned(),
        crate::BufferVisibility::declared(vec!["rust".to_owned()])
    );
    for (name, kind, entry) in [
        ("plain-run", CommandKind::Mappable, plain),
        ("full-run", CommandKind::Mappable, full.clone()),
        ("full-typed", CommandKind::Typed, full),
    ] {
        assert!(
            matches!(
                store.command_holder(name),
                Some(CommandHolder::Lazy { kind: held, entry: owner }) if held == kind && owner == entry
            ),
            "{name}"
        );
    }
}

#[test]
fn declare_plugin_refuses_a_config_no_trigger_and_a_declaration_outside_the_top_level() {
    let (mut host, _dir) = plugin_host(&[("acme/refused/plugin.scm", "1")]);
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused_in_init(
            &mut host,
            &mut store,
            r#"(declare-plugin! "acme/refused" #:commands '("r") #:config (hashmap (make-default-comparator)))"#
        ),
        CONFIG_HINT
    );
    assert_eq!(
        refused_in_init(&mut host, &mut store, r#"(declare-plugin! "acme/refused")"#),
        "'acme/refused' declares no activation entries; it could never be activated. \
         Add #:commands/#:typed-commands/#:functions/#:events/#:languages/#:text-formatters."
    );
    let refused = refused_in_init(
        &mut host,
        &mut store,
        &in_body(r#"(declare-plugin! "acme/refused" #:commands '("r"))"#),
    );
    assert_eq!(
        refused,
        "can only be called at the top level of init.scm, not from a plugin body"
    );
}

/// The first line of the report `source` ends in, run as init code.
fn refused_in_init(host: &mut SchemeHost, store: &mut CommandStoreHost, source: &str) -> String {
    let Halted::Error(report) = init(host, store, source)
        .outcome
        .expect_err("the source is refused")
    else {
        panic!("{source} ends in an error");
    };
    report
        .lines()
        .next()
        .expect("a report has a line")
        .to_owned()
}

#[test]
fn declared_plugins_declared_plugin_ref_and_loaded_plugins_read_the_registries() {
    let (mut host, _dir) = plugin_host(&[
        ("acme/refd/plugin.scm", "1"),
        ("acme/eager/plugin.scm", "1"),
    ]);
    let mut store = CommandStoreHost::default();
    init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/refd" #:ref "v1") (load-plugin! "acme/eager")"#,
    )
    .outcome
    .expect("both load");
    holds_on(
        &mut host,
        &mut store,
        r#"(and (equal? (declared-plugin-ref "acme/refd") "v1")
                (not (declared-plugin-ref "acme/eager"))
                (lset= equal? (declared-plugins) '("acme/eager" "acme/refd"))
                (lset= equal? (loaded-plugins) '("acme/eager" "acme/refd")))"#,
    );
}

#[test]
fn load_plugin_refuses_an_entry_and_takes_a_config_of_either_comparator() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/conf/plugin.scm",
            r#"(define-command! "conf-run" "doc" (lambda () (plugin-config)))"#,
        ),
        (
            "acme/default/plugin.scm",
            r#"(define-command! "default-run" "doc" (lambda () (plugin-config)))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused_in_init(
            &mut host,
            &mut store,
            r#"(load-plugin! "acme/conf" #:entry "x.scm")"#
        ),
        "load-plugin!: takes no #:entry; a plugin's manifest.scm declares its entries"
    );
    for (index, comparator) in ["(make-default-comparator)", "(make-eq-comparator)"]
        .into_iter()
        .enumerate()
    {
        let plugin = format!("acme/c{index}");
        let (mut host, _dir) = plugin_host(&[(
            &format!("{plugin}/plugin.scm"),
            &format!(r#"(define-command! "c{index}-run" "doc" (lambda () (plugin-config)))"#),
        )]);
        let mut store = CommandStoreHost::default();
        init(
            &mut host,
            &mut store,
            &format!(r#"(load-plugin! {plugin:?} #:config (hashmap {comparator} 'depth 3))"#),
        )
        .outcome
        .expect("the config is taken");
        holds_on(
            &mut host,
            &mut store,
            &format!(r#"(= (hashmap-ref (call! "c{index}-run") 'depth) 3)"#),
        );
    }
    init(&mut host, &mut store, r#"(load-plugin! "acme/default")"#)
        .outcome
        .expect("the plugin loads");
    holds_on(
        &mut host,
        &mut store,
        r#"(let ((config (call! "default-run")))
             (and (hashmap? config) (hashmap-empty? config)))"#,
    );
}

#[test]
fn a_config_that_is_no_hashmap_with_symbol_keys_is_refused() {
    let (mut host, _dir) = plugin_host(&[("acme/bad/plugin.scm", "1")]);
    let mut store = CommandStoreHost::default();
    init(&mut host, &mut store, "(import (srfi 146))")
        .outcome
        .expect("the library imports");
    for (config, refusal) in [
        ("5", "#:config: expected a hashmap with symbol keys 5"),
        (
            r#"(hashmap (make-default-comparator) "k" 1)"#,
            r#"#:config: hashmap key must be a symbol "k""#,
        ),
        (
            "(mapping (make-default-comparator) 'a 1)",
            "#:config: expected a hashmap with symbol keys",
        ),
    ] {
        let text = refused_in_init(
            &mut host,
            &mut store,
            &format!(r#"(load-plugin! "acme/bad" #:config {config})"#),
        );
        assert!(text.starts_with(refusal), "{config}: {text}");
    }
}

#[test]
fn load_plugin_refuses_a_ref_that_is_no_string() {
    let (mut host, _dir) = plugin_host(&[("acme/ref/plugin.scm", "1")]);
    let mut store = CommandStoreHost::default();
    assert_eq!(
        refused_in_init(
            &mut host,
            &mut store,
            r#"(load-plugin! "acme/ref" #:ref 5)"#
        ),
        "#:ref: expected a string 5"
    );
}

#[test]
fn the_keywords_a_plugin_call_does_not_declare_are_refused_by_the_binder() {
    let (mut host, _dir) = plugin_host(&[("acme/kw/plugin.scm", "1")]);
    let mut store = CommandStoreHost::default();
    for source in [
        r#"(load-plugin! "acme/kw" #:nope 1)"#,
        r#"(declare-plugin! "acme/kw" #:nope 1)"#,
    ] {
        assert!(
            refused_in_init(&mut host, &mut store, source).contains("unknown keyword"),
            "{source}"
        );
    }
}

#[test]
fn an_owner_has_no_environment_until_one_is_kept_for_it() {
    let (mut host, _dir) = plugin_host(&[]);
    host.eval(
        "import",
        "(import (only (hume %editor) %new-environment %kept-environment %keep-environment!))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the private natives import");
    holds(
        &mut host,
        r#"(let ((environment (car (%new-environment))))
             (and (not (%kept-environment "acme/env"))
                  (begin (%keep-environment! "acme/env" environment)
                         (eq? (%kept-environment "acme/env") environment))
                  (not (eq? (car (%new-environment)) environment))))"#,
    );
}

#[test]
fn a_plugin_body_imports_a_library_that_is_imported_on_request() {
    let (mut host, _dir) = plugin_host(&[
        (
            "acme/bare/manifest.scm",
            r#"(declare-plugin! "acme/bare" #:functions '("bare/bound?"))"#,
        ),
        (
            "acme/bare/plugin.scm",
            r#"(define bound
                 (guard (e (#t (error-text e))) (procedure? replace-dir!)))
               (define-function! "bare/bound?" "doc" (lambda () bound))"#,
        ),
        (
            "acme/asks/manifest.scm",
            r#"(declare-plugin! "acme/asks" #:functions '("asks/bound?"))"#,
        ),
        (
            "acme/asks/plugin.scm",
            r#"(import (hume install))
               (define-function! "asks/bound?" "doc" (lambda () (procedure? replace-dir!)))"#,
        ),
    ]);
    let mut store = CommandStoreHost::default();
    init(
        &mut host,
        &mut store,
        r#"(load-plugin! "acme/bare") (load-plugin! "acme/asks")"#,
    )
    .outcome
    .expect("both manifests load");
    let bare = text_on(&mut host, &mut store, r#"(call! "bare/bound?")"#).expect("a text");
    assert!(bare.starts_with("unbound variable replace-dir!"), "{bare}");
    holds_on(&mut host, &mut store, r#"(eq? (call! "asks/bound?") #t)"#);
}

#[test]
fn every_layer_imports_into_one_environment() {
    let (mut host, _) = host();
    let import = host.layers.import_text();
    host.eval("layers", &import, 1000, &mut NullHost)
        .outcome
        .unwrap_or_else(|halted| panic!("{import} halts: {halted:?}"));
}

#[test]
fn the_layers_hold_every_provided_library_and_every_library_compiled_into_hume() {
    let (host, _) = host();
    let import = host.layers.import_text();
    for name in hume_scheme::provided_libraries() {
        let parts: Vec<String> = name
            .iter()
            .map(|part| match part {
                LibraryNamePart::Identifier(name) => name.to_string(),
                LibraryNamePart::Integer(n) => n.to_string(),
            })
            .collect();
        let set = format!(" ({})", parts.join(" "));
        assert!(import.contains(&set), "{set}");
    }
    for library in LIBRARIES {
        let name = format!("({})", library.name().join(" "));
        assert_eq!(
            import.contains(&name),
            library.runtime_file().is_none(),
            "{name}"
        );
    }
    assert!(import.contains(" (hume fs)"), "{import}");
    assert!(import.contains(" (only (hume install))"), "{import}");
}
