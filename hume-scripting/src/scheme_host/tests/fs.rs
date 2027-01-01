use std::fs::File;
use std::path::{MAIN_SEPARATOR_STR, Path};

use hume_platform::dirs::Dirs;
use hume_platform::path::AbsolutePath;

use super::*;
use crate::scheme_host::libraries::fs;
use crate::testing::recording_host::RecordingHost;

#[cfg(unix)]
mod unix;

pub(super) const FS_NAMES: &[&str] = &[
    "data-dir",
    "runtime-dir",
    "home-dir",
    "cwd",
    "set-cwd!",
    "trust-folder?",
    "trust-code?",
    "trust-program?",
    "path-join",
    "path->display",
    "safe-path-segment?",
    "expand-home",
    "split-path-position",
    "repository-root",
    "path-entries",
    "read-data-file",
    "dir?",
    "file?",
    "symlink?",
    "dir-entries",
    "make-dir!",
    "remove-dir!",
    "remove-file!",
    "rename-file!",
    "read-file",
    "write-file!",
    "path-parent",
    "path-file-name",
    "path-absolute?",
    "path-separator",
    "data-file-names",
    "data-file",
];

/// The names `(hume install)` exports.
pub(super) const INSTALL_NAMES: &[&str] = &[
    "replace-dir!",
    "first-path-outside",
    "try-lock-file!",
    "unlock-file!",
    "stems-with-suffix",
];

/// A host whose interaction environment imports `(hume fs)` and
/// `(hume install)`, and whose directories are `dirs`.
fn fs_host_in(dirs: &Dirs) -> SchemeHost {
    let (mut host, _) = host_in(dirs);
    host.eval(
        "import",
        "(import (hume fs) (hume install))",
        1000,
        &mut NullHost,
    )
    .outcome
    .expect("the library imports");
    host
}

fn fs_host() -> SchemeHost {
    fs_host_in(&Dirs::none())
}

/// The strings of the list `source` evaluates to, run on `editor`.
fn strings_on(host: &mut SchemeHost, editor: &mut dyn EditorHost, source: &str) -> Vec<String> {
    let rooted = run_on(host, editor, source);
    read_rooted(host, &rooted, strings)
}

#[test]
fn the_library_exports_every_native_and_read_data_file() {
    let (mut host, _) = host();
    let library = LIBRARIES
        .iter()
        .find(|library| library.name() == fs::SOURCE_NAME)
        .expect("the library is provided");
    assert_eq!(
        sorted(host.layers.exported_names(library)),
        sorted(FS_NAMES.iter().copied())
    );
    let source = format!("(import (only (hume fs) {}))", FS_NAMES.join(" "));
    host.eval("import", &source, 1000, &mut NullHost)
        .outcome
        .unwrap_or_else(|halted| panic!("{source} halts: {halted:?}"));
}

#[test]
fn the_natives_library_imports_and_the_source_library_is_served_by_name() {
    let (mut host, _) = host();
    host.eval("import", "(import (hume %fs))", 1000, &mut NullHost)
        .outcome
        .expect("the natives library imports");
    let (name, source) = library_source(
        LIBRARIES,
        None,
        &[
            LibraryNamePart::Identifier("hume".into()),
            LibraryNamePart::Identifier("fs".into()),
        ],
    )
    .expect("the library is shipped");
    assert_eq!(name, "(hume fs)");
    assert!(source.starts_with("(define-library (hume fs)"), "{source}");

    let mut host = fs_host();
    assert!(value_of(&mut host, "read-data-file", |_, value| matches!(
        value,
        Value::Closure(_)
    )));
    assert!(value_of(&mut host, "cwd", |_, value| matches!(
        value,
        Value::Native(_)
    )));
}

#[test]
fn the_directories_are_the_canonical_text_of_those_the_host_was_given() {
    let (data, runtime) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let dirs = Dirs {
        data: Some(data.path().to_path_buf()),
        runtime: Some(runtime.path().to_path_buf()),
        ..Dirs::none()
    };
    let canonical = |dir: &Path| {
        AbsolutePath::canonicalize(dir)
            .expect("a temp directory canonicalizes")
            .to_string_lossy()
            .into_owned()
    };
    let mut host = fs_host_in(&dirs);
    assert_eq!(
        string_or_false(&mut host, "(data-dir)"),
        Some(canonical(data.path()))
    );
    assert_eq!(
        string_or_false(&mut host, "(runtime-dir)"),
        Some(canonical(runtime.path()))
    );

    let mut host = fs_host();
    assert_eq!(string_or_false(&mut host, "(data-dir)"), None);
    assert_eq!(string_or_false(&mut host, "(runtime-dir)"), None);
}

#[test]
fn path_join_pushes_each_segment_as_a_path_does() {
    let mut host = fs_host();
    let sep = MAIN_SEPARATOR_STR;
    assert_eq!(
        string_or_false(&mut host, "(path-join \"a\" \"b\")"),
        Some(format!("a{sep}b"))
    );
    assert_eq!(
        string_or_false(&mut host, "(path-join \"only\")"),
        Some("only".to_owned())
    );
    assert!(matches!(halted(&mut host, "(path-join)"), Halted::Error(_)));
    assert_eq!(
        refusal(&mut host, "(path-join \"a\" 5)"),
        "segment: expected a string 5"
    );
    assert_eq!(
        refusal(&mut host, "(path-join \"a\" 'b)"),
        "segment: expected a string b"
    );
}

#[test]
fn a_safe_path_segment_is_a_string_one_directory_entry_can_be_named() {
    let mut host = fs_host();
    for (source, safe) in [
        ("(safe-path-segment? \"ok\")", true),
        ("(safe-path-segment? \"..\")", false),
        ("(safe-path-segment? \"a/b\")", false),
        ("(safe-path-segment? \"c:x\")", false),
        ("(safe-path-segment? 5)", false),
        ("(safe-path-segment? 'ok)", false),
    ] {
        holds(
            &mut host,
            &format!("(eq? {source} {})", if safe { "#t" } else { "#f" }),
        );
    }
}

/// A directory at `dir` holding one empty file named `file`.
fn dir_with(dir: &Path, file: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(file), "").unwrap();
}

/// The names of the entries of `dir`, sorted.
fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Runs `(replace-dir! src dest)`.
fn replace_dir(host: &mut SchemeHost, editor: &mut dyn EditorHost, src: &Path, dest: &Path) {
    let source = format!(
        "(replace-dir! {} {})",
        script_path_literal(src),
        script_path_literal(dest)
    );
    run_on(host, editor, &source);
}

#[test]
fn replace_dir_puts_src_where_dest_was_and_a_missing_src_keeps_dest() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, parent) = (tmp.path().join("stage/repo"), tmp.path().join("plugins"));
    let dest = parent.join("repo");
    dir_with(&src, "new");
    dir_with(&dest, "old");
    let (mut host, mut editor) = (fs_host(), site(&tmp));

    replace_dir(&mut host, &mut editor, &src, &dest);
    assert_eq!(entries(&dest), ["new"]);
    assert_eq!(entries(&parent), ["repo"], "nothing is left beside dest");
    assert!(!src.exists());

    let missing = tmp.path().join("stage/missing");
    let source = format!(
        "(guard (e ((file-error? e) \"file\")) (replace-dir! {} {}))",
        script_path_literal(&missing),
        script_path_literal(&dest)
    );
    assert_eq!(
        text_on(&mut host, &mut editor, &source),
        Some("file".to_owned())
    );
    assert_eq!(entries(&dest), ["new"]);
    assert_eq!(entries(&parent), ["repo"], "nothing is left beside dest");
}

#[test]
fn replace_dir_creates_a_missing_dest_and_its_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, dest) = (tmp.path().join("stage/repo"), tmp.path().join("a/b/repo"));
    dir_with(&src, "new");
    let (mut host, mut editor) = (fs_host(), site(&tmp));

    replace_dir(&mut host, &mut editor, &src, &dest);

    assert_eq!(entries(&dest), ["new"]);
    assert!(!src.exists());
}

/// A swap a crash interrupted leaves dest's backup behind; the next one
/// clears it.
#[test]
fn replace_dir_clears_a_backup_an_earlier_swap_left() {
    let tmp = tempfile::tempdir().unwrap();
    let (src, parent) = (tmp.path().join("stage/repo"), tmp.path().join("plugins"));
    let dest = parent.join("repo");
    dir_with(&src, "new");
    dir_with(&dest, "old");
    dir_with(&parent.join("repo.replaced"), "older");
    let (mut host, mut editor) = (fs_host(), site(&tmp));

    replace_dir(&mut host, &mut editor, &src, &dest);

    assert_eq!(entries(&dest), ["new"]);
    assert_eq!(entries(&parent), ["repo"]);
}

/// The Scheme literal of the lock file under `tmp`.
fn lock_file(tmp: &tempfile::TempDir) -> String {
    script_path_literal(&tmp.path().join("lock"))
}

#[test]
fn a_lock_is_held_for_the_run_that_took_it_and_released_when_the_run_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let lock = lock_file(&tmp);
    let take = format!("(try-lock-file! {lock})");
    holds_on(&mut host, &mut editor, &take);
    holds_on(&mut host, &mut editor, &take);

    let twice = format!("(begin {take} {take})");
    let refused = refusal_on(&mut host, &mut editor, &twice);
    assert!(
        refused.starts_with("this session already holds "),
        "{refused}"
    );
    holds_on(&mut host, &mut editor, &take);

    let unheld = format!("(unlock-file! {lock})");
    let refused = refusal_on(&mut host, &mut editor, &unheld);
    assert!(
        refused.starts_with("this session does not hold "),
        "{refused}"
    );

    holds_on(
        &mut host,
        &mut editor,
        &format!("(let* ((a {take}) (u (unlock-file! {lock})) (b {take})) (and a b))"),
    );
}

#[test]
fn a_lock_is_released_whether_the_run_raised_exited_or_was_interrupted() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let take = format!("(try-lock-file! {})", lock_file(&tmp));
    for (ending, budget) in [
        ("(error \"x\")", 1000),
        ("(exit 1)", 1000),
        ("(let loop () (loop))", 50),
    ] {
        let source = format!("(begin {take} {ending})");
        host.eval("test", &source, budget, &mut editor)
            .outcome
            .expect_err("the run halts");
        holds_on(&mut host, &mut editor, &take);
    }
}

#[test]
fn a_lock_another_holder_has_is_not_taken() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let other = File::create(tmp.path().join("lock")).unwrap();
    other.lock().unwrap();
    holds_on(
        &mut host,
        &mut editor,
        &format!("(eq? (try-lock-file! {}) #f)", lock_file(&tmp)),
    );
}

#[test]
fn a_lock_on_a_file_that_cannot_be_opened_is_a_file_error() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let path = script_path_literal(&tmp.path().join("missing/lock"));
    holds_on(
        &mut host,
        &mut editor,
        &format!("(guard (e ((file-error? e) #t)) (try-lock-file! {path}) #f)"),
    );
}

/// A tree of `srv/lib/x` and `srv/bin` beside `srv-evil/f` and `outside`.
fn server_tree() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("srv/lib")).unwrap();
    std::fs::create_dir_all(tmp.path().join("srv/bin")).unwrap();
    std::fs::write(tmp.path().join("srv/lib/x"), "").unwrap();
    std::fs::create_dir_all(tmp.path().join("srv-evil")).unwrap();
    std::fs::write(tmp.path().join("srv-evil/f"), "").unwrap();
    std::fs::write(tmp.path().join("outside"), "").unwrap();
    tmp
}

#[test]
fn the_first_path_outside_is_the_first_that_escapes_in_list_order() {
    let tmp = server_tree();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let under = |name: &str| script_path_literal(&tmp.path().join(name));
    let outside = |editor: &mut SiteHost, host: &mut SchemeHost, paths: &[&str]| {
        let paths: Vec<String> = paths.iter().map(|p| under(p)).collect();
        text_on(
            host,
            editor,
            &format!(
                "(first-path-outside {} (list {}))",
                under("srv"),
                paths.join(" ")
            ),
        )
    };
    assert_eq!(outside(&mut editor, &mut host, &["srv/lib/x", "srv"]), None);
    assert_eq!(
        outside(&mut editor, &mut host, &["srv/lib/x", "srv-evil/f"]),
        Some(tmp.path().join("srv-evil/f").to_string_lossy().into_owned())
    );
    assert_eq!(
        outside(
            &mut editor,
            &mut host,
            &["srv/lib/x", "outside", "srv-evil/f"]
        ),
        Some(tmp.path().join("outside").to_string_lossy().into_owned())
    );
    assert_eq!(
        text_on(
            &mut host,
            &mut editor,
            "(first-path-outside \"srv\" '(\"srv/lib/x\" \"outside\"))"
        ),
        Some("outside".to_owned())
    );
}

#[test]
fn a_path_list_must_be_a_proper_list() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let refused = refusal_on(
        &mut host,
        &mut editor,
        "(first-path-outside \"x\" (cons \"a\" \"b\"))",
    );
    assert!(
        refused.starts_with("paths: expected a proper list"),
        "{refused}"
    );
}

#[test]
fn path_entries_lists_what_a_typed_path_completes_to() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("a dir")).unwrap();
    for file in ["b.txt", "other", ".hidden"] {
        std::fs::write(tmp.path().join(file), "").unwrap();
    }
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let dir = script_path_literal(tmp.path());
    let mut listed = |prefix: &str| {
        strings_on(
            &mut host,
            &mut editor,
            &format!("(path-entries {dir} {prefix:?})"),
        )
    };
    assert_eq!(listed(""), ["a dir/", "b.txt", "other"]);
    assert_eq!(listed("b"), ["b.txt"]);
    assert_eq!(listed("."), [".hidden"]);
    assert_eq!(
        strings_on(&mut host, &mut editor, "(path-entries \"missing\" \"\")"),
        Vec::<String>::new()
    );
}

#[test]
fn a_path_shows_relative_to_the_base_it_is_inside_and_in_display_form_otherwise() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let mut shown = |source: &str| text_on(&mut host, &mut editor, source).unwrap();

    let inside = Path::new("src").join("a.rs").display().to_string();
    assert_eq!(
        shown("(path->display \"proj/src/a.rs\" #:relative \"proj\")"),
        inside
    );
    let outside = tmp.path().join("other").join("a.rs");
    assert_eq!(
        shown(&format!(
            "(path->display {} #:relative \"proj\")",
            script_path_literal(&outside)
        )),
        outside.display().to_string()
    );
    assert_eq!(
        shown(&format!(
            "(path->display {})",
            script_path_literal(&outside)
        )),
        outside.display().to_string()
    );
    assert_eq!(
        shown(&format!(
            "(path->display {} #:relative #f)",
            script_path_literal(&outside)
        )),
        outside.display().to_string()
    );
    let refused = refusal_on(
        &mut host,
        &mut editor,
        "(path->display \"a\" #:relative 42)",
    );
    assert!(
        refused.starts_with("#:relative: expected a string path"),
        "{refused}"
    );
}

#[test]
fn a_path_under_the_home_directory_collapses_to_a_tilde() {
    let Some(home) = hume_platform::dirs::home_dir() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let input = home.join("dev").join("hume").join("x.rs");
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        text_on(
            &mut host,
            &mut editor,
            &format!("(path->display {})", script_path_literal(&input))
        ),
        Some(format!("~{sep}dev{sep}hume{sep}x.rs"))
    );
}

#[test]
fn the_working_directory_is_the_editors_and_set_cwd_moves_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    assert_eq!(
        text_on(&mut host, &mut editor, "(cwd)"),
        Some(tmp.path().to_string_lossy().into_owned())
    );
    run_on(&mut host, &mut editor, "(set-cwd! \"sub\")");
    assert_eq!(
        editor.set_cwds,
        [AbsolutePath::rooted(tmp.path().join("sub"))]
    );

    assert_eq!(
        refusal(&mut fs_host(), "(set-cwd! \"sub\")"),
        "NullHost: set_cwd not available"
    );
}

#[test]
fn the_home_directory_is_the_platform_home_directory() {
    let mut host = fs_host();
    let expected = hume_platform::dirs::home_dir().map(|home| home.to_string_lossy().into_owned());
    assert_eq!(string_or_false(&mut host, "(home-dir)"), expected);
}

#[test]
fn expand_home_replaces_a_leading_tilde_and_no_variable() {
    let mut host = fs_host();
    let home = hume_platform::dirs::home_dir().expect("the test user has a home directory");
    let home = home.to_string_lossy();
    for (text, expected) in [
        ("~", home.to_string()),
        ("~/a", format!("{home}/a")),
        ("~//etc/hosts", format!("{home}//etc/hosts")),
        ("~a/b", "~a/b".to_owned()),
        ("a/~", "a/~".to_owned()),
        ("$HOME/a", "$HOME/a".to_owned()),
    ] {
        assert_eq!(
            string_or_false(&mut host, &format!("(expand-home \"{text}\")")),
            Some(expected),
            "{text}"
        );
    }
}

#[test]
fn split_path_position_is_the_path_and_the_numbers_it_ends_in() {
    let mut host = fs_host();
    for (text, expected) in [
        ("a.rs:12", "'(\"a.rs\" 12)"),
        ("a.rs:12:5:", "'(\"a.rs\" 12 5)"),
        ("a.rs:0", "'(\"a.rs\" 0)"),
        ("a.rs", "#f"),
        ("src/:12", "#f"),
        ("a.rs:99999999999999999999999", "#f"),
    ] {
        holds(
            &mut host,
            &format!("(equal? (split-path-position \"{text}\") {expected})"),
        );
    }
}

#[test]
fn repository_root_is_the_nearest_folder_above_that_holds_a_repository() {
    let tmp = tempfile::tempdir().unwrap();
    for folder in ["repo/.git", "repo/docs", "repo/inner/.git", "plain"] {
        std::fs::create_dir_all(tmp.path().join(folder)).unwrap();
    }
    std::fs::write(tmp.path().join("repo/docs/a.md"), "").unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let repo = AbsolutePath::rooted(tmp.path())
        .resolve()
        .unwrap()
        .join("repo");
    let inner = repo.join("inner");
    for (path, expected) in [
        ("repo", &repo),
        ("repo/docs/a.md", &repo),
        ("repo/docs/missing.md", &repo),
        ("repo/inner", &inner),
    ] {
        let source = format!("(list (repository-root \"{path}\"))");
        assert_eq!(
            strings_on(&mut host, &mut editor, &source),
            [expected.display().to_string()],
            "{path}"
        );
    }
    for path in ["plain", "missing/../repo"] {
        let source = format!("(eq? (repository-root \"{path}\") #f)");
        holds_on(&mut host, &mut editor, &source);
    }
}

/// What `(read-data-file path)` gives for a file holding `contents`, as
/// `write` shows it, or the first line of its error report; the file's path
/// comes first.
fn read_data_file(contents: &str) -> (String, Result<String, String>) {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("data.scm");
    std::fs::write(&path, contents).unwrap();
    let source = format!(
        "(let ((port (open-output-string)))
           (write (read-data-file {}) port)
           (get-output-string port))",
        script_path_literal(&path)
    );
    let mut host = fs_host();
    let outcome = match host.eval("test", &source, 1000, &mut NullHost).outcome {
        Ok(rooted) => Ok(read_rooted(&host, &rooted, text_of)),
        Err(Halted::Error(report)) => Err(report.lines().next().unwrap().to_owned()),
        Err(other) => panic!("{other:?}"),
    };
    (path.to_string_lossy().into_owned(), outcome)
}

#[test]
fn read_data_file_gives_the_one_datum_of_a_file() {
    let (_, outcome) = read_data_file("; a comment\n(a \"b\" 3)\n");
    assert_eq!(outcome, Ok("(a \"b\" 3)".to_owned()));
}

#[test]
fn read_data_file_refuses_a_file_without_exactly_one_datum() {
    for (contents, found) in [("1 2", 2), ("", 0), ("; nothing\n", 0)] {
        let (path, outcome) = read_data_file(contents);
        assert_eq!(
            outcome,
            Err(format!(
                "{path}: expected one top-level form, found {found}"
            ))
        );
    }
}

#[test]
fn read_data_file_names_the_file_in_a_read_error() {
    let (path, outcome) = read_data_file("(a b");
    let message = outcome.expect_err("a datum that never ends is refused");
    assert!(message.starts_with(&format!("{path}: ")), "{message}");
}

#[test]
fn read_data_file_of_a_missing_file_is_a_file_error() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = script_path_literal(&tmp.path().join("missing.scm"));
    let mut host = fs_host();
    holds(
        &mut host,
        &format!("(guard (e ((file-error? e) #t)) (read-data-file {missing}) #f)"),
    );
}

#[test]
fn a_relative_path_is_taken_against_the_editors_working_directory() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.txt"), "hello").unwrap();
    assert_ne!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        tmp.path().canonicalize().unwrap()
    );
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    holds_on(&mut host, &mut editor, "(file? \"a.txt\")");
    assert_eq!(
        text_on(&mut host, &mut editor, "(read-file \"a.txt\")"),
        Some("hello".to_owned())
    );
}

#[test]
fn path_parts_are_what_path_gives() {
    let mut host = fs_host();
    for (source, expected) in [
        ("(path-parent \"a/b\")", Some("a")),
        ("(path-parent \"/\")", None),
        ("(path-parent \"foo\")", Some("")),
        ("(path-file-name \"a/b.scm\")", Some("b.scm")),
        ("(path-file-name \"/\")", None),
        ("(path-separator)", Some(MAIN_SEPARATOR_STR)),
    ] {
        assert_eq!(
            string_or_false(&mut host, source),
            expected.map(str::to_owned),
            "{source}"
        );
    }
    holds(&mut host, "(eq? (path-absolute? \"a\") #f)");
    assert_eq!(
        refusal(&mut host, "(path-parent 5)"),
        "path: expected a string 5"
    );
}

#[test]
fn queries_answer_for_a_directory_a_file_and_a_missing_path() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("d")).unwrap();
    std::fs::write(tmp.path().join("f"), "").unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    for (path, is_dir, is_file) in [
        ("d", true, false),
        ("f", false, true),
        ("missing", false, false),
    ] {
        for (procedure, expected) in [("dir?", is_dir), ("file?", is_file), ("symlink?", false)] {
            holds_on(
                &mut host,
                &mut editor,
                &format!(
                    "(eq? ({procedure} {path:?}) {})",
                    if expected { "#t" } else { "#f" }
                ),
            );
        }
    }
}

/// A `..` is followed on disk, so after a missing folder it leads nowhere.
#[test]
fn queries_find_nothing_past_a_missing_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    for query in [
        "(eq? (dir? \"missing/../gone\") #f)",
        "(eq? (file? \"missing/../gone\") #f)",
        "(eq? (symlink? \"missing/../gone\") #f)",
        "(equal? (path-entries \"missing/../gone\" \"\") '())",
    ] {
        holds_on(&mut host, &mut editor, query);
    }
}

#[test]
fn dir_entries_are_the_sorted_names_in_a_directory() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["b", "a", "c"] {
        std::fs::write(tmp.path().join(name), "").unwrap();
    }
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    assert_eq!(
        strings_on(&mut host, &mut editor, "(dir-entries \".\")"),
        ["a", "b", "c"]
    );
}

#[test]
fn directories_and_files_are_made_replaced_moved_and_removed() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    run_on(
        &mut host,
        &mut editor,
        "(make-dir! \"x/y/z\") (make-dir! \"x/y/z\")",
    );
    assert!(tmp.path().join("x/y/z").is_dir());

    run_on(
        &mut host,
        &mut editor,
        "(write-file! \"x/f\" \"long-content\")",
    );
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("x/f")).unwrap(),
        "long-content"
    );
    // A shorter text leaves nothing of the longer one.
    run_on(&mut host, &mut editor, "(write-file! \"x/f\" \"short\")");
    assert_eq!(
        text_on(&mut host, &mut editor, "(read-file \"x/f\")"),
        Some("short".to_owned())
    );

    run_on(&mut host, &mut editor, "(rename-file! \"x/f\" \"x/g\")");
    assert!(!tmp.path().join("x/f").exists());
    assert!(tmp.path().join("x/g").is_file());

    run_on(
        &mut host,
        &mut editor,
        "(remove-file! \"x/g\") (remove-file! \"x/g\") (remove-dir! \"x\") (remove-dir! \"x\")",
    );
    assert!(!tmp.path().join("x").exists());
}

#[test]
fn a_failed_file_operation_is_a_file_error() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("file"), "").unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    for call in [
        "(dir-entries \"missing\")",
        "(read-file \"missing\")",
        "(write-file! \"missing/f\" \"x\")",
        "(rename-file! \"missing\" \"other\")",
        "(make-dir! \"file/sub\")",
        "(stems-with-suffix \"file\" \".scm\")",
        "(data-file-names \"file\")",
        "(data-file \"file\" \"x\")",
    ] {
        holds_on(
            &mut host,
            &mut editor,
            &format!("(guard (e ((file-error? e) #t)) {call} #f)"),
        );
    }
}

#[test]
fn a_file_error_names_the_path_and_a_rename_names_both() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let missing = tmp.path().join("missing");
    let message = refusal_on(&mut host, &mut editor, "(read-file \"missing\")");
    assert!(
        message.contains(&missing.display().to_string()),
        "{message}"
    );
    let message = refusal_on(
        &mut host,
        &mut editor,
        "(rename-file! \"missing\" \"other\")",
    );
    assert!(
        message.contains(&format!(
            "{} -> {}",
            missing.display(),
            tmp.path().join("other").display()
        )),
        "{message}"
    );
}

#[test]
fn a_directory_that_cannot_be_deleted_is_a_file_error_naming_it() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("file"), "").unwrap();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let file = script_path_literal(&tmp.path().join("file"));
    holds_on(
        &mut host,
        &mut editor,
        &format!(
            "(guard (e ((file-error? e) (equal? (error-object-irritants e) (list {file})))) (remove-dir! {file}) #f)"
        ),
    );
}

/// `a.scm`, `a-b.scm`, `b.scm`, `.scm` and `c.txt` in `dir/data`, and `x.scm`
/// beside it.
fn data_tree() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("data")).unwrap();
    for file in [
        "data/a.scm",
        "data/a-b.scm",
        "data/b.scm",
        "data/.scm",
        "data/c.txt",
        "x.scm",
    ] {
        std::fs::write(tmp.path().join(file), "").unwrap();
    }
    tmp
}

#[test]
fn data_file_names_are_the_sorted_stems_of_the_scm_files() {
    let tmp = data_tree();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    assert_eq!(
        strings_on(&mut host, &mut editor, "(data-file-names \"data\")"),
        ["a", "a-b", "b"]
    );
    assert_eq!(
        strings_on(&mut host, &mut editor, "(data-file-names \"missing\")"),
        Vec::<String>::new()
    );
}

#[test]
fn a_data_file_is_found_by_its_exact_name_inside_its_directory() {
    let tmp = data_tree();
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    let joined = |dir: &str, file: &str| format!("{dir}{MAIN_SEPARATOR_STR}{file}");
    assert_eq!(
        text_on(&mut host, &mut editor, "(data-file \"data\" \"a-b\")"),
        Some(joined("data", "a-b.scm"))
    );
    let absolute = script_path_literal(&tmp.path().join("data"));
    assert_eq!(
        text_on(
            &mut host,
            &mut editor,
            &format!("(data-file {absolute} \"a\")")
        ),
        Some(joined(
            &tmp.path().join("data").display().to_string(),
            "a.scm"
        ))
    );
    for source in [
        "(data-file \"data\" \"zz\")",
        "(data-file \"data\" \"../x\")",
        "(data-file \"missing\" \"a\")",
        "(data-file \"data\" \"c\")",
    ] {
        assert_eq!(text_on(&mut host, &mut editor, source), None, "{source}");
    }
}

#[test]
fn stems_with_suffix_cuts_the_suffix_and_sorts_after_the_cut() {
    let tmp = tempfile::tempdir().unwrap();
    for file in ["y.toml", "x.toml", ".toml", "z.txt", "a-b.toml", "a.toml"] {
        std::fs::write(tmp.path().join(file), "").unwrap();
    }
    let (mut host, mut editor) = (fs_host(), site(&tmp));
    assert_eq!(
        strings_on(
            &mut host,
            &mut editor,
            "(stems-with-suffix \".\" \".toml\")"
        ),
        ["a", "a-b", "x", "y"]
    );
}

/// `(trust-code?)` answers for the code running, not for the run: a
/// command's code in a restricted run may not reach outside the editor, a
/// plugin's body in it may.
#[test]
fn trust_code_says_whether_the_code_running_may_reach_outside_the_editor() {
    let mut editor = RecordingHost::new();
    let mut host = fs_host();
    run_on(
        &mut host,
        &mut editor,
        r#"(unless (eq? (trust-code?) #t) (error "restricted with every folder trusted"))"#,
    );

    editor.restricted_by = Some(crate::testing::test_support::untrusted_folder());
    run_on(
        &mut host,
        &mut editor,
        r#"(unless (eq? (trust-code?) #f) (error "a command is not restricted"))"#,
    );
    run_on(
        &mut host,
        &mut editor,
        &in_body(r#"(unless (eq? (trust-code?) #t) (error "a body is restricted"))"#),
    );
}

#[test]
fn trust_folder_asks_about_the_absolute_path() {
    let mut editor = RecordingHost::new();
    editor.cwd = Some(AbsolutePath::rooted("/work"));
    editor.trusted = Some(AbsolutePath::rooted("/work/mine"));
    let mut host = fs_host();
    run_on(
        &mut host,
        &mut editor,
        r#"(unless (equal? (map trust-folder? '("mine" "other")) '(#t #f))
             (error "wrong answers"))"#,
    );
}

/// `(trust-program? dir)` answers as a program started in `dir` would be
/// let or refused, and logs nothing.
#[test]
fn trust_program_answers_as_a_program_start_would_and_logs_nothing() {
    let mut editor = RecordingHost::new();
    editor.cwd = Some(AbsolutePath::rooted("/work"));
    editor.trusted = Some(AbsolutePath::rooted("/work/mine"));
    let mut host = fs_host();
    run_on(
        &mut host,
        &mut editor,
        r#"(unless (equal? (map trust-program? '("mine" "other")) '(#t #f))
             (error "wrong answers by the folder"))"#,
    );

    editor.restricted_by = Some(crate::testing::test_support::untrusted_folder());
    run_on(
        &mut host,
        &mut editor,
        r#"(unless (eq? (trust-program? "mine") #f) (error "a restricted command starts one"))"#,
    );
    run_on(
        &mut host,
        &mut editor,
        &in_body(r#"(unless (eq? (trust-program? "mine") #t) (error "a body starts none"))"#),
    );
    assert_eq!(host.take_pending_messages(), vec![]);
}
