//! Reading `Cargo.toml` manifests, for the lints about dependency edges.

use std::path::Path;
use std::str::FromStr;

use toml::{Table, Value};

/// Which table a dependency is declared in, at the top level or under a
/// `[target.<cfg>]` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DepKind {
    Normal,
    Dev,
    Build,
}

const KINDS: [(&str, DepKind); 3] = [
    ("dependencies", DepKind::Normal),
    ("dev-dependencies", DepKind::Dev),
    ("build-dependencies", DepKind::Build),
];

/// One dependency a manifest declares: the package it names and its table.
#[derive(Debug)]
pub struct Dependency {
    pub package: String,
    pub kind: DepKind,
}

/// The parsed manifest at `path`, panicking when it is missing or invalid.
pub fn read_manifest(path: &Path) -> Table {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
    Table::from_str(&text)
        .unwrap_or_else(|err| panic!("{} is not valid TOML: {err}", path.display()))
}

/// The member directories the root `Cargo.toml` at `root` lists.
pub fn workspace_members(root: &Path) -> Vec<String> {
    read_manifest(&root.join("Cargo.toml"))
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(Value::as_array)
        .expect("the root Cargo.toml has no `workspace.members` array")
        .iter()
        .map(|member| {
            member
                .as_str()
                .expect("a workspace member is a string")
                .to_owned()
        })
        .collect()
}

/// The `[package] name` of every member the root manifest at `root` lists.
pub fn workspace_packages(root: &Path) -> Vec<String> {
    workspace_members(root)
        .iter()
        .map(|dir| {
            read_manifest(&root.join(dir).join("Cargo.toml"))
                .get("package")
                .and_then(|package| package.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{dir}/Cargo.toml has no `package.name`"))
                .to_owned()
        })
        .collect()
}

/// Every dependency `manifest` declares, with the package each names: an
/// entry's `package` key when it renames one, else its own key. An entry
/// inherited with `workspace = true` is renamed in the root manifest
/// `workspace`'s `[workspace.dependencies]`, so its package is read there.
pub fn declared_dependencies(manifest: &Table, workspace: &Table) -> Vec<Dependency> {
    let inherited = workspace
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(Value::as_table);
    let targets = manifest
        .get("target")
        .and_then(Value::as_table)
        .into_iter()
        .flat_map(|targets| targets.values().filter_map(Value::as_table));
    std::iter::once(manifest)
        .chain(targets)
        .flat_map(|table| {
            KINDS
                .iter()
                .filter_map(move |(name, kind)| Some((table.get(*name)?.as_table()?, *kind)))
        })
        .flat_map(|(deps, kind)| {
            deps.iter().map(move |(key, spec)| {
                let source = if spec.get("workspace").and_then(Value::as_bool) == Some(true) {
                    inherited
                        .and_then(|table| table.get(key))
                        .unwrap_or_else(|| {
                            panic!("`{key}.workspace = true` has no [workspace.dependencies] entry")
                        })
                } else {
                    spec
                };
                Dependency {
                    package: source
                        .get("package")
                        .and_then(Value::as_str)
                        .unwrap_or(key)
                        .to_owned(),
                    kind,
                }
            })
        })
        .collect()
}
