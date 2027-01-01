use super::*;

#[test]
fn a_drive_letter_is_no_path_before_a_position() {
    assert_eq!(split("C:12"), None);
    assert_eq!(split(r"src\:12"), None);
    assert_eq!(split(r"C:\a.rs:12"), Some((r"C:\a.rs", 12, None)));
}
