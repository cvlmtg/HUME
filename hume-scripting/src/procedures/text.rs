//! The text procedures: the compiled regex, word and
//! cluster handling, and JSON parsing.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use hume_editing::text::BufferText;
use hume_editing::word::{WordChars, word_runs};
use hume_ops::search::{compile_search_input, find_all_str_matches};
use hume_rope::offset::{CharOffset, ExclusiveRange};
use regex_cursor::engines::meta::Regex;

use crate::ScriptValue;
use crate::ids::script_value;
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

script_value!(ScriptRegex as "a regex" => |r| format!("#<regex {:?}>", r.0.pattern));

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

/// Every match of `regex` in `text`, in order, as char ranges into `text`.
/// As at `/`, none overlaps, none is empty, and each covers whole clusters.
pub(crate) fn string_matches(text: &str, regex: &ScriptRegex) -> Vec<ExclusiveRange<CharOffset>> {
    find_all_str_matches(text, regex.regex())
        .into_iter()
        .map(|range| range.chars())
        .collect()
}

/// The JSON in `text`, a container as a handle. `Err` is the parse error.
pub(crate) fn json_parse(text: &str) -> Result<ScriptValue, String> {
    let value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(ScriptValue::Json {
        value: Arc::new(value),
        origin: WireOrigin::Local,
    })
}

#[cfg(test)]
mod tests;
