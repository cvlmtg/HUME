//! What a script may do while a file in an untrusted folder is in view, or
//! is what its code runs for, where a program has to start to show it.

use hume_platform::path::test_support::write_script;

use super::*;
use crate::editor::tests::restricted::{Scene, scene};

/// The commands of [`scene_with_program`], with `BIN` for the folder of the
/// `mark` program, a string literal.
const PROGRAM_COMMANDS: &str = r#"
(define-command! "scene/run" "Run a program."
  (lambda (pane) (run-capture! (path-join BIN "mark") '("run"))))
(define (report result)
  (log! 'warning (string-append "program said: " (hashmap-ref result 'stderr))))
(define-command! "scene/async" "Run a program in the background."
  (lambda (pane) (spawn-async! (path-join BIN "mark") '("async") report)))
(define-command! "scene/async-cancelled" "Run a program in the background and drop it."
  (lambda (pane) (cancel-async! (spawn-async! (path-join BIN "mark") '("async") report))))
"#;

/// [`scene`] with the program `bin/mark`, which leaves the mark it is
/// given, and the commands that run it.
fn scene_with_program() -> Scene {
    let mut s = scene();
    let bin = s.path("bin");
    std::fs::create_dir(&bin).unwrap();
    write_script(
        &bin,
        "mark",
        &format!("touch '{}'/\"$1\"\n", s.path("marks").display()),
        0o755,
    );
    let commands = PROGRAM_COMMANDS.replace("BIN", &script_path(&bin));
    run(&mut s.ed, &s.tmp.path().join("config"), &commands);
    s
}

#[test]
fn a_script_runs_a_program_only_while_a_trusted_file_is_in_view() {
    let mut s = scene_with_program();
    for (file, let_through) in [("trusted/a.txt", true), ("untrusted/b.txt", false)] {
        s.view(file);
        s.call("run");
        assert_eq!(s.marked("run"), let_through, "viewing {file}");
    }
}

#[test]
fn no_program_starts_in_an_untrusted_working_directory_whatever_is_in_view() {
    let mut s = scene_with_program();
    s.view("trusted/a.txt");
    s.work_in_the_untrusted_folder();

    s.call("run");
    assert!(!s.marked("run"));
    let refusals = s.refusals();
    assert!(
        refusals.iter().any(|r| r.contains("no program runs in")),
        "{refusals:?}"
    );

    s.call("write");
    assert!(s.marked("write"), "a file change follows what is in view");
}

/// A plugin linked into the data directory is code HUME runs, so a program
/// starts in its folder with no answer. The folder the link names takes one
/// when it is reached by its own path.
#[test]
fn a_program_starts_in_a_plugin_folder_linked_into_the_data_directory() {
    let mut s = scene_with_program();
    let plugin = made_folder(s.tmp.path(), "plugin");
    make_repository(&plugin);
    let link = s.path("own/data/linked");
    std::os::unix::fs::symlink(&plugin, &link).unwrap();
    let commands = [("through-link", &link), ("by-own-path", &plugin)].map(|(name, cwd)| {
        format!(
            "(define-command! \"scene/{name}\" \"Run a program there.\"
               (lambda (pane) (run-capture! {bin} '(\"{name}\") #:cwd {cwd})))\n",
            bin = script_path(&s.path("bin/mark")),
            cwd = script_path(cwd),
        )
    });
    run(&mut s.ed, &s.tmp.path().join("config"), &commands.concat());
    s.view("trusted/a.txt");

    s.call("through-link");
    assert!(s.marked("through-link"), "{:?}", s.refusals());
    s.call("by-own-path");
    assert!(!s.marked("by-own-path"));
}

/// `load` takes a plugin linked into the data directory as HUME's own code
/// too, in a run that may load nobody else's.
#[test]
fn a_restricted_script_loads_code_only_through_the_link_in_the_data_directory() {
    let mut s = scene();
    let plugin = made_folder(s.tmp.path(), "plugin");
    std::fs::write(
        plugin.join("code.scm"),
        "(log! 'warning \"linked code ran\")\n",
    )
    .unwrap();
    let link = s.path("own/data/linked");
    std::os::unix::fs::symlink(&plugin, &link).unwrap();
    let commands = [("load-link", &link), ("load-target", &plugin)].map(|(name, folder)| {
        format!(
            "(define-command! \"scene/{name}\" \"Load it.\" (lambda (pane) (load {})))\n",
            script_path(&folder.join("code.scm")),
        )
    });
    run(&mut s.ed, &s.tmp.path().join("config"), &commands.concat());
    s.view("untrusted/b.txt");
    let runs = |s: &Scene| {
        let log = log_at(&s.ed, Severity::Warning);
        log.iter().filter(|w| w.contains("linked code ran")).count()
    };

    s.call("load-target");
    assert_eq!(runs(&s), 0);
    assert!(s.refusals().iter().any(|r| r.contains("load: refused")));
    s.call("load-link");
    assert_eq!(runs(&s), 1);
}

impl Scene {
    /// Makes `untrusted/` the working directory.
    fn work_in_the_untrusted_folder(&mut self) {
        let untrusted = self.path("untrusted");
        self.ed.state.set_cwd(&untrusted).unwrap();
    }

    /// Pipes the selection, as the user does with `|`, through a command
    /// that leaves the mark `piped` and prints `y`.
    fn pipe_leaving_a_mark(&mut self) {
        let bin = self.path("bin");
        self.ed.feed_key(key('|'));
        type_cmd(
            &mut self.ed,
            &format!("{}/mark piped; printf y", bin.display()),
        );
        self.wait_for_the_pipe();
    }

    fn wait_for_the_pipe(&mut self) {
        let bid = self.ed.focused_buffer_id();
        drain_until(&mut self.ed, |ed| !busy(ed, bid));
    }
}

#[test]
fn a_script_opens_the_pipe_prompt_only_in_a_trusted_working_directory() {
    let mut s = scene_with_program();
    s.view("trusted/a.txt");
    s.call("pipe-as-key");
    assert!(s.ed.state.input.minibuf().is_some(), "sanity: it opens");
    s.ed.feed_key(key_esc());

    s.work_in_the_untrusted_folder();
    s.call("pipe-as-key");
    assert!(s.ed.state.input.minibuf().is_none());
    let [refusal] = s.refusals().try_into().expect("one refusal");
    assert!(
        refusal.contains("pipe: refused: no program runs in"),
        "{refusal}"
    );
}

#[test]
fn a_restricted_script_opens_no_pipe_prompt() {
    let mut s = scene_with_program();
    s.view("untrusted/b.txt");
    s.call("pipe-as-key");
    assert!(s.ed.state.input.minibuf().is_none());
    assert!(refused(&s.ed, "pipe"), "{:?}", s.refusals());
}

/// The shell command is the user's, typed earlier. The directory it would
/// start in now is not one a script may start a program in.
#[test]
fn a_pipe_a_script_repeats_runs_only_in_a_trusted_working_directory() {
    let mut s = scene_with_program();
    s.view("trusted/a.txt");
    s.pipe_leaving_a_mark();
    assert!(s.marked("piped"), "sanity: the pipe leaves its mark");

    s.call("repeat-as-key");
    s.wait_for_the_pipe();
    assert!(s.marked("piped"), "sanity: a script repeats it when let");

    s.work_in_the_untrusted_folder();
    let before = text(&s.ed);
    s.call("repeat-as-key");
    s.wait_for_the_pipe();
    assert!(!s.marked("piped"));
    assert_eq!(text(&s.ed), before);
    let [refusal] = s.refusals().try_into().expect("one refusal");
    assert!(
        refusal.contains("pipe: refused: no program runs in"),
        "{refusal}"
    );

    s.ed.feed_key(key('.'));
    s.wait_for_the_pipe();
    assert!(s.marked("piped"), "the user's own repeat is the user's");
}

/// The pipe is the step that reaches outside, so it is what is refused.
#[test]
fn a_pipe_a_restricted_script_repeats_is_refused_where_it_starts() {
    let mut s = scene_with_program();
    s.view("trusted/a.txt");
    s.pipe_leaving_a_mark();
    assert!(s.marked("piped"), "sanity: the pipe leaves its mark");

    s.view("untrusted/b.txt");
    let before = text(&s.ed);
    s.call("repeat-as-key");
    s.wait_for_the_pipe();

    assert!(!s.marked("piped"));
    assert_eq!(text(&s.ed), before);
    assert!(refused(&s.ed, "pipe"), "{:?}", s.refusals());
}

#[test]
fn a_script_repeats_an_edit_in_an_untrusted_working_directory() {
    let mut s = scene_with_program();
    s.view("trusted/a.txt");
    s.ed.feed_key(key('d'));
    assert_eq!(text(&s.ed), "ext\n", "sanity: d deletes the selection");

    s.work_in_the_untrusted_folder();
    s.call("repeat-as-key");
    assert_eq!(text(&s.ed), "xt\n");
    assert_eq!(s.refusals(), Vec::<String>::new());
}

/// Startup sets HUME up the same whatever file is opened first: `init.scm`
/// runs whole, its file changes included, and every core plugin loads, the
/// ones the first file's events activate too.
#[test]
fn init_and_every_core_plugin_load_when_the_first_file_is_in_an_untrusted_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = canonical(tmp.path());
    for folder in ["config", "data", "state", "project"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let file = root.join("project/a.md");
    std::fs::write(&file, "# A\n").unwrap();
    let ran = root.join("project/init-ran");
    let init = format!(
        "{}(write-file! \"{}\" \"x\")\n\
         (define-command! \"after-init\" \"Do nothing.\" (lambda (pane) #t))",
        core_plugins_init(),
        ran.display()
    );
    std::fs::write(root.join("config/init.scm"), init).unwrap();
    let dirs = Dirs {
        config: Some(root.join("config")),
        data: Some(root.join("data")),
        state: Some(root.join("state")),
        runtime: Some(repo_runtime_dir()),
        ..process_dirs()
    };
    let project = AbsolutePath::rooted(root.join("project"));

    let mut ed = start_headless(&[file], &project, dirs, crate::cli::ConfigSource::Default);
    ed.settle();

    assert!(ran.exists(), "init.scm's own file change was refused");
    assert_eq!(error_log(&ed), Vec::<String>::new());
    assert!(ed.state.config.registry.mappable("after-init").is_ok());
    let stubs = ed.state.config.registry.lazy_stubs();
    let status = ed.scripting.as_ref().unwrap().lazy_status_string(&stubs);
    assert!(!status.contains("failed"), "{status}");
    for plugin in CORE_PLUGINS {
        assert!(
            status.contains(&format!("core:{plugin}")),
            "{plugin} in {status}"
        );
    }
}

/// A program refused in the background ends as one that failed to start:
/// its callback runs once, with the refusal as what the program said, and
/// a job dropped first never calls back.
#[test]
fn a_background_program_refused_answers_its_callback_once_with_the_refusal() {
    let mut s = scene_with_program();
    let said = |s: &Scene| -> Vec<String> {
        warning_log(&s.ed)
            .into_iter()
            .filter(|warning| warning.starts_with("program said: "))
            .collect()
    };
    s.view("untrusted/b.txt");

    s.call("async-cancelled");
    assert_eq!(said(&s), Vec::<String>::new());

    s.call("async");
    let answers = said(&s);
    let [answer] = answers.as_slice() else {
        panic!("expected one answer, found {answers:?}");
    };
    assert!(answer.contains("spawn-async!: refused"), "{answer}");
    assert!(!s.marked("async"));
}
