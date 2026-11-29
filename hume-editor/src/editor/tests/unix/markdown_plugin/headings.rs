//! `G H` turns the lines a selection touches into a heading, or back.

use super::*;

/// The state after `G H` in Normal mode.
fn toggled(marked: &str) -> String {
    after(marked, "GH")
}

/// The state after `<count> G H` in Normal mode.
fn set_to(marked: &str, count: usize) -> String {
    after(marked, &format!("{count}GH"))
}

#[test]
fn a_plain_line_gets_a_level_one_heading() {
    assert_eq!(toggled("-[a]>bc\n"), "# -[a]>bc\n");
}

#[test]
fn a_heading_becomes_a_plain_line() {
    assert_eq!(toggled("-[#]> abc\n"), "-[a]>bc\n");
}

#[test]
fn the_marker_follows_the_lines_indentation() {
    assert_eq!(toggled("  -[x]>\n"), "  # -[x]>\n");
}

#[test]
fn an_indented_heading_loses_only_its_marker() {
    assert_eq!(toggled("  -[#]> x\n"), "  -[x]>\n");
}

#[test]
fn the_blanks_after_a_marker_go_with_it() {
    assert_eq!(toggled("-[#]>   abc\n"), "-[a]>bc\n");
}

#[test]
fn a_marker_with_no_space_after_it_is_text() {
    // `#foo` is not an ATX heading: the marker needs a blank or the line's
    // end after its `#`s.
    assert_eq!(toggled("-[#]>foo\n"), "# -[#]>foo\n");
}

#[test]
fn seven_hashes_are_text() {
    // Only one to six `#`s make a heading.
    assert_eq!(toggled("-[#]>###### x\n"), "# -[#]>###### x\n");
}

#[test]
fn a_closing_run_goes_with_the_marker() {
    assert_eq!(toggled("## -[Foo]> ##\n"), "-[Foo]>\n");
    assert_eq!(toggled("# -[foo]> #  \n"), "-[foo]>\n");
    assert_eq!(toggled("> ## -[Foo]> ##\n"), "> -[Foo]>\n");
}

#[test]
fn an_empty_heading_with_a_closing_run_becomes_a_blank_line() {
    assert_eq!(toggled("-[#]> #\n"), "-[\n]>");
}

#[test]
fn a_new_level_keeps_the_closing_run() {
    assert_eq!(set_to("## -[Foo]> ##\n", 3), "### -[Foo]> ##\n");
}

#[test]
fn a_hash_run_without_a_blank_before_it_is_text() {
    // A closing run needs a blank before it, so `foo#` and an escaped `\#`
    // stay in the text.
    assert_eq!(toggled("# -[foo]>#\n"), "-[foo]>#\n");
    assert_eq!(toggled("# -[foo]> \\#\n"), "-[foo]> \\#\n");
}

#[test]
fn a_count_sets_the_level() {
    assert_eq!(set_to("-[a]>bc\n", 3), "### -[a]>bc\n");
}

#[test]
fn a_count_replaces_an_existing_level() {
    assert_eq!(set_to("# -[a]>bc\n", 2), "## -[a]>bc\n");
}

#[test]
fn a_count_above_six_gives_six() {
    assert_eq!(set_to("-[a]>bc\n", 7), "###### -[a]>bc\n");
}

#[test]
fn a_count_sets_the_level_of_every_line_a_selection_spans() {
    assert_eq!(set_to("-[abc\ndef]>\n", 2), "## -[abc\n## def]>\n");
}

#[test]
fn a_bare_toggle_toggles_every_line_a_selection_spans() {
    assert_eq!(toggled("-[abc\ndef]>\n"), "# -[abc\n# def]>\n");
}

#[test]
fn a_primary_heading_strips_the_other_lines_markers() {
    // The primary selection's head is on the heading line; the plain line
    // stays plain.
    let mut p = editing("-{## Title}>\n-[body]>\n");
    p.ed.feed_keys("GH".chars().map(key));
    assert_eq!(text(&p.ed), "Title\nbody\n");
}

#[test]
fn a_primary_plain_line_makes_every_line_level_one() {
    // The primary selection's head is on the plain line, so the heading
    // drops to level one too.
    let mut p = editing("-[## Title]>\n-{body}>\n");
    p.ed.feed_keys("GH".chars().map(key));
    assert_eq!(text(&p.ed), "# Title\n# body\n");
}

#[test]
fn a_backward_selections_head_decides() {
    let mut p = editing("<[## Title\nbody]-\n");
    p.ed.feed_keys("GH".chars().map(key));
    assert_eq!(text(&p.ed), "Title\nbody\n");
}

#[test]
fn a_blank_line_is_left_alone() {
    assert_eq!(toggled("-[ ]>  \n"), "-[ ]>  \n");
    assert_eq!(set_to("-[ ]>  \n", 2), "-[ ]>  \n");
}

#[test]
fn a_blank_line_inside_the_selection_is_left_alone() {
    // `abc`, a blank line, and the selection's head on that blank line's
    // break, then the buffer's own final break.
    assert_eq!(toggled("-[abc\n\n]>\n"), "# -[abc\n\n]>\n");
}

#[test]
fn one_undo_takes_back_the_heading_on_every_line() {
    let mut p = editing("-[abc\ndef]>\n");
    p.ed.feed_keys("GHu".chars().map(key));
    assert_eq!(text(&p.ed), "abc\ndef\n");
}

#[test]
fn dot_repeats_the_heading_toggle() {
    assert_eq!(after("-[a]>\nlong\n", "GHj."), "# a\n# lo-[n]>g\n");
}

// ── Setext headings ───────────────────────────────────────────────────

#[test]
fn a_setext_heading_becomes_a_plain_line() {
    assert_eq!(toggled("-[Title]>\n=====\n"), "-[Title]>\n");
}

#[test]
fn a_count_above_two_turns_a_setext_heading_into_an_atx_one() {
    assert_eq!(set_to("-[Title]>\n=====\n", 3), "### -[Title]>\n");
}

#[test]
fn a_count_of_one_or_two_keeps_the_underline_and_sets_its_char() {
    assert_eq!(set_to("-[Title]>\n-----\n", 1), "-[Title]>\n=====\n");
    assert_eq!(set_to("-[Title]>\n=====\n", 2), "-[Title]>\n-----\n");
    assert_eq!(set_to("-[Title]>\n===  \n", 2), "-[Title]>\n---  \n");
}

#[test]
fn a_count_of_its_own_level_leaves_a_setext_heading_alone() {
    assert_eq!(set_to("-[Title]>\n===\n", 1), "-[Title]>\n===\n");
    assert_eq!(set_to("-[Title]>\n---\n", 2), "-[Title]>\n---\n");
}

#[test]
fn a_dashes_underline_is_a_setext_heading_too() {
    assert_eq!(toggled("-[Sub]>\n---\n"), "-[Sub]>\n");
    assert_eq!(set_to("-[Sub]>\n---\n", 3), "### -[Sub]>\n");
}

#[test]
fn the_underline_line_toggles_its_heading() {
    let mut p = editing("Title\n-[=====]>\n");
    p.ed.feed_keys("GH".chars().map(key));
    assert_eq!(text(&p.ed), "Title\n");

    let mut p = editing("Title\n-[=====]>\n");
    p.ed.feed_keys("3GH".chars().map(key));
    assert_eq!(text(&p.ed), "### Title\n");
}

#[test]
fn an_indented_setext_heading_keeps_its_indentation() {
    assert_eq!(toggled("  -[Title]>\n  =====\n"), "  -[Title]>\n");
    assert_eq!(set_to("  -[Title]>\n  =====\n", 3), "  ### -[Title]>\n");
    assert_eq!(
        set_to("  -[Title]>\n  =====\n", 2),
        "  -[Title]>\n  -----\n"
    );
}

#[test]
fn a_count_above_two_joins_a_multi_line_setext_heading_into_one_line() {
    assert_eq!(toggled("foo\n-[bar]>\n---\n"), "foo\n-[bar]>\n");
    assert_eq!(set_to("foo\n-[bar]>\n---\n", 3), "### foo -[bar]>\n");
}

#[test]
fn a_joined_line_loses_its_trailing_and_leading_blanks() {
    assert_eq!(set_to("-[foo]>  \n  bar\n===\n", 3), "### -[foo]> bar\n");
}

#[test]
fn a_dashed_line_is_a_setext_underline_only_under_a_paragraph() {
    // A paragraph right above `---` makes it a setext heading; a blank line
    // above makes it a thematic break.
    assert_eq!(toggled("-[foo]>\n---\n"), "-[foo]>\n");
    assert_eq!(toggled("-[foo]>\n\n---\n"), "# -[foo]>\n\n---\n");
}

#[test]
fn a_setext_heading_in_a_markdown_fence_is_left_alone() {
    assert_eq!(
        toggled("```markdown\n-[Title]>\n=====\n```\n"),
        "```markdown\n-[Title]>\n=====\n```\n"
    );
}

#[test]
fn one_undo_takes_back_a_setext_heading() {
    let mut p = editing("-[Title]>\n=====\n");
    p.ed.feed_keys("GHu".chars().map(key));
    assert_eq!(text(&p.ed), "Title\n=====\n");

    let mut p = editing("-[Title]>\n=====\n");
    p.ed.feed_keys("2GHu".chars().map(key));
    assert_eq!(text(&p.ed), "Title\n=====\n");
}

// ── Headings inside containers ────────────────────────────────────────

#[test]
fn a_heading_in_a_quote_loses_its_marker() {
    assert_eq!(toggled("> # -[title]>\n"), "> -[title]>\n");
    assert_eq!(set_to("> # -[title]>\n", 2), "> ## -[title]>\n");
}

#[test]
fn a_plain_line_in_a_quote_gets_its_marker_after_the_quote() {
    assert_eq!(set_to("> -[title]>\n", 2), "> ## -[title]>\n");
}

#[test]
fn a_heading_in_a_list_loses_its_marker() {
    assert_eq!(toggled("- # -[title]>\n"), "- -[title]>\n");
    assert_eq!(set_to("- # -[title]>\n", 2), "- ## -[title]>\n");
}

#[test]
fn a_plain_line_in_a_list_gets_its_marker_after_the_item_marker() {
    assert_eq!(set_to("- -[title]>\n", 2), "- ## -[title]>\n");
    assert_eq!(set_to("1. -[title]>\n", 2), "1. ## -[title]>\n");
}

#[test]
fn a_setext_heading_in_a_quote_toggles_with_its_underline() {
    assert_eq!(toggled("> -[Title]>\n> ---\n"), "> -[Title]>\n");
    assert_eq!(set_to("> -[Title]>\n> ---\n", 3), "> ### -[Title]>\n");
    assert_eq!(set_to("> -[Title]>\n> ---\n", 1), "> -[Title]>\n> ===\n");
    assert_eq!(set_to("> -[a]>\n> b\n> ===\n", 4), "> #### -[a]> b\n");
}

#[test]
fn a_setext_heading_in_a_list_toggles_with_its_underline() {
    assert_eq!(toggled("- -[Title]>\n  ---\n"), "- -[Title]>\n");
    assert_eq!(set_to("- -[Title]>\n  ---\n", 3), "- ### -[Title]>\n");
    assert_eq!(set_to("- -[Title]>\n  ---\n", 1), "- -[Title]>\n  ===\n");
    assert_eq!(
        set_to("- -[foo]>\n  bar\n  ---\n", 3),
        "- ### -[foo]> bar\n"
    );
}

// ── Blocks G H leaves alone ───────────────────────────────────────────

#[test]
fn an_atx_looking_line_in_a_fence_is_left_alone() {
    assert_eq!(
        toggled("```\n-[# Title]>\n```\n"),
        "```\n-[# Title]>\n```\n"
    );
}

#[test]
fn a_list_looking_line_in_a_fence_is_left_alone() {
    assert_eq!(
        toggled("```markdown\n-[- item]>\n```\n"),
        "```markdown\n-[- item]>\n```\n"
    );
}

#[test]
fn a_fence_delimiter_is_left_alone() {
    assert_eq!(
        toggled("-[```markdown]>\n# x\n```\n"),
        "-[```markdown]>\n# x\n```\n"
    );
}

#[test]
fn an_indented_code_block_is_left_alone() {
    assert_eq!(toggled("    -[# foo]>\n"), "    -[# foo]>\n");
    assert_eq!(set_to("    -[foo]>\n", 2), "    -[foo]>\n");
}

#[test]
fn a_table_is_left_alone() {
    assert_eq!(
        toggled("-[| a | b |]>\n|---|---|\n| c | d |\n"),
        "-[| a | b |]>\n|---|---|\n| c | d |\n"
    );
    assert_eq!(
        set_to("| a | b |\n|---|---|\n-[| c | d |]>\n", 2),
        "| a | b |\n|---|---|\n-[| c | d |]>\n"
    );
}

#[test]
fn an_html_block_is_left_alone() {
    assert_eq!(toggled("<!--\n-[note]>\n-->\n"), "<!--\n-[note]>\n-->\n");
    assert_eq!(set_to("<!--\n-[note]>\n-->\n", 3), "<!--\n-[note]>\n-->\n");
}

#[test]
fn a_selection_across_skipped_blocks_toggles_only_body_lines() {
    let mut p = editing(
        "-[a\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n<!--\nnote\n-->\n\n```\n- item\n```\n\nb]>\n",
    );
    p.ed.feed_keys("GH".chars().map(key));
    assert_eq!(
        text(&p.ed),
        "# a\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n<!--\nnote\n-->\n\n```\n- item\n```\n\n# b\n"
    );
}

#[test]
fn frontmatter_is_left_alone() {
    assert_eq!(
        toggled("---\n-[title: Foo]>\n---\n"),
        "---\n-[title: Foo]>\n---\n"
    );
    assert_eq!(
        set_to("---\n-[title: Foo]>\n---\n", 2),
        "---\n-[title: Foo]>\n---\n"
    );
    assert_eq!(
        toggled("-[---]>\ntitle: Foo\n---\n"),
        "-[---]>\ntitle: Foo\n---\n"
    );
    assert_eq!(
        toggled("+++\n-[title = \"x\"]>\n+++\n"),
        "+++\n-[title = \"x\"]>\n+++\n"
    );
}

#[test]
fn a_thematic_break_is_left_alone() {
    // The selection's head lands on the break line, which is no heading:
    // the plain line still becomes one.
    assert_eq!(toggled("-[foo\n\n---]>\n"), "# -[foo\n\n---]>\n");
    assert_eq!(set_to("-[foo\n\n---]>\n", 2), "## -[foo\n\n---]>\n");
}

#[test]
fn a_stars_rule_is_left_alone() {
    assert_eq!(set_to("-[foo\n\n***]>\n", 3), "### -[foo\n\n***]>\n");
}

// ── Without a parse ───────────────────────────────────────────────────

/// The text of every warning the editor logged.
fn warnings(p: &Preview) -> Vec<String> {
    p.ed.state
        .message_log
        .entries()
        .filter(|e| e.severity == hume_core::Severity::Warning)
        .map(|e| e.text.to_string())
        .collect()
}

#[test]
fn without_the_markdown_grammar_nothing_changes_and_a_warning_names_the_install() {
    let mut p = preview_with(None, Grammars::Neither);
    p.open("a.md", "# title\n");
    p.ed.settle();
    select_marked(&mut p.ed, "# -[title]>\n");
    p.ed.feed_keys("GH".chars().map(key));
    assert_eq!(state(&p.ed), "# -[title]>\n");
    let warned = warnings(&p);
    assert!(
        warned
            .iter()
            .any(|w| w.contains("heading") && w.contains(":plum-install-grammar markdown")),
        "got {warned:?}"
    );
}

#[test]
fn outside_a_markdown_buffer_nothing_changes_and_a_warning_says_so() {
    let mut p = editing_plain("# -[title]>\n");
    call_counted(&mut p.ed, "markdown/heading", Count::UNTYPED);
    p.ed.settle();
    assert_eq!(state(&p.ed), "# -[title]>\n");
    let warned = warnings(&p);
    assert!(
        warned.iter().any(|w| w.contains("not a Markdown buffer")),
        "got {warned:?}"
    );
}
