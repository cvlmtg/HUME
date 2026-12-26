use super::*;
use hume_grid::Rect;

/// The statusline row of `ed` drawn `width` cells wide.
fn statusline_row(ed: &mut Editor, width: u16) -> String {
    let rect = Rect::new(0, 0, width, 6);
    let grid = ed.render_to_buf(rect);
    grid.row(rect.bottom() - 1)
        .iter()
        .map(|cell| cell.text())
        .collect()
}

/// However narrow the row, the selection count has a blank cell or the row's
/// edge on each side, whichever section it or its neighbours are in.
#[test]
fn sections_never_touch_at_any_width() {
    const COUNT: &str = "⌶ 1/2";
    for sections in [
        "FilePath||Selections",
        "Position,FilePath||Selections",
        "FileName||Selections",
        "FilePath|Selections|Mode",
        "FileName|Selections|FileName",
        "Selections|FilePath|Mode",
        "Selections||FilePath",
    ] {
        let mut ed = editor_with_path("a\nb\n", "/some/dir/long_file_name.txt");
        select_marked(&mut ed, "-{a}>\n-[b]>\n");
        run_set(&mut ed, &format!("global statusline={sections}")).expect("valid sections");

        let mut shown = 0;
        for width in 8..80 {
            let row = statusline_row(&mut ed, width);
            let Some((before, after)) = row.split_once(COUNT) else {
                continue;
            };
            shown += 1;
            assert!(
                matches!(before.chars().next_back(), None | Some(' '))
                    && matches!(after.chars().next(), None | Some(' ')),
                "{sections} at width {width}: {row:?}"
            );
        }
        assert!(shown > 0, "{sections} never showed the count");
    }
}

/// A shortened path gives up only the cells the row lacks.
#[test]
fn a_shortened_path_leaves_one_blank_cell_before_the_right_section() {
    let mut ed = editor_with_path("a\n", "/some/dir/long_file_name.txt");
    run_set(&mut ed, "global statusline=FilePath||Mode").expect("valid sections");
    let row = statusline_row(&mut ed, 24);
    assert!(row.contains("… NOR"), "got {row:?}");
}

/// With nothing beside it, a shortened path in the center takes the whole row.
#[test]
fn a_shortened_path_alone_in_the_center_fills_the_row() {
    let mut ed = editor_with_path("a\n", "/some/dir/long_file_name.txt");
    run_set(&mut ed, "global statusline=|FilePath|").expect("valid sections");
    // `/s/d/long_file_name.txt` is 23 cells, one more than the row.
    let row = statusline_row(&mut ed, 22);
    assert_eq!(row.trim(), row, "blank cell at an edge");
}
