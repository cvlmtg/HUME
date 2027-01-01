use super::*;

#[test]
fn is_safe_segment_empty_is_rejected() {
    assert!(!is_safe_segment(""));
}

#[test]
fn is_safe_segment_dot_is_rejected() {
    assert!(!is_safe_segment("."));
}

#[test]
fn is_safe_segment_dotdot_is_rejected() {
    assert!(!is_safe_segment(".."));
}

#[test]
fn is_safe_segment_forward_slash_is_rejected() {
    assert!(!is_safe_segment("a/b"));
}

#[test]
fn is_safe_segment_backslash_is_rejected() {
    assert!(!is_safe_segment(r"a\b"));
}

#[test]
fn is_safe_segment_nul_is_rejected() {
    assert!(!is_safe_segment("a\0b"));
}

#[test]
fn is_safe_segment_quote_is_rejected() {
    assert!(!is_safe_segment("a\"b"));
}

#[test]
fn is_safe_segment_colon_is_rejected() {
    // "c:evil" would make PathBuf::push treat the segment as a Windows
    // drive-relative root, escaping the sandboxed base directory.
    assert!(!is_safe_segment("c:evil"));
    assert!(!is_safe_segment("a:b"));
}

#[test]
fn is_safe_segment_version_string_is_valid() {
    // Dots within a segment are fine (e.g. "v1.2.3").
    assert!(is_safe_segment("v1.2.3"));
}

#[test]
fn is_safe_segment_plain_name_is_valid() {
    assert!(is_safe_segment("vim-keybind"));
}
