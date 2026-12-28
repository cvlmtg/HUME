//! The text forms setting values parse from and print to.

use super::*;

// ── TabStyle parsing ─────────────────────────────────────────────────────

#[test]
fn tab_style_parses_hard_soft_case_insensitive() {
    assert_eq!(TabStyle::parse("hard").unwrap(), TabStyle::Hard);
    assert_eq!(TabStyle::parse("HARD").unwrap(), TabStyle::Hard);
    assert_eq!(TabStyle::parse("soft").unwrap(), TabStyle::Soft);
    assert_eq!(TabStyle::parse("SOFT").unwrap(), TabStyle::Soft);
}

#[test]
fn tab_style_rejects_unknown() {
    assert!(TabStyle::parse("bogus").is_err());
}

#[test]
fn tab_style_values_round_trip_through_parse() {
    // Every completion-offered value must
    // actually parse, so `VALUES` can't silently drift from `parse`.
    for v in TabStyle::VALUES {
        assert!(TabStyle::parse(v).is_ok(), "'{v}' should parse as TabStyle");
    }
}

// ── CursorShape parsing ──────────────────────────────────────────────────

#[test]
fn cursor_shape_parses_case_insensitive() {
    assert_eq!(CursorShape::parse("block").unwrap(), CursorShape::Block);
    assert_eq!(CursorShape::parse("BLOCK").unwrap(), CursorShape::Block);
    assert_eq!(CursorShape::parse("bar").unwrap(), CursorShape::Bar);
    assert_eq!(
        CursorShape::parse("underline").unwrap(),
        CursorShape::Underline
    );
}

#[test]
fn cursor_shape_rejects_unknown() {
    assert!(CursorShape::parse("bogus").is_err());
}

#[test]
fn cursor_shape_values_round_trip_through_from_str() {
    for v in CursorShape::VALUES {
        assert!(
            CursorShape::parse(v).is_ok(),
            "'{v}' should parse as CursorShape"
        );
    }
}

// ── SignColumnConfig parsing ──────────────────────────────────────────────

#[test]
fn gutter_signs_default_is_always_auto_sized() {
    let cfg = SignColumnConfig::default();
    assert_eq!(cfg.mode, SignColumnMode::Always);
    assert_eq!(cfg.pinned_slots, None);
    assert_eq!(cfg.slots_for(0), 1, "at least 1 slot even with zero signs");
}

#[test]
fn gutter_signs_auto_size_follows_registered_source_count() {
    let cfg = SignColumnConfig::default();
    assert_eq!(
        cfg.slots_for(10),
        10,
        "auto-size grows to however many sign sources are registered"
    );
}

#[test]
fn gutter_signs_auto_size_caps_at_max_slots() {
    let cfg = SignColumnConfig::default();
    assert_eq!(
        cfg.slots_for(1000),
        SignColumnConfig::MAX_SLOTS,
        "auto-size never exceeds the type-domain cap, however many sources are registered"
    );
}

#[test]
fn gutter_signs_parses_always() {
    let cfg = SignColumnConfig::parse("always").unwrap();
    assert_eq!(cfg.mode, SignColumnMode::Always);
    assert_eq!(cfg.pinned_slots, None, "bare always auto-sizes");
}

#[test]
fn gutter_signs_parses_auto() {
    let cfg = SignColumnConfig::parse("auto").unwrap();
    assert_eq!(cfg.mode, SignColumnMode::Auto);
    assert_eq!(cfg.pinned_slots, None, "bare auto auto-sizes");
}

#[test]
fn gutter_signs_bare_and_explicit_one_are_distinct() {
    let bare = SignColumnConfig::parse("always").unwrap();
    let explicit = SignColumnConfig::parse("always:1").unwrap();
    assert_ne!(
        bare, explicit,
        "bare always auto-sizes; always:1 pins to exactly one slot"
    );
}

#[test]
fn gutter_signs_parses_always_with_columns() {
    let cfg = SignColumnConfig::parse("always:3").unwrap();
    assert_eq!(cfg.mode, SignColumnMode::Always);
    assert_eq!(cfg.pinned_slots, Some(3));
    assert_eq!(cfg.slots_for(0), 3, "pinned count ignores the ladder");
}

#[test]
fn gutter_signs_parses_auto_with_columns() {
    let cfg = SignColumnConfig::parse("auto:2").unwrap();
    assert_eq!(cfg.mode, SignColumnMode::Auto);
    assert_eq!(cfg.pinned_slots, Some(2));
    assert_eq!(cfg.slots_for(0), 2, "pinned count ignores the ladder");
}

#[test]
fn gutter_signs_rejects_zero_columns() {
    assert!(SignColumnConfig::parse("always:0").is_err());
    assert!(SignColumnConfig::parse("auto:0").is_err());
}

#[test]
fn gutter_signs_rejects_columns_above_127() {
    assert!(SignColumnConfig::parse("always:128").is_err());
    assert!(SignColumnConfig::parse("auto:255").is_err());
}

#[test]
fn gutter_signs_values_round_trip_through_from_str() {
    // Every completion-offered value must
    // actually parse, so `VALUES` can't silently drift from `FromStr`
    // (mirrors `tab_style_values_round_trip_through_parse`).
    for v in SignColumnConfig::VALUES {
        assert!(
            SignColumnConfig::parse(v).is_ok(),
            "'{v}' should parse as SignColumnConfig"
        );
    }
}

#[test]
fn gutter_signs_rejects_invalid_mode() {
    assert!(SignColumnConfig::parse("bogus").is_err());
    assert!(SignColumnConfig::parse("bogus:1").is_err());
}

#[test]
fn gutter_signs_rejects_non_numeric_columns() {
    assert!(SignColumnConfig::parse("always:abc").is_err());
}

#[test]
fn gutter_signs_display_round_trips() {
    for input in ["always", "auto", "always:1", "auto:1", "always:3", "auto:2"] {
        let cfg = SignColumnConfig::parse(input).unwrap();
        assert_eq!(cfg.to_text(), input);
    }
}

#[test]
fn set_global_gutter_signs() {
    let s = global("gutter-signs", "auto:2").unwrap();
    assert_eq!(s.gutter_signs.mode, SignColumnMode::Auto);
    assert_eq!(s.gutter_signs.pinned_slots, Some(2));
}

#[test]
fn set_buffer_gutter_signs() {
    let global = default_settings();
    let ov = buffer("gutter-signs", "always:3").unwrap();
    let cfg = ov.gutter_signs(&global);
    assert_eq!(cfg.mode, SignColumnMode::Always);
    assert_eq!(cfg.pinned_slots, Some(3));
}

// `settings_enum!` generates the parse error from `VALUES`; these pin the
// exact wording, which is what a user sees after a typo in `init.scm`.
#[test]
fn settings_enum_parse_error_lists_every_accepted_value() {
    assert_eq!(
        ObjectJumpAlign::parse("bogus").unwrap_err(),
        "expected top, center, or off, got 'bogus'"
    );
    assert_eq!(
        CursorShape::parse("bogus").unwrap_err(),
        "expected block, bar, or underline, got 'bogus'"
    );
    assert_eq!(
        DiagSeverity::parse("bogus").unwrap_err(),
        "expected error, warning, info, or hint, got 'bogus'"
    );
    assert_eq!(
        WordJumpLabels::parse("bogus").unwrap_err(),
        "expected two-letter or first-letter, got 'bogus'"
    );
}

#[test]
fn set_names_the_failing_key_in_enum_errors() {
    let mut settings = default_settings();
    assert_eq!(
        write_global_for_test(
            "whitespace-tab",
            &text("bogus"),
            &mut settings,
            ConfigOrigin::User
        )
        .unwrap_err(),
        "invalid value for 'whitespace-tab': expected none, all, or trailing, got 'bogus'"
    );
    assert_eq!(
        write_global_for_test(
            "whitespace-space",
            &text("bogus"),
            &mut settings,
            ConfigOrigin::User
        )
        .unwrap_err(),
        "invalid value for 'whitespace-space': expected none, all, or trailing, got 'bogus'"
    );
    assert_eq!(
        write_global_for_test(
            "wrap-mode",
            &text("sideways:3"),
            &mut settings,
            ConfigOrigin::User
        )
        .unwrap_err(),
        "invalid value for 'wrap-mode': expected none, soft[:N], word[:N], or indent[:N], got 'sideways:3'"
    );
}

#[test]
fn every_parser_kind_names_the_key_once() {
    let cases = [
        (
            "mouse",
            "maybe",
            "invalid value for 'mouse': expected true/false, got 'maybe'",
        ),
        (
            "scroll-margin",
            "x",
            "invalid value for 'scroll-margin': expected a non-negative integer, got 'x'",
        ),
        (
            "jump-list-capacity",
            "0",
            "invalid value for 'jump-list-capacity': must be at least 1",
        ),
        (
            "indent-width",
            "0",
            "invalid value for 'indent-width': must be at least 1",
        ),
        (
            "indent-width",
            "x",
            "invalid value for 'indent-width': expected 1–255, got 'x'",
        ),
        (
            "whitespace-newline",
            "trailing",
            "invalid value for 'whitespace-newline': expected none or all, got 'trailing'",
        ),
        (
            "word-chars",
            "- ",
            "invalid value for 'word-chars': cannot contain whitespace or newline: ' '",
        ),
        (
            "statusline",
            "Mode",
            "invalid value for 'statusline': expected three sections separated by '|' (e.g. 'Mode,FileName||Position'), got 'Mode'",
        ),
        (
            "statusline",
            "Mode,,x||",
            "invalid value for 'statusline': section 'Mode,,x' has an empty element name",
        ),
    ];
    for (key, value, expected) in cases {
        let mut settings = default_settings();
        assert_eq!(
            write_global_for_test(key, &text(value), &mut settings, ConfigOrigin::User)
                .unwrap_err(),
            expected,
            "{key}={value}"
        );
    }
}

#[test]
fn or_list_joins_one_two_and_many() {
    assert_eq!(super::or_list(&["a"]), "a");
    assert_eq!(super::or_list(&["a", "b"]), "a or b");
    assert_eq!(super::or_list(&["a", "b", "c"]), "a, b, or c");
}

// ── WrapMode text form ───────────────────────────────────────────────

#[test]
fn wrap_mode_parse_none() {
    assert_eq!(WrapMode::parse("none").unwrap(), WrapMode::None);
    assert_eq!(WrapMode::parse("NONE").unwrap(), WrapMode::None);
}

#[test]
fn wrap_mode_parse_variants() {
    assert_eq!(
        WrapMode::parse("soft:80").unwrap(),
        WrapMode::Soft { width: 80 }
    );
    assert_eq!(
        WrapMode::parse("word:40").unwrap(),
        WrapMode::Word { width: 40 }
    );
    assert_eq!(
        WrapMode::parse("indent:76").unwrap(),
        WrapMode::Indent { width: 76 }
    );
}

#[test]
fn wrap_mode_parse_bare_keywords() {
    // Bare keyword (no colon) → sentinel width 0 (content width).
    assert_eq!(
        WrapMode::parse("soft").unwrap(),
        WrapMode::Soft { width: 0 }
    );
    assert_eq!(
        WrapMode::parse("word").unwrap(),
        WrapMode::Word { width: 0 }
    );
    assert_eq!(
        WrapMode::parse("indent").unwrap(),
        WrapMode::Indent { width: 0 }
    );
}

#[test]
fn wrap_mode_parse_colon_zero_is_sentinel() {
    // `:0` is the same sentinel as bare keyword.
    assert_eq!(
        WrapMode::parse("soft:0").unwrap(),
        WrapMode::Soft { width: 0 }
    );
}

#[test]
fn wrap_mode_parse_case_insensitive() {
    assert_eq!(
        WrapMode::parse("Soft:80").unwrap(),
        WrapMode::Soft { width: 80 }
    );
    assert_eq!(
        WrapMode::parse("INDENT:76").unwrap(),
        WrapMode::Indent { width: 76 }
    );
}

#[test]
fn wrap_mode_parse_error_unknown_kind() {
    assert!(WrapMode::parse("hard:80").is_err());
}

#[test]
fn wrap_mode_parse_error_non_numeric_width() {
    assert!(WrapMode::parse("soft:abc").is_err());
}

#[test]
fn wrap_mode_values_round_trip_through_parse() {
    // Every completion-offered value must
    // actually parse, so `VALUES` can't silently drift from `parse`.
    // One-directional: this can't catch a variant added to `parse` but
    // left out of `VALUES` (it would just silently vanish from
    // completion). `wrap_mode_parse_bare_keywords` above is the
    // closest thing to a reverse check, but it's a second
    // hand-maintained list, not a derived one.
    for v in WrapMode::VALUES {
        assert!(WrapMode::parse(v).is_ok(), "'{v}' should parse as WrapMode");
    }
}

#[test]
fn wrap_mode_to_text_round_trips_through_parse() {
    for mode in [
        WrapMode::None,
        WrapMode::Soft { width: 0 },
        WrapMode::Soft { width: 80 },
        WrapMode::Word { width: 40 },
        WrapMode::Indent { width: 76 },
    ] {
        let rendered = mode.to_text();
        assert_eq!(WrapMode::parse(&rendered).unwrap(), mode);
    }
}

// ── WhitespaceRender text form ───────────────────────────────────────

#[test]
fn whitespace_render_parse_all_variants() {
    assert_eq!(
        WhitespaceRender::parse("none").unwrap(),
        WhitespaceRender::None
    );
    assert_eq!(
        WhitespaceRender::parse("all").unwrap(),
        WhitespaceRender::All
    );
    assert_eq!(
        WhitespaceRender::parse("trailing").unwrap(),
        WhitespaceRender::Trailing
    );
}

#[test]
fn whitespace_render_parse_case_insensitive() {
    assert_eq!(
        WhitespaceRender::parse("None").unwrap(),
        WhitespaceRender::None
    );
    assert_eq!(
        WhitespaceRender::parse("ALL").unwrap(),
        WhitespaceRender::All
    );
    assert_eq!(
        WhitespaceRender::parse("Trailing").unwrap(),
        WhitespaceRender::Trailing
    );
}

#[test]
fn whitespace_render_parse_error() {
    let err = WhitespaceRender::parse("always").unwrap_err();
    assert!(err.contains("always"), "error should contain input: {err}");
}

#[test]
fn whitespace_render_values_round_trip_through_parse() {
    // Every completion-offered value must parse.
    for v in WhitespaceRender::VALUES {
        assert!(
            WhitespaceRender::parse(v).is_ok(),
            "'{v}' should parse as WhitespaceRender"
        );
    }
}

#[test]
fn whitespace_render_to_text_round_trips_through_parse() {
    // `kind::Typed` (settings/kind.rs) reads this type back as
    // `Str(to_text())` for `(get-option "whitespace-space"|"whitespace-tab")`,
    // so `to_text` must round-trip through the `parse` that writes it.
    for variant in [
        WhitespaceRender::None,
        WhitespaceRender::All,
        WhitespaceRender::Trailing,
    ] {
        let rendered = variant.to_text();
        assert_eq!(WhitespaceRender::parse(&rendered).unwrap(), variant);
    }
}

// ── LineNumberStyle text form ────────────────────────────────────────

#[test]
fn line_number_style_parse_all_variants() {
    assert_eq!(
        LineNumberStyle::parse("absolute").unwrap(),
        LineNumberStyle::Absolute
    );
    assert_eq!(
        LineNumberStyle::parse("relative").unwrap(),
        LineNumberStyle::Relative
    );
    assert_eq!(
        LineNumberStyle::parse("hybrid").unwrap(),
        LineNumberStyle::Hybrid
    );
}

#[test]
fn line_number_style_parse_case_insensitive() {
    assert_eq!(
        LineNumberStyle::parse("Absolute").unwrap(),
        LineNumberStyle::Absolute
    );
    assert_eq!(
        LineNumberStyle::parse("RELATIVE").unwrap(),
        LineNumberStyle::Relative
    );
    assert_eq!(
        LineNumberStyle::parse("Hybrid").unwrap(),
        LineNumberStyle::Hybrid
    );
}

#[test]
fn line_number_style_parse_error() {
    let err = LineNumberStyle::parse("invalid").unwrap_err();
    assert!(err.contains("invalid"), "error should mention input: {err}");
    assert!(
        err.contains("absolute"),
        "error should list valid values: {err}"
    );
}

#[test]
fn line_number_style_to_text_round_trips_through_parse() {
    for v in LineNumberStyle::VALUES {
        let parsed = LineNumberStyle::parse(v).unwrap();
        assert_eq!(&parsed.to_text(), v);
    }
}

// ── LineEnding text form ─────────────────────────────────────────────────

#[test]
fn line_ending_names_round_trip() {
    for ending in [LineEnding::Lf, LineEnding::CrLf] {
        assert_eq!(LineEnding::parse(&ending.to_text()), Ok(ending));
    }
    assert_eq!(LineEnding::Lf.to_text(), "lf");
    assert_eq!(LineEnding::CrLf.to_text(), "crlf");
}

#[test]
fn line_ending_parse_rejects_unknown_names() {
    let err = LineEnding::parse("dos").unwrap_err();
    assert!(err.contains("lf") && err.contains("crlf"), "{err}");
}

#[test]
fn line_ending_parse_ignores_case() {
    assert_eq!(LineEnding::parse("LF"), Ok(LineEnding::Lf));
    assert_eq!(LineEnding::parse("CrLf"), Ok(LineEnding::CrLf));
}

#[test]
fn line_ending_values_parse_to_their_own_spelling() {
    for v in LineEnding::VALUES {
        assert_eq!(LineEnding::parse(v).map(|e| e.to_text()).as_deref(), Ok(*v));
    }
}
