//! The scripts a buffer runs when it takes a language: when they run, for
//! which buffer, and which of the values set around them wins.

use super::*;
use pretty_assertions::assert_eq;

use crate::cli::ConfigSource;
use hume_editing::tab_style::TabStyle;

/// The languages of every session here: `css` and `make` by extension, `one`
/// and `two` by the interpreter a file's first line names.
const LANGUAGES: &str = r#"
(define-language! "css" '("css"))
(define-language! "make" '("mk"))
(define-language! "one" '() '() '("one"))
(define-language! "two" '() '() '("two"))
"#;

/// The directories of a session: `config/`, `data/`, `runtime/` and the
/// `files/` it opens.
struct Site {
    tmp: tempfile::TempDir,
}

impl Site {
    /// A site holding `files`, each a path under it and its text.
    fn new(files: &[(&str, &str)]) -> Self {
        let site = Self {
            tmp: tempfile::tempdir().unwrap(),
        };
        site.write("runtime/scheme/languages.scm", LANGUAGES);
        std::fs::create_dir_all(site.path("data")).unwrap();
        for (path, text) in files {
            site.write(path, text);
        }
        site
    }

    fn path(&self, path: &str) -> PathBuf {
        self.tmp.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.path(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// The session `hume <files>` starts with `config`, settled. The user
    /// trusts the folder of the files, so no script runs restricted.
    fn start_with(&self, files: &[&str], config: ConfigSource) -> Editor {
        let files: Vec<PathBuf> = files
            .iter()
            .map(|name| {
                let path = self.path("files").join(name);
                if !path.is_file() {
                    self.write(&format!("files/{name}"), "x\n");
                }
                path
            })
            .collect();
        let dirs = Dirs {
            config: Some(self.path("config")),
            data: Some(self.path("data")),
            state: Some(self.path("state")),
            runtime: Some(self.path("runtime")),
            ..process_dirs()
        };
        std::fs::create_dir_all(self.path("files")).unwrap();
        let trusted = canonical(&self.path("files"));
        crate::editor::trust::save_trusted(&self.path("state"), &trusted);
        let mut ed = start_headless(&files, &test_cwd(), dirs, config);
        ed.settle();
        ed
    }

    /// [`Self::start_with`] the default config file.
    fn start(&self, files: &[&str]) -> Editor {
        self.start_with(files, ConfigSource::Default)
    }

    /// The buffer of `ed` open on the file `name`.
    fn buffer(&self, ed: &Editor, name: &str) -> BufferId {
        let path = AbsolutePath::canonicalize(&self.path("files").join(name)).unwrap();
        ed.state
            .buffers
            .find_by_path(&path)
            .expect("the file is open")
    }
}

/// The source that logs `text`, a Scheme expression, where [`noted`] finds it.
fn note(text: &str) -> String {
    format!("(log! 'trace (string-append \"note: \" {text}))")
}

/// The source that logs `label` and the name of the running script's buffer.
fn note_buffer(label: &str) -> String {
    note(&format!(
        "\"{label} \" (let ((b (language-script-buffer))) (if b (buffer-name b) \"none\"))"
    ))
}

/// What the scripts of the session noted, in order.
fn noted(ed: &Editor) -> Vec<String> {
    log_at(ed, Severity::Trace)
        .iter()
        .filter_map(|line| line.strip_prefix("note: "))
        .map(str::to_owned)
        .collect()
}

/// What `step` made the scripts note.
fn noted_by(ed: &mut Editor, step: impl FnOnce(&mut Editor)) -> Vec<String> {
    let before = noted(ed).len();
    step(ed);
    noted(ed).split_off(before)
}

/// Types the command `text` and settles.
fn command(ed: &mut Editor, text: &str) {
    type_cmd(ed, text);
    ed.settle();
}

fn indent_width(ed: &Editor, buffer: BufferId) -> Option<u8> {
    ed.state.buffers.get(buffer).overrides.indent_width
}

fn word_chars(ed: &Editor, buffer: BufferId) -> Option<&str> {
    ed.state.buffers.get(buffer).overrides.word_chars.as_deref()
}

/// A script that sets the running script's buffer's `indent-width`.
fn sets_width(width: u8) -> String {
    format!("(set-buffer-option! (language-script-buffer) \"indent-width\" {width})")
}

fn assert_no_error(ed: &Editor) {
    assert_eq!(error_log(ed), Vec::<String>::new());
}

// ── When scripts run ─────────────────────────────────────────────────────────

#[test]
fn each_buffer_of_a_language_runs_its_script_once() {
    let site = Site::new(&[(
        "config/languages/css.scm",
        &format!("{} {}", note_buffer("css"), sets_width(3)),
    )]);
    let mut ed = site.start(&["a.css", "b.css", "c.mk"]);
    assert_eq!(noted(&ed), ["css a.css", "css b.css"]);
    let (a, b) = (site.buffer(&ed, "a.css"), site.buffer(&ed, "b.css"));
    assert_eq!(ed.focused_buffer_id(), a, "b.css opens in the background");
    assert_eq!(indent_width(&ed, a), Some(3));
    assert_eq!(indent_width(&ed, b), Some(3));
    assert_eq!(indent_width(&ed, site.buffer(&ed, "c.mk")), None);

    let shown = noted_by(&mut ed, |ed| command(ed, ":bn"));
    assert_eq!(ed.focused_buffer_id(), b, "setup");
    assert_eq!(shown, [""; 0]);
    assert_no_error(&ed);
}

#[test]
fn a_buffer_a_script_opens_in_the_background_runs_its_own() {
    let site = Site::new(&[
        ("files/b.css", "x\n"),
        ("config/languages/css.scm", &note_buffer("css")),
    ]);
    let path = script_path(&site.path("files/b.css"));
    site.write(
        "config/init.scm",
        &format!(r#"(define-typed-command! "back" "" (lambda () (open-buffer! {path})))"#),
    );
    let mut ed = site.start(&["a.css"]);
    let ran = noted_by(&mut ed, |ed| command(ed, ":back"));
    assert_eq!(ed.focused_buffer_id(), site.buffer(&ed, "a.css"), "setup");
    assert_eq!(ran, ["css b.css"]);
}

#[test]
fn only_a_change_of_language_runs_scripts() {
    let site = Site::new(&[
        ("runtime/languages/css.scm", &note("\"shipped css\"")),
        ("config/languages/css.scm", &note("\"user css\"")),
        ("config/languages/make.scm", &note("\"user make\"")),
    ]);
    let mut ed = site.start(&["a.css"]);
    assert_eq!(noted(&ed), ["shipped css", "user css"]);
    let mut set = |language: &str| {
        let line = format!(":set buffer language={language}");
        noted_by(&mut ed, |ed| command(ed, &line))
    };
    assert_eq!(set("css"), [""; 0]);
    assert_eq!(set("make"), ["user make"]);
    assert_eq!(set(""), [""; 0]);
    assert_eq!(set("css"), ["shipped css", "user css"]);
}

#[test]
fn a_reload_from_disk_that_detects_another_language_runs_its_scripts() {
    let site = Site::new(&[
        ("files/tool", "#!/usr/bin/env one\n"),
        ("config/languages/one.scm", &note("\"one\"")),
        ("config/languages/two.scm", &note("\"two\"")),
    ]);
    let mut ed = site.start(&["tool"]);
    assert_eq!(noted(&ed), ["one"]);
    site.write("files/tool", "#!/usr/bin/env two\n");
    assert_eq!(noted_by(&mut ed, |ed| command(ed, ":e!")), ["two"]);
}

#[test]
fn a_config_reload_runs_the_edited_script_on_each_buffer() {
    let site = Site::new(&[("config/languages/css.scm", &note_buffer("old"))]);
    let mut ed = site.start(&["a.css", "b.css"]);
    site.write(
        "config/languages/css.scm",
        &format!("{} {}", note_buffer("new"), sets_width(5)),
    );
    let mut ran = noted_by(&mut ed, |ed| command(ed, ":reload-config"));
    ran.sort();
    assert_eq!(ran, ["new a.css", "new b.css"]);
    for name in ["a.css", "b.css"] {
        assert_eq!(indent_width(&ed, site.buffer(&ed, name)), Some(5), "{name}");
    }
    assert_eq!(ed.state.status_msg.text(), Some("Config reloaded"));
}

/// The options a failed script set stay. The keymap it bound and attached goes,
/// so `h` keeps its global meaning.
#[test]
fn a_script_that_raises_keeps_its_options_and_drops_its_keymap() {
    for (end, column) in [("", "a-[b]>\n"), ("(error \"boom\")", "-[a]>b\n")] {
        let site = Site::new(&[
            ("files/a.css", "ab\n"),
            (
                "config/languages/css.scm",
                &format!(
                    r#"{}
                       (bind-key! 'normal "h" "move-right" #:keymap "css-keys")
                       (attach-keymap! (language-script-buffer) "css-keys")
                       {end}"#,
                    sets_width(3)
                ),
            ),
        ]);
        let mut ed = site.start(&["a.css"]);
        assert_eq!(
            has_error(&ed, "languages/css.scm: boom"),
            !end.is_empty(),
            "{:?}",
            error_log(&ed)
        );
        assert_eq!(indent_width(&ed, site.buffer(&ed, "a.css")), Some(3));
        ed.feed_key(key('h'));
        assert_eq!(state(&ed), column);
    }
}

#[test]
fn a_config_reload_reports_a_script_that_raises() {
    let site = Site::new(&[]);
    let mut ed = site.start(&["a.css"]);
    site.write("config/languages/css.scm", r#"(error "boom")"#);
    command(&mut ed, ":reload-config");
    assert!(
        has_error(&ed, "languages/css.scm: boom"),
        "{:?}",
        error_log(&ed)
    );
    assert_ne!(ed.state.status_msg.text(), Some("Config reloaded"));
}

// ── Outdated and closed buffers ──────────────────────────────────────────────

#[test]
fn only_the_last_of_two_queued_languages_runs_its_scripts() {
    let site = Site::new(&[
        (
            "config/init.scm",
            r#"(define-typed-command! "twice" "" (lambda (pane)
                 (set-buffer-option! pane "language" "css")
                 (set-buffer-option! pane "language" "make")))"#,
        ),
        ("runtime/languages/css.scm", &note("\"shipped css\"")),
        ("config/languages/css.scm", &note("\"user css\"")),
        ("config/languages/make.scm", &note("\"user make\"")),
    ]);
    let mut ed = site.start(&["plain"]);
    assert_eq!(noted_by(&mut ed, |ed| command(ed, ":twice")), ["user make"]);
}

#[test]
fn a_script_that_changes_the_language_stops_the_scripts_of_the_old_one() {
    let site = Site::new(&[
        (
            "runtime/languages/css.scm",
            r#"(set-buffer-option! (language-script-buffer) "language" "make")"#,
        ),
        ("config/languages/css.scm", &note("\"user css\"")),
        ("config/languages/make.scm", &note("\"user make\"")),
    ]);
    let ed = site.start(&["a.css"]);
    assert_eq!(noted(&ed), ["user make"]);
}

#[test]
fn a_buffer_closed_before_its_turn_runs_no_script() {
    let site = Site::new(&[(
        "config/languages/css.scm",
        &format!(
            r#"{}
               (for-each (lambda (b)
                           (when (equal? (buffer-name b) "b.css") (close-buffer! b)))
                         (buffers))"#,
            note_buffer("css")
        ),
    )]);
    let ed = site.start(&["a.css", "b.css"]);
    assert_eq!(noted(&ed), ["css a.css"]);
    assert_no_error(&ed);
}

#[test]
fn nothing_further_runs_for_a_buffer_its_script_closes() {
    let closes = format!(
        "{} (close-buffer! (language-script-buffer))",
        note_buffer("closes")
    );
    let quiet = note_buffer("stays");
    let init = format!(
        r#"(register-hook! 'on-language-set (lambda (buffer lang) {}))
           (register-hook! 'on-buffer-open (lambda (buffer) {}))"#,
        note("\"hook \" lang"),
        note("\"open \" (buffer-name buffer)"),
    );
    for (shipped, user, expected) in [
        (&closes, &quiet, vec!["closes a.css"]),
        (&quiet, &closes, vec!["stays a.css", "closes a.css"]),
    ] {
        let site = Site::new(&[
            ("config/init.scm", &init),
            ("runtime/languages/css.scm", shipped),
            ("config/languages/css.scm", user),
        ]);
        let ed = site.start(&["a.css"]);
        let for_the_buffer: Vec<String> = noted(&ed)
            .into_iter()
            .filter(|line| line.contains("css"))
            .collect();
        assert_eq!(for_the_buffer, expected);
        assert_no_error(&ed);
    }
}

// ── Which value wins ─────────────────────────────────────────────────────────

#[test]
fn the_users_script_overrides_the_shipped_one_per_option() {
    let site = Site::new(&[
        (
            "runtime/languages/css.scm",
            &format!(
                "{} (set-buffer-option! (language-script-buffer) \"word-chars\" \"-\")",
                sets_width(3)
            ),
        ),
        ("config/languages/css.scm", &sets_width(7)),
    ]);
    let ed = site.start(&["a.css"]);
    let buffer = site.buffer(&ed, "a.css");
    assert_eq!(indent_width(&ed, buffer), Some(7));
    assert_eq!(word_chars(&ed, buffer), Some("-"));
}

/// A plugin's `on-language-set` handler runs after both scripts, so an equal
/// rank would let it win.
#[test]
fn a_plugins_value_beats_the_shipped_scripts_and_loses_to_the_users() {
    let plugin = r#"(register-hook! 'on-language-set (lambda (buffer lang)
                      (set-buffer-option! buffer "indent-width" 5)))"#;
    for (user, expected) in [("", 5), (sets_width(7).as_str(), 7)] {
        let site = Site::new(&[
            ("config/init.scm", r#"(load-plugin! "user/tp")"#),
            ("data/plugins/user/tp/plugin.scm", plugin),
            ("runtime/languages/css.scm", &sets_width(3)),
            ("config/languages/css.scm", user),
        ]);
        let ed = site.start(&["a.css"]);
        assert_eq!(indent_width(&ed, site.buffer(&ed, "a.css")), Some(expected));
        assert_no_error(&ed);
    }
}

#[test]
fn what_the_user_sets_after_the_script_overrides_it() {
    let site = Site::new(&[
        (
            "config/init.scm",
            r#"(set-option! "indent-width" 9)
               (register-hook! 'on-language-set (lambda (buffer lang)
                 (when (equal? lang "css") (set-buffer-option! buffer "indent-width" 5))))"#,
        ),
        ("runtime/languages/make.scm", &sets_width(3)),
        ("config/languages/css.scm", &sets_width(7)),
    ]);
    let mut ed = site.start(&["a.css", "b.mk"]);
    let (css, make) = (site.buffer(&ed, "a.css"), site.buffer(&ed, "b.mk"));
    assert_eq!(indent_width(&ed, css), Some(5), "the init.scm handler");
    assert_eq!(ed.state.settings.indent_width, 9, "setup");
    let in_effect = ed
        .state
        .buffers
        .get(make)
        .overrides
        .indent_width(&ed.state.settings);
    assert_eq!(in_effect, 3, "over the global value");
    command(&mut ed, ":set buffer indent-width=6");
    assert_eq!(indent_width(&ed, css), Some(6), "the typed value");
}

/// Takes the focused buffer out of css and back, which runs the css script
/// and the `on-language-set` handlers again.
fn retake_css(ed: &mut Editor) {
    command(ed, ":set buffer language=make");
    command(ed, ":set buffer language=css");
}

#[test]
fn a_value_typed_at_the_prompt_survives_the_script_and_the_hook_that_run_after_it() {
    let site = Site::new(&[
        (
            "config/init.scm",
            r#"(register-hook! 'on-language-set (lambda (buffer lang)
                 (when (equal? lang "css") (set-buffer-option! buffer "indent-width" 5))))"#,
        ),
        ("config/languages/css.scm", &sets_width(7)),
    ]);
    let mut ed = site.start(&["a.css"]);
    let css = site.buffer(&ed, "a.css");
    retake_css(&mut ed);
    assert_eq!(
        indent_width(&ed, css),
        Some(5),
        "setup: the handler runs again"
    );

    command(&mut ed, ":set buffer indent-width=6");
    retake_css(&mut ed);

    assert_eq!(indent_width(&ed, css), Some(6));
    assert_no_error(&ed);
}

/// A command run from a key ranks with `:set buffer`, whoever wrote it, so
/// each replaces the other's value.
#[test]
fn a_command_run_by_hand_and_a_typed_value_replace_each_other() {
    let command_source = r#"(define-command! "width-4" ""
        (lambda (pane) (set-buffer-option! (pane-buffer pane) "indent-width" 4)))"#;
    let from_init = [("config/init.scm", command_source)];
    let from_a_plugin = [
        ("config/init.scm", r#"(load-plugin! "user/tp")"#),
        ("data/plugins/user/tp/plugin.scm", command_source),
    ];
    for files in [&from_init[..], &from_a_plugin[..]] {
        let site = Site::new(files);
        let mut ed = site.start(&["a.css"]);
        let css = site.buffer(&ed, "a.css");

        command(&mut ed, ":set buffer indent-width=6");
        call(&mut ed, "width-4");
        ed.settle();
        assert_eq!(indent_width(&ed, css), Some(4), "the command, run last");

        command(&mut ed, ":set buffer indent-width=6");
        assert_eq!(indent_width(&ed, css), Some(6), "the typed value, set last");
        assert_no_error(&ed);
    }
}

/// What a command run by hand sets up to run later ranks as the command
/// does: its callback replaces a typed value.
#[test]
fn the_callback_of_a_command_run_by_hand_replaces_a_typed_value() {
    let site = Site::new(&[(
        "config/init.scm",
        r#"(define-command! "width-of-next-key" ""
             (lambda (pane)
               (on-next-char! (lambda (ch)
                 (set-buffer-option! (pane-buffer pane) "indent-width" 4)))))"#,
    )]);
    let mut ed = site.start(&["a.css"]);
    let css = site.buffer(&ed, "a.css");

    command(&mut ed, ":set buffer indent-width=6");
    call(&mut ed, "width-of-next-key");
    ed.feed_key(key('x'));
    ed.settle();

    assert_eq!(indent_width(&ed, css), Some(4));
    assert_no_error(&ed);
}

/// In global scope the user's writes are one rank: a handler of `init.scm`
/// that runs after a typed `:set global` replaces its value.
#[test]
fn a_hook_that_runs_after_a_typed_global_value_replaces_it() {
    let site = Site::new(&[(
        "config/init.scm",
        r#"(register-hook! 'on-language-set (lambda (buffer lang)
             (when (equal? lang "css") (set-option! "indent-width" 5))))"#,
    )]);
    let mut ed = site.start(&["a.css"]);

    command(&mut ed, ":set global indent-width=6");
    assert_eq!(ed.state.settings.indent_width, 6, "setup");
    retake_css(&mut ed);

    assert_eq!(ed.state.settings.indent_width, 5);
    assert_no_error(&ed);
}

// ── What a script can do ─────────────────────────────────────────────────────

#[test]
fn a_script_sets_a_global_option_and_attaches_a_keymap() {
    let site = Site::new(&[(
        "config/languages/css.scm",
        r#"(set-option! "scroll-margin" 9)
           (bind-key! 'normal "h" "move-right" #:keymap "css-keys")
           (attach-keymap! (language-script-buffer) "css-keys")"#,
    )]);
    site.write("files/a.css", "ab\n");
    let mut ed = site.start(&["a.css"]);
    assert_no_error(&ed);
    assert_eq!(ed.state.settings.scroll_margin, 9);
    ed.feed_key(key('h'));
    assert_eq!(state(&ed), "a-[b]>\n");
}

#[test]
fn a_script_that_registers_a_hook_or_a_global_key_is_refused() {
    for call in [
        "(register-hook! 'on-buffer-open (lambda (buffer) buffer))",
        r#"(bind-key! 'normal "Q" "move-right")"#,
    ] {
        let site = Site::new(&[("config/languages/css.scm", call)]);
        let ed = site.start(&["a.css"]);
        assert!(
            has_error(&ed, "languages/css.scm: "),
            "{:?}",
            error_log(&ed)
        );
        assert!(
            has_error(&ed, "only valid during init.scm or plugin load"),
            "{:?}",
            error_log(&ed)
        );
    }
}

#[test]
fn the_users_script_runs_after_a_shipped_one_that_fails() {
    for (shipped, message) in [
        (r#"(error "boom")"#, "runtime/languages/css.scm: boom"),
        (
            "(let loop () (loop))",
            "runtime/languages/css.scm: interrupted: ran past its 1000 ms budget",
        ),
    ] {
        let site = Site::new(&[
            ("runtime/languages/css.scm", shipped),
            ("config/languages/css.scm", &sets_width(7)),
        ]);
        let ed = site.start(&["a.css"]);
        assert!(has_error(&ed, message), "{:?}", error_log(&ed));
        assert_eq!(indent_width(&ed, site.buffer(&ed, "a.css")), Some(7));
    }
}

/// The script buffer follows the run into a command it calls, and is absent
/// from every run a script's own code starts later.
#[test]
fn the_script_buffer_is_known_only_while_the_script_runs() {
    let site = Site::new(&[
        (
            "config/init.scm",
            &format!(
                r#"{}
                   (define-command! "who" "" (lambda () {}))
                   (register-hook! 'on-language-set (lambda (buffer lang) {}))"#,
                note_buffer("init"),
                note_buffer("command"),
                note_buffer("hook"),
            ),
        ),
        (
            "config/languages/css.scm",
            &format!(
                r#"{} (call! "who") (after! 0 (lambda () {}))"#,
                note_buffer("script"),
                note_buffer("timer"),
            ),
        ),
    ]);
    let mut ed = site.start(&["a.css"]);
    ed.settle();
    call(&mut ed, "who");
    assert_eq!(
        noted(&ed),
        [
            "init none",
            "script a.css",
            "command a.css",
            "hook none",
            "timer none",
            "command none"
        ]
    );
    assert_no_error(&ed);
}

// ── Where the scripts are ────────────────────────────────────────────────────

/// A shipped and a user script, and another config file with its own.
fn site_with_two_configs() -> Site {
    Site::new(&[
        ("runtime/languages/css.scm", &note("\"shipped\"")),
        ("config/languages/css.scm", &note("\"default\"")),
        ("other/custom.scm", ""),
        ("other/languages/css.scm", &note("\"other\"")),
    ])
}

#[test]
fn the_users_scripts_are_beside_the_config_file_in_use() {
    let site = site_with_two_configs();
    let config = ConfigSource::File(site.path("other/custom.scm"));
    for (config, expected) in [
        (ConfigSource::Default, vec!["shipped", "default"]),
        (config, vec!["shipped", "other"]),
        (ConfigSource::Skip, vec!["shipped"]),
    ] {
        let ed = site.start_with(&["a.css"], config);
        assert_eq!(noted(&ed), expected);
        assert_no_error(&ed);
    }
}

#[test]
fn a_reload_refused_for_a_config_file_gone_runs_no_language_script() {
    let site = site_with_two_configs();
    let config = site.path("other/custom.scm");
    let mut ed = site.start_with(&["a.css"], ConfigSource::File(config.clone()));
    std::fs::remove_file(&config).unwrap();
    let ran = noted_by(&mut ed, |ed| command(ed, ":reload-config"));
    assert_eq!(ran, Vec::<String>::new());
    assert!(
        has_error(&ed, "--config: not found"),
        "{:?}",
        error_log(&ed)
    );
}

// ── Together with plugins ────────────────────────────────────────────────────

/// A plugin declared for `language` that notes the events it gets and defines a
/// script function.
fn language_plugin(name: &str, language: &str) -> (String, String, String) {
    let declared = format!(
        "(declare-plugin! \"user/{name}\" #:languages '(\"{language}\") \
         #:functions '(\"{name}/greet\"))"
    );
    let body = format!(
        r#"(define-function! "{name}/greet" "Greet." (lambda () {}))
           (register-hook! 'on-language-set (lambda (buffer lang) {}))
           (register-hook! 'on-buffer-open (lambda (buffer) {}))
           (register-hook! 'on-buffer-close (lambda (buffer) {}))"#,
        note(&format!("\"{name} greets\"")),
        note(&format!("\"{name} set \" lang")),
        note(&format!("\"{name} open\"")),
        note(&format!("\"{name} close\"")),
    );
    (
        declared,
        format!("data/plugins/user/{name}/plugin.scm"),
        body,
    )
}

#[test]
fn scripts_run_before_the_events_of_the_plugins_the_buffer_enters_and_leaves() {
    let (declare_a, file_a, body_a) = language_plugin("a", "css");
    let (declare_b, file_b, body_b) = language_plugin("b", "make");
    let site = Site::new(&[
        ("config/init.scm", &format!("{declare_a} {declare_b}")),
        (&file_a, &body_a),
        (&file_b, &body_b),
        ("config/languages/css.scm", &note("\"css script\"")),
        (
            "config/languages/make.scm",
            &format!("{} (call! \"b/greet\")", note("\"make script\"")),
        ),
    ]);
    let mut ed = site.start(&["f.css"]);
    assert_eq!(noted(&ed), ["css script", "a set css", "a open"]);
    let moved = noted_by(&mut ed, |ed| command(ed, ":set buffer language=make"));
    assert_eq!(
        moved,
        ["make script", "b greets", "a close", "b set make", "b open"]
    );
    assert_no_error(&ed);
}

// ── The scripts HUME ships ───────────────────────────────────────────────────

/// Every script `runtime/languages/` holds: its language, then the one
/// buffer option it sets and the value.
const SHIPPED: &[(&str, &str, &str)] = &[
    ("make", "indent-style", "hard"),
    ("go", "indent-style", "hard"),
    ("gomod", "indent-style", "hard"),
    ("gowork", "indent-style", "hard"),
    ("yaml", "indent-style", "soft"),
    ("docker-compose", "indent-style", "soft"),
    ("github-action", "indent-style", "soft"),
    ("gitlab-ci", "indent-style", "soft"),
    ("woodpecker-ci", "indent-style", "soft"),
    ("helm", "indent-style", "soft"),
    ("elm", "indent-style", "soft"),
    ("nim", "indent-style", "soft"),
    ("fsharp", "indent-style", "soft"),
    ("css", "word-chars", "-"),
    ("scss", "word-chars", "-"),
    ("less", "word-chars", "-"),
    ("scheme", "word-chars", "-!$%&*+/<=>?"),
    ("racket", "word-chars", "-!$%&*+/<=>?"),
    ("common-lisp", "word-chars", "-!$%&*+/<=>?"),
    ("elisp", "word-chars", "-!$%&*+/<=>?"),
    ("clojure", "word-chars", "-!$%&*+/<=>?"),
    ("fennel", "word-chars", "-!$%&*+/<=>?"),
    ("hy", "word-chars", "-!$%&*+/<=>?"),
    ("janet", "word-chars", "-!$%&*+/<=>?"),
    ("yuck", "word-chars", "-!$%&*+/<=>?"),
];

/// The session of `files` with HUME's own runtime directory and no config.
fn start_shipped(site: &Site, files: &[&str]) -> Editor {
    let files: Vec<PathBuf> = files
        .iter()
        .map(|name| site.path("files").join(name))
        .collect();
    let mut ed = start_headless(&files, &test_cwd(), repo_runtime_dirs(), ConfigSource::Skip);
    ed.settle();
    ed
}

#[test]
fn each_shipped_script_sets_its_option_and_no_indent_width() {
    let site = Site::new(&[("files/plain", "x\n")]);
    let mut shipped: Vec<String> = std::fs::read_dir(repo_runtime_dir().join("languages"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".scm").map(str::to_owned))
        .collect();
    shipped.sort();
    let mut expected: Vec<String> = SHIPPED.iter().map(|(name, ..)| name.to_string()).collect();
    expected.sort();
    assert_eq!(shipped, expected);

    for &(language, option, value) in SHIPPED {
        let mut ed = start_shipped(&site, &["plain"]);
        let buffer = site.buffer(&ed, "plain");
        let id = ed.state.config.languages.defined_id(language);
        assert!(id.is_some(), "languages.scm defines no {language}");
        ed.set_buffer_language(buffer, id).expect_open();
        ed.settle();
        assert_no_error(&ed);
        let overrides = &ed.state.buffers.get(buffer).overrides;
        let indent_style = overrides.indent_style.map(|style| match style {
            TabStyle::Hard => "hard",
            TabStyle::Soft => "soft",
        });
        let set: Vec<(&str, &str)> = [
            ("indent-style", indent_style),
            ("word-chars", overrides.word_chars.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value?)))
        .collect();
        assert_eq!(set, [(option, value)], "{language}");
        assert_eq!(overrides.indent_width, None, "{language}");
    }
}

/// `-` is a word character in CSS, yet a space before it makes it a sign.
#[test]
fn ctrl_a_reads_the_minus_sign_of_a_css_value() {
    let site = Site::new(&[("files/a.css", "margin: -4px\n")]);
    let mut ed = start_shipped(&site, &["a.css"]);
    assert_eq!(
        word_chars(&ed, site.buffer(&ed, "a.css")),
        Some("-"),
        "setup"
    );
    ed.feed_key(key_ctrl('a'));
    assert_eq!(ed.doc().text().to_string(), "margin: -3px\n");
}

/// A language script runs for its buffer: one for a file in a folder the
/// user has not trusted reaches nothing outside the editor, whatever file
/// is in view.
#[test]
fn a_script_for_a_file_in_an_untrusted_folder_runs_restricted_whatever_is_in_view() {
    let site = Site::new(&[("files/a.mk", "x\n"), ("elsewhere/b.css", "x\n")]);
    let marks = site.path("marks");
    std::fs::create_dir(&marks).unwrap();
    site.write(
        "config/languages/css.scm",
        &format!(
            "(write-file! (path-join {} (buffer-name (language-script-buffer))) \"x\")",
            script_path(&marks)
        ),
    );
    let mut ed = site.start(&["a.mk", "c.css"]);
    assert!(marks.join("c.css").is_file(), "sanity: the script marks");

    let untrusted = canonical(&site.path("elsewhere/b.css"));
    ed.open_extra_file(&untrusted).expect("the file opens");
    ed.settle();

    assert!(!marks.join("b.css").exists());
    let refused: Vec<String> = log_at(&ed, Severity::Warning)
        .into_iter()
        .filter(|warning| warning.contains("write-file!: refused"))
        .collect();
    assert_eq!(refused.len(), 1, "{refused:?}");
}
