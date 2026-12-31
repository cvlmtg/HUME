use super::*;
use std::time::Duration;

// FileSignature must compare on size as well as mtime: some filesystems
// (HFS+, FAT) only report mtime to one-second resolution, so a same-second
// rewrite would be invisible to mtime alone. A mtime-only implementation
// would pass every other test in this module but silently miss this one.
#[test]
fn signature_differs_on_size_alone_when_mtime_matches() {
    let mtime = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000));
    let a = FileSignature { mtime, size: 10 };
    let b = FileSignature { mtime, size: 11 };
    assert_ne!(a, b);
}

#[test]
fn signature_equal_when_mtime_and_size_match() {
    let mtime = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000));
    let a = FileSignature { mtime, size: 10 };
    let b = FileSignature { mtime, size: 10 };
    assert_eq!(a, b);
}

#[test]
fn signature_differs_on_earlier_mtime_too() {
    // Equality, not ordering: restoring a file from a backup moves mtime
    // *backwards*, and that must still register as a change.
    let earlier = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(500));
    let later = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000));
    let a = FileSignature {
        mtime: later,
        size: 10,
    };
    let b = FileSignature {
        mtime: earlier,
        size: 10,
    };
    assert_ne!(a, b);
}

#[test]
fn read_signature_reflects_write_file_new() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt");

    let meta = write_file_new("hello\n", &AbsolutePath::rooted(&path)).unwrap();
    let on_disk = read_signature(&path).unwrap();
    assert_eq!(meta.signature(), on_disk);
}

#[test]
fn write_file_atomic_refreshes_signature_so_self_write_is_not_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt");
    std::fs::write(&path, "initial\n").unwrap();

    let mut meta = read_file_meta(&AbsolutePath::rooted(&path)).unwrap();
    write_file_atomic("updated\n", &mut meta, false).unwrap();

    // The rename swaps in a fresh inode, which always changes mtime. If
    // `write_file_atomic` didn't refresh `meta.signature` after persisting,
    // this would spuriously report a change on the very next check.
    let on_disk = read_signature(&path).unwrap();
    assert_eq!(meta.signature(), on_disk);
}

#[test]
fn write_file_new_on_plain_missing_path_is_unaffected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.txt");

    let meta = write_file_new("hi\n", &AbsolutePath::rooted(&path)).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "hi\n");
    assert_eq!(
        meta.resolved_path().as_path(),
        crate::path::strip_unc_prefix(std::fs::canonicalize(&path).unwrap())
    );
}

#[test]
fn write_private_file_round_trips_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt.dump");

    write_private_file(b"a\r\nb\n", &path).unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), b"a\r\nb\n");
}

#[test]
fn write_private_file_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt.dump");
    std::fs::write(&path, "older crash\n").unwrap();

    write_private_file(b"newer crash\n", &path).unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "newer crash\n");
}

#[test]
fn read_own_file_reads_a_regular_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.txt.dump");
    std::fs::write(&path, "a\r\nb\n").unwrap();

    check_own_file(&path).unwrap();
    assert_eq!(read_own_file(&path).unwrap(), "a\r\nb\n");
}

#[test]
fn open_own_file_reads_content_that_is_not_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.undo");
    std::fs::write(&path, [0xff, 0x00, 0xfe]).unwrap();

    let mut content = Vec::new();
    std::io::Read::read_to_end(&mut open_own_file(&path).unwrap(), &mut content).unwrap();
    assert_eq!(content, vec![0xff, 0x00, 0xfe]);
}

#[test]
fn create_private_dir_all_creates_every_missing_level() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("a").join("b");

    create_private_dir_all(&nested).unwrap();

    assert!(nested.is_dir());
}

#[test]
fn a_file_is_no_folder_of_the_users_own_and_a_missing_path_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, b"x").unwrap();

    assert!(!is_own_folder(&file).unwrap());
    assert_eq!(
        is_own_folder(&dir.path().join("missing"))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::NotFound
    );
}

#[cfg(unix)]
mod unix;
