//! # A script reaches outside the editor only through a proof
//!
//! A script may change a file or start a program only where no untrusted
//! folder restricts the code running. Each crate proves that with a value
//! only the check makes, and what reaches outside is a method of that value
//! or takes it:
//!
//! - `hume-scripting`: `OutsidePermit` and `ProgramSite`
//!   (`run_state/permits.rs`), for a script's own calls;
//! - `hume-scheme`: `FileChange` (`host.rs`), for the standard file
//!   procedures;
//! - `hume-editor`: `FilePermit` and `ProgramDir` (`editor/asker.rs`), for
//!   a command a script asks for, given by the `Asker` of its dispatch.
//!
//! A type cannot stop another function from calling `std::fs::write`
//! itself, nor from claiming that the user asked. Two scans cover that.
//!
//! `outside_calls_live_only_where_listed` scans the non-test source of
//! every workspace crate for a call that changes a file or starts a
//! program, and for an import that would let one be spelled bare. [`HOMES`]
//! lists each file that may hold one, with the proof it takes or why it
//! needs none, and [`UNSCANNED`] each crate that is left out and why. No
//! module of command bodies is among the homes, so a command reaches
//! outside through one of them and the proof it asks for.
//!
//! `the_user_asks_only_where_input_enters` counts the places that make the
//! user's `Asker`, per file, against [`USER_ASKERS`]: where a key or a
//! typed line becomes a command.
//!
//! No opt-out: a new call belongs with a proof, and a new home or a new
//! place the user asks from is a change to a list here.

use std::path::Path;

use arch_lints::manifest::workspace_members;
use arch_lints::{
    Violation, crate_source_paths, listed, scan_lines, scan_type_bodies, workspace_root,
};

/// The spellings of a call that changes a file or starts a program. A
/// platform function is spelled by its bare name where that name is its
/// own, and with its path where a crate has a method of the same name.
const CALLS: &[&str] = &[
    "fs::write(",
    "fs::create_dir",
    "fs::remove_",
    "fs::rename(",
    "fs::copy(",
    "fs::hard_link(",
    "fs::set_permissions(",
    "fs::symlink(",
    "fs::symlink_file(",
    "fs::symlink_dir(",
    "File::create",
    "File::options(",
    "OpenOptions::new(",
    "write_file_atomic(",
    "write_file_new(",
    "write_private_file(",
    "create_private_dir",
    "stamped_file::write(",
    "Command::new(",
    "Launch {",
    "hume_platform::process::run_",
    "spawn_job(",
    "spawn_line_source(",
    "spawn_piped(",
    "ShellBatch::new(",
    ".start_server(",
];

fn outside_calls(line: &str) -> usize {
    CALLS.iter().map(|call| line.matches(call).count()).sum()
}

/// The functions of `std::fs` and its platform extensions that change a
/// file, which a `use` must not bring into scope by name.
const FS_CHANGES: &[&str] = &[
    "write",
    "create_dir",
    "create_dir_all",
    "remove_file",
    "remove_dir",
    "remove_dir_all",
    "rename",
    "copy",
    "hard_link",
    "set_permissions",
    "symlink",
    "symlink_file",
    "symlink_dir",
];

/// The platform's functions that start a program and share their name with
/// a method of a scanned crate, so only their path spells them.
const PLATFORM_RUNS: &[&str] = &["run_capture", "run_inline_output"];

/// Whether the `use` statement `statement` brings into scope, by its bare
/// name, a function that changes a file or starts a program.
fn imports_outside(statement: &str) -> bool {
    let names: Vec<&str> = statement
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|name| !name.is_empty())
        .collect();
    let has = |name: &str| names.contains(&name);
    (has("fs") && FS_CHANGES.iter().any(|name| has(name)))
        || (has("hume_platform") && has("process") && PLATFORM_RUNS.iter().any(|name| has(name)))
}

/// The 0-based index of the first line of each `use` statement of `source`
/// that [`imports_outside`] holds for.
fn outside_imports(source: &str) -> Vec<usize> {
    let mut hits = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (index, line) in source.lines().enumerate() {
        let line = line.trim();
        let starts =
            line.starts_with("use ") || (line.starts_with("pub") && line.contains(" use "));
        if open.is_none() && starts {
            open = Some((index, String::new()));
        }
        let Some((first, statement)) = &mut open else {
            continue;
        };
        statement.push_str(line);
        if line.contains(';') {
            if imports_outside(statement) {
                hits.push(*first);
            }
            open = None;
        }
    }
    hits
}

#[test]
fn outside_calls_counts_every_call() {
    assert_eq!(outside_calls("std::fs::write(path, text)"), 1);
    assert_eq!(
        outside_calls("removed_or_absent(std::fs::remove_dir_all(dir))"),
        1
    );
    assert_eq!(
        outside_calls("fs::rename(a, b).and_then(|()| File::create_new(c))"),
        2
    );
    assert_eq!(outside_calls("File::options().write(true).open(path)"), 1);
    assert_eq!(outside_calls("let launch = Launch {"), 1);
    assert_eq!(
        outside_calls("let from = hume_platform::process::Launch {"),
        1
    );
    assert_eq!(
        outside_calls("hume_platform::process::run_capture(cmd, args, launch)"),
        1
    );
    assert_eq!(
        outside_calls("hume_platform::io::write_file_new(content, target)"),
        1
    );
    assert_eq!(outside_calls("write_private_file(bytes, &path)"), 1);
    assert_eq!(outside_calls("stamped_file::write(path, &bytes)"), 1);
    assert_eq!(outside_calls("spawn_piped(cmd, args, launch, env)?"), 1);
    assert_eq!(
        outside_calls("self.backend_mut().start_server(&config.command, &[], launch, &[])?"),
        1
    );
    assert_eq!(outside_calls("std::fs::read_to_string(path)"), 0);
    assert_eq!(outside_calls("std::fs::symlink_metadata(&path)"), 0);
    assert_eq!(
        outside_calls("hume_platform::io::read_file_meta(target)"),
        0
    );
    assert_eq!(
        outside_calls("process::run_capture(ctx, &cmd, &args, cwd)"),
        0
    );
    assert_eq!(outside_calls("permit.write_file(&path, &text)"), 0);
    assert_eq!(
        outside_calls("state.park_write(reach, bid, pid, None, false, after)"),
        0
    );
}

#[test]
fn an_import_of_a_bare_outside_call_is_found_across_its_lines() {
    let source = "use std::fs::{self, File};\n\
                  use std::fs::{\n    read_to_string,\n    rename,\n};\n\
                  use std::io::{self, Write};\n\
                  pub(crate) use std::os::unix::fs::symlink;\n\
                  use hume_platform::process::{Launch, run_capture};\n\
                  use hume_platform::process::Launch;\n";
    assert_eq!(outside_imports(source), vec![1, 6, 7]);
}

/// The crates left out of the scan, and why.
const UNSCANNED: &[(&str, &str)] = &[
    (
        "hume-platform",
        "the functions that change a file or start a program are its own",
    ),
    ("test-fixtures", "the fixtures of the test suites"),
    ("arch-lints", "holds the spellings scanned for"),
];

/// The files, by crate, that change a file or start a program, and what
/// makes each safe.
const HOMES: &[(&str, &[(&str, &str)])] = &[
    (
        "hume-scripting",
        &[(
            "run_state/permits.rs",
            "a script's own call: the methods of `OutsidePermit` and `ProgramSite`",
        )],
    ),
    (
        "hume-scheme",
        &[
            (
                "host.rs",
                "the standard file procedures: the methods of `FileChange`",
            ),
            (
                "testing/temp_file.rs",
                "tests clear their own temporary files",
            ),
        ],
    ),
    (
        "hume-engine",
        &[(
            "theme/loader/vocabulary.rs",
            "a test-only module, which rewrites the generated vocabulary file on request",
        )],
    ),
    (
        "hume-lsp",
        &[
            (
                "transport.rs",
                "a server's process, started for `LspBackend::start_server`",
            ),
            (
                "test_util.rs",
                "a test's backend, which hands `start_server` on",
            ),
        ],
    ),
    (
        "hume-editor",
        &[
            (
                "editor/buffer/write.rs",
                "a buffer's text: takes `FilePermit`",
            ),
            ("editor/pipe_run.rs", "a pipe: takes `ProgramDir`"),
            (
                "editor/picker_source.rs",
                "a script's program: takes `ProgramSite`",
            ),
            (
                "editor/host_impl/async_process.rs",
                "a script's program: takes `ProgramSite`",
            ),
            ("editor/lsp/instances.rs", "a server: takes `TrustedRoot`"),
            (
                "editor/stamped_file.rs",
                "the writer of HUME's own state files",
            ),
            (
                "editor/session/mod.rs",
                "the session file, in the state directory",
            ),
            (
                "editor/buffer/undo_file.rs",
                "undo history, in the state directory",
            ),
            (
                "editor/trust/answers.rs",
                "the trust answers, in the state directory",
            ),
            (
                "editor/buffer/dump.rs",
                "crash dumps, written as HUME exits",
            ),
            (
                "editor/tutor.rs",
                "the lesson's copy, which only `:tutor` asks for",
            ),
            (
                "lib.rs",
                "the output file a headless run names on the command line",
            ),
            ("editor/bench.rs", "the bench harness's own files"),
            (
                "editor/bench/language_scripts.rs",
                "the runtime tree a bench lays out for itself",
            ),
        ],
    ),
];

/// The files of `hume-editor/src` that make the user's `Asker`, and how
/// many times: where input becomes a command.
const USER_ASKERS: &[(&str, usize)] = &[
    ("editor/dispatch.rs", 1),
    ("editor/input.rs", 2),
    ("editor/input_stack/base.rs", 1),
    ("editor/input_stack/command.rs", 1),
    ("editor/input_stack/insert.rs", 1),
    ("editor/minibuf/mod.rs", 1),
];

/// What makes the user's `Asker`, called or passed as a value.
const USER_MINT: &str = "Asker::user";

#[test]
fn outside_calls_live_only_where_listed() {
    let root = workspace_root();
    let mut paths = Vec::new();
    for member in workspace_members(&root) {
        if UNSCANNED.iter().any(|(krate, _)| *krate == member) {
            continue;
        }
        let src = root.join(&member).join("src");
        let homes: Vec<_> = HOMES
            .iter()
            .filter(|(krate, _)| *krate == member)
            .flat_map(|(_, files)| files.iter())
            .map(|(file, _)| src.join(file))
            .collect();
        for home in &homes {
            assert!(
                home.is_file(),
                "{} is listed and is no file",
                home.display()
            );
        }
        paths.extend(crate_source_paths(&root, &member, &homes));
    }

    let mut violations = scan_lines(&paths, &root, None, outside_calls);
    violations.extend(scan_type_bodies(&paths, &root, None, outside_imports));

    assert!(
        violations.is_empty(),
        "\nA call that changes a file or starts a program, or an import that \
         lets one be spelled bare, outside the files `HOMES` lists.\n\
         For a script, make it a method of `OutsidePermit` or `ProgramSite` \
         (`hume-scripting/src/run_state/permits.rs`), or of `FileChange` \
         (`hume-scheme/src/host.rs`), and take the proof where it is called. \
         A command saves through `park_write` and pipes through \
         `start_pipe_run`, which take the proof its body is given. Other \
         work belongs in a file of `HOMES`, or adds one with what makes it \
         safe.\n\
         Violations:\n{}\n",
        listed(&violations)
    );
}

#[test]
fn the_user_asks_only_where_input_enters() {
    let root = workspace_root();
    let src = root.join("hume-editor/src");
    let paths = crate_source_paths(&root, "hume-editor", &[]);
    let made = scan_lines(&paths, &src, None, |line| line.matches(USER_MINT).count());
    let count = |file: &str| {
        made.iter()
            .filter(|v| Path::new(&v.file) == Path::new(file))
            .count()
    };

    let unlisted: Vec<&Violation> = made
        .iter()
        .filter(|v| {
            !USER_ASKERS
                .iter()
                .any(|(file, _)| Path::new(&v.file) == Path::new(file))
        })
        .collect();
    let miscounted: Vec<String> = USER_ASKERS
        .iter()
        .filter(|(file, expected)| count(file) != *expected)
        .map(|(file, expected)| format!("  {file}: {} found, {expected} listed", count(file)))
        .collect();

    assert!(
        unlisted.is_empty() && miscounted.is_empty(),
        "\nThe user's `Asker` is made somewhere `USER_ASKERS` does not list.\n\
         A command a script asks for runs for `Asker::script`, with the \
         script's standing; `Asker::user()` there would lift its \
         restriction. Make it only where a key or a typed line becomes a \
         command, and count it in the list.\n\
         Unlisted:\n{}\nMiscounted:\n{}\n",
        listed(unlisted),
        miscounted.join("\n")
    );
}
