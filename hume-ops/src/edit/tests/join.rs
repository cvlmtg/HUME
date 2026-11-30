use super::super::*;
use hume_core::{BlockCommentTokens, CommentTokens, LineCommentTokens};
use hume_editing::selection::{EditView, SelectionSet};
use hume_editing::text::BufferText;
use test_fixtures::assert_state;

// ── plan_join_lines ────────────────────────────────────────────────────────

/// Plan and apply one join, every line in a language with `comments`.
fn join(text: BufferText, sels: SelectionSet, comments: Option<CommentTokens<'_>>) -> Edited {
    let comments = join_comment_sites(EditView::bind(&text, &sels)).resolve(&text, |_| comments);
    let plan = plan_join_lines(EditView::bind(&text, &sels), &comments);
    apply_join_plan(test_fixtures::testing::state(text, sels), plan)
}

#[test]
fn join_lines_cursor_on_line_joins_with_next() {
    // Cursor on '2' (line 2 of 5). Single-line selection → extends to next line.
    assert_state!(
        "1\n-[2]>\n3\n4\n5\n",
        |(text, sels)| join(text, sels, None),
        "1\n2-[ ]>3\n4\n5\n"
    );
}

#[test]
fn join_lines_range_spans_two_lines_joins_them() {
    // Forward selection spanning lines 2-3 → joins them.
    assert_state!(
        "1\n-[2\n3]>\n4\n5\n",
        |(text, sels)| join(text, sels, None),
        "1\n2-[ ]>3\n4\n5\n"
    );
}

#[test]
fn join_lines_range_spans_three_lines_joins_all() {
    // Forward selection spanning lines 2-3-4 → joins all three.
    assert_state!(
        "1\n-[2\n3\n4]>\n5\n",
        |(text, sels)| join(text, sels, None),
        "1\n2-{ }>3-[ ]>4\n5\n"
    );
}

#[test]
fn join_lines_two_disjoint_cursors_each_joins_independently() {
    // Two cursors: one on '2' (line 2), one on '4' (line 4).
    // Each joins its line with the next, independently.
    assert_state!(
        "1\n-{2}>\n3\n-[4]>\n5\n",
        |(text, sels)| join(text, sels, None),
        "1\n2-{ }>3\n4-[ ]>5\n"
    );
}

#[test]
fn join_lines_two_cursors_on_one_line_join_it_once() {
    assert_state!(
        "a-{b}>c d-[e]>\nf\n",
        |(text, sels)| join(text, sels, None),
        "abc de-[ ]>f\n"
    );
}

#[test]
fn join_lines_keeps_a_cursor_that_has_nothing_to_join() {
    // The cursor on '1' joins with the empty line after it (no space); the
    // cursor on the last line has no next line and stays where it is.
    assert_state!(
        "-{1}>\n\n-[3]>\n",
        |(text, sels)| join(text, sels, None),
        "-{1}>\n-[3]>\n"
    );
}

#[test]
fn join_lines_skips_empty_line_no_space() {
    // Cursor on line 2, next line is empty → no space inserted.
    assert_state!(
        "1\n-[2]>\n\n3\n",
        |(text, sels)| join(text, sels, None),
        "1\n-[2]>\n3\n"
    );
}

#[test]
fn join_lines_multi_cursor_including_last_line_joins_others() {
    // Cursors on every line, including the last. The last-line cursor has no
    // next line to join, so it must not consume the structural '\n' (which would
    // make the changeset invalid). The other cursors join normally and the
    // inserted spaces become the new selections.
    assert_state!(
        "-{1}>\n-[2]>\n-[3]>\n",
        |(text, sels)| join(text, sels, None),
        "1-{ }>2-[ ]>3\n"
    );
}

#[test]
fn join_lines_cursor_on_last_line_noop() {
    // Cursor on the last line: nothing to join, buffer and cursor unchanged.
    assert_state!(
        "1\n2\n3\n4\n-[5]>\n",
        |(text, sels)| join(text, sels, None),
        "1\n2\n3\n4\n-[5]>\n"
    );
}

#[test]
fn join_lines_skips_an_indent_cluster_made_of_a_space_and_a_combining_mark() {
    assert_state!(
        "-[a]>\n \u{301}b\n",
        |(text, sels)| join(text, sels, None),
        "a-[ ]>b\n"
    );
}

#[test]
fn join_lines_drops_a_non_breaking_space_indent() {
    assert_state!(
        "-[a]>\n\u{a0}\u{3000}b\n",
        |(text, sels)| join(text, sels, None),
        "a-[ ]>b\n"
    );
}

#[test]
fn a_space_joined_after_a_prepend_char_selects_the_cluster_it_joins() {
    // A Prepend char glues to what follows, so the inserted space joins it.
    assert_state!(
        "-[a]>\u{600}\nb\n",
        |(text, sels)| join(text, sels, None),
        "a-[\u{600} ]>b\n"
    );
}

#[test]
fn join_lines_on_an_empty_first_line_keeps_the_cursor_on_its_break() {
    assert_state!("-[\n]>\n", |(text, sels)| join(text, sels, None), "-[\n]>");
}

#[test]
fn join_lines_over_a_blank_line_after_an_empty_first_line_keeps_the_cursor_on_its_break() {
    assert_state!(
        "-[\n   \n]>x\n",
        |(text, sels)| join(text, sels, None),
        "-[\n]>x\n"
    );
}

#[test]
fn join_lines_on_an_empty_line_without_a_space_lands_on_that_lines_own_break() {
    assert_state!(
        "a\n-[\n]>\n\nb\n",
        |(text, sels)| join(text, sels, None),
        "a\n-[\n]>\nb\n"
    );
}

// ── Comment lines ─────────────────────────────────────────────────────────

/// Join in a language whose line comment tokens are `//` and `///`.
fn join_in_comments(text: BufferText, sels: SelectionSet) -> Edited {
    let tokens = LineCommentTokens::from_strs(&["//", "///"]);
    join(text, sels, Some(CommentTokens::Line(&tokens)))
}

#[test]
fn join_lines_drops_the_next_comment_lines_token() {
    assert_state!(
        "  // -[a]>\n  // b\n",
        |(text, sels)| join_in_comments(text, sels),
        "  // a-[ ]>b\n"
    );
}

#[test]
fn join_lines_drops_the_blanks_after_the_next_lines_token() {
    assert_state!(
        "// -[a]>\n//   b\n",
        |(text, sels)| join_in_comments(text, sels),
        "// a-[ ]>b\n"
    );
}

#[test]
fn join_lines_keeps_a_different_token() {
    assert_state!(
        "/// -[a]>\n// b\n",
        |(text, sels)| join_in_comments(text, sels),
        "/// a-[ ]>// b\n"
    );
}

#[test]
fn join_lines_keeps_the_token_of_a_comment_after_code() {
    assert_state!(
        "-[x]>;\n// b\n",
        |(text, sels)| join_in_comments(text, sels),
        "x;-[ ]>// b\n"
    );
}

#[test]
fn join_lines_keeps_code_after_a_comment_line() {
    assert_state!(
        "// -[a]>\nx;\n",
        |(text, sels)| join_in_comments(text, sels),
        "// a-[ ]>x;\n"
    );
}

#[test]
fn join_lines_with_an_empty_comment_line_adds_no_space() {
    assert_state!(
        "// -[a]>\n//\n",
        |(text, sels)| join_in_comments(text, sels),
        "// -[a]>\n"
    );
}

#[test]
fn join_lines_drops_every_joined_comment_lines_token() {
    assert_state!(
        "-[// a\n// b\n// c]>\n",
        |(text, sels)| join_in_comments(text, sels),
        "// a-{ }>b-[ ]>c\n"
    );
}

#[test]
fn join_lines_drops_the_token_at_each_cursor() {
    assert_state!(
        "// -{a}>\n// b\n/// -[c]>\n/// d\n",
        |(text, sels)| join_in_comments(text, sels),
        "// a-{ }>b\n/// c-[ ]>d\n"
    );
}

#[test]
fn join_lines_keeps_a_block_comment_opener_that_starts_with_the_line_token() {
    let line = LineCommentTokens::from_strs(&["#"]);
    let block = BlockCommentTokens::from_pairs(&[("#[[", "]]")]);
    assert_state!(
        "# -[a]>\n#[[ b\n",
        |(text, sels)| join(text, sels, Some(CommentTokens::Both(&line, &block))),
        "# a-[ ]>#[[ b\n"
    );
}

#[test]
fn join_lines_keeps_a_julia_block_comment_opener() {
    let line = LineCommentTokens::from_strs(&["#"]);
    let block = BlockCommentTokens::from_pairs(&[("#=", "=#")]);
    assert_state!(
        "# -[a]>\n#= b\n",
        |(text, sels)| join(text, sels, Some(CommentTokens::Both(&line, &block))),
        "# a-[ ]>#= b\n"
    );
}

#[test]
fn join_lines_keeps_the_token_of_a_comment_after_a_shebang() {
    let line = LineCommentTokens::from_strs(&["#"]);
    assert_state!(
        "-[#]>!/bin/sh\n# x\n",
        |(text, sels)| join(text, sels, Some(CommentTokens::Line(&line))),
        "#!/bin/sh-[ ]># x\n"
    );
}

// ── join_comment_sites ─────────────────────────────────────────────────────

/// The char offsets of the sites `marked`'s selections read a token at.
fn join_sites(marked: &str) -> Vec<usize> {
    let (text, sels) = test_fixtures::testing::parse_state(marked);
    join_comment_sites(EditView::bind(&text, &sels))
        .positions()
        .iter()
        .map(|site| site.offset().index())
        .collect()
}

#[test]
fn a_cursor_reads_its_line_and_the_next_at_their_indent_ends() {
    assert_eq!(join_sites("a\n  -[b]>\n c\n"), [4, 7]);
}

#[test]
fn a_selection_over_two_lines_reads_both() {
    assert_eq!(join_sites("-[a\n  b]>\nc\n"), [0, 4]);
}

#[test]
fn a_cursor_on_the_last_line_reads_none() {
    assert_eq!(join_sites("a\n-[b]>\n"), [] as [usize; 0]);
}

#[test]
fn a_cursor_on_the_line_a_selection_ends_on_reads_on_from_it() {
    assert_eq!(join_sites("-{a\nb}>c-[d]>\ne\n"), [0, 2, 6]);
}

#[test]
#[should_panic(expected = "no comment site was resolved at 2")]
fn a_join_planned_with_a_line_breaks_comments_panics_at_the_line_it_adds() {
    let (text, sels) = test_fixtures::testing::parse_state("-[a]>\nb\n");
    let comments = line_break_comment_sites(EditView::bind(&text, &sels)).resolve(&text, |_| None);
    plan_join_lines(EditView::bind(&text, &sels), &comments);
}

#[test]
#[should_panic(expected = "the sites were computed for another text")]
fn resolving_comment_sites_against_another_text_panics() {
    let (text, sels) = test_fixtures::testing::parse_state("-[a]>\nb\n");
    let sites = join_comment_sites(EditView::bind(&text, &sels));
    let (other, _) = test_fixtures::testing::parse_state("-[c]>\nd\n");
    sites.resolve(&other, |_| None);
}
