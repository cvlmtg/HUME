use hume_platform::dirs::Dirs;

use super::*;
use crate::scheme_host::libraries::{HumeLibrary, SourceLibrary, SourceText};

#[cfg(unix)]
mod unix;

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
        &format!("(load {})", script_path_literal(&file)),
        1000,
        &mut NullHost,
    )
    .outcome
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
        script_path_literal(&absent)
    );
    assert_eq!(
        string_or_false(&mut host, &source).as_deref(),
        Some("missing")
    );
}

static GREETING: &[HumeLibrary] = &[HumeLibrary::Source(SourceLibrary {
    name: &["hume", "greeting"],
    text: SourceText::Embedded(
        "(import (scheme base))
               (export greeting (rename hidden renamed))
               (begin (define greeting 42) (define hidden 1) (define private 2))",
    ),
})];

/// A shipped library's declarations say what it exports, and the layers
/// read the same declarations: a renamed export under its new name, and
/// no name the library keeps to itself.
#[test]
fn an_import_loads_a_shipped_library_by_name_with_the_exports_it_declares() {
    let mut host = SchemeHost::with_libraries(TestClock::new(), &Dirs::none(), GREETING);
    host.eval("import", "(import (hume greeting))", 1000, &mut NullHost)
        .outcome
        .expect("the library imports");
    assert_eq!(fixnum(&mut host, "greeting"), 42);
    assert_eq!(fixnum(&mut host, "renamed"), 1);
    assert!(host.layers.exports("greeting"));
    assert!(host.layers.exports("renamed"));
    assert!(!host.layers.exports("hidden"));
    assert!(!host.layers.exports("private"));
}

#[test]
fn an_import_of_a_library_nobody_ships_names_it_in_the_report() {
    let mut host = SchemeHost::with_libraries(TestClock::new(), &Dirs::none(), GREETING);
    let Halted::Error(report) = halted(&mut host, "(import (hume nonesuch))") else {
        panic!("an unknown library ends the run");
    };
    let first_line = report.lines().next().expect("a report has a first line");
    assert!(first_line.contains("(hume nonesuch)"), "{report}");
}
