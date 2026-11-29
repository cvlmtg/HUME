//! How indentation whitespace is written: what the Tab key inserts in Insert
//! mode, and how a leading-whitespace width is rendered.

use hume_rope::column::BufferLineCol;
use hume_rope::width::indent_stop;

/// `Hard` inserts a literal `\t` character; `Soft` inserts enough spaces to
/// reach the next tab stop (governed by `indent-width`). This is the single knob;
/// there is no separate "shiftwidth" or "softtabstop": `indent-width` is the
/// only width, used for both rendering and Tab-key spacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabStyle {
    /// Tab key inserts one `\t` character per press.
    #[default]
    Hard,
    /// Tab key inserts spaces up to the next tab stop.
    Soft,
}

/// How a buffer writes indentation: its `indent-style` and `indent-width`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndentFormat {
    pub style: TabStyle,
    /// Columns per indent level and per tab stop.
    pub width: u8,
}

impl IndentFormat {
    /// `cols` columns of leading whitespace: tabs then spaces for `Hard`
    /// (a tab is one indent stop wide), spaces for `Soft`.
    pub fn render(self, cols: BufferLineCol) -> String {
        let width = cols.get() as usize;
        match self.style {
            TabStyle::Soft => " ".repeat(width),
            TabStyle::Hard => {
                let tw = indent_stop(1, self.width) as usize;
                std::iter::repeat_n('\t', width / tw)
                    .chain(std::iter::repeat_n(' ', width % tw))
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests;
