//! Writing a global setting.

use super::*;

#[test]
fn set_global_scroll_margin() {
    assert_eq!(global("scroll-margin", "1").unwrap().scroll_margin, 1);
}

#[test]
fn set_global_pane_dividers() {
    assert!(!global("pane-dividers", "false").unwrap().pane_dividers);
}

#[test]
fn set_global_statusline_mode_colors() {
    assert!(
        !global("statusline-mode-colors", "false")
            .unwrap()
            .statusline_mode_colors
    );
}

#[test]
fn set_global_tabline() {
    assert_eq!(
        global("tabline", "always").unwrap().tabline,
        TablineVisibility::Always
    );
    assert_eq!(
        global("tabline", "never").unwrap().tabline,
        TablineVisibility::Never
    );
    assert_eq!(
        global("tabline", "dynamic").unwrap().tabline,
        TablineVisibility::Dynamic
    );
}

#[test]
fn set_global_word_jump_labels() {
    for (text, value) in [
        ("two-letter", WordJumpLabels::TwoLetter),
        ("first-letter", WordJumpLabels::FirstLetter),
    ] {
        assert_eq!(
            global("word-jump-labels", text).unwrap().word_jump_labels,
            value
        );
    }
}

#[test]
fn set_global_tabline_rejects_unknown_value() {
    assert!(global("tabline", "sometimes").is_err());
}

#[test]
fn set_global_mouse_scroll_lines() {
    assert_eq!(
        global("mouse-scroll-lines", "5")
            .unwrap()
            .mouse_scroll_lines,
        5
    );
}

#[test]
fn set_global_mouse() {
    assert!(!global("mouse", "false").unwrap().mouse);
}

#[test]
fn set_global_mouse_select() {
    assert!(global("mouse-select", "true").unwrap().mouse_select);
}

#[test]
fn set_global_jump_list_capacity() {
    assert_eq!(
        global("jump-list-capacity", "50")
            .unwrap()
            .jump_list_capacity
            .get(),
        50
    );
}

#[test]
fn set_global_jump_list_capacity_zero_errors() {
    assert!(global("jump-list-capacity", "0").is_err());
}

#[test]
fn set_global_jump_line_threshold() {
    assert_eq!(
        global("jump-list-min-lines", "10")
            .unwrap()
            .jump_list_min_lines,
        10
    );
}

#[test]
fn set_global_history_capacity() {
    assert_eq!(
        global("prompt-history-levels", "50")
            .unwrap()
            .prompt_history_levels
            .get(),
        50
    );
}

#[test]
fn set_global_history_capacity_zero_errors() {
    assert!(global("prompt-history-levels", "0").is_err());
}

#[test]
fn set_global_undo_levels() {
    assert_eq!(global("undo-levels", "30").unwrap().undo_levels, 30);
}

#[test]
fn set_global_undo_levels_zero_ok() {
    // Unlike prompt-history-levels, 0 is the meaningful "unlimited" default here,
    // not a rejected value.
    assert_eq!(global("undo-levels", "0").unwrap().undo_levels, 0);
}

#[test]
fn set_global_tab_width() {
    assert_eq!(global("indent-width", "8").unwrap().indent_width, 8);
}

#[test]
fn set_global_tab_width_zero_errors() {
    assert!(global("indent-width", "0").is_err());
}

#[test]
fn set_global_viewport_debounce_ms() {
    assert_eq!(
        global("hook-viewport-debounce-ms", "50")
            .unwrap()
            .hook_viewport_debounce_ms,
        50
    );
}

#[test]
fn set_global_viewport_debounce_ms_zero_errors() {
    // 0 would fire on every frame during a scroll burst instead of
    // collapsing it into one OnViewportChanged, which defeats the setting.
    assert!(global("hook-viewport-debounce-ms", "0").is_err());
}

#[test]
fn set_global_lsp_diagnostics_pull_debounce_ms() {
    assert_eq!(
        global("lsp-diagnostics-pull-debounce-ms", "50")
            .unwrap()
            .lsp_diagnostics_pull_debounce_ms,
        50
    );
}

#[test]
fn set_global_lsp_diagnostics_pull_debounce_ms_zero_errors() {
    assert!(global("lsp-diagnostics-pull-debounce-ms", "0").is_err());
}

#[test]
fn set_global_tab_style() {
    assert_eq!(
        global("indent-style", "soft").unwrap().indent_style,
        TabStyle::Soft
    );
}

#[test]
fn set_global_tab_style_invalid_errors() {
    assert!(global("indent-style", "bogus").is_err());
}

#[test]
fn set_global_cursor_shape_insert() {
    assert_eq!(
        global("insert-cursor-shape", "block")
            .unwrap()
            .insert_cursor_shape,
        CursorShape::Block
    );
}

#[test]
fn set_global_cursor_shape_insert_invalid_errors() {
    assert!(global("insert-cursor-shape", "bogus").is_err());
}

#[test]
fn set_global_line_number_style() {
    assert_eq!(
        global("gutter-line-numbers", "relative")
            .unwrap()
            .gutter_line_numbers,
        LineNumberStyle::Relative,
    );
}

#[test]
fn set_global_wrap_mode_none() {
    assert_eq!(
        global("wrap-mode", "none").unwrap().wrap_mode,
        WrapMode::None
    );
}

#[test]
fn set_global_wrap_mode_indent() {
    assert_eq!(
        global("wrap-mode", "indent:80").unwrap().wrap_mode,
        WrapMode::Indent { width: 80 },
    );
}

#[test]
fn set_global_wrap_mode_indent_no_colon() {
    assert_eq!(
        global("wrap-mode", "indent").unwrap().wrap_mode,
        WrapMode::Indent { width: 0 },
    );
}

#[test]
fn set_global_wrap_mode_soft_no_colon() {
    assert_eq!(
        global("wrap-mode", "soft").unwrap().wrap_mode,
        WrapMode::Soft { width: 0 },
    );
}

#[test]
fn set_global_auto_pairs() {
    assert!(
        !global("insert-auto-pairs", "false")
            .unwrap()
            .insert_auto_pairs
    );
}

#[test]
fn set_global_indent_guides() {
    assert!(!global("indent-guides", "false").unwrap().indent_guides);
}

#[test]
fn set_global_select_inserted_text() {
    assert!(
        !global("insert-select-on-exit", "false")
            .unwrap()
            .insert_select_on_exit
    );
}

#[test]
fn set_global_prefer_line_comments() {
    assert!(
        global("comment-prefer-line", "true")
            .unwrap()
            .comment_prefer_line
    );
}

#[test]
fn set_global_word_selects_whitespace() {
    for (text, value) in [
        ("off", WordSelectsWhitespace::Off),
        ("before", WordSelectsWhitespace::Before),
        ("after", WordSelectsWhitespace::After),
    ] {
        assert_eq!(
            global("word-selects-whitespace", text)
                .unwrap()
                .word_selects_whitespace,
            value
        );
    }
}

#[test]
fn set_global_word_selects_whitespace_rejects_bool() {
    assert!(global("word-selects-whitespace", "true").is_err());
    assert!(global("word-selects-whitespace", "false").is_err());
}

#[test]
fn set_global_word_chars() {
    assert_eq!(global("word-chars", "-").unwrap().word_chars, "-");
}

#[test]
fn word_chars_rejects_whitespace() {
    // Validated at the `write_global`/`write_buffer` chokepoint: a value
    // containing whitespace or newline is refused, never stored.
    assert!(global("word-chars", "- ").is_err());
    assert!(buffer("word-chars", "-\n").is_err());
}

#[test]
fn set_global_whitespace_space() {
    assert_eq!(
        global("whitespace-space", "all").unwrap().whitespace.space,
        WhitespaceRender::All,
    );
}

#[test]
fn set_global_whitespace_tab() {
    assert_eq!(
        global("whitespace-tab", "trailing").unwrap().whitespace.tab,
        WhitespaceRender::Trailing,
    );
}

#[test]
fn set_global_whitespace_newline() {
    assert!(
        global("whitespace-newline", "all")
            .unwrap()
            .whitespace
            .newline,
    );
    assert!(
        !global("whitespace-newline", "none")
            .unwrap()
            .whitespace
            .newline,
    );
}

#[test]
fn set_global_whitespace_newline_trailing_rejected() {
    // `trailing` is meaningless for newlines (always at end-of-line), so
    // only `none`/`all` are accepted.
    let err = global("whitespace-newline", "trailing").err().unwrap();
    assert!(
        err.contains("none or all"),
        "expected 'none or all' in error: {err}"
    );
}

#[test]
fn show_newline_values_round_trip_through_its_kind() {
    // Every completion-offered value must parse, and read back as itself.
    use kind::{Kind, ShowNewline};
    for v in <ShowNewline as Kind<bool>>::NAMES {
        let parsed = <ShowNewline as Kind<bool>>::parse_text(v)
            .unwrap_or_else(|e| panic!("'{v}' should parse: {e}"));
        assert_eq!(<ShowNewline as Kind<bool>>::shape(&parsed).text(), *v);
    }
}

#[test]
fn set_global_unknown_key_errors() {
    assert!(global("nonexistent", "42").is_err());
}

#[test]
fn set_global_invalid_value_errors() {
    assert!(global("scroll-margin", "abc").is_err());
}

#[test]
fn set_global_empty_value_errors() {
    assert!(global("scroll-margin", "").is_err());
    assert!(global("indent-width", "").is_err());
    assert!(global("mouse", "").is_err());
}
