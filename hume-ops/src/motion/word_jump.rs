//! Jumping to a word of a view: which words can be picked, in which order,
//! with which label, how a typed key narrows them, and what picking one does
//! to the selections. A [`WordPick`] picks a word in one of two ways: by a
//! two-letter label, or by its first character, which every word is marked
//! with, and then, while several words are left, by a one-character label.

use hume_editing::selection::{Facing, Selection};
use hume_editing::state::EditState;
use hume_editing::text::BufferText;
use hume_editing::word::{WordChars, word_runs_in};
use hume_rope::cluster::{ClusterRange, ClusterStart};
use hume_rope::line::ContentLine;

use super::land_on_span;
use super::word::expand_in_text;
use crate::search::SearchDirection;
use crate::word_unit::first_char;
use crate::{MotionMode, WhitespaceSide};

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
    shown: &[(ContentLine, ClusterRange)],
    head: ClusterStart,
    chars: WordChars<'_>,
    candidate: impl Fn(ClusterRange, ClusterRange) -> Option<T>,
) -> Vec<(ClusterRange, T)> {
    let mut found = Vec::new();
    for drawn in shown.chunk_by(|(line, _), (next, _)| line == next) {
        let whole = text.lines().range(drawn[0].0);
        let words = word_runs_in(text, whole.start().into(), whole.end(), chars);
        found.extend(words.into_iter().filter_map(|word| {
            let &(_, run) = drawn.iter().find(|(_, run)| run.contains(word.start()))?;
            Some((word, candidate(word, run)?))
        }));
    }
    let (before, after) = found.split_at(found.partition_point(|(word, _)| word.start() < head));
    alternate(after, before.iter().rev()).copied().collect()
}

/// The pick of a word of a view, one typed character at a time.
#[derive(Debug, Clone)]
pub struct WordPick(Progress);

/// How a pick tells its words apart, and how far its characters have got.
#[derive(Debug, Clone)]
enum Progress {
    TwoLetter(TwoLetterLabels),
    OneKey(KeyedWords),
}

/// What a pick made of a character it took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickStep {
    /// It waits for another character.
    More,
    /// The word picked.
    Word(ClusterRange),
}

impl WordPick {
    /// A pick by two-letter label of one of the words `shown` holds, the runs
    /// of clusters a pane draws, each within one line, in text order. A word
    /// gets a label when it is at least two clusters long and its first two
    /// are drawn, in one run of `shown`. Labels go nearest first, `aa`, `ab`
    /// and on to `zz`, alternating between the words starting at or after
    /// `head` and those starting before it, until two letters run out. `None`
    /// when no word gets one.
    pub fn two_letter(
        text: &BufferText,
        shown: &[(ContentLine, ClusterRange)],
        head: ClusterStart,
        chars: WordChars<'_>,
    ) -> Option<Self> {
        let second_drawn = |word: ClusterRange, run: ClusterRange| {
            text.clusters()
                .next(word.start())
                .filter(|&second| second <= word.last() && second <= run.last())
        };
        let words: Vec<Labelled> = nearest_words(text, shown, head, chars, second_drawn)
            .into_iter()
            .take(LABEL_COUNT)
            .map(|(word, second)| Labelled { word, second })
            .collect();
        let labels = TwoLetterLabels { words, first: None };
        (!labels.words.is_empty()).then_some(Self(Progress::TwoLetter(labels)))
    }

    /// A pick by first character of one of the words `shown` holds, the runs
    /// of clusters a pane draws, each within one line, in text order: every
    /// run of word characters whose first cluster is drawn, one cluster long
    /// or more. Each is marked with the character it starts with, letter case
    /// included: the first of its first cluster, the base letter of one
    /// written with combining marks. The words a typed character leaves are
    /// labelled nearest first, alternating between those starting at or after
    /// `head` and those starting before it. `None` when `shown` holds no
    /// word.
    pub fn by_first_letter(
        text: &BufferText,
        shown: &[(ContentLine, ClusterRange)],
        head: ClusterStart,
        chars: WordChars<'_>,
    ) -> Option<Self> {
        let first_letter = |word: ClusterRange, _| Some(first_char(text, word.start()));
        let words = nearest_words(text, shown, head, chars, first_letter);
        (!words.is_empty()).then_some(Self(Progress::OneKey(KeyedWords { words, head })))
    }

    /// Each cluster a label character draws over, with the character.
    pub fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        let (two_letter, one_key) = match &self.0 {
            Progress::TwoLetter(labels) => (Some(labels), None),
            Progress::OneKey(words) => (None, Some(words)),
        };
        let two_letter = two_letter.into_iter().flat_map(TwoLetterLabels::cells);
        let one_key = one_key.into_iter().flat_map(KeyedWords::cells);
        two_letter.chain(one_key)
    }

    /// Hands the pick `typed`, `None` when it does not fit: the pick is then
    /// as it was.
    pub fn take(&mut self, typed: char) -> Option<PickStep> {
        match &mut self.0 {
            Progress::TwoLetter(labels) => labels.take(typed),
            Progress::OneKey(words) => words.take(typed),
        }
    }
}

/// A word a two-letter label is drawn over.
#[derive(Debug, Clone, Copy)]
struct Labelled {
    word: ClusterRange,
    /// The word's second cluster, which draws the label's second letter.
    second: ClusterStart,
}

/// The words of a view that carry a two-letter label.
#[derive(Debug, Clone)]
struct TwoLetterLabels {
    /// In label order: the first is `aa`, the next `ab`, up to `zz`.
    words: Vec<Labelled>,
    /// The place in [`ALPHABET`] of the label's first letter, once typed.
    first: Option<usize>,
}

impl TwoLetterLabels {
    /// A word's first cluster, then its second, each with the label letter
    /// it draws, word by word in label order.
    fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        self.words.iter().enumerate().flat_map(|(index, labelled)| {
            [
                (labelled.word.start(), letter_at(index / ALPHABET.len())),
                (labelled.second, letter_at(index % ALPHABET.len())),
            ]
        })
    }

    /// A label's first letter, which must begin one, then its second, which
    /// names the word.
    fn take(&mut self, typed: char) -> Option<PickStep> {
        let letter = letter_index(typed)?;
        match self.first {
            None => (letter * ALPHABET.len() < self.words.len()).then(|| {
                self.first = Some(letter);
                PickStep::More
            }),
            Some(first) => self
                .words
                .get(first * ALPHABET.len() + letter)
                .map(|labelled| PickStep::Word(labelled.word)),
        }
    }
}

/// The words a pick by first character has left, each with the character
/// that keeps it: the one it starts with, then its label.
#[derive(Debug, Clone)]
struct KeyedWords {
    /// Nearest first on each side of `head`.
    words: Vec<(ClusterRange, char)>,
    head: ClusterStart,
}

impl KeyedWords {
    /// The first cluster of each word, with the word's character drawn over
    /// it.
    fn cells(&self) -> impl Iterator<Item = (ClusterStart, char)> + '_ {
        self.words.iter().map(|&(word, key)| (word.start(), key))
    }

    /// Keeps the words whose character is `typed`. Several are labelled `a`
    /// to `z`, then `0` to `9`, then `a` again, nearest first, alternating
    /// between those starting at or after the head and those starting before
    /// it.
    fn take(&mut self, typed: char) -> Option<PickStep> {
        let kept = self
            .words
            .iter()
            .filter_map(|&(word, key)| (key == typed).then_some(word));
        let (after, before): (Vec<_>, Vec<_>) = kept.partition(|word| word.start() >= self.head);
        let left: Vec<ClusterRange> = alternate(after, before).collect();
        match left[..] {
            [] => None,
            [word] => Some(PickStep::Word(word)),
            _ => {
                let labels = ALPHABET.iter().chain(DIGITS).cycle();
                self.words = left
                    .into_iter()
                    .zip(labels)
                    .map(|(word, &label)| (word, char::from(label)))
                    .collect();
                Some(PickStep::More)
            }
        }
    }
}

/// The primary selection moved to `word`, the others left as they are. In
/// Move mode it becomes the word, with the whitespace `whitespace` names. In
/// Extend mode it keeps its anchor and its head goes to the far edge of the
/// word and that whitespace: the last cluster for a word starting at or
/// after the head, the first for one starting before.
#[must_use]
pub fn goto_word(
    state: EditState,
    word: ClusterRange,
    mode: MotionMode,
    whitespace: Option<WhitespaceSide>,
) -> EditState {
    let primary = state.view().primary();
    let direction = if word.start() >= primary.head() {
        SearchDirection::Forward
    } else {
        SearchDirection::Backward
    };
    let unit = expand_in_text(state.text(), word, whitespace);
    let moved = land_on_span(primary, mode, unit, direction);
    state.replace_primary(moved)
}

/// `word` added to the selections as the primary one, with the whitespace
/// `whitespace` names, in either mode.
#[must_use]
pub fn add_selection_at_word(
    state: EditState,
    word: ClusterRange,
    _mode: MotionMode,
    whitespace: Option<WhitespaceSide>,
) -> EditState {
    let mut selections: Vec<Selection> = state.view().iter().map(|sel| sel.selection()).collect();
    let primary = selections.len();
    let unit = expand_in_text(state.text(), word, whitespace);
    selections.push(Selection::covering(unit, Facing::Forward));
    state.with_selections(selections, primary)
}
