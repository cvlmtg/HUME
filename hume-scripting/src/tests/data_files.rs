//! `stems-with-suffix`, `data-file-names` and `data-file` through Steel,
//! with an absolute and a relative directory.

use crate::ScriptingHost;
use crate::testing::site_host::SiteHost;
use hume_platform::dirs::Dirs;
use std::path::{MAIN_SEPARATOR, Path};

/// A directory `data` holding `a.scm`, `a-b.scm`, `b.scm`, `.scm` and
/// `c.txt`, with `x.scm` beside it and `x.toml`, `y.toml`, `.toml` in `toml`.
fn tree() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("create temp dir");
    let write = |rel: &str| {
        let path = root.path().join(rel);
        std::fs::create_dir_all(path.parent().expect("a file has a parent"))
            .expect("create parent dir");
        std::fs::write(path, "").expect("write file");
    };
    for rel in [
        "data/a.scm",
        "data/a-b.scm",
        "data/b.scm",
        "data/.scm",
        "data/c.txt",
        "x.scm",
        "toml/x.toml",
        "toml/y.toml",
        "toml/.toml",
    ] {
        write(rel);
    }
    root
}

/// Evaluates `body` with `(expect-equal what got want)` defined, in an
/// editor whose working directory is `cwd`.
fn run(cwd: &Path, body: &str) {
    let src = format!(
        r#"(define (expect-equal what got want)
             (unless (equal? got want)
               (error (string-append what ": " (to-string got)))))
           {body}"#
    );
    ScriptingHost::for_testing(&Dirs::none())
        .eval_source(&src, &mut SiteHost::at(cwd))
        .expect("the checks hold");
}

/// `path` as a Scheme string literal.
fn lit(path: &Path) -> String {
    format!("{:?}", path.to_string_lossy())
}

#[test]
fn listings_hold_for_absolute_and_relative_dirs() {
    let root = tree();
    let data = lit(&root.path().join("data"));
    let toml = lit(&root.path().join("toml"));
    let missing = lit(&root.path().join("missing"));
    run(
        root.path(),
        &format!(
            r#"
            (expect-equal "names" (data-file-names {data}) '("a" "a-b" "b"))
            (expect-equal "names relative" (data-file-names "data") '("a" "a-b" "b"))
            (expect-equal "names missing" (data-file-names {missing}) '())
            (expect-equal "stems" (stems-with-suffix {toml} ".toml") '("x" "y"))
            (expect-equal "stems relative" (stems-with-suffix "toml" ".toml") '("x" "y"))
            (expect-equal "stems missing" (stems-with-suffix {missing} ".toml") '())
            "#
        ),
    );
}

#[test]
fn data_file_joins_dir_as_written_and_refuses_what_is_not_inside_it() {
    let root = tree();
    let sep = MAIN_SEPARATOR;
    let absolute = root.path().join("data");
    let want_absolute = format!("{}{sep}a.scm", absolute.display());
    run(
        root.path(),
        &format!(
            r#"
            (expect-equal "relative" (data-file "data" "a") "data{sep_lit}a.scm")
            (expect-equal "relative as written" (data-file "./data" "a-b") ".{sep_lit}data{sep_lit}a-b.scm")
            (expect-equal "absolute" (data-file {absolute} "a") {want})
            (expect-equal "no such stem" (data-file "data" "zz") #f)
            (expect-equal "outside the dir" (data-file "data" "../x") #f)
            (expect-equal "missing dir" (data-file "missing" "a") #f)
            "#,
            sep_lit = if sep == '\\' {
                "\\\\".to_string()
            } else {
                sep.to_string()
            },
            absolute = lit(&absolute),
            want = lit(Path::new(&want_absolute)),
        ),
    );
}
