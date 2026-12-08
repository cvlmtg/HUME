//! # Only `hume-scripting` reaches Steel
//!
//! The editor talks to scripts through `hume-scripting` alone, so a Steel
//! value cannot appear anywhere else: `steel_val_fields.rs` then needs to
//! scan only that crate. Two checks keep that true.
//! `only_hume_scripting_depends_on_steel` reads every member's manifest
//! and fails on a `steel`/`steel-*` or `hume-scheme` package any other
//! member declares, normal, dev or build, renamed or not. The one exception
//! is `hume-scheme`'s `vm` bench, which measures it against Steel.
//! `hume_scripting_reexports_no_steel_item` fails on a public re-export or
//! alias of a Steel item, the other way a dependent crate could name one.

use std::str::FromStr;

use arch_lints::manifest::{
    DepKind, Dependency, declared_dependencies, read_manifest, workspace_members,
};
use arch_lints::{crate_source_paths, scan_lines, workspace_root};
use toml::Table;

/// Whether `package` is the Steel engine or the interpreter replacing it.
fn is_scheme_engine(package: &str) -> bool {
    package == "steel" || package.starts_with("steel-") || package == "hume-scheme"
}

/// The one dependency on Steel outside `hume-scripting`.
fn allowed(member: &str, dependency: &Dependency) -> bool {
    member == "hume-scheme" && dependency.kind == DepKind::Dev && dependency.package == "steel-core"
}

#[test]
fn only_hume_scripting_depends_on_steel() {
    let root = workspace_root();
    let workspace = read_manifest(&root.join("Cargo.toml"));
    let members = workspace_members(&root);
    assert!(
        members.iter().any(|member| member == "hume-scripting"),
        "the member list missed hume-scripting: Cargo.toml parsing broke"
    );
    let found: Vec<String> = members
        .iter()
        .filter(|member| *member != "hume-scripting")
        .flat_map(|member| {
            let manifest = read_manifest(&root.join(member).join("Cargo.toml"));
            declared_dependencies(&manifest, &workspace)
                .into_iter()
                .filter(|dependency| {
                    is_scheme_engine(&dependency.package) && !allowed(member, dependency)
                })
                .map(|dependency| {
                    format!("{member}: {} ({:?})", dependency.package, dependency.kind)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        found.is_empty(),
        "only hume-scripting may depend on Steel or hume-scheme; found {found:?}"
    );
}

#[test]
fn hume_scripting_reexports_no_steel_item() {
    let root = workspace_root();
    let paths = crate_source_paths(&root, "hume-scripting", &[]);
    assert!(!paths.is_empty(), "the scan found no source files");
    let violations = scan_lines(&paths, &root, "// steel-reexport-allowed:", |line| {
        let code = line.trim_start();
        let public = ["pub use ", "pub type ", "pub extern crate "]
            .iter()
            .any(|form| code.starts_with(form));
        usize::from(public && (code.contains("steel") || code.contains("SteelVal")))
    });
    assert!(
        violations.is_empty(),
        "\nhume-scripting re-exports a Steel item, so a dependent crate can name it:\n{}",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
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
