//! What a folder being trusted, or not, lets a script do.

use std::time::Duration;

use hume_platform::dirs::Dirs;

use super::*;
use crate::editor::event::EditorEvent;
use crate::editor::trust::FolderTrust;

/// An editor whose user has trusted nothing, with a config, data, runtime
/// and state directory of its own under `tmp`.
fn untrusting(tmp: &std::path::Path) -> Editor {
    let mut ed = editor_from("-[h]>ello\n");
    let own = |name: &str| {
        let dir = tmp.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Some(dir)
    };
    ed.state.dirs = Dirs {
        config: own("config"),
        data: own("data"),
        runtime: own("runtime"),
        state: own("state"),
        ..Dirs::none()
    };
    ed.state.trust = FolderTrust::default();
    ed
}

#[test]
fn the_folders_hume_runs_its_own_code_from_are_trusted() {
    let tmp = tempfile::tempdir().unwrap();
    let ed = untrusting(tmp.path());
    for own in [
        "config",
        "data/plugins/user/x",
        "runtime/plugins/core/stdlib",
    ] {
        assert!(
            ed.state.runs_code_from(&made_folder(tmp.path(), own)),
            "{own}"
        );
    }
    for other in ["state", "project"] {
        assert!(
            !ed.state.runs_code_from(&made_folder(tmp.path(), other)),
            "{other}"
        );
    }
}

/// `--config` can name a file outside the config directory. Its folder
/// holds the user's own code, local plugins and language scripts included,
/// down to a git repository, which is another author's code wherever the
/// config file sits.
#[test]
fn the_folder_of_the_config_file_in_use_is_trusted_down_to_a_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let elsewhere = made_folder(tmp.path(), "elsewhere");
    assert!(!ed.state.runs_code_from(&elsewhere));
    let cloned = made_folder(tmp.path(), "elsewhere/cloned");
    make_repository(&cloned);

    ed.state.own_config_file(&elsewhere.join("init.scm"));
    for own in ["elsewhere", "elsewhere/languages"] {
        assert!(
            ed.state.runs_code_from(&made_folder(tmp.path(), own)),
            "{own}"
        );
    }
    for other in ["elsewhere/cloned", "elsewhere/cloned/src"] {
        assert!(
            !ed.state.runs_code_from(&made_folder(tmp.path(), other)),
            "{other}"
        );
    }
}

/// A repository around the config file's folder leaves the folder own.
#[test]
fn the_folder_of_a_config_file_inside_a_repository_is_trusted() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let dotfiles = made_folder(tmp.path(), "dotfiles");
    make_repository(&dotfiles);
    let config = made_folder(tmp.path(), "dotfiles/hume");

    ed.state.own_config_file(&config.join("init.scm"));
    assert!(
        ed.state
            .runs_code_from(&made_folder(tmp.path(), "dotfiles/hume/languages"))
    );
    assert!(!ed.state.runs_code_from(&dotfiles));
}

/// With no file to go by, `:trust` answers for the repository the working
/// directory is in, which is where the answer counts.
#[test]
fn trust_with_no_file_answers_for_the_repository_around_the_working_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let project = made_folder(tmp.path(), "project");
    make_repository(&project);
    let inside = made_folder(tmp.path(), "project/src");
    ed.state.cwd = inside.clone();

    ed.execute_typed("trust", None).unwrap();

    assert!(ed.state.runs_code_from(&inside));
    assert!(ed.state.runs_code_from(&project));
}

/// Another HUME can trust a folder while this one is in the background.
#[test]
fn an_answer_saved_elsewhere_counts_once_focus_returns() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let project = made_folder(tmp.path(), "project");
    assert!(!ed.state.runs_code_from(&project));

    crate::editor::trust::save_trusted(&tmp.path().join("state"), &project);
    ed.state.queue_event(EditorEvent::OnFocusGained);
    ed.settle();

    assert!(ed.state.runs_code_from(&project));
}

/// `:trust` with no folder named answers for the file the buffer holds
/// now, not for one it was asked about before it was saved elsewhere.
#[test]
fn trust_with_no_folder_named_answers_for_the_file_the_buffer_holds_now() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let old = made_folder(tmp.path(), "old");
    make_repository(&old);
    std::fs::write(old.join("a.txt"), "text\n").unwrap();
    let new = made_folder(tmp.path(), "new");
    ed.execute_typed("e", Some(old.join("a.txt").to_str().unwrap()))
        .unwrap();
    let bid = ed.focused_buffer_id();
    ed.state.ask_trust(bid);

    let saved_as = new.join("a.txt");
    ed.execute_typed("write", Some(saved_as.to_str().unwrap()))
        .unwrap();
    ed.settle();
    ed.execute_typed("trust", None).unwrap();

    assert!(ed.state.runs_code_from(&new));
    assert!(!ed.state.runs_code_from(&old));
}

/// The folder of a config file is HUME's own only where `:trust` could
/// answer: not the home directory, which holds everything the user has.
#[test]
fn the_folder_of_a_config_file_in_the_home_directory_is_not_humes_own() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let home = made_folder(tmp.path(), "home");
    ed.state.dirs.home = Some(home.to_path_buf());
    let downloads = made_folder(tmp.path(), "home/downloads");

    ed.state.own_config_file(&home.join("init.scm"));

    assert!(!ed.state.runs_code_from(&downloads));
    let shown = hume_platform::path::display_form(&home);
    let warnings = warning_log(&ed);
    assert!(
        warnings.iter().any(|warning| warning.contains(&*shown)),
        "{warnings:?}"
    );

    let dotfiles = made_folder(tmp.path(), "home/dotfiles");
    ed.state.own_config_file(&dotfiles.join("init.scm"));
    assert!(ed.state.runs_code_from(&dotfiles));
    assert!(!ed.state.runs_code_from(&downloads));
}

/// A repository that holds the home directory is the user's own and takes
/// no answer, so `:trust` in a folder of it answers for that folder.
#[test]
fn trust_inside_a_repository_that_holds_the_home_directory_answers_for_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let home = made_folder(tmp.path(), "home");
    make_repository(&home);
    ed.state.dirs.home = Some(home.to_path_buf());
    let work = made_folder(tmp.path(), "home/work");
    let other = made_folder(tmp.path(), "home/other");
    ed.state.cwd = work.clone();

    ed.execute_typed("trust", None).unwrap();

    assert!(ed.state.runs_code_from(&work));
    assert!(!ed.state.runs_code_from(&other));
}

/// Asking about a buffer tells the user only where an answer is missing
/// and counts: for a file in a repository nobody answered for.
#[test]
fn asking_about_a_buffer_names_only_an_unanswered_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let named = |ed: &Editor| {
        warning_log(ed)
            .into_iter()
            .filter(|warning| warning.contains(":trust"))
            .count()
    };
    let scratch = ed.focused_buffer_id();
    ed.state.ask_trust(scratch);
    ed.settle();
    assert_eq!(named(&ed), 0, "a buffer with no file");

    let plain = made_folder(tmp.path(), "plain");
    let repository = made_folder(tmp.path(), "repository");
    make_repository(&repository);
    for (dir, names) in [(&plain, 0), (&repository, 1)] {
        let file = dir.join("a.txt");
        std::fs::write(&file, "text\n").unwrap();
        ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
        let bid = ed.focused_buffer_id();
        ed.state.ask_trust(bid);
        ed.settle();
        assert_eq!(named(&ed), names, "{}", dir.display());
    }
}

/// A buffer asks until the user is told what it waits for. A settle with
/// nothing new to tell then has no folder to look up for it.
#[test]
fn a_buffer_stops_asking_once_its_folder_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let named = |ed: &Editor| {
        warning_log(ed)
            .into_iter()
            .filter(|warning| warning.contains(":trust"))
            .count()
    };
    let repository = made_folder(tmp.path(), "repository");
    make_repository(&repository);
    let file = repository.join("a.txt");
    std::fs::write(&file, "text\n").unwrap();
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    let bid = ed.focused_buffer_id();

    ed.state.ask_trust(bid);
    assert!(ed.state.trust.asks(bid));
    ed.settle();
    assert!(!ed.state.trust.asks(bid));
    assert_eq!(named(&ed), 1);

    ed.settle();
    assert_eq!(named(&ed), 1);
}

/// When focus returns another HUME may have changed an answer. The folders
/// an open file is in are read again, and the rest when next asked about.
#[test]
fn focus_gain_reads_again_only_the_folders_in_use() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let (open, idle) = (
        made_folder(tmp.path(), "open"),
        made_folder(tmp.path(), "idle"),
    );
    let file = open.join("a.txt");
    std::fs::write(&file, "text\n").unwrap();
    ed.execute_typed("e", Some(file.to_str().unwrap())).unwrap();
    for asked in [&open, &idle] {
        assert!(!ed.state.runs_code_from(asked));
        assert!(ed.state.trust.judged(asked));
    }

    assert!(!ed.state.answers_changed_elsewhere());

    assert!(ed.state.trust.judged(&open));
    assert!(!ed.state.trust.judged(&idle));
}

// ── A scene of commands that reach outside the editor ────────────────────────

/// An editor whose user trusts `trusted/` and not `untrusted/`, started in
/// `trusted/`, with a file in each and commands that reach outside the
/// editor. Each command leaves the file `marks/<what>` when it is let.
pub(in crate::editor::tests) struct Scene {
    pub(in crate::editor::tests) ed: Editor,
    pub(in crate::editor::tests) tmp: tempfile::TempDir,
}

/// The commands of a [`Scene`], with `ROOT` for the scene's folder and
/// `MARKS` for the marks folder, each a string literal.
const COMMANDS: &str = r#"
(define (mark what) (write-file! (path-join MARKS what) "x"))
(define-command! "scene/write" "Write a file." (lambda (pane) (mark "write")))
(define-command! "scene/save" "Save the buffer." (lambda (pane) (call! "buffer-write" pane)))
(define-command! "scene/save-as-key" "Save the buffer as a key would."
  (lambda (pane) (run-command-as-key! pane "buffer-write")))
(define-command! "scene/pipe-as-key" "Open the pipe prompt as a key would."
  (lambda (pane) (run-command-as-key! pane "pipe")))
(define-command! "scene/repeat-as-key" "Repeat the last change as a key would."
  (lambda (pane) (run-command-as-key! pane "repeat-last-action")))
(define-command! "scene/set-shell" "Set the shell."
  (lambda (pane) (set-option! "shell" '("scene-shell" "-c"))))
(define-command! "scene/register-server" "Register a language server."
  (lambda (pane) (register-lsp-server! "scene-server" #:command "scene-server")))
(define-command! "scene/set-indent" "Set this buffer's indent width."
  (lambda (pane) (set-buffer-option! (pane-buffer pane) "indent-width" 7)))
(define-command! "scene/cd" "Move the working directory."
  (lambda (pane) (set-cwd! MARKS)))
(define-command! "scene/later" "Write a file soon."
  (lambda (pane) (after! 10 (lambda () (mark "later")))))
(define-command! "scene/swallow" "Write a file and hide the failure."
  (lambda (pane) (guard (e (#t #f)) (mark "swallow"))))
(define-command! "scene/port" "Write a file through a port."
  (lambda (pane) (call-with-output-file (path-join MARKS "port") (lambda (port) (write 1 port)))))
(define-command! "scene/delete" "Delete a file."
  (lambda (pane) (delete-file (path-join MARKS "victim"))))
(define-command! "scene/load" "Load a project's code."
  (lambda (pane) (load (path-join ROOT "trusted" "code.scm"))))
(define-command! "scene/load-own" "Load code from HUME's data directory."
  (lambda (pane) (load (path-join ROOT "own" "data" "code.scm"))))
(define-command! "scene/load-beside" "Load code beside the config file."
  (lambda (pane) (load (path-join ROOT "elsewhere" "code.scm"))))
(register-hook! 'on-buffer-open
  (lambda (buffer) (mark (string-append "opened-" (buffer-name buffer)))))
(register-hook! 'on-before-buffer-save
  (lambda (pane) (mark (string-append "saving-" (buffer-name (pane-buffer pane))))))
"#;

pub(in crate::editor::tests) fn scene() -> Scene {
    let tmp = tempfile::tempdir().unwrap();
    for folder in ["trusted", "untrusted", "marks", "config", "own/data/notes"] {
        std::fs::create_dir_all(tmp.path().join(folder)).unwrap();
    }
    let root = canonical(tmp.path());
    for file in ["trusted/a.txt", "untrusted/b.txt", "own/data/notes/c.txt"] {
        std::fs::write(root.join(file), "text\n").unwrap();
    }
    let mut ed = editor_from("-[x]>\n");
    ed.state.dirs = Dirs {
        data: Some(root.join("own/data")),
        ..process_dirs()
    };
    ed.state.trust = FolderTrust::default();
    let trusted = canonical(&root.join("trusted"));
    ed.state.trust.trust_in_test(&trusted);
    ed.state.set_cwd(&trusted).unwrap();
    ed.state.clock.hold();
    for (code, says) in [("trusted", "project"), ("own/data", "own")] {
        let source = format!("(log! 'warning \"{says} code ran\")\n");
        std::fs::write(root.join(code).join("code.scm"), source).unwrap();
    }
    let commands = COMMANDS
        .replace("MARKS", &script_path(&root.join("marks")))
        .replace("ROOT", &script_path(&root));
    // The folder of the file that defines them is the user's own code.
    run(&mut ed, &tmp.path().join("config"), &commands);
    Scene { ed, tmp }
}

impl Scene {
    /// `relative` under the scene's folder, which need not exist.
    pub(in crate::editor::tests) fn path(&self, relative: &str) -> AbsolutePath {
        let root = canonical(self.tmp.path());
        AbsolutePath::from_path(std::path::Path::new(relative), &root).unwrap()
    }

    /// Opens and focuses `relative`.
    pub(in crate::editor::tests) fn view(&mut self, relative: &str) -> BufferId {
        let path = self.path(relative);
        view_file(&mut self.ed, &path);
        self.ed.focused_buffer_id()
    }

    /// Whether `what` left its mark, which is then removed.
    pub(in crate::editor::tests) fn marked(&self, what: &str) -> bool {
        std::fs::remove_file(self.path("marks").join(what)).is_ok()
    }

    /// Runs the scene's command `name` and everything it leaves to run at
    /// once.
    pub(in crate::editor::tests) fn call(&mut self, name: &str) {
        call(&mut self.ed, &format!("scene/{name}"));
        self.ed.settle();
    }

    /// Lets the timers set so far come due and run.
    pub(in crate::editor::tests) fn pass_timers(&mut self) {
        self.ed.state.clock.advance(Duration::from_millis(50));
        self.ed.settle();
    }

    /// The warnings logged that refuse something.
    pub(in crate::editor::tests) fn refusals(&self) -> Vec<String> {
        refusals(&self.ed)
    }
}

#[test]
fn a_script_changes_files_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    for (file, let_through) in [("trusted/a.txt", true), ("untrusted/b.txt", false)] {
        s.view(file);
        s.call("write");
        assert_eq!(s.marked("write"), let_through, "viewing {file}");
    }
}

#[test]
fn a_refusal_is_logged_naming_the_call_and_the_folder_even_when_the_script_hides_it() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    s.call("swallow");
    assert!(!s.marked("swallow"));
    let refusals = s.refusals();
    let [refusal] = refusals.as_slice() else {
        panic!("expected one refusal, found {refusals:?}");
    };
    let folder = hume_platform::path::display_form(&s.path("untrusted"));
    assert!(
        refusal.contains("write-file!") && refusal.contains(&folder) && refusal.contains(":trust"),
        "{refusal}"
    );

    s.call("swallow");
    assert_eq!(s.refusals().len(), 1, "a repeated refusal is named once");
}

impl Scene {
    fn shell(&self) -> Vec<String> {
        self.ed.state.settings.shell.words()
    }

    fn server_registered(&self) -> bool {
        self.ed
            .state
            .lsp
            .registered_command_for_test("scene-server")
            .is_some()
    }
}

/// The shell is the program the user's next `|` runs.
#[test]
fn a_script_sets_a_global_option_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    let default = s.shell();
    s.view("untrusted/b.txt");
    s.call("set-shell");
    assert_eq!(s.shell(), default);
    assert!(refused(&s.ed, "set-option!"), "{:?}", s.refusals());

    s.view("trusted/a.txt");
    s.call("set-shell");
    assert_eq!(s.shell(), ["scene-shell", "-c"]);
}

/// A registered server starts later, for a file in a trusted folder.
#[test]
fn a_script_registers_a_language_server_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    s.call("register-server");
    assert!(!s.server_registered());
    assert!(refused(&s.ed, "register-lsp-server!"), "{:?}", s.refusals());

    s.view("trusted/a.txt");
    s.call("register-server");
    assert!(s.server_registered());
}

#[test]
fn the_user_sets_a_global_option_by_hand_whatever_is_in_view() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    type_cmd_event(&mut s.ed, ":set global shell=scene-shell -c");
    assert_eq!(s.shell(), ["scene-shell", "-c"]);
}

/// No option of a buffer names a program or a path.
#[test]
fn a_restricted_script_still_sets_an_option_of_a_buffer() {
    let mut s = scene();
    let bid = s.view("untrusted/b.txt");
    s.call("set-indent");
    assert_eq!(s.ed.state.buffers.get(bid).overrides.indent_width, Some(7));
}

/// The working directory is where the user's own next `|` starts.
#[test]
fn a_script_moves_the_working_directory_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    let (started_in, marks) = (s.ed.state.cwd.clone(), s.path("marks"));
    s.view("untrusted/b.txt");
    s.call("cd");
    assert_eq!(s.ed.state.cwd, started_in);
    assert!(refused(&s.ed, "set-cwd!"), "{:?}", s.refusals());

    s.view("trusted/a.txt");
    s.call("cd");
    assert_eq!(s.ed.state.cwd, marks);
}

#[test]
fn the_user_moves_the_working_directory_by_hand_whatever_is_in_view() {
    let mut s = scene();
    let marks = s.path("marks");
    s.view("untrusted/b.txt");
    type_cmd_event(&mut s.ed, &format!(":cd {}", marks.display()));
    assert_eq!(s.ed.state.cwd, marks);
}

#[test]
fn a_buffer_with_no_file_restricts_nothing() {
    let mut s = scene();
    s.call("write");
    assert!(s.marked("write"));
}

#[test]
fn a_file_in_one_of_humes_own_folders_restricts_nothing() {
    let mut s = scene();
    s.view("own/data/notes/c.txt");
    s.call("write");
    assert!(s.marked("write"));
}

/// A file opened without being shown, as several files named on the command
/// line are: its hooks run while another file is in view.
#[test]
fn a_hook_about_an_untrusted_file_is_restricted_while_a_trusted_one_is_in_view() {
    let mut s = scene();
    s.view("trusted/a.txt");
    assert!(s.marked("opened-a.txt"), "sanity: the hook marks an open");

    let unfocused = s.path("untrusted/b.txt");
    s.ed.open_extra_file(&unfocused).expect("the file opens");
    s.ed.settle();
    assert!(!s.marked("opened-b.txt"));
}

/// A close is about the file that was closed, whose buffer is gone by the
/// time its hooks run.
#[test]
fn a_hook_about_a_closed_untrusted_file_is_restricted_while_a_trusted_one_is_in_view() {
    use crate::editor::buffer::lifecycle::close_buffer_and_notify;
    use hume_core::OnUnsaved;

    let mut s = scene();
    let config = s.tmp.path().join("config");
    let on_close = r#"(register-hook! 'on-buffer-close (lambda (buffer) (mark "closed")))"#;
    run(&mut s.ed, &config, on_close);
    s.view("trusted/a.txt");
    for (file, let_through) in [("trusted/other.txt", true), ("untrusted/b.txt", false)] {
        let path = s.path(file);
        std::fs::write(&path, "text\n").unwrap();
        let unfocused = s.ed.open_extra_file(&path).expect("the file opens");
        s.ed.settle();
        close_buffer_and_notify(
            &mut s.ed.view,
            &mut s.ed.state,
            unfocused,
            OnUnsaved::Refuse,
        )
        .expect("an unchanged buffer closes");
        s.ed.settle();
        assert_eq!(s.marked("closed"), let_through, "{file}");
    }
}

/// A scene whose `on-buffer-open` hook asks for the key command `command`
/// at the focused pane, and whose `on-paste` handler leaves the mark
/// `paste`.
fn scene_asking_for_key(command: &str) -> Scene {
    let mut s = scene();
    let source = format!(
        r#"(register-hook! 'on-paste
             (lambda (pane pasted previous) (mark "paste") #f))
           (register-hook! 'on-buffer-open
             (lambda (buffer) (run-command-as-key! (focused-pane) "{command}")))"#
    );
    let config = s.tmp.path().join("config");
    run(&mut s.ed, &config, &source);
    s
}

/// The hook of a file opened without being shown runs while another file is
/// in view, and so does the key it asks for.
#[test]
fn a_key_a_restricted_script_asks_for_runs_its_script_command_restricted() {
    let mut s = scene_asking_for_key("scene/write");
    s.view("trusted/a.txt");
    assert!(s.marked("write"), "sanity: the key writes when let");

    let unfocused = s.path("untrusted/b.txt");
    s.ed.open_extra_file(&unfocused).expect("the file opens");
    s.ed.settle();
    assert!(!s.marked("write"));
}

#[test]
fn a_key_a_restricted_script_asks_for_runs_its_paste_handlers_restricted() {
    let mut s = scene_asking_for_key("paste-after");
    seed_ring(&mut s.ed, &["pasted"]);
    s.view("trusted/a.txt");
    assert!(s.marked("paste"), "sanity: the handler writes when let");

    let unfocused = s.path("untrusted/b.txt");
    s.ed.open_extra_file(&unfocused).expect("the file opens");
    s.ed.settle();
    assert!(!s.marked("paste"));
}

#[test]
fn work_scheduled_while_restricted_stays_restricted_when_a_trusted_file_is_in_view() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    s.call("later");
    s.view("trusted/a.txt");
    s.pass_timers();
    assert!(!s.marked("later"));
}

#[test]
fn work_scheduled_while_restricted_is_let_once_its_folder_is_trusted() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    s.call("later");
    type_cmd_event(&mut s.ed, ":trust");
    s.pass_timers();
    assert!(s.marked("later"));
}

/// Work whose folder was trusted since is judged as work nothing marked: by
/// the file in view when it runs.
#[test]
fn work_whose_folder_was_trusted_since_is_restricted_by_another_untrusted_file_in_view() {
    let mut s = scene();
    std::fs::create_dir(s.path("other")).unwrap();
    std::fs::write(s.path("other/c.txt"), "text\n").unwrap();
    s.view("untrusted/b.txt");
    s.call("later");
    type_cmd_event(&mut s.ed, ":trust");
    s.view("other/c.txt");
    s.pass_timers();
    assert!(!s.marked("later"));
}

#[test]
fn work_scheduled_while_trusted_is_restricted_when_an_untrusted_file_is_in_view() {
    let mut s = scene();
    s.view("trusted/a.txt");
    s.call("later");
    s.pass_timers();
    assert!(s.marked("later"), "sanity: the timer writes when let");

    s.call("later");
    s.view("untrusted/b.txt");
    s.pass_timers();
    assert!(!s.marked("later"));
}

#[test]
fn a_script_saves_a_buffer_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    for (file, saved) in [("trusted/a.txt", true), ("untrusted/b.txt", false)] {
        for command in ["save", "save-as-key"] {
            s.view(file);
            for ch in "iX".chars() {
                s.ed.feed_key(key(ch));
            }
            s.ed.feed_key(key_esc());
            s.call(command);
            let on_disk = std::fs::read_to_string(s.path(file)).unwrap();
            assert_eq!(on_disk.starts_with('X'), saved, "{command} viewing {file}");
            // The next round starts from what is on disk.
            std::fs::write(s.path(file), "text\n").unwrap();
            type_cmd_event(&mut s.ed, ":e!");
        }
    }
}

#[test]
fn trusting_the_folder_lifts_the_restriction_and_untrusting_it_brings_it_back() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    s.call("write");
    assert!(!s.marked("write"));

    type_cmd_event(&mut s.ed, ":trust");
    s.call("write");
    assert!(s.marked("write"));

    type_cmd_event(&mut s.ed, ":untrust");
    s.call("write");
    assert!(!s.marked("write"));
    assert_eq!(s.refusals().len(), 2, "the refusal is named again");
}

#[test]
fn a_script_writes_and_deletes_through_scheme_ports_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    for (file, let_through) in [("trusted/a.txt", true), ("untrusted/b.txt", false)] {
        s.view(file);
        s.call("port");
        assert_eq!(s.marked("port"), let_through, "a port, viewing {file}");

        let victim = s.path("marks/victim");
        std::fs::write(&victim, "").unwrap();
        s.call("delete");
        assert_eq!(!victim.exists(), let_through, "a delete, viewing {file}");
    }
    let refusals = s.refusals();
    assert!(
        refusals.iter().any(|r| r.contains("a file change")),
        "{refusals:?}"
    );
}

#[test]
fn a_script_loads_code_from_outside_humes_folders_only_while_a_trusted_file_is_in_view() {
    let mut s = scene();
    let ran = |s: &Scene, whose: &str| {
        warning_log(&s.ed)
            .iter()
            .filter(|warning| **warning == format!("{whose} code ran"))
            .count()
    };
    s.view("trusted/a.txt");
    s.call("load");
    assert_eq!(ran(&s, "project"), 1);

    s.view("untrusted/b.txt");
    s.call("load");
    assert_eq!(ran(&s, "project"), 1, "refused while restricted");
    s.call("load-own");
    assert_eq!(
        ran(&s, "own"),
        1,
        "HUME's own code loads whatever is in view"
    );
}

/// A save of every buffer reaches an untrusted file's handlers while a
/// trusted file is in view.
#[test]
fn a_before_save_handler_for_an_untrusted_buffer_is_restricted_while_a_trusted_one_is_in_view() {
    let mut s = scene();
    for file in ["untrusted/b.txt", "trusted/a.txt"] {
        s.view(file);
        call(&mut s.ed, "delete");
    }

    type_cmd(&mut s.ed, ":wa");
    s.ed.settle();

    assert!(s.marked("saving-a.txt"), "sanity: the handler marks a save");
    assert!(!s.marked("saving-b.txt"));
}

/// The folder of the config file in use is HUME's own, wherever `--config`
/// put it: a restricted script still loads the code beside it.
#[test]
fn a_restricted_script_loads_the_code_beside_the_config_file_in_use() {
    let mut s = scene();
    let beside = s.path("elsewhere");
    std::fs::create_dir(&beside).unwrap();
    let code = "(log! 'warning \"config code ran\")\n";
    std::fs::write(beside.join("code.scm"), code).unwrap();
    s.view("untrusted/b.txt");
    let loads_refused = |s: &Scene| {
        s.refusals()
            .iter()
            .filter(|refusal| refusal.contains("load: refused"))
            .count()
    };

    s.call("load-beside");
    assert_eq!(loads_refused(&s), 1, "sanity: not yet HUME's own folder");

    s.ed.state.own_config_file(&beside.join("init.scm"));
    s.call("load-beside");
    assert!(warning_log(&s.ed).contains(&"config code ran".to_owned()));
    assert_eq!(loads_refused(&s), 1);
}

/// A repeat is checked step by step, as the change it repeats was: a
/// restricted script repeats an edit that reaches nothing outside.
#[test]
fn a_restricted_script_repeats_a_plain_edit() {
    let mut s = scene();
    s.view("untrusted/b.txt");
    s.ed.feed_key(key('d'));
    assert_eq!(text(&s.ed), "ext\n", "sanity: d deletes the selection");

    s.call("repeat-as-key");

    assert_eq!(text(&s.ed), "xt\n");
    let refused: Vec<String> = s
        .refusals()
        .into_iter()
        .filter(|refusal| refusal.contains("repeat-last-action"))
        .collect();
    assert_eq!(refused, Vec::<String>::new());
}

/// Inside a repository only the answer on its root counts, so a damaged
/// answer file left for a folder below it changes nothing and is no error.
#[test]
fn a_damaged_answer_below_a_trusted_repositorys_root_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = untrusting(tmp.path());
    let state = tmp.path().join("state");
    let project = made_folder(tmp.path(), "project");
    make_repository(&project);
    let inside = made_folder(tmp.path(), "project/src");
    crate::editor::trust::save_trusted(&state, &project);
    crate::editor::trust::save_unreadable(&state, &inside);

    assert!(ed.state.runs_code_from(&inside));
    ed.name_untrusted_folder();
    let reported: Vec<String> = warning_log(&ed)
        .into_iter()
        .filter(|warning| warning.starts_with("folder trust:"))
        .collect();
    assert_eq!(reported, Vec::<String>::new());
}

/// The focused pane decides: an untrusted file shown in another pane does
/// not restrict what runs for the trusted file the user is working on.
#[test]
fn an_untrusted_file_in_an_unfocused_pane_restricts_nothing() {
    let mut s = scene();
    let untrusted = s.view("untrusted/b.txt");
    let trusted = s.path("trusted/a.txt");
    s.ed.execute_typed("vsplit", Some(trusted.to_str().unwrap()))
        .unwrap();
    s.ed.settle();
    let shown = s.ed.state.buffer_panes(&s.ed.view, untrusted).count();
    assert_eq!(shown, 1, "sanity: the untrusted file is still shown");
    assert_ne!(s.ed.focused_buffer_id(), untrusted);

    s.call("write");

    assert!(s.marked("write"));
}
