//! The text procedures both hosts share: the compiled regex, word and
//! cluster handling, the diffs and JSON parsing.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use hume_editing::diff::{WordHunkKind, diff_words};
use hume_editing::hunk::ChangeHunk;
use hume_editing::text::BufferText;
use hume_editing::word::{WordChars, word_runs};
use hume_ops::search::{compile_search_input, find_all_str_matches};
use hume_rope::offset::CharOffset;
use regex_cursor::engines::meta::Regex;

use crate::ScriptValue;
use crate::builtins::ids::script_value;
use crate::json::WireOrigin;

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

/// The hashmap `diff-lines` and every other whole-text diff return: `hunks`
/// holds the changed hunks, oldest side first.
pub(crate) fn hunks_value(hunks: Vec<ChangeHunk>) -> ScriptValue {
    ScriptValue::Hash(vec![("hunks", ScriptValue::Hunks(hunks))])
}

/// The word-level changes from `old` to `new`, in order, with the runs both
/// share dropped, as the hashmap `diff-words` returns: `hunks` lists one
/// hashmap per change, with the char offsets it covers in each text and its
/// text there, which is empty on the side that has none.
pub(crate) fn word_diff(old: &str, new: &str) -> ScriptValue {
    let offset = |n: usize| ScriptValue::Int(n as i64);
    let hunks = diff_words(old, new)
        .into_iter()
        .filter_map(|hunk| {
            let (old_text, new_text) = match hunk.kind {
                WordHunkKind::Equal => return None,
                WordHunkKind::Delete(old) => (old, String::new()),
                WordHunkKind::Insert(new) => (String::new(), new),
                WordHunkKind::Replace { old, new } => (old, new),
            };
            Some(ScriptValue::Hash(vec![
                ("old-start-char", offset(hunk.old.start)),
                ("old-end-char", offset(hunk.old.end)),
                ("new-start-char", offset(hunk.new.start)),
                ("new-end-char", offset(hunk.new.end)),
                ("old-text", ScriptValue::String(old_text)),
                ("new-text", ScriptValue::String(new_text)),
            ]))
        })
        .collect();
    ScriptValue::Hash(vec![("hunks", ScriptValue::List(hunks))])
}

/// Every match of `regex` in `text`, in order, as `(start . end)` char
/// offsets into `text`, end exclusive. As at `/`, none overlaps, none is
/// empty, and each covers whole clusters.
pub(crate) fn string_matches(text: &str, regex: &ScriptRegex) -> ScriptValue {
    let offset = |n: CharOffset| Box::new(ScriptValue::Int(n.index() as i64));
    ScriptValue::List(
        find_all_str_matches(text, regex.regex())
            .into_iter()
            .map(|range| {
                let chars = range.chars();
                ScriptValue::Pair(offset(chars.start), offset(chars.end))
            })
            .collect(),
    )
}

/// The JSON in `text`, a container as a handle. `Err` is the parse error.
pub(crate) fn json_parse(text: &str) -> Result<ScriptValue, String> {
    let value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(ScriptValue::Json {
        value: Arc::new(value),
        origin: WireOrigin::Local,
    })
}
