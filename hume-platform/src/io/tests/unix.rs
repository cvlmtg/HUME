use super::*;

#[test]
fn write_file_new_through_dangling_symlink_creates_target_leaves_link() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target.txt");
    let link = dir.path().join("link.txt");
    symlink(&target, &link).unwrap(); // target does not exist yet, so it's dangling

    let meta = write_file_new("hello\n", &AbsolutePath::rooted(&link)).unwrap();

    assert!(
        !target.is_symlink() && target.exists(),
        "target must be a real file"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello\n");
    assert_eq!(
        meta.resolved_path().as_path(),
        crate::path::strip_unc_prefix(std::fs::canonicalize(&target).unwrap()),
        "FileMeta must key on the resolved target, not the link"
    );
    assert!(
        std::fs::symlink_metadata(&link).unwrap().is_symlink(),
        "the symlink itself must survive the write"
    );
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        target,
        "the symlink must still point at the same target"
    );
}

#[test]
fn write_file_new_through_symlink_chain_follows_to_final_target() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("final.txt");
    let middle = dir.path().join("middle.txt");
    let link = dir.path().join("link.txt");
    symlink(&target, &middle).unwrap();
    symlink(&middle, &link).unwrap();

    write_file_new("chain\n", &AbsolutePath::rooted(&link)).unwrap();

    assert_eq!(std::fs::read_to_string(&target).unwrap(), "chain\n");
    assert!(std::fs::symlink_metadata(&middle).unwrap().is_symlink());
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
}

#[test]
fn write_file_new_symlink_cycle_errors_instead_of_looping() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    symlink(&b, &a).unwrap();
    symlink(&a, &b).unwrap();

    let Err(err) = write_file_new("x\n", &AbsolutePath::rooted(&a)) else {
        panic!("a symlink cycle must error, not succeed");
    };
    assert!(
        err.to_string().contains("levels of symbolic links"),
        "got: {err}"
    );
}

#[test]
fn write_private_file_is_private_to_the_owner() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt.dump");

    write_private_file(b"secret\n", &path).unwrap();

    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn read_own_file_refuses_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("secret");
    let link = dir.path().join("f.txt.dump");
    std::fs::write(&target, "secret\n").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();

    assert_eq!(
        check_own_file(&link).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    assert!(read_own_file(&link).is_err());
}

#[test]
fn create_private_dir_all_makes_new_levels_private_and_leaves_existing_ones() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let nested = dir.path().join("a").join("b");

    create_private_dir_all(&nested).unwrap();

    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(dir.path()), 0o755);
    assert_eq!(mode(&dir.path().join("a")), 0o700);
    assert_eq!(mode(&nested), 0o700);
}

#[test]
fn a_folder_below_one_its_group_can_write_to_is_writable_by_others() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    let project = shared.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::set_permissions(&project, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o770)).unwrap();

    assert_eq!(writable_by_others(&project).unwrap(), Some(shared));
}

#[test]
fn a_folder_is_open_to_others_by_its_mode_or_its_owner() {
    use nix::unistd::Uid;

    let (me, root, other) = (Uid::from_raw(501), Uid::from_raw(0), Uid::from_raw(502));
    for (mode, owner, open) in [
        (0o755, me, false),
        (0o700, me, false),
        (0o755, root, false),
        (0o755, other, true),
        (0o700, other, true),
        (0o775, me, true),
        (0o775, root, true),
        (0o757, me, true),
        (0o1777, root, true),
    ] {
        assert_eq!(open_to_others(mode, owner, me), open, "{mode:o} {owner}");
    }
}

#[test]
fn a_folder_is_the_users_own_by_its_mode_and_a_symlink_to_one_is_not() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    for (mode, own) in [(0o700, true), (0o755, true), (0o775, false), (0o777, false)] {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(is_own_folder(&folder).unwrap(), own, "{mode:o}");
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    assert!(!is_own_folder(&link).unwrap());
}

#[test]
fn a_private_dir_is_new_and_the_users_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");

    create_private_dir(&private).unwrap();
    let mode = std::fs::metadata(&private).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    assert_eq!(
        create_private_dir(&private).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
}
