//! No server starts for a file until the user trusts its folder.

use std::path::Path;

use hume_platform::dirs::Dirs;
use hume_platform::path::display_form;

use super::rig::{LspRig, RigSpec, answering};
use super::*;
use crate::editor::buffer::{EditorView, ViewLabel};
use crate::editor::event::EditorEvent;
use crate::editor::trust::FolderTrust;

/// A `rust-analyzer` rig on `src/main.rs` in a repository, whose user has
/// answered nothing yet.
fn unanswered(tmp: &Path) -> LspRig {
    unanswered_by(tmp, FolderTrust::default())
}

/// [`unanswered`], for a user who has answered `trust` about other folders.
fn unanswered_by(tmp: &Path, trust: FolderTrust) -> LspRig {
    make_repository(tmp);
    let spec = RigSpec {
        trust,
        ..RigSpec::rust("-[f]>n main() {}\n")
    };
    LspRig::drained(tmp, spec, answering(2))
}

fn servers_running(rig: &LspRig) -> usize {
    rig.ed.state.lsp.instance_count_for_test()
}

/// The warnings that name `:trust`.
fn trust_warnings(rig: &LspRig) -> Vec<String> {
    rig.warnings()
        .into_iter()
        .filter(|warning| warning.contains(":trust"))
        .collect()
}

/// The one warning that names `:trust`.
fn the_trust_warning(rig: &LspRig) -> String {
    let warnings = trust_warnings(rig);
    let [warning] = warnings.as_slice() else {
        panic!("expected one warning, found {warnings:?}");
    };
    warning.clone()
}

#[test]
fn opening_a_file_starts_no_server_and_names_its_folder_and_the_command() {
    let tmp = tempfile::tempdir().unwrap();
    let rig = unanswered(tmp.path());
    assert_eq!(servers_running(&rig), 0);
    let warning = the_trust_warning(&rig);
    assert!(warning.contains(&display_form(&rig.root)), "{warning}");
}

#[test]
fn the_warning_names_the_repository_around_a_nested_project() {
    let tmp = tempfile::tempdir().unwrap();
    make_repository(tmp.path());
    std::fs::create_dir_all(tmp.path().join("crates/a")).unwrap();
    std::fs::write(tmp.path().join("crates/a/Cargo.toml"), "").unwrap();
    let spec = RigSpec {
        trust: FolderTrust::default(),
        file: "crates/a/lib.rs",
        markers: &[],
        ..RigSpec::rust("-[f]>n main() {}\n")
    };
    let rig = LspRig::drained(tmp.path(), spec, answering(1));
    let warning = the_trust_warning(&rig);
    assert!(
        warning.ends_with(&display_form(&rig.root)),
        "the repository, not the crate in it: {warning}"
    );
}

#[test]
fn a_file_in_the_config_directory_gets_its_server_with_no_answer() {
    let tmp = tempfile::tempdir().unwrap();
    make_repository(tmp.path());
    let spec = RigSpec {
        trust: FolderTrust::default(),
        dirs: Dirs {
            config: Some(tmp.path().to_path_buf()),
            ..Dirs::none()
        },
        ..RigSpec::rust("-[f]>n main() {}\n")
    };
    let rig = LspRig::drained(tmp.path(), spec, answering(2));
    assert_eq!(rig.attached(), vec![rig.sid("rust-analyzer")]);
    assert_eq!(trust_warnings(&rig), Vec::<String>::new());
}

#[test]
fn an_answer_that_cannot_be_read_is_reported_once_and_starts_no_server() {
    let tmp = tempfile::tempdir().unwrap();
    let (state, work) = (tmp.path().join("state"), tmp.path().join("work"));
    make_repository(&work);
    crate::editor::trust::save_unreadable(&state, &canonical(&work));
    let spec = RigSpec {
        trust: FolderTrust::default(),
        dirs: Dirs {
            state: Some(state),
            ..Dirs::none()
        },
        ..RigSpec::rust("-[f]>n main() {}\n")
    };
    let mut rig = LspRig::drained(&work, spec, answering(2));
    rig.show_other_file();
    rig.ed.settle();

    assert_eq!(servers_running(&rig), 0);
    let unreadable: Vec<String> = rig
        .warnings()
        .into_iter()
        .filter(|warning| warning.starts_with("folder trust:"))
        .collect();
    let [warning] = unreadable.as_slice() else {
        panic!("expected one warning, found {unreadable:?}");
    };
    assert!(warning.contains(".trust"), "{warning}");
}

/// Another HUME can trust a folder while this one is in the background.
#[test]
fn an_answer_saved_elsewhere_starts_the_server_once_focus_returns() {
    let tmp = tempfile::tempdir().unwrap();
    let (state, work) = (tmp.path().join("state"), tmp.path().join("work"));
    make_repository(&work);
    let spec = RigSpec {
        trust: FolderTrust::default(),
        dirs: Dirs {
            state: Some(state.clone()),
            ..Dirs::none()
        },
        ..RigSpec::rust("-[f]>n main() {}\n")
    };
    let mut rig = LspRig::drained(&work, spec, answering(2));
    assert_eq!(servers_running(&rig), 0);

    crate::editor::trust::save_trusted(&state, &rig.root);
    rig.ed.state.queue_event(EditorEvent::OnFocusGained);
    rig.ed.settle();

    assert_eq!(rig.attached(), vec![rig.sid("rust-analyzer")]);
}

/// A `rust-analyzer` rig whose user trusts its repository, the server
/// running for `src/main.rs`.
fn trusting(tmp: &Path) -> LspRig {
    let mut trust = FolderTrust::default();
    trust.trust_in_test(&canonical(tmp));
    unanswered_by(tmp, trust)
}

/// Shows a file of `elsewhere`, a folder nobody answered for, so the
/// scripts run next are restricted.
fn view_untrusted_file(rig: &mut LspRig, elsewhere: &Path) {
    let notes = elsewhere.join("notes.txt");
    std::fs::write(&notes, "notes\n").unwrap();
    view_file(&mut rig.ed, &notes);
}

fn view_trusted_file(rig: &mut LspRig) {
    let main = rig.root.join("src/main.rs");
    view_file(&mut rig.ed, &main);
}

#[test]
fn a_script_restarts_a_server_only_while_a_trusted_file_is_in_view() {
    let (tmp, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut rig = trusting(tmp.path());
    let running = rig.sid("rust-analyzer");

    view_untrusted_file(&mut rig, elsewhere.path());
    rig.probe(r#"(lsp-restart! "rust-analyzer")"#);
    assert_eq!(rig.sid("rust-analyzer"), running);
    assert!(refused(&rig.ed, "lsp-restart!"), "{:?}", rig.warnings());

    view_trusted_file(&mut rig);
    rig.probe(r#"(lsp-restart! "rust-analyzer")"#);
    assert_ne!(rig.sid("rust-analyzer"), running);
}

/// The list decides which program starts for the next file of the language.
#[test]
fn a_script_sets_a_language_s_servers_only_while_a_trusted_file_is_in_view() {
    let (tmp, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut rig = trusting(tmp.path());
    let attached = rig.attached();
    assert_eq!(attached.len(), 1, "sanity: the server serves the file");

    view_untrusted_file(&mut rig, elsewhere.path());
    rig.probe(r#"(set-language-servers! "rust" '())"#);
    assert_eq!(rig.attached(), attached);
    assert!(
        refused(&rig.ed, "set-language-servers!"),
        "{:?}",
        rig.warnings()
    );

    view_trusted_file(&mut rig);
    rig.probe(r#"(set-language-servers! "rust" '())"#);
    assert_eq!(rig.attached(), vec![]);
}

/// `T` is a Normal-mode key: typed for the buffer, it must not trust.
#[test]
fn no_key_answers_for_a_folder() {
    for typed in ['T', 'y', 'N', 'V'] {
        let tmp = tempfile::tempdir().unwrap();
        let mut rig = unanswered(tmp.path());
        rig.ed.feed_event(key(typed));
        rig.ed.settle();
        assert_eq!(servers_running(&rig), 0, "{typed}");
        assert!(rig.ed.state.input.confirm().is_none(), "{typed}");
        let root = rig.root.clone();
        assert!(!rig.ed.state.runs_code_from(&root), "{typed}");
    }
}

#[test]
fn a_folder_is_named_once_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    rig.show_other_file();
    rig.ed.settle();
    assert_eq!(servers_running(&rig), 0);
    assert_eq!(trust_warnings(&rig).len(), 1);
}

#[test]
fn trusting_the_folder_starts_its_server() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    type_cmd_event(&mut rig.ed, ":trust");
    assert_eq!(rig.attached(), vec![rig.sid("rust-analyzer")]);
}

#[test]
fn untrust_stops_a_running_server_and_trust_starts_it_again() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    type_cmd_event(&mut rig.ed, ":trust");
    assert_eq!(servers_running(&rig), 1);

    type_cmd_event(&mut rig.ed, ":untrust");
    assert_eq!(rig.attached(), vec![]);
    assert_eq!(servers_running(&rig), 0);

    type_cmd_event(&mut rig.ed, ":trust");
    assert_eq!(rig.attached().len(), 1);
}

#[test]
fn untrusting_the_folder_that_was_trusted_leaves_it_with_no_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    type_cmd_event(&mut rig.ed, ":trust");
    type_cmd_event(&mut rig.ed, ":untrust");

    let root = rig.root.clone();
    assert!(!rig.ed.state.runs_code_from(&root));
    let file = rig.ed.focused_buffer_id();
    type_cmd_event(&mut rig.ed, ":trusted-folders");
    assert_eq!(rig.ed.focused_buffer_id(), file, "nothing left to list");
}

#[test]
fn trust_and_untrust_log_the_folder_as_a_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let root = display_form(&rig.root);
    for (command, verb) in [(":trust", "trusted"), (":untrust", "not trusted")] {
        let before = rig.warnings().len();
        type_cmd_event(&mut rig.ed, command);
        let logged = &rig.warnings()[before..];
        assert!(
            logged
                .iter()
                .any(|w| w.starts_with(verb) && w.ends_with(&root)),
            "{command}: {logged:?}"
        );
    }
}

#[test]
fn trusted_folders_shows_the_answers_in_a_view() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let file = rig.ed.focused_buffer_id();

    type_cmd_event(&mut rig.ed, ":trusted-folders");
    assert_eq!(rig.ed.focused_buffer_id(), file, "nothing to list yet");

    type_cmd_event(&mut rig.ed, ":trust");
    type_cmd_event(&mut rig.ed, ":trusted-folders");
    let view = rig.ed.state.buffers.get(rig.ed.focused_buffer_id());
    assert_eq!(
        view.label(),
        Some(&ViewLabel::editor(EditorView::TrustedFolders))
    );
    let text = view.text().to_string();
    assert!(text.contains(&display_form(&rig.root)), "{text}");
}

#[test]
fn a_loose_file_does_not_borrow_the_trust_of_the_working_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let project = canonical(project.path());
    let mut trust = FolderTrust::default();
    trust.trust_in_test(&project);
    let spec = RigSpec {
        trust,
        markers: &[],
        ..RigSpec::rust("-[f]>n main() {}\n")
    };
    let mut rig = LspRig::open(tmp.path(), spec, answering(1));
    rig.ed.state.cwd = project;
    rig.ed.state.lsp_reconcile_all(&rig.ed.view);
    assert_eq!(servers_running(&rig), 0);
}

#[test]
fn trust_of_a_folder_inside_a_repository_is_refused_naming_the_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let folder = canonical(&rig.root.join("src"));
    let refused = rig
        .ed
        .execute_typed("trust", Some(folder.to_str().unwrap()))
        .expect_err("the repository takes the answer");
    let refused = refused.to_string();
    assert!(refused.contains(&display_form(&rig.root)), "{refused}");
    assert_eq!(servers_running(&rig), 0);
    assert!(!rig.ed.state.runs_code_from(&folder));

    let root = rig.root.clone();
    rig.ed
        .execute_typed("trust", Some(root.to_str().unwrap()))
        .unwrap();
    assert_eq!(servers_running(&rig), 1);
}

#[test]
fn a_repository_below_a_trusted_folder_waits_for_its_own_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let mut trust = FolderTrust::default();
    trust.trust_in_test(&canonical(tmp.path()));
    let mut rig = unanswered_by(&repo, trust);
    assert_eq!(servers_running(&rig), 0);
    let warning = the_trust_warning(&rig);
    assert!(warning.ends_with(&display_form(&rig.root)), "{warning}");

    type_cmd_event(&mut rig.ed, ":trust");
    assert_eq!(rig.attached(), vec![rig.sid("rust-analyzer")]);
}

#[test]
fn trusting_a_folder_outside_a_repository_says_it_leaves_the_repositories_below() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let plain = tempfile::tempdir().unwrap();
    let plain = canonical(plain.path());

    rig.ed
        .execute_typed("trust", Some(plain.to_str().unwrap()))
        .unwrap();

    let logged = rig.warnings();
    let said = logged.last().expect("the answer is logged");
    assert!(said.contains(&display_form(&plain)), "{said}");
    assert!(said.contains("repositories"), "{said}");
}

/// A home directory under `at` that the rig's editor takes as the user's.
fn home_in(rig: &mut LspRig, at: &Path) -> AbsolutePath {
    let home = at.join("home");
    std::fs::create_dir(&home).unwrap();
    rig.ed.state.dirs.home = Some(home.clone());
    canonical(&home)
}

#[test]
fn the_home_directory_the_folders_above_it_and_a_root_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let elsewhere = tempfile::tempdir().unwrap();
    let mut at = Some(home_in(&mut rig, elsewhere.path()));
    while let Some(folder) = at {
        let refused = rig
            .ed
            .execute_typed("trust", Some(folder.to_str().unwrap()))
            .expect_err("the folder takes no answer");
        assert!(
            refused.to_string().contains("holds everything you have"),
            "{refused}"
        );
        assert!(
            !rig.ed.state.runs_code_from(&folder),
            "{}",
            folder.display()
        );
        at = folder.parent_dir();
    }
}

/// The home directory takes no answer, so the warning for a file right in
/// it does not send the user to a command that refuses.
#[test]
fn a_folder_that_takes_no_answer_is_named_without_the_command() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let elsewhere = tempfile::tempdir().unwrap();
    let home = home_in(&mut rig, elsewhere.path());
    let loose = home.join("loose.rs");
    std::fs::write(&loose, "fn loose() {}\n").unwrap();
    let before = rig.warnings().len();

    rig.ed
        .execute_typed("e", Some(loose.to_str().unwrap()))
        .unwrap();
    rig.ed.settle();

    let warnings = rig.warnings();
    let [warning] = &warnings[before..] else {
        panic!("expected one warning, found {warnings:?}");
    };
    assert!(warning.contains(&display_form(&home)), "{warning}");
    assert!(!warning.contains(":trust"), "{warning}");
}

/// An answer outlives its folder: a drive unplugged, a project deleted.
/// `:untrust` takes the path all the same, and `:trust` does not.
#[test]
fn untrust_takes_the_path_of_a_folder_that_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let gone = tempfile::tempdir().unwrap();
    let folder = canonical(gone.path());
    let typed = folder.to_str().unwrap().to_owned();
    rig.ed.execute_typed("trust", Some(&typed)).unwrap();
    drop(gone);
    assert!(!folder.exists(), "sanity: the folder is gone");
    assert!(rig.ed.state.runs_code_from(&folder));

    rig.ed.execute_typed("untrust", Some(&typed)).unwrap();
    assert!(!rig.ed.state.runs_code_from(&folder));
    assert!(rig.ed.execute_typed("trust", Some(&typed)).is_err());
}

#[test]
fn an_answer_reaches_a_plugins_trust_hook() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    rig.eval(r#"(register-hook! 'on-trust-changed (lambda () (log! 'warning "answered")))"#);
    type_cmd_event(&mut rig.ed, ":trust");
    assert_eq!(rig.warnings().last().map(String::as_str), Some("answered"));
}

/// A server runs its project's code at the root and is handed the file: the
/// user's answer is needed for the root and for the file's own repository.
#[test]
fn a_server_starts_only_where_its_root_and_the_files_repository_are_both_trusted() {
    let servers_with = |trust_root: bool, trust_nested: bool| {
        let tmp = tempfile::tempdir().unwrap();
        let nested = tmp.path().join("src");
        make_repository(&nested);
        let mut trust = FolderTrust::default();
        if trust_root {
            trust.trust_in_test(&canonical(tmp.path()));
        }
        if trust_nested {
            trust.trust_in_test(&canonical(&nested));
        }
        let spec = RigSpec {
            trust,
            ..RigSpec::rust("-[f]>n main() {}\n")
        };
        servers_running(&LspRig::drained(tmp.path(), spec, answering(2)))
    };
    assert_eq!(servers_with(true, false), 0);
    assert_eq!(servers_with(false, true), 0);
    assert_eq!(servers_with(true, true), 1);
}

/// What the user reads about a folder's trust, with `<repository>` for the
/// rig's root, `<inside>` for a folder in it, `<home>` for the home directory
/// and `<plain>` for a folder outside a repository.
#[test]
fn the_messages_about_trust_read_as_follows() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rig = unanswered(tmp.path());
    let elsewhere = tempfile::tempdir().unwrap();
    let home = home_in(&mut rig, elsewhere.path());
    std::fs::create_dir(elsewhere.path().join("plain")).unwrap();
    let plain = canonical(&elsewhere.path().join("plain"));
    let inside = canonical(&rig.root.join("src"));
    let root = rig.root.clone();
    let shown = |text: &str| {
        // `<inside>` goes first: its path starts with the repository's.
        [
            (&inside, "<inside>"),
            (&root, "<repository>"),
            (&home, "<home>"),
            (&plain, "<plain>"),
        ]
        .into_iter()
        .fold(text.to_owned(), |text, (path, name)| {
            text.replace(&*display_form(path), name)
        })
    };

    insta::assert_snapshot!(
        shown(&the_trust_warning(&rig)),
        @"run :trust to let language servers and git run code from <repository>"
    );
    let said = |rig: &mut LspRig, command: &str, folder: Option<&std::path::Path>| {
        let before = rig.warnings().len();
        let typed = folder.map(|folder| folder.to_str().unwrap().to_owned());
        match rig.ed.execute_typed(command, typed.as_deref()) {
            Ok(()) => rig.warnings()[before..].join("\n"),
            Err(refused) => refused.to_string(),
        }
    };
    let answers = [
        said(&mut rig, "trust", None),
        said(&mut rig, "untrust", None),
        said(&mut rig, "trust", Some(&plain)),
        said(&mut rig, "trust", Some(&inside)),
        said(&mut rig, "trust", Some(&home)),
    ]
    .map(|answer| shown(&answer));
    insta::assert_snapshot!(answers.join("\n"), @"
    trusted for this session only (there is no state directory): <repository>
    not trusted: <repository>
    trusted for this session only (there is no state directory): <plain>, not the repositories below it
    <inside> is inside the repository <repository>: trust the repository itself
    <home> holds everything you have, your downloads included: trust a folder inside it, or :cd to a trusted one
    ");
}
