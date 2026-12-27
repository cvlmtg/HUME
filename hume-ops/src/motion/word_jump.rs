//! Jumping to a word by a two-letter label: which words of a view get a
//! label, in which order, and what picking one does to the selections.

use hume_editing::selection::{Facing, Selection};
use hume_editing::state::EditState;
use hume_editing::text::BufferText;
use hume_editing::word::{WordChars, word_runs_in};
use hume_rope::cluster::{ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;

use super::land_on_span;
use crate::MotionMode;
use crate::search::SearchDirection;

/// The letters a label is written in, in label order.
const ALPHABET: &[u8; 26] = b"abcdefghijklmnopqrstuvwxyz";
/// How many words two letters can label.
const LABEL_COUNT: usize = ALPHABET.len() * ALPHABET.len();

/// The place of `letter` in [`ALPHABET`].
fn letter_index(letter: char) -> Option<usize> {
    ALPHABET.iter().position(|&l| char::from(l) == letter)
}

/// The letter at place `index` of [`ALPHABET`].
fn letter_at(index: usize) -> char {
    char::from(ALPHABET[index])
}

/// A word a label is drawn over.
#[derive(Debug, Clone, Copy)]
struct Labelled {
    word: ClusterRange,
    /// The word's second cluster, which draws the label's second letter.
    second: ClusterStart,
}

/// The words of a view that carry a label, in label order: the first is
/// `aa`, the next `ab`, up to `zz`.
#[derive(Debug)]
pub struct WordLabels {
    words: Vec<Labelled>,
}

impl WordLabels {
    /// The labels of the words `shown` holds: the runs of clusters a pane
    /// draws, each within one line, in text order. A word is a run of word
    /// characters at least two clusters long whose first two clusters are
    /// drawn, in one run of `shown`. Labels go
    /// nearest first, alternating between the words starting at or after
    /// `head` and those starting before it, until two letters run out.
    pub fn in_view(
        text: &BufferText,
        shown: impl IntoIterator<Item = (ContentLine, ClusterRange)>,
        head: ClusterStart,
        chars: WordChars<'_>,
    ) -> Self {
        let mut shown = shown.into_iter().peekable();
        let mut found = Vec::new();
        while let Some(&(line, _)) = shown.peek() {
            let drawn: Vec<ClusterRange> =
                std::iter::from_fn(|| shown.next_if(|&(next, _)| next == line))
                    .map(|(_, run)| run)
                    .collect();
            let whole = text.lines().range(line);
            let words = word_runs_in(text, whole.start().into(), whole.end(), chars);
            found.extend(words.into_iter().filter_map(|word| {
                let run = drawn.iter().find(|run| run.contains(word.start()))?;
                let second = text
                    .clusters()
                    .next(word.start())
                    .filter(|&second| second <= word.last() && second <= run.last())?;
                Some(Labelled { word, second })
            }));
        }
        let (before, after) = found.split_at(found.partition_point(|l| l.word.start() < head));
        let mut after = after.iter();
        let mut before = before.iter().rev();
        let words = std::iter::from_fn(|| match (after.next(), before.next()) {
            (None, None) => None,
            (after, before) => Some(after.into_iter().chain(before)),
        })
        .flatten()
        .take(LABEL_COUNT)
        .copied()
        .collect();
        Self { words }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Each cluster a label letter draws over, with the letter: a word's
    /// first cluster, then its second, word by word in label order.
    pub fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        self.words.iter().enumerate().flat_map(|(index, labelled)| {
            [
                (labelled.word.start(), letter_at(index / ALPHABET.len())),
                (labelled.second, letter_at(index % ALPHABET.len())),
            ]
        })
    }

    /// Whether a label begins with `first`.
    pub fn starts(&self, first: char) -> bool {
        letter_index(first).is_some_and(|first| first * ALPHABET.len() < self.words.len())
    }

    /// The word labelled `first` then `second`.
    pub fn pick(&self, first: char, second: char) -> Option<ClusterRange> {
        let index = letter_index(first)? * ALPHABET.len() + letter_index(second)?;
        self.words.get(index).map(|labelled| labelled.word)
    }
}

/// The primary selection moved to `word`, the others left as they are. In
/// Move mode it becomes the word. In Extend mode it keeps its anchor and
/// its head goes to the word's far edge: the last cluster of a word
/// starting at or after the head, the first cluster of one starting before.
#[must_use]
pub fn goto_word(state: EditState, word: ClusterRange, mode: MotionMode) -> EditState {
    let primary = state.view().primary();
    let direction = if word.start() >= primary.head() {
        SearchDirection::Forward
    } else {
        SearchDirection::Backward
    };
    let moved = land_on_span(primary, mode, word, direction);
    state.replace_primary(moved)
}

/// `word` added to the selections as the primary one, in either mode.
#[must_use]
pub fn add_selection_at_word(state: EditState, word: ClusterRange, _mode: MotionMode) -> EditState {
    let mut selections: Vec<Selection> = state.view().iter().map(|sel| sel.selection()).collect();
    let primary = selections.len();
    selections.push(Selection::covering(word, Facing::Forward));
    state.with_selections(selections, primary)
}
