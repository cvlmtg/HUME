//! The key names and shape texts that several procedure modules and both
//! script hosts' decoders share. A key list of one procedure lives in its
//! own module.

/// The keys a position hash names its unit with. A char range is
/// `(hash 'start-char s 'end-char e)`, char offsets into a whole text (the
/// buffer, or a text the script passed); a char-column range is `(hash
/// 'start-char-col s 'end-char-col e)`, char columns within one line; a
/// content-line range is `(hash 'start-line s 'end-line e)`. All are 0-based
/// and end-exclusive, and one char position is `'char-offset`.
pub(crate) const START_CHAR: &str = "start-char";
pub(crate) const END_CHAR: &str = "end-char";
pub(crate) const START_CHAR_COL: &str = "start-char-col";
pub(crate) const END_CHAR_COL: &str = "end-char-col";
pub(crate) const START_LINE: &str = "start-line";
pub(crate) const END_LINE: &str = "end-line";
pub(crate) const CHAR_OFFSET: &str = "char-offset";

/// The keys of a char range.
pub(crate) const CHAR_RANGE_KEYS: &[&str] = &[START_CHAR, END_CHAR];
/// The keys of a content-line range.
pub(crate) const LINE_RANGE_KEYS: &[&str] = &[START_LINE, END_LINE];

/// The entry shape of an `#:env` list, as an error shows it.
pub(crate) const ENV_PAIR_SHAPE: &str = "(\"KEY\" . \"VALUE\")";
