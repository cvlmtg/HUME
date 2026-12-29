use super::*;

fn row(key: &str, doc: &str) -> KeyHintRow {
    KeyHintRow {
        key: key.to_owned(),
        doc: doc.to_owned(),
    }
}

fn area(width: u16, height: u16) -> Rect {
    Rect::new(0, 0, width, height)
}

#[test]
fn docs_line_up_after_the_widest_key() {
    let state = resolve_key_hints(
        "g",
        &[row("d", "Go to the definition"), row("ctrl-p", "Panes")],
        area(80, 24),
        true,
    );
    insta::assert_snapshot!(state.rows.join("\n"), @r"
    d       Go to the definition
    ctrl-p  Panes
    ");
}

#[test]
fn a_long_doc_is_cut_at_the_doc_budget() {
    let doc = "word ".repeat(30);
    let state = resolve_key_hints("g", &[row("d", &doc)], area(200, 24), true);
    let shown = &state.rows[0];
    assert_eq!(chrome_width(shown), "d".len() + 2 + KEY_HINT_DOC_CELLS);
    insta::assert_snapshot!(shown, @"d  word word word word word word word word word word…");
}

#[test]
fn a_narrow_area_cuts_docs_to_the_room_left() {
    let state = resolve_key_hints("g", &[row("d", &"x".repeat(40))], area(20, 24), true);
    assert_eq!(state.rect.width, 20);
    assert_eq!(chrome_width(&state.rows[0]), 20 - 2);
}

#[test]
fn the_box_sits_in_the_bottom_right_corner_of_the_area() {
    let screen_area = Rect::new(0, 1, 80, 22);
    let state = resolve_key_hints("g", &[row("d", "Go"), row("e", "End")], screen_area, true);
    assert_eq!(state.rect.right(), screen_area.right());
    assert_eq!(state.rect.bottom(), screen_area.bottom());
    assert_eq!(state.rect.height, 2 + 2);
}

#[test]
fn rows_past_the_area_height_are_cut() {
    let rows: Vec<KeyHintRow> = (0..30).map(|i| row(&i.to_string(), "doc")).collect();
    let state = resolve_key_hints("g", &rows, area(80, 10), true);
    assert_eq!(state.rect.height, 10);
    assert_eq!(state.rows.len(), 8);
    assert_eq!(state.total_rows, 30);
}

#[test]
fn the_box_is_wide_enough_for_its_title() {
    let title = "G T and a longer title";
    let state = resolve_key_hints(title, &[row("a", "x")], area(80, 24), true);
    assert_eq!(
        usize::from(state.rect.width),
        chrome_width(title) + 2 + usize::from(FRAME_CELLS)
    );
}

#[test]
fn a_box_with_no_rows_holds_a_message() {
    let state = resolve_key_hints("ctrl-z", &[], area(80, 24), true);
    insta::assert_snapshot!(state.rows.join("\n"), @"no commands available");
    assert_eq!(state.total_rows, 1);
}
