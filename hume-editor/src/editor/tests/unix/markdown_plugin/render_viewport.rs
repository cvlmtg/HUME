//! Drawing what the viewport shows, across scrolls and panes.

use super::*;

/// `lines` lines, `# hN` on every tenth line `N` and `x` on the others:
/// every heading opens a section of ten lines.
fn sectioned(lines: usize) -> String {
    (0..lines)
        .map(|line| {
            if line % 10 == 0 {
                format!("# h{line}\n")
            } else {
                "x\n".to_owned()
            }
        })
        .collect()
}

/// The heading starts of [`sectioned`] text whose section shares a line
/// with `lines`: the headings a pane showing `lines` draws, the one above
/// its top line in a header row.
fn sections_meeting(text: &str, lines: std::ops::Range<usize>) -> Vec<usize> {
    let starts = line_starts(text);
    (0..starts.len() - 1)
        .step_by(10)
        .filter(|&heading| heading < lines.end && lines.start < heading + 10)
        .map(|heading| starts[heading])
        .collect()
}

#[test]
fn scroll_past_the_rendered_window_renders_the_new_lines_after_the_debounce() {
    let mut p = preview();
    let text = sectioned(100);
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    p.render();
    let first = visible_lines(&p.ed, pid);
    assert_eq!(
        p.conceal_starts(bid),
        sections_meeting(&text, first.clone())
    );

    p.ed.feed_key(key_ctrl('d'));
    p.ed.feed_key(key_ctrl('d'));
    p.frame();
    let second = visible_lines(&p.ed, pid);
    assert!(
        second.start >= first.end,
        "premise: the view scrolled past {first:?}, to {second:?}"
    );
    assert_eq!(
        p.conceal_starts(bid),
        sections_meeting(&text, first),
        "the new lines wait for the debounce"
    );

    p.render();
    assert_eq!(p.conceal_starts(bid), sections_meeting(&text, second));
}

#[test]
fn a_fence_crossing_the_window_edge_is_set_whole() {
    let mut p = preview();
    // Lines 0..20 `x`, the fence on lines 20..=60, then `x` to line 70.
    let text: String = (0..71)
        .map(|line| match line {
            20 | 60 => "```\n",
            21..60 => "c\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    p.render();
    let shown = visible_lines(&p.ed, pid);
    assert!(
        shown.contains(&20) && !shown.contains(&60),
        "premise: {shown:?} shows the opening fence only"
    );
    let block = (starts[20], starts[61]);
    assert_eq!(
        p.conceals(bid),
        [
            hidden(starts[20], starts[20] + 3).revealing(block.0, block.1),
            hidden(starts[60], starts[60] + 3).revealing(block.0, block.1),
        ]
    );
    assert_eq!(p.bands(bid), bands(20..61, "markup.raw.block.line"));
}

#[test]
fn a_table_crossing_the_window_edge_is_set_whole_with_its_widths() {
    let mut p = preview();
    // `x` lines, a blank line 9, the table on lines 10..60, a blank line 60,
    // `x` lines to line 70. The header's first cell shows `hhhh` (4 wide),
    // every other cell one char.
    let text: String = (0..71)
        .map(|line| match line {
            9 | 60 => "\n",
            10 => "| **hhhh** | k |\n",
            11 => "|---|---|\n",
            12..60 => "| r | s |\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    seek_to_line(&mut p.ed, 70);
    p.render();
    let shown = visible_lines(&p.ed, pid);
    assert!(
        (11..60).contains(&shown.start),
        "premise: {shown:?} starts inside the table"
    );
    // The top border's line 9 lies above the render's range, so it gets
    // none: nothing in range says whether a table ends on line 8.
    let head = starts[10];
    let mut expected = vec![
        bar(head, head + 2, "│ "),
        hidden(head + 2, head + 3),
        hidden(head + 3, head + 4),
        hidden(head + 8, head + 9),
        hidden(head + 9, head + 10),
        bar(head + 10, head + 13, " │ "),
        bar(head + 14, head + 16, " │"),
        bar(starts[11], starts[11] + 9, "├──────┼───┤"),
    ];
    for &row in &starts[12..60] {
        expected.extend([
            bar(row, row + 2, "│ "),
            bar(row + 3, row + 6, "    │ "),
            bar(row + 7, row + 9, " │"),
        ]);
    }
    expected.push(edge(starts[60], "└──────┴───┘"));
    assert_eq!(p.conceals(bid), revealing(expected, starts[10], starts[60]));
}

#[test]
fn the_empty_line_between_two_tables_at_the_window_top_carries_the_upper_tables_border() {
    const SHARED: usize = 34;
    let mut p = preview();
    // `x` lines, a blank line 31, the table `| a |` on lines 32..=33, the
    // shared blank line 34, the table `| b |` on lines 35..=36, a blank
    // line 37, `x` lines to line 70.
    let text: String = (0..71)
        .map(|line| match line {
            31 | SHARED | 37 => "\n",
            32 => "| a |\n",
            35 => "| b |\n",
            33 | 36 => "|---|\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    // `z k` puts the cursor line on the first row below the pinned header
    // row, which covers the line above it.
    run_set(&mut p.ed, "global scroll-margin=0").expect("the setting applies");
    seek_to_line(&mut p.ed, SHARED + 1);
    keys(&mut p.ed, "zk");
    p.render();
    assert_eq!(
        visible_lines(&p.ed, pid).start,
        SHARED,
        "premise: the shared line is the first visible line"
    );
    let at = starts[SHARED];
    assert_eq!(
        p.conceals(bid)
            .into_iter()
            .filter(|c| c.start == at)
            .collect::<Vec<_>>(),
        [edge(at, "└───┘").revealing(starts[32], at)]
    );
}

#[test]
fn emphasis_crossing_the_window_edge_hides_both_delimiters() {
    const EDGE: usize = 23;
    let mut p = preview();
    // `x` lines, a blank line before line EDGE, `**a` on line EDGE and `b**`
    // on the next, then a blank line and `x` lines to line 40.
    let text: String = (0..41)
        .map(|line| match line {
            l if l == EDGE - 1 || l == EDGE + 2 => "\n",
            l if l == EDGE => "**a\n",
            l if l == EDGE + 1 => "b**\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    p.render();
    let shown = visible_lines(&p.ed, pid);
    assert!(
        shown.contains(&EDGE) && !shown.contains(&(EDGE + 1)),
        "premise: {shown:?} ends at the line holding the opening `**`"
    );
    let (open, close) = (starts[EDGE], starts[EDGE + 1]);
    let reveal = (open, starts[EDGE + 2]);
    assert_eq!(
        p.conceals(bid),
        [
            hidden(open, open + 1).revealing(reveal.0, reveal.1),
            hidden(open + 1, open + 2).revealing(reveal.0, reveal.1),
            hidden(close + 1, close + 2).revealing(reveal.0, reveal.1),
            hidden(close + 2, close + 3).revealing(reveal.0, reveal.1),
        ]
    );
}

#[test]
fn a_heading_above_the_window_is_set_for_its_pinned_section() {
    let mut p = preview();
    // `# a` on line 0, `# b` on line 10, `## c` on line 20 and its section
    // to the end: the window at the end is inside both `b` and `c`.
    let text: String = (0..100)
        .map(|line| match line {
            0 => "# a\n",
            10 => "# b\n",
            20 => "## c\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let bid = p.open("a.md", &text);
    let pid = p.ed.view.focused_pane();
    seek_to_line(&mut p.ed, 99);
    p.render();
    assert!(
        visible_lines(&p.ed, pid).start > 20,
        "premise: the window starts below `## c`"
    );
    assert_eq!(p.conceal_starts(bid), [starts[10], starts[20]]);
}

/// Two side-by-side panes on `text`'s buffer: the first at the top, the
/// second at `line`. Returns the buffer and the two panes.
fn two_panes(p: &mut Preview, text: &str, line: usize) -> (BufferId, PaneId, PaneId) {
    let bid = p.open("a.md", text);
    let first = p.ed.view.focused_pane();
    p.ed.execute_typed("vsplit", None).unwrap();
    let second = p.ed.view.focused_pane();
    seek_to_line(&mut p.ed, line);
    (bid, first, second)
}

#[test]
fn two_panes_on_one_buffer_render_each_viewport_and_not_the_lines_between() {
    let mut p = preview();
    let text = sectioned(100);
    let (bid, first, second) = two_panes(&mut p, &text, 80);
    p.render();
    let (first, second) = (visible_lines(&p.ed, first), visible_lines(&p.ed, second));
    assert!(
        first.end <= 30 && second.start >= 40 && second.end <= 90,
        "premise: {first:?} and {second:?} leave the section at 30 between them and the one at 90 after"
    );
    let mut expected = sections_meeting(&text, first);
    expected.extend(sections_meeting(&text, second));
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(p.conceal_starts(bid), expected);
}

#[test]
fn a_quoted_code_block_spanning_two_panes_is_set_once() {
    let mut p = preview();
    // `# a` on line 0, `x` lines, a code block inside a quote on lines
    // 10..=70, then `x` lines to line 99.
    let text: String = (0..100)
        .map(|line| match line {
            0 => "# a\n",
            10 | 70 => "> ```\n",
            11..70 => "> c\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let (bid, first, second) = two_panes(&mut p, &text, 75);
    p.render();
    let (first, second) = (visible_lines(&p.ed, first), visible_lines(&p.ed, second));
    assert!(
        first.contains(&11)
            && !first.contains(&70)
            && second.contains(&70)
            && first.end < second.start,
        "premise: {first:?} shows the block's start and {second:?} its end, apart"
    );
    let block = (starts[10], starts[71]);
    let mut expected = vec![replaced(0, 1, "⠈▌", Some("markup.heading.1.marker"))];
    for (line, &at) in starts.iter().enumerate().take(71).skip(10) {
        expected.push(replaced(at, at + 1, "┃", Some("markup.quote")));
        if line == 10 || line == 70 {
            expected.push(hidden(at + 2, at + 5).revealing(block.0, block.1));
        }
    }
    assert_eq!(p.conceals(bid), expected);
    let mut expected_bands = vec![band(0, "markup.heading.1.line")];
    expected_bands.extend(bands(10..71, "markup.raw.block.line"));
    assert_eq!(p.bands(bid), expected_bands);
    assert_eq!(
        p.highlights(bid),
        [highlight(2, 3, "markup.heading.1.text")]
    );
}

#[test]
fn a_table_spanning_two_panes_keeps_its_top_border_and_sets_each_row_once() {
    let mut p = preview();
    // `x` lines, a blank line 9, the table `| a |` on lines 10..70, a blank
    // line 70, `x` lines to line 99.
    let text: String = (0..100)
        .map(|line| match line {
            9 | 70 => "\n",
            10 => "| a |\n",
            11 => "|---|\n",
            12..70 => "| r |\n",
            _ => "x\n",
        })
        .collect();
    let starts = line_starts(&text);
    let (bid, first, second) = two_panes(&mut p, &text, 75);
    p.render();
    let (first, second) = (visible_lines(&p.ed, first), visible_lines(&p.ed, second));
    assert!(
        first.contains(&8)
            && !first.contains(&70)
            && second.contains(&70)
            && first.end < second.start,
        "premise: {first:?} shows the line above the top border and {second:?} the bottom border, apart"
    );
    let mut expected = vec![edge(starts[9], "┌───┐")];
    for (line, &row) in starts.iter().enumerate().take(70).skip(10) {
        if line == 11 {
            expected.push(bar(row, row + 5, "├───┤"));
        } else {
            expected.extend([bar(row, row + 2, "│ "), bar(row + 3, row + 5, " │")]);
        }
    }
    expected.push(edge(starts[70], "└───┘"));
    assert_eq!(p.conceals(bid), revealing(expected, starts[10], starts[70]));
}

#[test]
fn render_is_skipped_while_the_tree_is_stale() {
    let mut p = preview();
    let text = sectioned(100);
    let bid = p.open("a.md", &text);
    p.render();
    let rendered = p.conceals(bid).len();

    // The scroll arms the viewport debounce; the edit after it leaves the
    // tree behind the text when the debounce runs out.
    p.ed.feed_key(key_ctrl('d'));
    p.frame();
    for k in [key('O'), key('#'), key(' '), key('n'), key_esc()] {
        p.ed.feed_key(k);
    }
    let heading =
        p.ed.doc()
            .text()
            .to_string()
            .find("# n\n")
            .expect("the typed heading");
    p.wait();
    assert_eq!(
        p.conceals(bid).len(),
        rendered,
        "the viewport hook found the tree stale and set nothing"
    );
    assert!(!p.conceal_starts(bid).contains(&heading));

    p.render();
    assert!(p.conceal_starts(bid).contains(&heading));
}

#[test]
fn buffer_shown_by_no_pane_renders_nothing() {
    let mut p = preview();
    let hidden_bid = p.open("a.md", "# a\n");
    let shown = p.open("b.md", "# b\n");
    p.render();
    assert!(
        has_layers(&p.ed, hidden_bid),
        "premise: the hidden buffer was parsed"
    );
    assert_eq!(
        p.conceal_starts(shown),
        [0],
        "premise: the shown buffer renders"
    );
    assert!(p.is_blank(hidden_bid));
}
