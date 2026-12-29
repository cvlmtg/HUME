use super::super::*;
use crate::WhitespaceSide;
use hume_editing::selection::SelectionSet;
use hume_editing::text::BufferText;
use hume_editing::word::{CharClass, WordChars};
use hume_rope::cluster::ClusterRange;
use hume_rope::line::ContentLine;
use hume_rope::offset::{CharOffset, ExclusiveRange};
use pretty_assertions::assert_eq;
use test_fixtures::assert_state;
use test_fixtures::testing::{at, state};

/// The clusters of `text` covering the `len` chars from `start`.
fn word_at(text: &BufferText, start: usize, len: usize) -> ClusterRange {
    text.covering(ExclusiveRange::new(
        CharOffset::new(start),
        CharOffset::new(start + len),
    ))
    .expect("a word is not empty")
}

/// The clusters of `text` covering the first occurrence of `needle`.
fn word(text: &BufferText, needle: &str) -> ClusterRange {
    let whole = text.rope().to_string();
    let byte = whole.find(needle).expect("the needle is in the text");
    word_at(text, whole[..byte].chars().count(), needle.chars().count())
}

/// `goto_word` on the bare word.
fn goto(text: BufferText, sels: SelectionSet, needle: &str, mode: MotionMode) -> EditState {
    let target = word(&text, needle);
    goto_word(state(text, sels), target, mode, None)
}

/// `add_selection_at_word` on the bare word.
fn add(text: BufferText, sels: SelectionSet, needle: &str) -> EditState {
    let target = word(&text, needle);
    add_selection_at_word(state(text, sels), target, MotionMode::Move, None)
}

const BEFORE: Option<WhitespaceSide> = Some(WhitespaceSide::Before);
const AFTER: Option<WhitespaceSide> = Some(WhitespaceSide::After);

/// Every line of `text`, whole, as the lines a pane shows.
fn whole_lines(text: &BufferText) -> Vec<(ContentLine, ClusterRange)> {
    (0..text.content_line_count().get())
        .map(ContentLine::new)
        .map(|line| (line, text.lines().range(line)))
        .collect()
}

/// The two-letter pick of `shown` for a head at char `head`.
fn two_letter(text: &BufferText, shown: &[(ContentLine, ClusterRange)], head: usize) -> WordPick {
    WordPick::two_letter(text, shown, at(text, head), WordChars::default())
        .expect("a word gets a label")
}

/// The two-letter pick of `text` shown whole, for a head at char `head`.
fn labels_from(text: &BufferText, head: usize) -> WordPick {
    two_letter(text, &whole_lines(text), head)
}

/// The labelled words of `labels`, in label order, read back from the cells
/// their letters draw over: each word as its label and its first cluster's
/// char offset.
fn labelled(labels: &WordPick) -> Vec<(String, usize)> {
    let cells: Vec<_> = labels.cells().collect();
    cells
        .chunks(2)
        .map(|pair| {
            let label: String = pair.iter().map(|&(_, letter)| letter).collect();
            (label, pair[0].0.offset().index())
        })
        .collect()
}

/// `pick` once `keys` are typed, each leaving it waiting for another.
fn after(mut pick: WordPick, keys: &str) -> WordPick {
    for key in keys.chars() {
        assert_eq!(pick.take(key), Some(PickStep::More), "{key:?}");
    }
    pick
}

/// What `pick` makes of the last of `keys`, typed from where it stands.
fn typed(pick: &WordPick, keys: &str) -> Option<PickStep> {
    let mut keys = keys.chars();
    let last = keys.next_back().expect("a key is typed");
    after(pick.clone(), keys.as_str()).take(last)
}

// ── goto_word ────────────────────────────────────────────────────────────────

#[test]
fn goto_word_selects_the_word_forward() {
    assert_state!(
        "-[o]>ne two three\n",
        |(text, sels)| goto(text, sels, "three", MotionMode::Move),
        "one two -[three]>\n"
    );
}

#[test]
fn goto_word_replaces_the_primary_and_keeps_the_others() {
    assert_state!(
        "-[one]> -{two}> three four\n",
        |(text, sels)| goto(text, sels, "four", MotionMode::Move),
        "-[one]> two three -{four}>\n"
    );
}

#[test]
fn goto_word_extends_the_head_to_the_end_of_a_word_after_it() {
    assert_state!(
        "o-[ne t]>wo three\n",
        |(text, sels)| goto(text, sels, "three", MotionMode::Extend),
        "o-[ne two three]>\n"
    );
}

#[test]
fn goto_word_extends_the_head_to_the_start_of_a_word_before_it() {
    assert_state!(
        "one two -[thr]>ee\n",
        |(text, sels)| goto(text, sels, "one", MotionMode::Extend),
        "<[one two t]-hree\n"
    );
}

#[test]
fn goto_word_extends_back_to_a_word_inside_the_selection() {
    assert_state!(
        "-[one two three]>\n",
        |(text, sels)| goto(text, sels, "two", MotionMode::Extend),
        "-[one t]>wo three\n"
    );
}

#[test]
fn goto_word_extends_over_the_word_the_head_starts() {
    assert_state!(
        "-[one t]>wo three\n",
        |(text, sels)| goto(text, sels, "two", MotionMode::Extend),
        "-[one two]> three\n"
    );
}

#[test]
fn goto_word_takes_the_whitespace_on_the_side_named() {
    let cases = [
        ("two", BEFORE, "one-[ two]> three\n"),
        ("two", AFTER, "one -[two ]>three\n"),
        // A line's first word has indentation before it, never a run to take.
        ("one", BEFORE, "-[one ]>two three\n"),
        ("three", AFTER, "one two-[ three]>\n"),
    ];
    for (needle, whitespace, expected) in cases {
        assert_state!(
            "one t-[w]>o three\n",
            |(text, sels): (BufferText, SelectionSet)| {
                let target = word(&text, needle);
                goto_word(state(text, sels), target, MotionMode::Move, whitespace)
            },
            expected
        );
    }
}

#[test]
fn goto_word_extends_the_head_over_the_whitespace_past_the_word() {
    let cases = [
        ("-[o]>ne two three\n", "two", BEFORE, "-[one two]> three\n"),
        ("-[o]>ne two three\n", "two", AFTER, "-[one two ]>three\n"),
        ("one two -[thr]>ee\n", "two", BEFORE, "one<[ two t]-hree\n"),
        ("one two -[thr]>ee\n", "two", AFTER, "one <[two t]-hree\n"),
    ];
    for (initial, needle, whitespace, expected) in cases {
        assert_state!(
            initial,
            |(text, sels): (BufferText, SelectionSet)| {
                let target = word(&text, needle);
                goto_word(state(text, sels), target, MotionMode::Extend, whitespace)
            },
            expected
        );
    }
}

// ── add_selection_at_word ────────────────────────────────────────────────────

#[test]
fn add_selection_at_word_adds_the_word_as_the_primary() {
    assert_state!(
        "-[one]> two three\n",
        |(text, sels)| add(text, sels, "three"),
        "-[one]> two -{three}>\n"
    );
}

#[test]
fn add_selection_at_word_keeps_every_selection_it_starts_from() {
    assert_state!(
        "-{one}> -[two]> three four\n",
        |(text, sels)| add(text, sels, "four"),
        "-[one]> -[two]> three -{four}>\n"
    );
}

#[test]
fn add_selection_at_word_merges_with_a_selection_it_overlaps() {
    assert_state!(
        "one -[two th]>ree\n",
        |(text, sels)| add(text, sels, "three"),
        "one -[two three]>\n"
    );
}

#[test]
fn add_selection_at_word_takes_the_whitespace_on_the_side_named() {
    let cases = [
        (BEFORE, "-[o]>ne two-{ three}> four\n"),
        (AFTER, "-[o]>ne two -{three }>four\n"),
    ];
    for (whitespace, expected) in cases {
        assert_state!(
            "-[o]>ne two three four\n",
            |(text, sels): (BufferText, SelectionSet)| {
                let target = word(&text, "three");
                add_selection_at_word(state(text, sels), target, MotionMode::Move, whitespace)
            },
            expected
        );
    }
}

// ── Two-letter labels ────────────────────────────────────────────────────────

#[test]
fn labels_alternate_after_and_before_the_head_nearest_first() {
    let text = BufferText::from("ab cd ef gh\n");
    let labels = labels_from(&text, 6);
    assert_eq!(
        labelled(&labels),
        [
            ("aa".to_owned(), 6),
            ("ab".to_owned(), 3),
            ("ac".to_owned(), 9),
            ("ad".to_owned(), 0),
        ]
    );
}

#[test]
fn labels_run_on_along_one_side_once_the_other_is_spent() {
    let text = BufferText::from("ab cd\nef gh\n");
    let labels = labels_from(&text, 0);
    assert_eq!(
        labelled(&labels),
        [
            ("aa".to_owned(), 0),
            ("ab".to_owned(), 3),
            ("ac".to_owned(), 6),
            ("ad".to_owned(), 9),
        ]
    );
}

#[test]
fn a_head_inside_a_word_counts_that_word_as_before_it() {
    let text = BufferText::from("abc def\n");
    let labels = labels_from(&text, 1);
    assert_eq!(
        labelled(&labels),
        [("aa".to_owned(), 4), ("ab".to_owned(), 0)]
    );
}

/// `cd` lies between the two runs line 0 is drawn in, so the labels pass
/// over it.
#[test]
fn a_word_outside_every_drawn_run_gets_no_label() {
    let text = BufferText::from("ab cd ef\n");
    let run = |start, len| (ContentLine::new(0), word_at(&text, start, len));
    let labels = two_letter(&text, &[run(0, 3), run(6, 2)], 0);
    assert_eq!(
        labelled(&labels),
        [("aa".to_owned(), 0), ("ab".to_owned(), 6)]
    );
}

#[test]
fn a_one_cluster_word_gets_no_label() {
    let text = BufferText::from("a bc d\n");
    let labels = labels_from(&text, 0);
    assert_eq!(labelled(&labels), [("aa".to_owned(), 2)]);
}

#[test]
fn a_word_whose_first_two_clusters_are_not_shown_gets_no_label() {
    let text = BufferText::from("ab cd ef gh\n");
    let line = ContentLine::new(0);
    let shown = |start, len| two_letter(&text, &[(line, word_at(&text, start, len))], 0);
    // `ab` starts left of what is shown.
    assert_eq!(
        labelled(&shown(1, 10)),
        [
            ("aa".to_owned(), 3),
            ("ab".to_owned(), 6),
            ("ac".to_owned(), 9)
        ]
    );
    // The second cluster of `cd` is past what is shown.
    assert_eq!(labelled(&shown(0, 4)), [("aa".to_owned(), 0)]);
}

#[test]
fn a_line_that_is_not_shown_gets_no_label() {
    let text = BufferText::from("ab cd\nef gh\nij kl\n");
    let line = ContentLine::new(1);
    let labels = two_letter(&text, &[(line, text.lines().range(line))], 0);
    assert_eq!(
        labelled(&labels),
        [("aa".to_owned(), 6), ("ab".to_owned(), 9)]
    );
}

#[test]
fn labels_stop_at_two_letters_worth_of_words() {
    let text = BufferText::from(format!("{}\n", "ab ".repeat(700)).as_str());
    let labels = labels_from(&text, 0);
    let words = labelled(&labels);
    assert_eq!(words.len(), 26 * 26);
    assert_eq!(words.last(), Some(&("zz".to_owned(), 675 * 3)));
    assert_eq!(
        typed(&labels, "zz"),
        Some(PickStep::Word(word_at(&text, 675 * 3, 2)))
    );
}

#[test]
fn two_letters_name_a_word() {
    let text = BufferText::from("ab cd ef gh\n");
    let labels = labels_from(&text, 0);
    assert_eq!(
        typed(&labels, "ac"),
        Some(PickStep::Word(word_at(&text, 6, 2)))
    );
    for second in ["ae", "aA", "a1", "a "] {
        assert_eq!(typed(&labels, second), None, "{second:?}");
    }
}

#[test]
fn the_first_letter_typed_must_begin_a_label() {
    let text = BufferText::from("ab cd ef gh\n");
    let labels = labels_from(&text, 0);
    assert_eq!(typed(&labels, "a"), Some(PickStep::More));
    for first in ["b", "A", " "] {
        assert_eq!(typed(&labels, first), None, "{first:?}");
    }
}

#[test]
fn no_word_in_view_gives_no_label() {
    let text = BufferText::from("a . !\n");
    let labels = WordPick::two_letter(
        &text,
        &whole_lines(&text),
        at(&text, 0),
        WordChars::default(),
    );
    assert!(labels.is_none());
}

#[test]
fn labels_follow_the_buffer_s_word_chars() {
    let text = BufferText::from("a-b cd\n");
    let with = |chars| {
        let labels = WordPick::two_letter(&text, &whole_lines(&text), at(&text, 0), chars)
            .expect("a word gets a label");
        labelled(&labels)
    };
    assert_eq!(with(WordChars::default()), [("aa".to_owned(), 4)]);
    assert_eq!(
        with(WordChars::new("-")),
        [("aa".to_owned(), 0), ("ab".to_owned(), 4)]
    );
}

/// The char offsets of the first and the second cluster of each word run
/// of `s` at least two clusters long, from `unicode-segmentation` over a
/// plain `&str`: independent of the rope walk the labels use.
fn two_cluster_runs(s: &str) -> Vec<(usize, usize)> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut runs = Vec::new();
    // The open run's first cluster, and its second once reached.
    let mut open: Option<(usize, Option<usize>)> = None;
    let mut at = 0;
    for g in s.graphemes(true) {
        let first = g.chars().next().expect("a grapheme is never empty");
        if WordChars::default().classify(first) == CharClass::Word {
            open = Some(match open {
                None => (at, None),
                Some((start, None)) => (start, Some(at)),
                Some(run) => run,
            });
        } else if let Some((start, Some(second))) = open.take() {
            runs.push((start, second));
        }
        at += g.chars().count();
    }
    runs
}

#[test]
fn labels_count_clusters_over_the_unicode_corpus() {
    for s in test_fixtures::unicode::single_clusters() {
        let content = format!("{s} {s}b x{s} {s}{s}\n");
        let text = BufferText::from(content.as_str());
        let labels = WordPick::two_letter(
            &text,
            &whole_lines(&text),
            at(&text, 0),
            WordChars::default(),
        );
        let cells: Vec<_> = labels.iter().flat_map(WordPick::cells).collect();
        let mut letters: Vec<(usize, usize)> = cells
            .chunks(2)
            .map(|pair| (pair[0].0.offset().index(), pair[1].0.offset().index()))
            .collect();
        letters.sort_unstable();
        assert_eq!(letters, two_cluster_runs(&content), "sample {s:?}");
    }
}

// ── First characters ─────────────────────────────────────────────────────────

/// The pick by first character of `shown`, for a head at char `head`.
fn by_first_letter(
    text: &BufferText,
    shown: &[(ContentLine, ClusterRange)],
    head: usize,
) -> WordPick {
    WordPick::by_first_letter(text, shown, at(text, head), WordChars::default())
        .expect("the view holds a word")
}

/// The pick by first character of `text` shown whole, for a head at char
/// `head`.
fn words_from(text: &BufferText, head: usize) -> WordPick {
    by_first_letter(text, &whole_lines(text), head)
}

/// The pick of `text` for a head at char `head` once `keys` are typed, each
/// leaving several words.
fn labels_after(text: &BufferText, head: usize, keys: &str) -> WordPick {
    after(words_from(text, head), keys)
}

/// Each character `pick` draws with the char offset of the cluster it draws
/// over.
fn one_key_cells(pick: &WordPick) -> Vec<(char, usize)> {
    pick.cells()
        .map(|(cluster, label)| (label, cluster.offset().index()))
        .collect()
}

#[test]
fn every_word_is_marked_with_the_character_it_starts_with() {
    // `e` with a combining acute accent is one cluster of two chars.
    let text = BufferText::from("pa Pb e\u{301}x 7 _y\n");
    // The head is on `e`, so the words come out of text order.
    let mut cells = one_key_cells(&words_from(&text, 6));
    cells.sort_unstable_by_key(|&(_, offset)| offset);
    assert_eq!(cells, [('p', 0), ('P', 3), ('e', 6), ('7', 10), ('_', 12)]);
}

#[test]
fn a_first_letter_keeps_the_words_that_start_with_it_case_included() {
    let text = BufferText::from("pa Pb pc Pd\n");
    assert_eq!(
        one_key_cells(&labels_after(&text, 0, "p")),
        [('a', 0), ('b', 6)]
    );
    assert_eq!(
        one_key_cells(&labels_after(&text, 0, "P")),
        [('a', 3), ('b', 9)]
    );
}

#[test]
fn a_first_letter_one_word_starts_with_picks_it() {
    // (text, typed character, start and length of the word)
    let cases = [
        ("pa Pb\n", "P", 3, 2),
        ("a b cd\n", "b", 2, 1),
        ("ab 7up\n", "7", 3, 3),
        ("ab _x\n", "_", 3, 2),
        ("ab émile\n", "é", 3, 5),
        ("ab 漢字\n", "漢", 3, 2),
        // `e` with a combining acute accent is one cluster of two chars.
        ("ab e\u{301}mile\n", "e", 3, 6),
    ];
    for (content, first, start, len) in cases {
        let text = BufferText::from(content);
        assert_eq!(
            typed(&words_from(&text, 0), first),
            Some(PickStep::Word(word_at(&text, start, len))),
            "{content:?} {first:?}"
        );
    }
}

#[test]
fn a_first_letter_no_word_starts_with_keeps_nothing() {
    let text = BufferText::from("ab .cd\n");
    let words = words_from(&text, 0);
    for first in ["b", "A", ".", " ", "\n"] {
        assert_eq!(typed(&words, first), None, "{first:?}");
    }
}

#[test]
fn a_first_letter_follows_the_buffer_s_word_chars() {
    let text = BufferText::from("ab -cd\n");
    let words = WordPick::by_first_letter(
        &text,
        &whole_lines(&text),
        at(&text, 0),
        WordChars::new("-"),
    )
    .expect("the view holds a word");
    assert_eq!(
        typed(&words, "-"),
        Some(PickStep::Word(word_at(&text, 3, 3)))
    );
}

#[test]
fn a_view_of_one_cluster_words_has_words_by_first_letter() {
    let words = |content| {
        let text = BufferText::from(content);
        WordPick::by_first_letter(
            &text,
            &whole_lines(&text),
            at(&text, 0),
            WordChars::default(),
        )
    };
    assert!(words("a . !\n").is_some());
    assert!(words(". !\n").is_none());
}

/// Only the first cluster has to be drawn, whatever cuts the rest.
#[test]
fn a_word_is_kept_when_its_first_cluster_is_drawn() {
    let text = BufferText::from("ab ac ad\n");
    // `ab` starts left of what is shown, and `ad` shows its `a` alone.
    let run = word_at(&text, 1, 6);
    let words = by_first_letter(&text, &[(ContentLine::new(0), run)], 0);
    assert_eq!(one_key_cells(&after(words, "a")), [('a', 3), ('b', 6)]);
}

// ── One-character labels ─────────────────────────────────────────────────────

#[test]
fn one_key_labels_alternate_after_and_before_the_head_nearest_first() {
    let text = BufferText::from("w w w w x w\n");
    assert_eq!(
        one_key_cells(&labels_after(&text, 4, "w")),
        [('a', 4), ('b', 2), ('c', 6), ('d', 0), ('e', 10)]
    );
}

/// A text of `count` words `w`, the n-th at char `2 * n`.
fn w_words(count: usize) -> BufferText {
    BufferText::from(format!("{}\n", "w ".repeat(count)).as_str())
}

#[test]
fn one_key_labels_run_through_the_letters_and_the_digits_then_repeat() {
    let labels = labels_after(&w_words(80), 0, "w");
    let round = "abcdefghijklmnopqrstuvwxyz0123456789";
    let expected: Vec<(char, usize)> = [round, round, &round[..8]]
        .concat()
        .chars()
        .enumerate()
        .map(|(n, label)| (label, 2 * n))
        .collect();
    assert_eq!(one_key_cells(&labels), expected);
}

#[test]
fn a_label_one_word_carries_picks_it() {
    let text = w_words(37);
    let labels = labels_after(&text, 0, "w");
    for (label, nth) in [("b", 1), ("z", 25), ("0", 26), ("9", 35)] {
        assert_eq!(
            typed(&labels, label),
            Some(PickStep::Word(word_at(&text, 2 * nth, 1))),
            "{label:?}"
        );
    }
}

#[test]
fn a_label_several_words_carry_labels_them_again_nearest_first() {
    let text = w_words(80);
    let again = labels_after(&text, 0, "wc");
    assert_eq!(
        one_key_cells(&again),
        [('a', 2 * 2), ('b', 2 * 38), ('c', 2 * 74)]
    );
    assert_eq!(
        typed(&again, "c"),
        Some(PickStep::Word(word_at(&text, 2 * 74, 1)))
    );
    assert_eq!(typed(&again, "d"), None);
}

/// 36 * 36 + 1 words take three labels to tell the furthest one apart.
#[test]
fn labels_repeat_for_as_many_rounds_as_the_words_need() {
    let text = w_words(36 * 36 + 1);
    let second = labels_after(&text, 0, "wa");
    assert_eq!(second.cells().count(), 37);
    let third = after(second, "a");
    assert_eq!(one_key_cells(&third), [('a', 0), ('b', 2 * 36 * 36)]);
    assert_eq!(
        typed(&third, "b"),
        Some(PickStep::Word(word_at(&text, 2 * 36 * 36, 1)))
    );
}

#[test]
fn a_label_no_word_carries_keeps_nothing() {
    let labels = labels_after(&w_words(3), 0, "w");
    for label in ["d", "A", "0", " "] {
        assert_eq!(typed(&labels, label), None, "{label:?}");
    }
}

/// A word that does not start with the typed character takes no turn: `x`
/// and `y` right after the head leave the first label to the `w` after them.
#[test]
fn one_key_labels_alternate_among_the_words_left() {
    let text = BufferText::from("w w x y w w\n");
    assert_eq!(
        one_key_cells(&labels_after(&text, 4, "w")),
        [('a', 8), ('b', 2), ('c', 10), ('d', 0)]
    );
}

/// With ten words before the head and seventy from it on, `b` is on the
/// 9th, the 37th and the 73rd word.
#[test]
fn labels_given_again_alternate_after_and_before_the_head() {
    let again = labels_after(&w_words(80), 2 * 10, "wb");
    assert_eq!(
        one_key_cells(&again),
        [('a', 2 * 37), ('b', 2 * 9), ('c', 2 * 73)]
    );
}
