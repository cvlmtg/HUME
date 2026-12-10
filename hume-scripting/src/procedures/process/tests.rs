use super::*;
use crate::host::EditorHost;
use crate::testing::site_host::SiteHost;

#[test]
fn no_cwd_is_the_editors() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    let site = ProgramSite::new(host.workspace(), None);
    assert_eq!(site.cwd.as_path(), dir.path());
}

#[test]
fn a_given_cwd_is_the_sites() {
    let (editor, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut host = SiteHost::at(editor.path());
    let cwd = AbsolutePath::canonicalize(other.path()).unwrap();
    let site = ProgramSite::new(host.workspace(), Some(cwd.clone()));
    assert_eq!(site.cwd, cwd);
}

#[test]
fn the_site_carries_the_editors_search_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    host.search_path = Some("a:b".into());
    let site = ProgramSite::new(host.workspace(), None);
    assert_eq!(site.search_path.as_deref(), Some("a:b".as_ref()));
}
