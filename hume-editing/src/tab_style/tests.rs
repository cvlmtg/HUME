use pretty_assertions::assert_eq;

use super::*;

fn col(width: u32) -> BufferLineCol {
    BufferLineCol::new(width)
}

fn format(style: TabStyle, width: u8) -> IndentFormat {
    IndentFormat { style, width }
}

#[test]
fn hard_renders_tabs_then_spaces() {
    assert_eq!(format(TabStyle::Hard, 4).render(col(0)), "");
    assert_eq!(format(TabStyle::Hard, 4).render(col(6)), "\t  ");
}

#[test]
fn soft_renders_spaces_only() {
    assert_eq!(format(TabStyle::Soft, 4).render(col(0)), "");
    assert_eq!(format(TabStyle::Soft, 4).render(col(6)), "      ");
}

#[test]
fn hard_with_tab_width_zero_renders_one_tab_per_column() {
    assert_eq!(format(TabStyle::Hard, 0).render(col(3)), "\t\t\t");
}
