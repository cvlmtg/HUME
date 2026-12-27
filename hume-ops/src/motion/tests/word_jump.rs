use super::super::*;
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

fn goto(text: BufferText, sels: SelectionSet, needle: &str, mode: MotionMode) -> EditState {
    let target = word(&text, needle);
    goto_word(state(text, sels), target, mode)
}

fn add(text: BufferText, sels: SelectionSet, needle: &str) -> EditState {
    let target = word(&text, needle);
    add_selection_at_word(state(text, sels), target, MotionMode::Move)
}

/// Every line of `text`, whole, as the lines a pane shows.
fn whole_lines(text: &BufferText) -> Vec<(ContentLine, ClusterRange)> {
    (0..text.content_line_count().get())
        .map(ContentLine::new)
        .map(|line| (line, text.lines().range(line)))
        .collect()
}

/// The labels of `text` shown whole, for a head at char `head`.
fn labels_from(text: &BufferText, head: usize) -> WordLabels {
    WordLabels::in_view(
        text,
        whole_lines(text),
        at(text, head),
        WordChars::default(),
    )
}

/// The labelled words of `labels`, in label order, read back from the cells
/// their letters draw over: each word as its label and its first cluster's
/// char offset.
fn labelled(labels: &WordLabels) -> Vec<(String, usize)> {
    let cells: Vec<_> = labels.cells().collect();
    cells
        .chunks(2)
        .map(|pair| {
            let label: String = pair.iter().map(|&(_, letter)| letter).collect();
            (label, pair[0].0.offset().index())
        })
        .collect()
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

// ── WordLabels ───────────────────────────────────────────────────────────────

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
    let labels = WordLabels::in_view(
        &text,
        [run(0, 3), run(6, 2)],
        at(&text, 0),
        WordChars::default(),
    );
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
    let shown = |start, len| {
        let run = word_at(&text, start, len);
        WordLabels::in_view(&text, [(line, run)], at(&text, 0), WordChars::default())
    };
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
    let labels = WordLabels::in_view(
        &text,
        [(line, text.lines().range(line))],
        at(&text, 0),
        WordChars::default(),
    );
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
    assert_eq!(labels.pick('z', 'z'), Some(word_at(&text, 675 * 3, 2)));
}

#[test]
fn pick_names_a_word_by_its_two_letters() {
    let text = BufferText::from("ab cd ef gh\n");
    let labels = labels_from(&text, 0);
    assert_eq!(labels.pick('a', 'c'), Some(word_at(&text, 6, 2)));
    assert_eq!(labels.pick('a', 'e'), None);
    assert_eq!(labels.pick('b', 'a'), None);
    assert_eq!(labels.pick('A', 'a'), None);
    assert_eq!(labels.pick('a', '1'), None);
}

#[test]
fn starts_tells_whether_a_label_begins_with_a_letter() {
    let text = BufferText::from("ab cd ef gh\n");
    let labels = labels_from(&text, 0);
    assert!(labels.starts('a'));
    assert!(!labels.starts('b'));
    assert!(!labels.starts('A'));
    assert!(!labels.starts(' '));
}

#[test]
fn no_word_in_view_gives_no_label() {
    let text = BufferText::from("a . !\n");
    let labels = labels_from(&text, 0);
    assert!(labels.is_empty());
    assert!(!labels.starts('a'));
}

#[test]
fn labels_follow_the_buffer_s_word_chars() {
    let text = BufferText::from("a-b cd\n");
    let with = |chars| {
        let labels = WordLabels::in_view(&text, whole_lines(&text), at(&text, 0), chars);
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
        let cells: Vec<_> = labels_from(&text, 0).cells().collect();
        let mut letters: Vec<(usize, usize)> = cells
            .chunks(2)
            .map(|pair| (pair[0].0.offset().index(), pair[1].0.offset().index()))
            .collect();
        letters.sort_unstable();
        assert_eq!(letters, two_cluster_runs(&content), "sample {s:?}");
    }
}
