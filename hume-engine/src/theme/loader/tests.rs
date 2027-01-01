use hume_grid::Rgb;
use std::path::Path;

use super::*;
use crate::types::{Modifiers, UnderlineStyle};
use tempfile::TempDir;

// ── Test fixture helpers ──────────────────────────────────────────────────

fn write_theme(dir: &Path, name: &str, content: &str) {
    std::fs::write(dir.join(format!("{name}.toml")), content).expect("failed to write test theme");
}

fn paths(dir: &Path) -> Vec<PathBuf> {
    vec![dir.to_path_buf()]
}

/// Unwrap the one `ThemeError::InFile` wrapper a file-sourced error carries,
/// for tests that assert on the inner variant regardless of which file it came
/// from.
///
/// Not recursive: a file-sourced error is attributed once, since a second
/// wrap prints two paths for one error and the outer (less specific) one
/// wins the reader's eye. `inner` panics on a double wrap, in every test that
/// reaches for the inner variant.
fn inner(err: &ThemeError) -> &ThemeError {
    match err {
        ThemeError::InFile { error, .. } => {
            assert!(
                !matches!(**error, ThemeError::InFile { .. }),
                "error attributed to a file twice: {err}"
            );
            error
        }
        other => other,
    }
}

/// The path a file-sourced error is attributed to, for tests that assert on
/// the attribution itself rather than on the error inside it.
fn attributed_file(err: &ThemeError) -> &Path {
    match err {
        ThemeError::InFile { path, .. } => path,
        other => panic!("expected an InFile-attributed error, got: {other}"),
    }
}

/// The warning among `loaded.warnings` matching `predicate`. Panics unless
/// exactly one does. `predicate` sees each warning through `inner`, so it
/// matches on the payload regardless of file attribution; the returned
/// reference is the original (possibly `InFile`-wrapped) entry, so a caller
/// that also wants the attributed path can pass it to `attributed_file`.
fn the_warning(loaded: &LoadedTheme, predicate: impl Fn(&ThemeError) -> bool) -> &ThemeError {
    let matches: Vec<&ThemeError> = loaded
        .warnings
        .iter()
        .filter(|w| predicate(inner(w)))
        .collect();
    match matches.as_slice() {
        [w] => w,
        _ => panic!(
            "expected exactly one warning matching the predicate, got: {:?}",
            loaded.warnings
        ),
    }
}

/// A malformed key still resolves, to the default (empty) style Helix also
/// gives a bad key, not to whatever its dot-notation ancestor would supply.
/// This is what "warn and load" means in practice: the key isn't dropped,
/// its slot is just empty, so it still blocks fallback the way a real entry
/// would. Only holds when *nothing* in the entry parsed; see
/// `assert_bad_style_field` for the partial case.
fn assert_resolves_to_default_style(loaded: &LoadedTheme, key: &'static str) {
    assert_eq!(
        loaded.theme.resolve_by_name(crate::types::Scope(key)),
        ResolvedStyle::default(),
        "'{key}' must resolve to an empty style, not fall through to a dot-notation ancestor"
    );
}

/// Assert `loaded`'s one `BadStyleField` warning has this payload, and that
/// `key` resolves to `expected_style`: the fields that parsed cleanly
/// alongside the bad one, per `parse_style_table`'s partial-style behavior.
/// Every strict-type rejection produces the same variant, and only
/// `field`/`expected` say which arm fired.
fn assert_bad_style_field(
    loaded: &LoadedTheme,
    key: &'static str,
    field: &str,
    expected: &str,
    expected_style: ResolvedStyle,
) {
    let warning = the_warning(loaded, |w| matches!(w, ThemeError::BadStyleField { .. }));
    match inner(warning) {
        ThemeError::BadStyleField {
            key: k,
            field: f,
            expected: e,
        } => {
            assert_eq!((k.as_str(), f.as_str(), e.as_str()), (key, field, expected));
        }
        other => panic!("expected BadStyleField, got: {other}"),
    }
    assert_eq!(
        loaded.theme.resolve_by_name(crate::types::Scope(key)),
        expected_style,
        "'{key}' must resolve to the fields that parsed cleanly alongside the bad one"
    );
}

/// The behavior this whole warn-vs-fail split exists for: two independently
/// malformed entries each get collected as their own warning rather than the
/// load stopping at the first one, and every other, well-formed entry in the
/// same document loads normally, mirroring Helix's own `build_theme_values`,
/// which collects every bad key's warning instead of aborting on the first.
#[test]
fn multiple_malformed_entries_each_produce_their_own_warning() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "several_bad",
        r##"
"keyword" = "nonexistent_color"
"comment" = { fg = "#ffffff", modifiers = ["wiggly"] }
"constant" = "#00ff00"
"##,
    );
    let loaded = load_theme("several_bad", &paths(dir.path())).unwrap();

    the_warning(
        &loaded,
        |w| matches!(w, ThemeError::BadColor { key, .. } if key == "keyword"),
    );
    the_warning(
        &loaded,
        |w| matches!(w, ThemeError::BadModifier { key, .. } if key == "comment"),
    );
    assert_eq!(
        loaded.warnings.len(),
        2,
        "each bad key gets its own warning"
    );

    // The one well-formed scope in the same document is unaffected.
    let cn = loaded
        .theme
        .resolve_by_name(crate::types::Scope("constant"));
    assert_eq!(cn.fg, Some(Rgb(0, 0xff, 0)));
}

// ── Flat scope / happy path ───────────────────────────────────────────────

#[test]
fn flat_scope_happy_path() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "test",
        r##"
"keyword" = "#ff0000"
"keyword.function" = { fg = "#00ff00", modifiers = ["bold"] }
"ui.cursor" = { fg = "#ffffff", bg = "#000000" }
"##,
    );

    let theme = load_theme("test", &paths(dir.path())).unwrap().theme;

    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(kw.fg, Some(Rgb(0xff, 0, 0)));
    assert_eq!(kw.bg, None);

    let kw_fn = theme.resolve_by_name(crate::types::Scope("keyword.function"));
    assert_eq!(kw_fn.fg, Some(Rgb(0, 0xff, 0)));
    assert!(kw_fn.modifiers.contains(Modifiers::BOLD));

    // Fallback: "keyword.operator" → "keyword"
    let kw_op = theme.resolve_by_name(crate::types::Scope("keyword.operator"));
    assert_eq!(kw_op.fg, Some(Rgb(0xff, 0, 0)));
}

// ── Palette indirection ───────────────────────────────────────────────────

#[test]
fn palette_indirection() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "pal",
        r##"
"keyword"  = "red"
"comment"  = { fg = "green", modifiers = ["italic"] }
"constant" = "#abcdef"

[palette]
red    = "#cc241d"
green  = "#98971a"
"##,
    );

    let theme = load_theme("pal", &paths(dir.path())).unwrap().theme;

    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(kw.fg, Some(Rgb(0xcc, 0x24, 0x1d)));

    let cm = theme.resolve_by_name(crate::types::Scope("comment"));
    assert_eq!(cm.fg, Some(Rgb(0x98, 0x97, 0x1a)));
    assert!(cm.modifiers.contains(Modifiers::ITALIC));

    // Literal hex still works (not in palette).
    let cn = theme.resolve_by_name(crate::types::Scope("constant"));
    assert_eq!(cn.fg, Some(Rgb(0xab, 0xcd, 0xef)));
}

// ── ANSI colour names ────────────────────────────────────────────────────

#[test]
fn ansi_color_name_resolves_with_no_warning() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "ansi", r##""keyword" = "red""##);

    let loaded = load_theme("ansi", &paths(dir.path())).unwrap();
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);

    let kw = loaded.theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(kw.fg, Some(Rgb(0xcd, 0x00, 0x00)));
}

#[test]
fn every_ansi_color_name_resolves() {
    // Expected values are xterm's own default palette, not a read-back of
    // the loader's own table. Each color is used as its
    // own scope key (an arbitrary string as far as the loader is concerned),
    // so one theme document exercises the whole table in a single load.
    let names_and_values = [
        ("black", Rgb(0x00, 0x00, 0x00)),
        ("red", Rgb(0xcd, 0x00, 0x00)),
        ("green", Rgb(0x00, 0xcd, 0x00)),
        ("yellow", Rgb(0xcd, 0xcd, 0x00)),
        ("blue", Rgb(0x00, 0x00, 0xee)),
        ("magenta", Rgb(0xcd, 0x00, 0xcd)),
        ("cyan", Rgb(0x00, 0xcd, 0xcd)),
        ("light-gray", Rgb(0xe5, 0xe5, 0xe5)),
        ("gray", Rgb(0x7f, 0x7f, 0x7f)),
        ("light-red", Rgb(0xff, 0x00, 0x00)),
        ("light-green", Rgb(0x00, 0xff, 0x00)),
        ("light-yellow", Rgb(0xff, 0xff, 0x00)),
        ("light-blue", Rgb(0x5c, 0x5c, 0xff)),
        ("light-magenta", Rgb(0xff, 0x00, 0xff)),
        ("light-cyan", Rgb(0x00, 0xff, 0xff)),
        ("white", Rgb(0xff, 0xff, 0xff)),
    ];

    let dir = TempDir::new().unwrap();
    let body: String = names_and_values
        .iter()
        .map(|(name, _)| format!("\"{name}\" = \"{name}\"\n"))
        .collect();
    write_theme(dir.path(), "ansi-all", &body);

    let loaded = load_theme("ansi-all", &paths(dir.path())).unwrap();
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);

    for (name, expected) in names_and_values {
        let resolved = loaded.theme.resolve_by_name(crate::types::Scope(name));
        assert_eq!(resolved.fg, Some(expected), "name '{name}' resolved wrong");
    }
}

#[test]
fn theme_palette_entry_overrides_the_built_in_ansi_name() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "ansi-override",
        r##"
"keyword" = "red"

[palette]
red = "#123456"
"##,
    );

    let theme = load_theme("ansi-override", &paths(dir.path()))
        .unwrap()
        .theme;
    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(kw.fg, Some(Rgb(0x12, 0x34, 0x56)));
}

#[test]
fn a_color_name_helix_does_not_define_still_warns() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "notansi", r##""keyword" = "orange""##);

    let loaded = load_theme("notansi", &paths(dir.path())).unwrap();
    the_warning(
        &loaded,
        |w| matches!(w, ThemeError::BadColor { key, value, .. } if key == "keyword" && value == "orange"),
    );
    assert_resolves_to_default_style(&loaded, "keyword");
}

// ── `ui.text` → `default` fold ────────────────────────────────────────────

#[test]
fn ui_text_folds_into_default() {
    let theme = parse_theme(r##""ui.text" = { fg = "#d0d0d0" }"##)
        .unwrap()
        .theme;
    assert_eq!(theme.default_style().fg, Some(Rgb(0xd0, 0xd0, 0xd0)));
}

#[test]
fn inherits_child_overrides_parent_ui_text_default() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "base3", r##""ui.text" = { fg = "#111111" }"##);
    write_theme(
        dir.path(),
        "child3",
        r##"
inherits = "base3"
"ui.text" = { fg = "#222222" }
"##,
    );

    let theme = load_theme("child3", &paths(dir.path())).unwrap().theme;

    // The merge replaces the parent's "ui.text" with the child's wholesale;
    // `default` is folded once, from that final merged value.
    assert_eq!(theme.default_style().fg, Some(Rgb(0x22, 0x22, 0x22)));
}

#[test]
fn inherits_child_without_ui_text_keeps_parent_default() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "base4", r##""ui.text" = { fg = "#111111" }"##);
    write_theme(dir.path(), "child4", r#"inherits = "base4""#);

    let theme = load_theme("child4", &paths(dir.path())).unwrap().theme;

    // Child never redeclares "ui.text". The merge keeps the parent's entry
    // untouched, and `default` folds from that same value.
    assert_eq!(theme.default_style().fg, Some(Rgb(0x11, 0x11, 0x11)));
}

#[test]
fn inherits_child_ui_text_override_replaces_modifiers_wholesale() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "base7",
        r##""ui.text" = { fg = "#111111", modifiers = ["bold"] }"##,
    );
    write_theme(
        dir.path(),
        "child7",
        r##"
inherits = "base7"
"ui.text" = { fg = "#222222" }
"##,
    );

    let theme = load_theme("child7", &paths(dir.path())).unwrap().theme;

    // Child's "ui.text" replaces the parent's whole style for that scope.
    // It does not layer on top of it. A child that drops "modifiers" must
    // not still carry the parent's bold into `default`.
    assert_eq!(theme.default_style().fg, Some(Rgb(0x22, 0x22, 0x22)));
    assert!(
        !theme.default_style().modifiers.contains(Modifiers::BOLD),
        "child's ui.text override dropped modifiers; default must not stay bold"
    );
}

// ── Not found ─────────────────────────────────────────────────────────────

#[test]
fn not_found_returns_error() {
    let dir = TempDir::new().unwrap();
    let err = load_theme("nonexistent", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(matches!(inner(&err), ThemeError::NotFound { .. }));
}

// ── Bad palette reference ─────────────────────────────────────────────────

#[test]
fn bad_palette_ref_becomes_a_warning() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "bad",
        r#"
"keyword" = "nonexistent_color"
"#,
    );
    let loaded = load_theme("bad", &paths(dir.path())).unwrap();
    the_warning(&loaded, |w| matches!(w, ThemeError::BadColor { .. }));
    assert_resolves_to_default_style(&loaded, "keyword");
}

// ── Malformed reserved keys ────────────────────────────────────────────────

#[test]
fn non_string_inherits_is_error() {
    let err = parse_theme(r#"inherits = 42"#)
        .err()
        .expect("expected an Err result for a non-string inherits");
    assert!(
        matches!(
            inner(&err),
            ThemeError::BadReservedKey { key, expected }
                if *key == "inherits" && *expected == "a string"
        ),
        "expected BadReservedKey naming inherits, got: {err}"
    );
}

#[test]
fn non_table_palette_is_error() {
    let err = parse_theme(r#"palette = "light""#)
        .err()
        .expect("expected an Err result for a non-table palette");
    assert!(
        matches!(
            inner(&err),
            ThemeError::BadReservedKey { key, expected }
                if *key == "palette" && *expected == "a table"
        ),
        "expected BadReservedKey naming palette, got: {err}"
    );
}

#[test]
fn parent_side_non_table_palette_is_error() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "badpal_parent", r#"palette = "light""#);
    write_theme(
        dir.path(),
        "badpal_child",
        r##"
inherits = "badpal_parent"

[palette]
bg0 = "#111111"
"##,
    );

    let err = load_theme("badpal_child", &paths(dir.path()))
        .err()
        .expect("expected an Err result for a malformed parent palette");
    assert!(
        matches!(
            inner(&err),
            ThemeError::BadReservedKey { key, .. } if *key == "palette"
        ),
        "expected BadReservedKey naming palette, got: {err}"
    );
    // The whole point of this case: the child's own palette is well-formed.
    assert_eq!(
        attributed_file(&err).file_name().unwrap(),
        "badpal_parent.toml"
    );
}

#[test]
fn empty_string_color_becomes_a_warning() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "empty_color",
        r#""constant" = { fg = "white", bg = "" }"#,
    );
    let loaded = load_theme("empty_color", &paths(dir.path())).unwrap();
    the_warning(&loaded, |w| matches!(w, ThemeError::BadColor { .. }));
    let cn = loaded
        .theme
        .resolve_by_name(crate::types::Scope("constant"));
    assert_eq!(
        cn.fg,
        Some(Rgb(0xff, 0xff, 0xff)),
        "the valid fg must survive the bad bg alongside it"
    );
    assert_eq!(cn.bg, None);
}

// ── Bad modifier ─────────────────────────────────────────────────────────

#[test]
fn bad_modifier_becomes_a_warning() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "bad_mod",
        r##"
"keyword" = { fg = "#ff0000", modifiers = ["wiggly"] }
"##,
    );
    let loaded = load_theme("bad_mod", &paths(dir.path())).unwrap();
    the_warning(&loaded, |w| matches!(w, ThemeError::BadModifier { .. }));
    let kw = loaded.theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(
        kw.fg,
        Some(Rgb(0xff, 0, 0)),
        "the valid fg must survive the bad modifier alongside it"
    );
    assert_eq!(kw.modifiers, Modifiers::empty());
}

// ── crossed_out (Helix name for strikethrough) ────────────────────────────

#[test]
fn crossed_out_is_accepted_as_strikethrough() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "helix_compat",
        r##"
"keyword" = { fg = "#ff0000", modifiers = ["crossed_out"] }
"##,
    );
    let theme = load_theme("helix_compat", &paths(dir.path()))
        .unwrap()
        .theme;
    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    assert!(kw.modifiers.contains(Modifiers::STRIKETHROUGH));
}

/// Only Helix's "crossed_out" is accepted. Helix compatibility beats a
/// HUME-only "strikethrough" alias with no reason to exist once the real
/// name works everywhere.
#[test]
fn strikethrough_is_no_longer_accepted_as_a_modifier_name() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "old_alias",
        r##"
"keyword" = { fg = "#ff0000", modifiers = ["strikethrough"] }
"##,
    );
    let loaded = load_theme("old_alias", &paths(dir.path())).unwrap();
    the_warning(
        &loaded,
        |w| matches!(w, ThemeError::BadModifier { key, value } if key == "keyword" && value == "strikethrough"),
    );
    let kw = loaded.theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(
        kw.fg,
        Some(Rgb(0xff, 0, 0)),
        "the valid fg must survive the bad modifier alongside it"
    );
    assert_eq!(kw.modifiers, Modifiers::empty());
}

// ── Bad underline style ───────────────────────────────────────────────────

#[test]
fn bad_underline_becomes_a_warning() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "bad_underline",
        r##"
"keyword" = { fg = "#ff0000", underline = "squiggly" }
"##,
    );
    let loaded = load_theme("bad_underline", &paths(dir.path())).unwrap();
    the_warning(&loaded, |w| matches!(w, ThemeError::BadUnderline { .. }));
    let kw = loaded.theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(
        kw.fg,
        Some(Rgb(0xff, 0, 0)),
        "the valid fg must survive the bad underline alongside it"
    );
    assert_eq!(kw.underline, UnderlineStyle::None);
}

/// Only Helix's "line"/"curl" are accepted, for the same reason as `strikethrough` above.
#[test]
fn hume_only_underline_aliases_are_no_longer_accepted() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "old_underline_aliases",
        r##"
"a" = { underline = "solid" }
"b" = { underline = "wavy" }
"c" = { underline = "undercurl" }
"##,
    );
    let loaded = load_theme("old_underline_aliases", &paths(dir.path())).unwrap();
    for (key, value) in [("a", "solid"), ("b", "wavy"), ("c", "undercurl")] {
        the_warning(
            &loaded,
            |w| matches!(w, ThemeError::BadUnderline { key: k, value: v } if k == key && v == value),
        );
        assert_resolves_to_default_style(&loaded, key);
    }
}

// ── double_line underline (Helix's own name) ──────────────────────────────

#[test]
fn double_line_underline_is_accepted() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "double_underline",
        r##"
"keyword" = { fg = "#ffffff", underline = "double_line" }
"##,
    );
    let theme = load_theme("double_underline", &paths(dir.path()))
        .unwrap()
        .theme;
    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(kw.underline, UnderlineStyle::Double);
}

// ── Shorthand 3-digit hex ─────────────────────────────────────────────────

#[test]
fn shorthand_hex_expands_correctly() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "short", r##""keyword" = "#f0a""##);
    let theme = load_theme("short", &paths(dir.path())).unwrap().theme;
    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    // #f0a → #ff00aa
    assert_eq!(kw.fg, Some(Rgb(0xff, 0x00, 0xaa)));
}

// ── Path traversal rejection ──────────────────────────────────────────────

#[test]
fn path_traversal_is_rejected() {
    let dir = TempDir::new().unwrap();
    let err = load_theme("../etc/passwd", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(matches!(inner(&err), ThemeError::NotFound { .. }));
}

#[test]
fn a_name_with_a_separator_finds_no_file_below_the_search_directory() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    write_theme(dir.path(), "sub/theme", "");
    let err = load_theme("sub/theme", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(matches!(inner(&err), ThemeError::NotFound { .. }));
}

/// A NUL in the name must be refused by the name check rather than by the
/// filesystem: `read_to_string` reports it as `InvalidInput`, which is not the
/// `NotFound` kind the search loop skips on, and the search loop surfaces that
/// kind as a confusing `ThemeError::Io` instead of "no such theme".
#[test]
fn nul_embedded_name_reports_not_found_not_io() {
    let dir = TempDir::new().unwrap();
    let err = load_theme("a\0b", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(
        matches!(inner(&err), ThemeError::NotFound { .. }),
        "expected NotFound, got: {err}"
    );
}

/// A higher-priority candidate that exists but can't be read (here: a
/// directory sitting where `<name>.toml` should be a file) must not shadow a
/// working lower-priority one. Search order is a priority list, and one
/// broken candidate must not take the whole search down with it.
#[test]
fn unreadable_higher_priority_candidate_falls_through_to_the_next_search_dir() {
    let broken_dir = TempDir::new().unwrap();
    std::fs::create_dir(broken_dir.path().join("sand.toml")).unwrap();

    let working_dir = TempDir::new().unwrap();
    write_theme(working_dir.path(), "sand", r##""keyword" = "#ff0000""##);

    let search_paths = vec![
        broken_dir.path().to_path_buf(),
        working_dir.path().to_path_buf(),
    ];
    let theme = load_theme("sand", &search_paths).unwrap().theme;
    let kw = theme.resolve_by_name(crate::types::Scope("keyword"));
    assert_eq!(kw.fg, Some(Rgb(0xff, 0, 0)));
}

/// The other side of the fall-through above: when *no* candidate works, the
/// remembered read error is reported rather than being flattened into
/// "no such theme". A directory sitting where the file should be is the
/// reproducible stand-in for any non-`NotFound` read failure.
#[test]
fn an_unreadable_sole_candidate_reports_the_io_error_not_not_found() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir(dir.path().join("sand.toml")).unwrap();

    let err = load_theme("sand", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(
        matches!(inner(&err), ThemeError::Io { .. }),
        "expected Io, got: {err}"
    );
}

/// A cycle outranks a remembered I/O error: the cycle names a real mistake in
/// the theme being loaded, where the unreadable candidate was only ever a
/// lower-priority alternative the search moved past.
#[test]
fn a_cycle_is_reported_even_when_an_earlier_candidate_was_unreadable() {
    let broken = TempDir::new().unwrap();
    std::fs::create_dir(broken.path().join("a.toml")).unwrap();

    let real = TempDir::new().unwrap();
    write_theme(real.path(), "a", "inherits = \"a\"\n");

    let search_paths = vec![broken.path().to_path_buf(), real.path().to_path_buf()];
    let err = load_theme("a", &search_paths)
        .err()
        .expect("expected an Err result");
    assert!(
        matches!(inner(&err), ThemeError::Cycle { .. }),
        "expected Cycle, got: {err}"
    );
}

// ── Error file attribution ────────────────────────────────────────────────

#[test]
fn bad_color_in_parent_names_the_parent_file() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "attrib_parent",
        r#""keyword" = "nonexistent_color""#,
    );
    write_theme(dir.path(), "attrib_child", r#"inherits = "attrib_parent""#);

    let loaded = load_theme("attrib_child", &paths(dir.path())).unwrap();
    let warning = the_warning(&loaded, |w| matches!(w, ThemeError::BadColor { .. }));
    assert_eq!(
        attributed_file(warning).file_name().unwrap(),
        "attrib_parent.toml",
        "expected the warning to name the defining file"
    );
}

#[test]
fn missing_inherits_parent_names_the_requesting_file() {
    let dir = TempDir::new().unwrap();
    write_theme(
        dir.path(),
        "attrib_requester",
        r#"inherits = "does_not_exist""#,
    );

    let err = load_theme("attrib_requester", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(
        matches!(inner(&err), ThemeError::NotFound { .. }),
        "expected NotFound, got: {err}"
    );
    let message = err.to_string();
    assert!(
        message.contains("attrib_requester.toml"),
        "expected error to name the requesting file, got: {message}"
    );
}

/// The mirror of `bad_color_in_parent_names_the_parent_file`: when the child
/// restates a key the parent also defines, the child's value is the one that
/// survives the merge, so the child is what the error must name. This is the
/// half of provenance a whole-document attribution would get wrong.
#[test]
fn bad_color_in_child_override_names_the_child_file() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "ovr_parent", r##""keyword" = "#00ff00""##);
    write_theme(
        dir.path(),
        "ovr_child",
        r#"
inherits = "ovr_parent"
"keyword" = "nonexistent_color"
"#,
    );

    let loaded = load_theme("ovr_child", &paths(dir.path())).unwrap();
    let warning = the_warning(&loaded, |w| matches!(w, ThemeError::BadColor { .. }));
    assert_eq!(
        attributed_file(warning).file_name().unwrap(),
        "ovr_child.toml",
        "the child's override is the value that survived the merge"
    );
    assert_resolves_to_default_style(&loaded, "keyword");
}

/// A parse error in a grandparent must be attributed once, to the grandparent,
/// not re-wrapped by each level that propagated it. `inner` asserts the
/// single wrap; this pins which file it names.
#[test]
fn parse_error_in_a_grandparent_is_attributed_once() {
    let dir = TempDir::new().unwrap();
    write_theme(dir.path(), "gp", "\"keyword\" = \n");
    write_theme(dir.path(), "gp_mid", r#"inherits = "gp""#);
    write_theme(dir.path(), "gp_leaf", r#"inherits = "gp_mid""#);

    let err = load_theme("gp_leaf", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert!(
        matches!(inner(&err), ThemeError::Parse(_)),
        "expected Parse, got: {err}"
    );
    assert_eq!(attributed_file(&err).file_name().unwrap(), "gp.toml");
}

/// The requester is the file that asked for the too-deep parent, so it is the
/// one a reader can go edit.
#[test]
fn max_depth_names_the_requesting_file() {
    let dir = TempDir::new().unwrap();
    for i in 0..=9usize {
        let content = if i < 9 {
            format!("inherits = \"t{}\"", i + 1)
        } else {
            r##""keyword" = "#ff0000""##.to_owned()
        };
        write_theme(dir.path(), &format!("t{i}"), &content);
    }

    let err = load_theme("t0", &paths(dir.path()))
        .err()
        .expect("expected an Err result");
    assert_eq!(
        attributed_file(&err).file_name().unwrap(),
        "t8.toml",
        "the file whose inherits exceeded the limit is the one to name"
    );
}

mod inheritance;
mod parse;
mod validation;
