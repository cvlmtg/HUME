use super::*;
use crate::run_state::ProgramSite;
use crate::testing::site_host::SiteHost;
use crate::testing::test_support::RunHarness;

/// The site a run on `host` gets for a program in `cwd`.
fn site(host: &mut SiteHost, cwd: Option<AbsolutePath>) -> ProgramSite {
    RunHarness::new()
        .run_on(host)
        .permit_program("run-capture!", cwd)
        .expect("the run may start a program")
}

#[test]
fn no_cwd_is_the_editors() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    assert_eq!(site(&mut host, None).cwd().as_path(), dir.path());
}

#[test]
fn a_given_cwd_is_the_sites() {
    let (editor, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut host = SiteHost::at(editor.path());
    let cwd = AbsolutePath::canonicalize(other.path()).unwrap();
    assert_eq!(site(&mut host, Some(cwd.clone())).cwd(), &cwd);
}

#[test]
fn the_site_carries_the_editors_search_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = SiteHost::at(dir.path());
    host.search_path = Some("a:b".into());
    let site = site(&mut host, None);
    assert_eq!(site.launch().search_path, Some("a:b".as_ref()));
}
