//! Jumping to a word of a view: which words can be picked, in which order,
//! with which label, how a typed key narrows them, and what picking one does
//! to the selections. A word is picked in one of two ways: by a two-letter
//! label ([`WordLabels`]), or by its first character, which every word is
//! marked with ([`WordsByFirstLetter`]), and then, while several words are
//! left, a one-character label ([`OneKeyLabels`]).

use hume_editing::selection::{Facing, Selection};
use hume_editing::state::EditState;
use hume_editing::text::BufferText;
use hume_editing::word::{WordChars, word_runs_in};
use hume_rope::cluster::{ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;

use super::land_on_span;
use crate::MotionMode;
use crate::search::SearchDirection;
use crate::word_unit::first_char;

/// The letters a label is written in, in label order.
const ALPHABET: &[u8; 26] = b"abcdefghijklmnopqrstuvwxyz";
/// The digits a one-character label goes on with after the letters.
const DIGITS: &[u8; 10] = b"0123456789";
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

/// The items of `after` and `before` in turn, an `after` one first, then the
/// rest of the longer.
fn alternate<T>(
    after: impl IntoIterator<Item = T>,
    before: impl IntoIterator<Item = T>,
) -> impl Iterator<Item = T> {
    let mut after = after.into_iter();
    let mut before = before.into_iter();
    std::iter::from_fn(move || match (after.next(), before.next()) {
        (None, None) => None,
        (after, before) => Some(after.into_iter().chain(before)),
    })
    .flatten()
}

/// The words `shown` holds that `candidate` takes, each with what it answers:
/// `shown` is the runs of clusters a pane draws, each within one line, in text
/// order. A word is a run of word characters whose first cluster is drawn;
/// `candidate` is handed it with the run of `shown` that cluster is in. The
/// words come nearest first, alternating between those starting at or after
/// `head` and those starting before it.
fn nearest_words<T: Copy>(
    text: &BufferText,
    shown: impl IntoIterator<Item = (ContentLine, ClusterRange)>,
    head: ClusterStart,
    chars: WordChars<'_>,
    candidate: impl Fn(ClusterRange, ClusterRange) -> Option<T>,
) -> Vec<(ClusterRange, T)> {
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
            Some((word, candidate(word, *run)?))
        }));
    }
    let (before, after) = found.split_at(found.partition_point(|(word, _)| word.start() < head));
    alternate(after, before.iter().rev()).copied().collect()
}

/// A word a two-letter label is drawn over.
#[derive(Debug, Clone, Copy)]
struct Labelled {
    word: ClusterRange,
    /// The word's second cluster, which draws the label's second letter.
    second: ClusterStart,
}

/// The words of a view that carry a two-letter label, in label order: the
/// first is `aa`, the next `ab`, up to `zz`.
#[derive(Debug)]
pub struct WordLabels {
    words: Vec<Labelled>,
}

impl WordLabels {
    /// The labels of the words `shown` holds, the runs of clusters a pane
    /// draws, each within one line, in text order. A word gets one when it is
    /// at least two clusters long and its first two are drawn, in one run of
    /// `shown`. Labels go nearest first, alternating between the words
    /// starting at or after `head` and those starting before it, until two
    /// letters run out.
    pub fn in_view(
        text: &BufferText,
        shown: impl IntoIterator<Item = (ContentLine, ClusterRange)>,
        head: ClusterStart,
        chars: WordChars<'_>,
    ) -> Self {
        let second_drawn = |word: ClusterRange, run: ClusterRange| {
            text.clusters()
                .next(word.start())
                .filter(|&second| second <= word.last() && second <= run.last())
        };
        let words = nearest_words(text, shown, head, chars, second_drawn)
            .into_iter()
            .take(LABEL_COUNT)
            .map(|(word, second)| Labelled { word, second })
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

/// The words of a view, each by the character it starts with, for a pick
/// that begins with that character.
#[derive(Debug)]
pub struct WordsByFirstLetter {
    /// Nearest first. The character is the first of the word's first cluster:
    /// the base letter of one written with combining marks.
    words: Vec<(ClusterRange, char)>,
    head: ClusterStart,
}

impl WordsByFirstLetter {
    /// The words `shown` holds, the runs of clusters a pane draws, each
    /// within one line, in text order: every run of word characters whose
    /// first cluster is drawn, one cluster long or more. `head` is where the
    /// labels of [`Self::starting_with`] start from.
    pub fn in_view(
        text: &BufferText,
        shown: impl IntoIterator<Item = (ContentLine, ClusterRange)>,
        head: ClusterStart,
        chars: WordChars<'_>,
    ) -> Self {
        let first_letter = |word: ClusterRange, _| Some(first_char(text, word.start()));
        Self {
            words: nearest_words(text, shown, head, chars, first_letter),
            head,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The first cluster of each word, with the character the word starts
    /// with: the one [`Self::starting_with`] keeps it for.
    pub fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        self.words
            .iter()
            .map(|&(word, letter)| (word.start(), letter))
    }

    /// The words that start with `first`, letter case included, `None` when
    /// there is none.
    pub fn starting_with(&self, first: char) -> Option<Narrowed> {
        Narrowed::to(
            self.words
                .iter()
                .filter_map(|&(word, letter)| (letter == first).then_some(word)),
            self.head,
        )
    }
}

/// The words a typed key left.
#[derive(Debug)]
pub enum Narrowed {
    One(ClusterRange),
    Several(OneKeyLabels),
}

impl Narrowed {
    /// The words left of a nearest-first order, `None` when there is none.
    /// Several are put in label order: nearest first, alternating between
    /// those starting at or after `head` and those starting before it.
    fn to(words: impl Iterator<Item = ClusterRange>, head: ClusterStart) -> Option<Self> {
        let (after, before): (Vec<_>, Vec<_>) = words.partition(|word| word.start() >= head);
        let words: Vec<ClusterRange> = alternate(after, before).collect();
        match words[..] {
            [] => None,
            [word] => Some(Self::One(word)),
            _ => Some(Self::Several(OneKeyLabels { words, head })),
        }
    }
}

/// Two words or more, each labelled with one character: `a` to `z`, then `0`
/// to `9`, then `a` again, nearest word first.
#[derive(Debug)]
pub struct OneKeyLabels {
    /// In label order.
    words: Vec<ClusterRange>,
    head: ClusterStart,
}

impl OneKeyLabels {
    /// Each word with its label.
    fn labelled(&self) -> impl Iterator<Item = (ClusterRange, char)> + '_ {
        let labels = ALPHABET.iter().chain(DIGITS).cycle();
        self.words
            .iter()
            .zip(labels)
            .map(|(&word, &label)| (word, char::from(label)))
    }

    /// The first cluster of each word, which its label draws over, with the
    /// label.
    pub fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        self.labelled().map(|(word, label)| (word.start(), label))
    }

    /// The words labelled `label`, labelled again from `a`, `None` when no
    /// word carries it.
    pub fn pick(&self, label: char) -> Option<Narrowed> {
        Narrowed::to(
            self.labelled()
                .filter_map(|(word, carried)| (carried == label).then_some(word)),
            self.head,
        )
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
