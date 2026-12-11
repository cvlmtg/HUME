//! The labels an error text names a list's item or a keyed entry's key by,
//! shared by the decoders that raise one and the procedures that repeat it.

use std::fmt;

use hume_rope::spanned::SpannedText;

/// `"<ctx_name> '<key>"`, the label a decoder reports a bad `key` under,
/// formatted only when an error shows it.
pub(crate) struct KeyLabel<'a> {
    pub(crate) ctx_name: &'a dyn fmt::Display,
    pub(crate) key: &'a str,
}

impl fmt::Display for KeyLabel<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} '{}", self.ctx_name, self.key)
    }
}

/// `"<list> <index>"`, the label an error names one element of the list
/// `list` labels by, formatted only when an error shows it.
pub(crate) struct ItemLabel<'a> {
    pub(crate) list: &'a dyn fmt::Display,
    pub(crate) index: usize,
}

impl fmt::Display for ItemLabel<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.list, self.index)
    }
}

/// `"<list> <index> '<key>"`, the label an error names the key of one element
/// of the list `list` labels by.
pub(crate) fn key_label(list: &dyn fmt::Display, index: usize, key: &str) -> String {
    KeyLabel {
        ctx_name: &ItemLabel { list, index },
        key,
    }
    .to_string()
}

/// `text` with the payload `spans`, each a `(start, end, payload)` of char
/// offsets into `text`. A span that does not fit `text` is an error naming
/// it by its place in the list `label` labels, formatted only then.
pub(crate) fn spanned_text<T>(
    text: String,
    spans: Vec<(usize, usize, T)>,
    label: &dyn fmt::Display,
) -> Result<SpannedText<T>, String> {
    SpannedText::new(text, spans).map_err(|e| format!("{label} {}: {}", e.index, e.kind))
}
