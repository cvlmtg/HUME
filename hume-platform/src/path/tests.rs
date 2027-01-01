use std::path::PathBuf;

use super::*;

// ── expand_with ───────────────────────────────────────────────────────────

fn no_env(_: &str) -> Result<String, std::env::VarError> {
    Err(std::env::VarError::NotPresent)
}

fn home(h: &'static str) -> impl FnOnce() -> Option<PathBuf> {
    move || Some(PathBuf::from(h))
}

fn no_home() -> Option<PathBuf> {
    None
}

#[test]
fn expand_absolute_path_is_borrowed() {
    let result = expand_with("/abs/path", no_env, no_home);
    assert!(matches!(result, std::borrow::Cow::Borrowed(_)));
    assert_eq!(result, "/abs/path");
}

#[test]
fn expand_relative_path_is_borrowed() {
    let result = expand_with("relative/path", no_env, no_home);
    assert!(matches!(result, std::borrow::Cow::Borrowed(_)));
    assert_eq!(result, "relative/path");
}

#[test]
fn expand_tilde_alone() {
    let result = expand_with("~", no_env, home("/home/user"));
    assert_eq!(result, "/home/user");
}

#[test]
fn expand_tilde_slash() {
    let result = expand_with("~/foo", no_env, home("/home/user"));
    assert_eq!(result, "/home/user/foo");
}

#[test]
fn expand_tilde_user_form_unchanged() {
    let result = expand_with("~alice/foo", no_env, home("/home/user"));
    // `~alice` is not expanded (no getpwnam).
    assert_eq!(result, "~alice/foo");
}

#[test]
fn expand_tilde_mid_string_unchanged() {
    let result = expand_with("/foo~bar", no_env, no_home);
    assert_eq!(result, "/foo~bar");
}

#[test]
fn expand_tilde_home_unset_leaves_literal() {
    let result = expand_with("~/foo", no_env, no_home);
    assert_eq!(result, "~/foo");
}

// ── expand_home_with ──────────────────────────────────────────────────────

#[test]
fn expand_home_replaces_only_a_leading_tilde() {
    for (text, expected) in [
        ("~", "/home/user"),
        ("~/foo", "/home/user/foo"),
        ("~//etc", "/home/user//etc"),
        ("~alice/foo", "~alice/foo"),
        ("a/~/b", "a/~/b"),
        ("~/$HOME/%HOME%", "/home/user/$HOME/%HOME%"),
    ] {
        assert_eq!(expand_home_with(text, home("/home/user")), expected);
    }
    assert_eq!(expand_home_with("~/foo", no_home), "~/foo");
}

// ── split_path_at_sep ─────────────────────────────────────────────────────

#[test]
fn split_simple() {
    assert_eq!(split_path_at_sep("foo/bar"), ("foo/", "bar"));
}

#[test]
fn split_absolute() {
    assert_eq!(split_path_at_sep("/tmp/alpha"), ("/tmp/", "alpha"));
}

#[test]
fn split_trailing_sep() {
    assert_eq!(split_path_at_sep("/tmp/alpha/"), ("/tmp/alpha/", ""));
}

#[test]
fn split_no_sep() {
    assert_eq!(split_path_at_sep("foo"), ("", "foo"));
}

#[test]
fn split_empty() {
    assert_eq!(split_path_at_sep(""), ("", ""));
}

#[test]
fn split_root_only() {
    assert_eq!(split_path_at_sep("/"), ("/", ""));
}

// ── relative_to ───────────────────────────────────────────────────────────

#[test]
fn relative_to_strips_the_base() {
    let path = AbsolutePath::rooted(Path::new("/a/b").join("sub").join("f.rs"));
    assert_eq!(
        relative_to(&path, &AbsolutePath::rooted("/a/b")),
        Some(Path::new("sub").join("f.rs"))
    );
}

#[test]
fn relative_to_is_none_outside_the_base() {
    assert_eq!(
        relative_to(
            &AbsolutePath::rooted("/x/f.rs"),
            &AbsolutePath::rooted("/a/b")
        ),
        None
    );
}

#[test]
fn relative_to_matches_whole_components_only() {
    assert_eq!(
        relative_to(
            &AbsolutePath::rooted("/a/bc/f.rs"),
            &AbsolutePath::rooted("/a/b")
        ),
        None
    );
}

#[test]
fn relative_to_the_base_itself_is_empty() {
    assert_eq!(
        relative_to(&AbsolutePath::rooted("/a/b"), &AbsolutePath::rooted("/a/b")),
        Some(PathBuf::new())
    );
}

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

// ── mirrored_under ────────────────────────────────────────────────────────

#[test]
fn mirrored_under_has_no_mirror_for_a_root() {
    let base = AbsolutePath::rooted("/undo");
    assert_eq!(
        mirrored_under(&base, &AbsolutePath::rooted("/"), ".undo"),
        None
    );
}

// ── AbsolutePath::mirrored_at ─────────────────────────────────────────────

#[test]
fn a_mirror_names_the_path_it_mirrors() {
    let base = AbsolutePath::rooted("/state/trust");
    for path in ["/work", "/work/a.b/project", "/work/.hidden", "/work/end."] {
        let path = AbsolutePath::rooted(path);
        let mirror = mirrored_under(&base, &path, ".trust").unwrap();
        assert_eq!(
            AbsolutePath::mirrored_at(&base, &mirror, ".trust"),
            Some(path)
        );
    }
}

#[test]
fn a_file_that_mirrors_nothing_names_no_path() {
    let base = AbsolutePath::rooted("/state/trust");
    let mirror = mirrored_under(&base, &AbsolutePath::rooted("/work/project"), ".trust").unwrap();
    let other_suffix = mirror.with_extension("undo");
    let elsewhere = AbsolutePath::rooted("/other/work/project.trust");
    for file in [other_suffix.as_path(), elsewhere.as_path()] {
        assert_eq!(AbsolutePath::mirrored_at(&base, file, ".trust"), None);
    }
}
