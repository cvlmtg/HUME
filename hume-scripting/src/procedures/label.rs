//! The labels an error text names a list's item or a keyed entry's key by,
//! shared by the decoders that raise one and the procedures that repeat it.

use std::fmt;

/// `"<ctx_name> '<key>"`, the label a decoder reports a bad `key` under,
/// formatted only when an error shows it.
pub(crate) struct KeyLabel<'a> {
    pub(crate) ctx_name: &'a str,
    pub(crate) key: &'a str,
}

impl fmt::Display for KeyLabel<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} '{}", self.ctx_name, self.key)
    }
}

/// `"<ctx_name> <index>"`, the label an error names one element of the list
/// `ctx_name` labels by.
pub(crate) fn item_label(ctx_name: &str, index: usize) -> String {
    let mut label = String::new();
    write_item_label(&mut label, ctx_name, index);
    label
}

/// [`item_label`] written over `label`, so a decoder walking a list reuses
/// one buffer for every element's label.
pub(crate) fn write_item_label(label: &mut String, ctx_name: &str, index: usize) {
    use std::fmt::Write;

    label.clear();
    write!(label, "{ctx_name} {index}").expect("writing to a String cannot fail");
}
