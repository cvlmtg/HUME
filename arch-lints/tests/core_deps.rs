//! # `hume-core` stays a leaf
//!
//! `hume-core` holds the data two or more crates share, so every crate can
//! depend on it. That only holds while it depends on no workspace crate: a
//! dependency edge into one would make the shared crate part of that crate's
//! cycle risk. Third-party crates are fine.
//! `hume_core_depends_on_no_workspace_crate` reads its manifest and fails on
//! any workspace package it declares, normal, dev or build, renamed or not.

use std::str::FromStr;

use arch_lints::manifest::{declared_dependencies, read_manifest, workspace_packages};
use toml::Table;

/// The packages `manifest` declares that are among `members`.
fn workspace_dependencies(manifest: &Table, workspace: &Table, members: &[String]) -> Vec<String> {
    declared_dependencies(manifest, workspace)
        .into_iter()
        .map(|dependency| dependency.package)
        .filter(|name| members.contains(name))
        .collect()
}

#[test]
fn hume_core_depends_on_no_workspace_crate() {
    let root = arch_lints::workspace_root();
    let members = workspace_packages(&root);
    assert!(
        members.iter().any(|name| name == "hume-core"),
        "workspace_packages missed hume-core: Cargo.toml parsing broke"
    );
    let workspace = read_manifest(&root.join("Cargo.toml"));
    let manifest = read_manifest(&root.join("hume-core/Cargo.toml"));
    let found = workspace_dependencies(&manifest, &workspace, &members);
    assert!(
        found.is_empty(),
        "hume-core depends on workspace crates {found:?}; it may depend only on third-party crates"
    );
}

#[test]
fn workspace_dependencies_names_each_workspace_package_however_spelled() {
    let manifest = Table::from_str(
        "[package]\nname = \"x\"\n\n[dependencies]\nglobset = \"0.4\"\nrope = { package = \"hume-rope\", path = \"../hume-rope\" }\n\n[dev-dependencies.hume-grid]\npath = \"../hume-grid\"\n",
    )
    .expect("valid TOML");
    let members = ["hume-rope".to_owned(), "hume-grid".to_owned()];
    let mut names = workspace_dependencies(&manifest, &Table::new(), &members);
    names.sort_unstable();
    assert_eq!(names, ["hume-grid", "hume-rope"]);
}
