use std::path::PathBuf;

use super::answers::{STAMP, answer_path, save};
use super::*;
use crate::editor::error::named;
use crate::editor::tests::{made_folder, make_repository};

/// A state directory and a `work` folder to answer about, both canonical.
struct Disk {
    _tmp: tempfile::TempDir,
    state: PathBuf,
    work: AbsolutePath,
}

/// Whether an answer `trust` knows of covers `folder`: its own, or one
/// above it no further up than the root of the repository it is in.
fn covers(
    trust: &FolderTrust,
    state: Option<&Path>,
    folder: &AbsolutePath,
) -> Result<bool, String> {
    let reach = Reach::of(folder).map_err(|e| named(folder, e))?;
    trust.answers.trusts(state, reach.folders())
}

fn disk() -> Disk {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir(&work).unwrap();
    Disk {
        state: tmp.path().join("state"),
        work: AbsolutePath::canonicalize(&work).unwrap(),
        _tmp: tmp,
    }
}

impl Disk {
    fn folder(&self, relative: &str) -> AbsolutePath {
        made_folder(&self.work, relative)
    }

    /// `relative` under `work`, made a git repository.
    fn repository(&self, relative: &str) -> AbsolutePath {
        let root = self.folder(relative);
        make_repository(&root);
        root
    }

    /// Whether a session that recorded nothing itself trusts `folder`.
    fn read(&self, folder: &AbsolutePath) -> Result<bool, String> {
        covers(&FolderTrust::default(), Some(&self.state), folder)
    }

    fn save(&self, folder: &AbsolutePath) {
        save(&self.state, folder).unwrap();
    }

    /// HUME's directories with this state directory and no home.
    fn dirs(&self) -> Dirs {
        Dirs {
            state: Some(self.state.clone()),
            ..Dirs::none()
        }
    }
}

/// Every trusted folder `trust` and the state directory hold, by path.
fn trusted(trust: &FolderTrust, disk: &Disk) -> Vec<AbsolutePath> {
    trust
        .answers
        .list(Some(&disk.state))
        .unwrap()
        .into_iter()
        .map(|listed| listed.folder)
        .collect()
}

#[test]
fn a_folder_nobody_answered_for_is_not_trusted() {
    let disk = disk();
    assert_eq!(disk.read(&disk.work), Ok(false));
}

#[test]
fn a_saved_answer_covers_the_folders_below_it_in_another_session() {
    let disk = disk();
    disk.save(&disk.folder("a"));
    assert_eq!(disk.read(&disk.folder("a")), Ok(true));
    assert_eq!(disk.read(&disk.folder("a/b/c")), Ok(true));
    assert_eq!(disk.read(&disk.work), Ok(false));
}

#[test]
fn an_answer_does_not_cover_a_folder_whose_name_only_starts_the_same() {
    let disk = disk();
    disk.save(&disk.folder("foo"));
    assert_eq!(disk.read(&disk.folder("foobar")), Ok(false));
}

#[test]
fn an_answer_above_a_repository_does_not_cover_it() {
    let disk = disk();
    disk.save(&disk.work);
    let repo = disk.repository("repo");
    assert_eq!(disk.read(&repo), Ok(false));
    assert_eq!(disk.read(&disk.folder("repo/src")), Ok(false));
    assert_eq!(disk.read(&disk.folder("plain/deep")), Ok(true));
}

#[test]
fn an_answer_on_a_repository_covers_its_folders_but_not_a_repository_inside_it() {
    let disk = disk();
    let outer = disk.repository("outer");
    let inner = disk.repository("outer/vendor/inner");
    disk.save(&outer);
    assert_eq!(disk.read(&disk.folder("outer/src")), Ok(true));
    assert_eq!(disk.read(&disk.folder("outer/vendor")), Ok(true));
    assert_eq!(disk.read(&inner), Ok(false));
    assert_eq!(disk.read(&disk.folder("outer/vendor/inner/src")), Ok(false));
}

#[test]
fn a_damaged_answer_hides_the_trust_of_the_folder_above() {
    let disk = disk();
    disk.save(&disk.work);
    save_unreadable(&disk.state, &disk.folder("below"));
    assert!(disk.read(&disk.folder("below/x")).is_err());
}

#[test]
fn an_answer_saved_in_another_format_trusts_nothing() {
    let disk = disk();
    let file = answer_path(&disk.state, &disk.work).unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let mut other = STAMP.magic.to_vec();
    other.extend_from_slice(&(STAMP.format - 1).to_le_bytes());
    std::fs::write(&file, other).unwrap();
    assert_eq!(disk.read(&disk.work), Ok(false));
}

#[test]
fn a_session_answer_covers_the_folders_below_it() {
    let disk = disk();
    let mut trust = FolderTrust::default();
    trust.answers.trust_for_session(disk.work.clone());
    assert_eq!(
        covers(&trust, Some(&disk.state), &disk.folder("below")),
        Ok(true)
    );
}

#[test]
fn without_a_state_directory_an_answer_lasts_the_session() {
    let disk = disk();
    let mut trust = FolderTrust::default();
    assert_eq!(
        trust.record(&Dirs::none(), &disk.work),
        Ok(Kept::ThisSession("there is no state directory".to_owned()))
    );
    assert_eq!(covers(&trust, None, &disk.work), Ok(true));
}

/// An answer is saved where nobody else can write to the folder or to one
/// above it, and lasts the session elsewhere, naming the folder that is why.
#[test]
fn an_answer_is_saved_unless_another_user_can_write_to_the_folder() {
    let disk = disk();
    let mut trust = FolderTrust::default();

    let kept = trust.record(&disk.dirs(), &disk.work);

    match hume_platform::io::writable_by_others(&disk.work).unwrap() {
        None => {
            assert_eq!(kept, Ok(Kept::Saved));
            assert_eq!(disk.read(&disk.work), Ok(true));
            let listed = trust.answers.list(Some(&disk.state)).unwrap();
            assert_eq!(
                listed,
                [Listed {
                    folder: disk.work.clone(),
                    saved: true
                }]
            );
        }
        Some(shared) => {
            let why = format!("other users can write to {}", display_form(&shared));
            assert_eq!(kept, Ok(Kept::ThisSession(why)));
            assert_eq!(disk.read(&disk.work), Ok(false));
        }
    }
}

#[test]
fn every_trusted_folder_is_listed_by_path_with_whether_it_is_saved() {
    let disk = disk();
    let (a, b) = (disk.folder("a"), disk.folder("b"));
    disk.save(&b);
    let mut trust = FolderTrust::default();
    trust.answers.trust_for_session(a.clone());

    let listed = |folder, saved| Listed { folder, saved };
    assert_eq!(
        trust.answers.list(Some(&disk.state)),
        Ok(vec![listed(a, false), listed(b, true)])
    );
}

#[test]
fn with_no_answer_nothing_is_listed() {
    let disk = disk();
    assert_eq!(
        FolderTrust::default().answers.list(Some(&disk.state)),
        Ok(vec![])
    );
    assert_eq!(FolderTrust::default().answers.list(None), Ok(vec![]));
}

#[test]
fn untrusting_a_folder_removes_its_answer_and_those_below() {
    let disk = disk();
    let (a, sub, deep) = (
        disk.folder("a"),
        disk.folder("a/sub"),
        disk.folder("a/x/deep"),
    );
    disk.save(&a);
    disk.save(&deep);
    let mut trust = FolderTrust::default();
    trust.answers.trust_for_session(sub.clone());

    trust.untrust(Some(&disk.state), &a).unwrap();

    assert_eq!(trusted(&trust, &disk), vec![]);
    for folder in [&a, &sub, &deep] {
        assert_eq!(covers(&trust, Some(&disk.state), folder), Ok(false));
    }
}

#[test]
fn untrusting_a_folder_trusted_through_one_above_is_refused_naming_it() {
    let disk = disk();
    let (a, vendor) = (disk.folder("a"), disk.folder("a/vendor"));
    disk.save(&a);
    let mut trust = FolderTrust::default();

    let refused = trust.untrust(Some(&disk.state), &vendor).unwrap_err();

    assert!(refused.contains(&display_form(&a)), "{refused}");
    assert_eq!(trusted(&trust, &disk), vec![a]);
    assert_eq!(covers(&trust, Some(&disk.state), &vendor), Ok(true));
}

#[test]
fn untrusting_a_repository_below_a_trusted_folder_drops_its_own_answer() {
    let disk = disk();
    let repo = disk.repository("repo");
    disk.save(&disk.work);
    disk.save(&repo);
    let mut trust = FolderTrust::default();

    trust.untrust(Some(&disk.state), &repo).unwrap();

    assert_eq!(trusted(&trust, &disk), vec![disk.work.clone()]);
    assert_eq!(covers(&trust, Some(&disk.state), &repo), Ok(false));
}

#[test]
fn untrusting_a_folder_leaves_one_whose_name_only_starts_the_same() {
    let disk = disk();
    let (a, ab) = (disk.folder("a"), disk.folder("ab"));
    disk.save(&a);
    disk.save(&ab);
    let mut trust = FolderTrust::default();

    trust.untrust(Some(&disk.state), &a).unwrap();

    assert_eq!(trusted(&trust, &disk), vec![ab]);
}

#[cfg(unix)]
mod unix;
