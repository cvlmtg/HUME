//! The text procedures both hosts share: the compiled regex, word and
//! cluster handling, and the word diff.

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use hume_editing::diff::{WordHunkKind, diff_words};
use hume_editing::text::BufferText;
use hume_editing::word::{WordChars, word_runs};
use hume_ops::search::compile_search_input;
use regex_cursor::engines::meta::Regex;

use crate::builtins::ids::script_value;

/// The key of the hunk list `diff-lines` and `diff-words` return.
pub(crate) const HUNKS_KEY: &str = "hunks";

/// The keys of a word hunk `diff-words` returns.
pub(crate) const OLD_START_CHAR_KEY: &str = "old-start-char";
pub(crate) const OLD_END_CHAR_KEY: &str = "old-end-char";
pub(crate) const NEW_START_CHAR_KEY: &str = "new-start-char";
pub(crate) const NEW_END_CHAR_KEY: &str = "new-end-char";
pub(crate) const OLD_TEXT_KEY: &str = "old-text";
pub(crate) const NEW_TEXT_KEY: &str = "new-text";

struct Compiled {
    pattern: String,
    regex: Regex,
}

/// A `/` prompt pattern compiled once. Two are equal, and hash alike, when
/// their pattern texts are.
#[derive(Clone)]
pub(crate) struct ScriptRegex(Arc<Compiled>);

impl ScriptRegex {
    /// `pattern` compiled as the `/` prompt reads it, with its flags and
    /// smart case. The `m/` flag is accepted and changes nothing, so one
    /// pattern serves both `string-matches` and `buffer-search`. `Err` for an
    /// empty or invalid pattern.
    pub(crate) fn compile(pattern: &str) -> Result<Self, String> {
        let (_flags, regex) = compile_search_input(pattern)
            .map_err(|_| format!("{pattern:?} is not a valid search pattern"))?;
        Ok(Self(Arc::new(Compiled {
            pattern: pattern.to_owned(),
            regex,
        })))
    }

    pub(crate) fn regex(&self) -> &Regex {
        &self.0.regex
    }
}

impl PartialEq for ScriptRegex {
    fn eq(&self, other: &Self) -> bool {
        self.0.pattern == other.0.pattern
    }
}

impl Eq for ScriptRegex {}

impl Hash for ScriptRegex {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.pattern.hash(state);
    }
}

script_value!(pub(crate) fn into_steel_val for ScriptRegex as "a regex" => |r| format!("#<regex {:?}>", r.0.pattern));

/// The words of `line` as a `w` motion would select them, in order.
/// `word_chars` is validated first: a caller may pass any string, and one
/// `WordChars::classify` cannot handle correctly (a whitespace character
/// other than the four `classify_char` recognizes) is refused instead of
/// misclassifying.
pub(crate) fn split_words(line: &str, word_chars: &str) -> Result<Vec<String>, String> {
    WordChars::validate(word_chars).map_err(|e| format!("word-chars: {e}"))?;
    let text = BufferText::from(line);
    let chars = WordChars::new(word_chars);
    Ok(word_runs(&text, chars)
        .into_iter()
        .map(|range| text.slice(range.chars()).to_string())
        .collect())
}

/// The longest run of whole grapheme clusters every string of `strings`
/// starts with, `""` for none. A loop over chars would cut a combining
/// sequence.
pub(crate) fn common_prefix(strings: &[String]) -> &str {
    let mut rest = strings.iter();
    rest.next().map_or("", |first| {
        rest.fold(first.as_str(), |prefix, s| {
            hume_rope::grapheme::common_str_prefix(prefix, s)
        })
    })
}

/// One changed run of words between two texts: the char offsets it covers
/// in each, and its text there, which is empty on the side that has none.
pub(crate) struct WordChange {
    pub(crate) old: Range<usize>,
    pub(crate) new: Range<usize>,
    pub(crate) old_text: String,
    pub(crate) new_text: String,
}

/// The word-level changes from `old` to `new`, in order, with the runs both
/// share dropped.
pub(crate) fn changed_words(old: &str, new: &str) -> Vec<WordChange> {
    diff_words(old, new)
        .into_iter()
        .filter_map(|hunk| {
            let (old_text, new_text) = match hunk.kind {
                WordHunkKind::Equal => return None,
                WordHunkKind::Delete(old) => (old, String::new()),
                WordHunkKind::Insert(new) => (String::new(), new),
                WordHunkKind::Replace { old, new } => (old, new),
            };
            Some(WordChange {
                old: hunk.old,
                new: hunk.new,
                old_text,
                new_text,
            })
        })
        .collect()
}
