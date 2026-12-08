use std::path::Path;

use super::*;
use crate::scheme_host::resolvers::Library;

#[cfg(unix)]
mod unix;

/// `path` as an R7RS string literal: a backslash and a quote are escaped,
/// since hume-scheme rejects a backslash that starts no escape.
fn scheme_literal(path: &Path) -> String {
    let text = path.to_str().expect("a test path is UTF-8 text");
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A file called `file_name` in a fresh directory that defines
/// `from-file` and includes `sub.scm`, which sits beside it and defines
/// `from-sub`; loads it from a host whose working directory holds no
/// `sub.scm`, and gives `(list from-file from-sub)` as numbers.
pub(super) fn load_with_include(file_name: &str) -> Vec<i64> {
    let dir = tempfile::tempdir().expect("a temp directory");
    let file = dir.path().join(file_name);
    std::fs::write(&file, "(define from-file 1)\n(include \"sub.scm\")\n")
        .expect("the file writes");
    std::fs::write(dir.path().join("sub.scm"), "(define from-sub 2)\n").expect("the file writes");
    let (mut host, _) = host();
    host.eval(
        "load",
        &format!("(load {})", scheme_literal(&file)),
        1000,
        &mut NullHost,
    )
    .expect("the file loads");
    vec![
        fixnum(&mut host, "from-file"),
        fixnum(&mut host, "from-sub"),
    ]
}

#[test]
fn a_loaded_file_defines_names_and_includes_from_its_own_directory() {
    assert_eq!(load_with_include("it's a file.scm"), [1, 2]);
}

#[test]
fn a_load_of_an_absent_file_is_a_file_error() {
    let dir = tempfile::tempdir().expect("a temp directory");
    let absent = dir.path().join("absent.scm");
    let (mut host, _) = host();
    let source = format!(
        "(guard (e ((file-error? e) \"missing\")) (load {}))",
        scheme_literal(&absent)
    );
    assert_eq!(
        string_or_false(&mut host, &source).as_deref(),
        Some("missing")
    );
}

static GREETING: &[Library] = &[Library {
    name: &["hume", "greeting"],
    source: "(define-library (hume greeting)
               (export greeting)
               (import (scheme base))
               (begin (define greeting 42)))",
}];

#[test]
fn an_import_loads_a_shipped_library_by_name() {
    let mut host = SchemeHost::with_libraries(TestClock::new(), GREETING);
    host.eval("import", "(import (hume greeting))", 1000, &mut NullHost)
        .expect("the library imports");
    assert_eq!(fixnum(&mut host, "greeting"), 42);
}

#[test]
fn an_import_of_a_library_nobody_ships_names_it_in_the_report() {
    let mut host = SchemeHost::with_libraries(TestClock::new(), GREETING);
    let Halted::Error(report) = halted(&mut host, "(import (hume nonesuch))") else {
        panic!("an unknown library ends the run");
    };
    let first_line = report.lines().next().expect("a report has a first line");
    assert!(first_line.contains("(hume nonesuch)"), "{report}");
}
