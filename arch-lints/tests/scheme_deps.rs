//! # Only `hume-scripting` reaches the interpreter
//!
//! The editor talks to scripts through `hume-scripting` alone, so an
//! interpreter value cannot appear anywhere else: `scheme_value_fields.rs`
//! then needs to scan only that crate. Two checks keep that true.
//! `only_hume_scripting_depends_on_hume_scheme` reads every member's
//! manifest and fails on a `hume-scheme` package any other member declares,
//! normal, dev or build, renamed or not. It also fails on a `steel` or
//! `steel-*` package any member declares, but for the one that is the
//! baseline `hume-scheme`'s `vm` bench measures against: its dev-dependency
//! on `steel-core`.
//! `hume_scripting_reexports_no_hume_scheme_item` fails on a public
//! re-export or alias of a `hume_scheme` item, the other way a dependent
//! crate could name one.

use std::str::FromStr;

use arch_lints::manifest::{
    DepKind, Dependency, declared_dependencies, read_manifest, workspace_members,
};
use arch_lints::{crate_source_paths, scan_lines, workspace_root};
use toml::Table;

/// Whether `member` may not declare `dependency`.
fn refused(member: &str, dependency: &Dependency) -> bool {
    let package = dependency.package.as_str();
    if package == "steel" || package.starts_with("steel-") {
        !(member == "hume-scheme" && dependency.kind == DepKind::Dev && package == "steel-core")
    } else {
        package == "hume-scheme" && member != "hume-scripting"
    }
}

/// Whether the line `code` re-exports or aliases an interpreter item for
/// other crates.
fn reexports_interpreter_item(code: &str) -> bool {
    let code = code.trim_start();
    ["pub use ", "pub type ", "pub extern crate "]
        .iter()
        .any(|form| code.starts_with(form))
        && code.contains("hume_scheme")
}

#[test]
fn only_hume_scripting_depends_on_hume_scheme() {
    let root = workspace_root();
    let workspace = read_manifest(&root.join("Cargo.toml"));
    let members = workspace_members(&root);
    assert!(
        members.iter().any(|member| member == "hume-scripting"),
        "the member list missed hume-scripting: Cargo.toml parsing broke"
    );
    let found: Vec<String> = members
        .iter()
        .flat_map(|member| {
            let manifest = read_manifest(&root.join(member).join("Cargo.toml"));
            declared_dependencies(&manifest, &workspace)
                .into_iter()
                .filter(|dependency| refused(member, dependency))
                .map(|dependency| {
                    format!("{member}: {} ({:?})", dependency.package, dependency.kind)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        found.is_empty(),
        "only hume-scripting may depend on hume-scheme, and only hume-scheme's \
         bench on steel-core; found {found:?}"
    );
}

#[test]
fn hume_scripting_reexports_no_hume_scheme_item() {
    let root = workspace_root();
    let paths = crate_source_paths(&root, "hume-scripting", &[]);
    assert!(!paths.is_empty(), "the scan found no source files");
    let violations = scan_lines(&paths, &root, "// scheme-reexport-allowed:", |line| {
        usize::from(reexports_interpreter_item(line))
    });
    assert!(
        violations.is_empty(),
        "\nhume-scripting re-exports a hume-scheme item, so a dependent crate can name it:\n{}",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn a_dependency_on_the_interpreter_or_on_steel_is_refused_outside_its_one_place() {
    let dependency = |package: &str, kind| Dependency {
        package: package.to_owned(),
        kind,
    };
    for (member, package, kind, expected) in [
        ("hume-editor", "hume-scheme", DepKind::Normal, true),
        ("hume-editor", "hume-scheme", DepKind::Dev, true),
        ("arch-lints", "hume-scheme", DepKind::Build, true),
        ("hume-scripting", "hume-scheme", DepKind::Normal, false),
        ("hume-scripting", "steel-core", DepKind::Normal, true),
        ("hume-scripting", "steel-core", DepKind::Dev, true),
        ("hume-editor", "steel", DepKind::Normal, true),
        ("hume-scheme", "steel-core", DepKind::Normal, true),
        ("hume-scheme", "steel-parser", DepKind::Dev, true),
        ("hume-scheme", "steel-core", DepKind::Dev, false),
        ("hume-editor", "slotmap", DepKind::Normal, false),
        ("hume-editor", "stainless-steel", DepKind::Normal, false),
    ] {
        assert_eq!(
            refused(member, &dependency(package, kind)),
            expected,
            "{member}: {package} ({kind:?})"
        );
    }
}

#[test]
fn a_public_reexport_or_alias_of_an_interpreter_item_is_found() {
    for line in [
        "pub use hume_scheme::Value;",
        "    pub use hume_scheme::{Heap, Value};",
        "pub type Root = hume_scheme::Rooted;",
        "pub extern crate hume_scheme;",
    ] {
        assert!(reexports_interpreter_item(line), "{line}");
    }
    for line in [
        "use hume_scheme::Value;",
        "pub(crate) use hume_scheme::Value;",
        "pub use scheme_host::SchemeHost;",
        "pub fn root(&self) -> &hume_scheme::Rooted {",
    ] {
        assert!(!reexports_interpreter_item(line), "{line}");
    }
}

#[test]
fn declared_dependencies_names_each_package_with_its_table() {
    let workspace = Table::from_str(
        "[workspace.dependencies]\nengine = { package = \"steel-core\", version = \"0.8\" }\nslotmap = \"1\"\n",
    )
    .expect("valid TOML");
    let manifest = Table::from_str(
        "[package]\nname = \"x\"\n\n[dependencies]\nslotmap.workspace = true\nrope = { package = \"hume-rope\", path = \"../hume-rope\" }\n\n[dev-dependencies]\nengine.workspace = true\n\n[target.'cfg(unix)'.build-dependencies]\ncc = \"1\"\n",
    )
    .expect("valid TOML");
    let mut found: Vec<(String, DepKind)> = declared_dependencies(&manifest, &workspace)
        .into_iter()
        .map(|dependency| (dependency.package, dependency.kind))
        .collect();
    found.sort_unstable();
    assert_eq!(
        found,
        [
            ("cc".to_owned(), DepKind::Build),
            ("hume-rope".to_owned(), DepKind::Normal),
            ("slotmap".to_owned(), DepKind::Normal),
            ("steel-core".to_owned(), DepKind::Dev),
        ]
    );
}
