//! Default values, how an override resolves against the global value, and option reads.

use super::*;

// ── Default values ──────────────────────────────────────────────────────────

#[test]
fn editor_settings_default_values() {
    let s = default_settings();
    assert_eq!(s.scroll_margin, 3);
    assert_eq!(s.mouse_scroll_lines, 3);
    assert!(s.mouse);
    assert!(!s.mouse_select);
    assert_eq!(s.jump_list_capacity.get(), 100);
    assert_eq!(s.jump_list_min_lines, 5);
    assert_eq!(s.prompt_history_levels.get(), 100);
    assert_eq!(s.undo_levels, 0);
    assert_eq!(s.indent_width, 4);
    assert!(s.indent_guides);
    assert_eq!(s.indent_style, TabStyle::Soft);
    assert_eq!(s.wrap_mode, WrapMode::Indent { width: 0 });
    assert_eq!(s.gutter_line_numbers, LineNumberStyle::Hybrid);
    assert!(s.insert_auto_pairs);
    assert!(s.insert_select_on_exit);
    assert!(!s.comment_prefer_line);
    assert_eq!(s.word_selects_whitespace, WordSelectsWhitespace::Before);
    assert_eq!(s.word_chars, "");
    assert!(s.pane_dividers);
    assert!(s.statusline_mode_colors);
    assert_eq!(s.tabline, TablineVisibility::Dynamic);
    assert_eq!(s.word_jump_labels, WordJumpLabels::FirstLetter);
    assert_eq!(s.gutter_signs, SignColumnConfig::default());
    assert!(s.context_headers);
    assert!(!s.context_outer_level);
}

#[test]
fn buffer_overrides_default_is_all_none() {
    let ov = BufferOverrides::default();
    assert!(ov.indent_width.is_none());
    assert!(ov.indent_guides.is_none());
    assert!(ov.indent_style.is_none());
    assert!(ov.gutter_line_numbers.is_none());
    assert!(ov.insert_auto_pairs.is_none());
    assert!(ov.insert_select_on_exit.is_none());
    assert!(ov.comment_prefer_line.is_none());
    assert!(ov.word_selects_whitespace.is_none());
    assert!(ov.word_chars.is_none());
    assert!(ov.whitespace_space.is_none());
    assert!(ov.whitespace_tab.is_none());
    assert!(ov.whitespace_newline.is_none());
    assert!(ov.gutter_signs.is_none());
    assert!(ov.context_headers.is_none());
    assert!(ov.context_outer_level.is_none());
}

// ── Resolution: override present → returns override value ─────────────────

#[test]
fn resolution_override_wins_over_global() {
    let global = default_settings();
    let ov = BufferOverrides {
        indent_width: Some(8),
        ..Default::default()
    };
    assert_eq!(ov.indent_width(&global), 8);
}

#[test]
fn resolution_line_number_style_override_wins() {
    let global = default_settings();
    let ov = BufferOverrides {
        gutter_line_numbers: Some(LineNumberStyle::Relative),
        ..Default::default()
    };
    assert_eq!(ov.gutter_line_numbers(&global), LineNumberStyle::Relative);
}

// ── Resolution: override absent → returns global value ────────────────────

#[test]
fn resolution_falls_back_to_global_tab_width() {
    let global = default_settings();
    let ov = BufferOverrides::default();
    assert_eq!(ov.indent_width(&global), global.indent_width);
}

#[test]
fn resolution_tab_style_override_wins() {
    let global = default_settings();
    let ov = BufferOverrides {
        indent_style: Some(TabStyle::Soft),
        ..Default::default()
    };
    assert_eq!(ov.indent_style(&global), TabStyle::Soft);
}

#[test]
fn resolution_falls_back_to_global_tab_style() {
    let global = default_settings();
    let ov = BufferOverrides::default();
    assert_eq!(ov.indent_style(&global), global.indent_style);
}

// ── read_global / read_buffer (get-option, get-buffer-option) ──────────

#[test]
fn read_key_bool_key_returns_bool() {
    let global = default_settings();
    assert_eq!(
        read_key("mouse", &global, None),
        Some(OptionValue::Bool(true))
    );
}

#[test]
fn read_key_usize_key_returns_int() {
    let global = default_settings();
    assert_eq!(
        read_key("indent-width", &global, None),
        Some(OptionValue::Int(4))
    );
}

#[test]
fn read_key_enum_key_returns_its_name() {
    let global = default_settings();
    assert_eq!(
        read_key("indent-style", &global, None),
        Some(OptionValue::Str("soft".to_string()))
    );
}

/// A `name:N` value reads back bare for the content width, and with its
/// count otherwise.
#[test]
fn read_key_parameterized_keys_return_their_text() {
    let mut global = default_settings();
    assert_eq!(
        read_key("wrap-mode", &global, None),
        Some(OptionValue::Str("indent".to_string()))
    );
    global.wrap_mode = WrapMode::Word { width: 80 };
    assert_eq!(
        read_key("wrap-mode", &global, None),
        Some(OptionValue::Str("word:80".to_string()))
    );
    assert_eq!(
        read_key("gutter-signs", &global, None),
        Some(OptionValue::Str("always".to_string()))
    );
}

#[test]
fn read_key_shell_defaults_to_sh_c() {
    let global = default_settings();
    assert_eq!(
        read_key("shell", &global, None),
        Some(OptionValue::List(vec!["sh".to_string(), "-c".to_string()]))
    );
}

#[test]
fn shell_reads_back_the_words_it_was_set_to() {
    for value in [text(r#""/opt/my sh" -lc"#), words(&["/opt/my sh", "-lc"])] {
        let mut s = default_settings();
        write_global_for_test("shell", &value, &mut s, ConfigOrigin::User).unwrap();
        assert_eq!(
            read_key("shell", &s, None),
            Some(OptionValue::List(vec![
                "/opt/my sh".to_string(),
                "-lc".to_string()
            ])),
            "{value:?}"
        );
    }
}

#[test]
fn shell_refuses_an_empty_program() {
    for value in [text("  "), text(r#""" -c"#), words(&["", "-c"]), words(&[])] {
        let mut s = default_settings();
        let err = write_global_for_test("shell", &value, &mut s, ConfigOrigin::User)
            .expect_err(&format!("{value:?} names no program"));
        assert!(err.starts_with("invalid value for 'shell'"), "{err}");
        assert_eq!(s.shell, ShellCommand::default());
    }
}

#[test]
fn only_the_shell_setting_takes_a_list() {
    let mut s = default_settings();
    let err = write_global_for_test(
        "word-chars",
        &words(&["_", "-"]),
        &mut s,
        ConfigOrigin::User,
    )
    .expect_err("word-chars is not a word list");
    assert!(err.starts_with("invalid value for 'word-chars'"), "{err}");
    let mut ov = BufferOverrides::default();
    assert!(
        write_buffer_named(
            "indent-width",
            &words(&["4"]),
            &mut ov,
            Behalf::Own(ConfigOrigin::User)
        )
        .is_err()
    );
}

#[test]
fn read_key_buffer_override_wins_over_global() {
    let global = default_settings();
    let ov = BufferOverrides {
        indent_width: Some(8),
        ..Default::default()
    };
    assert_eq!(
        read_key("indent-width", &global, Some(&ov)),
        Some(OptionValue::Int(8))
    );
}

#[test]
fn read_key_falls_back_to_global_when_no_override() {
    let global = default_settings();
    let ov = BufferOverrides::default();
    assert_eq!(
        read_key("indent-width", &global, Some(&ov)),
        Some(OptionValue::Int(4))
    );
}

#[test]
fn read_key_subfield_key_falls_back_to_global_whitespace() {
    let mut global = default_settings();
    global.whitespace.space = WhitespaceRender::Trailing;
    global.whitespace.newline = true;
    assert_eq!(
        read_key("whitespace-space", &global, None),
        Some(OptionValue::Str("trailing".to_string()))
    );
    assert_eq!(
        read_key("whitespace-newline", &global, None),
        Some(OptionValue::Str("all".to_string()))
    );
}

#[test]
fn read_key_whitespace_newline_round_trips_through_write_global() {
    // Write the wire string, read it back: they must match.
    for wire in <kind::ShowNewline as kind::Kind<bool>>::NAMES {
        let mut s = default_settings();
        write_global_for_test(
            "whitespace-newline",
            &text(wire),
            &mut s,
            ConfigOrigin::User,
        )
        .unwrap();
        assert_eq!(
            read_key("whitespace-newline", &s, None),
            Some(OptionValue::Str(wire.to_string()))
        );
    }
}

#[test]
fn read_key_subfield_key_buffer_override_wins_over_global() {
    let global = default_settings();
    let ov = BufferOverrides {
        whitespace_tab: Some(WhitespaceRender::All),
        ..Default::default()
    };
    assert_eq!(
        read_key("whitespace-tab", &global, Some(&ov)),
        Some(OptionValue::Str("all".to_string()))
    );
}

#[test]
fn read_key_statusline_reads_back_the_sections_of_a_text_write() {
    let mut s = default_settings();
    write_global_for_test(
        "statusline",
        &text("Mode,FileName||Position"),
        &mut s,
        ConfigOrigin::User,
    )
    .unwrap();
    assert_eq!(
        read_key("statusline", &s, None),
        Some(OptionValue::Sections(StatuslineSections {
            left: vec!["Mode".to_string(), "FileName".to_string()],
            center: vec![],
            right: vec!["Position".to_string()],
        }))
    );
}

// ── Auto-pairs resolution ─────────────────────────────────────────────────

#[test]
fn auto_pairs_ref_enabled_resolves_override_over_global() {
    let global = default_settings();
    let ov = BufferOverrides {
        insert_auto_pairs: Some(false),
        ..Default::default()
    };
    let (enabled, pairs) = ov.auto_pairs_ref(&global);
    assert!(!enabled);
    assert_eq!(pairs, hume_ops::auto_pairs::DEFAULT_PAIRS);
}

#[test]
fn auto_pairs_ref_enabled_falls_back_to_global_when_no_override() {
    let global = default_settings();
    let ov = BufferOverrides::default();
    let (enabled, pairs) = ov.auto_pairs_ref(&global);
    assert_eq!(enabled, global.insert_auto_pairs);
    assert_eq!(pairs, hume_ops::auto_pairs::DEFAULT_PAIRS);
}

// ── Origin ranking ─────────────────────────────────────────────────────────

#[test]
fn a_global_value_ranks_by_its_writers_origin() {
    let mut s = default_settings();
    let mut write =
        |value: &str, by| write_global_for_test("indent-width", &text(value), &mut s, by);
    assert_eq!(write("2", ConfigOrigin::User), Ok(true));
    assert_eq!(write("8", ConfigOrigin::Plugin), Ok(false));
    assert_eq!(write("3", ConfigOrigin::User), Ok(true));
    assert_eq!(s.indent_width, 3);
}

#[test]
fn a_plugins_global_value_gives_way_to_a_later_plugins_and_a_users() {
    let mut s = default_settings();
    let mut write =
        |value: &str, by| write_global_for_test("indent-width", &text(value), &mut s, by);
    assert_eq!(write("2", ConfigOrigin::Plugin), Ok(true));
    assert_eq!(write("5", ConfigOrigin::Plugin), Ok(true));
    assert_eq!(write("7", ConfigOrigin::User), Ok(true));
    assert_eq!(s.indent_width, 7);
}

#[test]
fn a_shadowed_global_write_still_rejects_a_bad_value() {
    let mut s = default_settings();
    write_global_for_test("indent-width", &text("2"), &mut s, ConfigOrigin::User).unwrap();
    assert!(
        write_global_for_test("indent-width", &text("wide"), &mut s, ConfigOrigin::Plugin).is_err()
    );
}

#[test]
fn global_origins_are_per_key() {
    let mut s = default_settings();
    write_global_for_test("indent-width", &text("2"), &mut s, ConfigOrigin::User).unwrap();
    assert_eq!(
        write_global_for_test("scroll-margin", &text("1"), &mut s, ConfigOrigin::Plugin),
        Ok(true)
    );
    assert_eq!(s.scroll_margin, 1);
}

#[test]
fn a_buffer_override_ranks_by_its_writers_behalf() {
    let mut ov = BufferOverrides::default();
    let mut write = |value: &str, by| write_buffer_named("indent-width", &text(value), &mut ov, by);
    assert_eq!(write("2", Behalf::Own(ConfigOrigin::User)), Ok(true));
    assert_eq!(write("8", Behalf::Own(ConfigOrigin::Plugin)), Ok(false));
    assert_eq!(write("6", Behalf::Hand), Ok(true));
    assert_eq!(write("9", Behalf::Own(ConfigOrigin::User)), Ok(false));
    assert_eq!(ov.indent_width, Some(6));
}

#[test]
fn default_settings_and_overrides_hold_no_origin() {
    let mut s = default_settings();
    let mut ov = BufferOverrides::default();
    assert_eq!(
        write_global_for_test("indent-width", &text("2"), &mut s, ConfigOrigin::Bundled),
        Ok(true)
    );
    assert_eq!(
        write_buffer_named(
            "indent-width",
            &text("2"),
            &mut ov,
            Behalf::Own(ConfigOrigin::Bundled)
        ),
        Ok(true)
    );
}

// ── Scope resolvers ─────────────────────────────────────────────────────────

#[test]
fn global_names_every_setting_with_a_global_value() {
    let global = |key| SettingKey::named(key).and_then(SettingKey::global);
    assert_eq!(
        global("scroll-margin"),
        Some(TableKey::Global(GlobalKey::scroll_margin))
    );
    assert_eq!(
        global("indent-width"),
        Some(TableKey::Buffer(BufferKey::indent_width))
    );
    assert_eq!(global("language"), None);
}

#[test]
fn buffer_names_an_override_or_an_option_the_buffer_stores() {
    let buffer = |key| SettingKey::named(key).and_then(SettingKey::buffer);
    assert_eq!(
        buffer("whitespace-tab"),
        Some(BufferTarget::Override(BufferKey::whitespace_tab))
    );
    assert_eq!(
        buffer("line-ending"),
        Some(BufferTarget::Intrinsic(BufferIntrinsicOption::LineEnding))
    );
    assert_eq!(buffer("statusline"), None);
}

#[test]
fn pane_names_only_a_setting_a_pane_overrides() {
    let pane = |key| SettingKey::named(key).and_then(SettingKey::pane);
    assert_eq!(pane("wrap-mode"), Some(PaneSetting::WrapMode));
    assert_eq!(pane("indent-width"), None);
    assert_eq!(pane("language"), None);
}

/// Every value `:set` value completion offers is one the setting accepts.
#[test]
fn every_completed_value_parses() {
    for key in TableKey::all() {
        for name in key.value_names() {
            let mut settings = default_settings();
            let written = write_global(key, &text(name), &mut settings, ConfigOrigin::User);
            assert_eq!(written, Ok(true), "'{}={name}'", key.name());
        }
    }
}
