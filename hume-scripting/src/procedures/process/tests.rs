use super::*;
use crate::testing::site_host::SiteHost;

#[test]
fn no_cwd_is_the_editors() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    let site = ProgramSite::new(&mut host, None, "f").unwrap();
    assert_eq!(site.cwd.as_path(), dir.path());
}

#[test]
fn a_relative_cwd_joins_onto_the_editors() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    let site = ProgramSite::new(&mut host, Some(Path::new("sub/x")), "f").unwrap();
    assert_eq!(site.cwd.as_path(), dir.path().join("sub").join("x"));
}

#[test]
fn an_absolute_cwd_stays_itself() {
    let (editor, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut host = SiteHost::at(editor.path());
    let site = ProgramSite::new(&mut host, Some(other.path()), "f").unwrap();
    assert_eq!(site.cwd.as_path(), other.path());
}

#[test]
fn a_cwd_that_cannot_be_made_absolute_is_refused_naming_the_parameter() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    let path = Path::new(if cfg!(windows) { "Q:x" } else { "missing/../x" });
    let refused = ProgramSite::new(&mut host, Some(path), "f")
        .err()
        .expect("the path is refused");
    assert!(
        refused.starts_with(&format!("f: {}: ", path.display())),
        "{refused}"
    );
}

#[test]
fn the_site_carries_the_editors_search_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    host.search_path = Some("a:b".into());
    let site = ProgramSite::new(&mut host, Some(Path::new("sub")), "f").unwrap();
    assert_eq!(site.search_path.as_deref(), Some("a:b".as_ref()));
}
