//! What an accepted completion replaces around a cursor: the one rule the
//! accept applies at every cursor and `.` applies again at its own.

use std::borrow::Cow;

use hume_editing::text::BufferText;
use hume_editing::word::WordChars;
use hume_ops::edit::{SpanAroundHead, TextAroundHead, word_start_before};
use hume_rope::offset::{CharOffset, ExclusiveRange};

/// The characters that belong to a source's token on top of the buffer's
/// word characters: its `#:token-chars`.
#[derive(Debug, Clone)]
pub(in crate::editor) struct TokenChars(Box<str>);

impl TokenChars {
    pub(in crate::editor) fn new(chars: impl Into<Box<str>>) -> Self {
        Self(chars.into())
    }

    /// The characters classified as `Word` while scanning the token: the
    /// buffer's `word_chars` and these. Borrows `word_chars` when the source
    /// adds none.
    pub(in crate::editor) fn over<'a>(&self, word_chars: &'a str) -> Cow<'a, str> {
        if self.0.is_empty() {
            Cow::Borrowed(word_chars)
        } else {
            Cow::Owned(format!("{word_chars}{}", self.0))
        }
    }

    /// Where the token ending at `head` starts in `text`, over the buffer's
    /// `word_chars`: the one scan both invoking a source and accepting its
    /// item without a `textEdit` use.
    pub(in crate::editor) fn token_start(
        &self,
        text: &BufferText,
        head: CharOffset,
        word_chars: &str,
    ) -> CharOffset {
        word_start_before(text, head, WordChars::new(&self.over(word_chars)))
    }
}

/// What a completion replaces around each cursor.
#[derive(Debug, Clone)]
pub(in crate::editor) struct Replaced {
    /// The text taken out around the primary cursor.
    taken: TextAroundHead,
    /// The token characters of the source, for an item with no `textEdit`:
    /// the token before a cursor is replaced, whatever it is. `None` for an
    /// edit of a given range, which another cursor repeats on `taken` where
    /// it has that text, and on its own word where it doesn't.
    token: Option<TokenChars>,
}

impl Replaced {
    /// The text of `taken`, for an edit that gave its own range.
    pub(in crate::editor) fn range(taken: TextAroundHead) -> Self {
        Self { taken, token: None }
    }

    /// The token before the primary cursor at `head` of `text`, in the
    /// characters of `token` and the buffer's `word_chars`.
    pub(in crate::editor) fn token(
        token: TokenChars,
        text: &BufferText,
        head: CharOffset,
        word_chars: &str,
    ) -> Self {
        let start = token.token_start(text, head, word_chars);
        Self {
            taken: TextAroundHead::of(text, ExclusiveRange::new(start, head), head),
            token: Some(token),
        }
    }

    pub(in crate::editor) fn taken(&self) -> &TextAroundHead {
        &self.taken
    }

    /// What is replaced around a cursor at each of `heads` of `text`, a
    /// buffer whose word characters are `word_chars`.
    pub(in crate::editor) fn spans(
        &self,
        text: &BufferText,
        heads: impl Iterator<Item = CharOffset>,
        word_chars: &str,
    ) -> Vec<SpanAroundHead> {
        match &self.token {
            Some(token) => {
                let chars = token.over(word_chars);
                heads
                    .map(|head| SpanAroundHead::word_before(text, head, WordChars::new(&chars)))
                    .collect()
            }
            None => heads
                .map(|head| self.taken.span_at(text, head, WordChars::new(word_chars)))
                .collect(),
        }
    }
}
