//! Unix-only tests, gated once at the `mod unix;` declaration in the parent.

use std::os::unix::fs::PermissionsExt;

use super::*;

#[test]
fn a_symlink_is_trusted_as_the_folder_it_names() {
    let disk = disk();
    disk.save(&disk.folder("real"));
    let link = disk.work.join("link");
    std::os::unix::fs::symlink(disk.work.join("real"), &link).unwrap();
    let link = AbsolutePath::from_path(&link, &disk.work).unwrap();
    assert_eq!(disk.read(&link), Ok(true));
}

#[test]
fn an_answer_below_a_folder_others_can_write_to_is_not_saved() {
    let disk = disk();
    let shared = disk.folder("shared");
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o1777)).unwrap();
    let project = disk.folder("shared/project");

    let mut trust = FolderTrust::default();
    let kept = trust.record(&disk.dirs(), &project);

    let why = format!("other users can write to {}", display_form(&shared));
    assert_eq!(kept, Ok(Kept::ThisSession(why)));
    assert_eq!(covers(&trust, Some(&disk.state), &project), Ok(true));
    assert_eq!(disk.read(&project), Ok(false));
}

#[test]
fn the_list_names_each_trusted_folder_and_marks_one_not_saved() {
    let listed = |folder, saved| Listed {
        folder: AbsolutePath::rooted(folder),
        saved,
    };
    insta::assert_snapshot!(
        answers_text(&[listed("/src", true), listed("/tmp/work", false)]),
        @"
    Trusted: language servers, git and plugins work on the files in these folders and the ones below. A repository below one needs its own :trust.
      /src
      /tmp/work  (until HUME quits)
    "
    );
}
