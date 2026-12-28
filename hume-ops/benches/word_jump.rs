use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use hume_editing::text::BufferText;
use hume_editing::word::WordChars;
use hume_ops::motion::{PickStep, WordPick};
use hume_rope::cluster::ClusterRange;
use hume_rope::line::ContentLine;

/// A pick by first character over a 200x60 view of one-cluster words that
/// all start with `w`, 100 to a line: the most a first letter can leave in a
/// view of that size.
fn pick_over_a_full_view() -> WordPick {
    let line = format!("{}\n", "w ".repeat(100));
    let text = BufferText::from(line.repeat(60).as_str());
    let shown: Vec<(ContentLine, ClusterRange)> = (0..60)
        .map(ContentLine::new)
        .map(|line| (line, text.lines().range(line)))
        .collect();
    let head = text.clusters().first();
    WordPick::by_first_letter(&text, &shown, head, WordChars::default())
        .expect("the view holds words")
}

/// One key of a read over the 6000 words: the first letter, which keeps them
/// all, then a label, which keeps one in 36.
fn bench_keys_of_a_full_view(c: &mut Criterion) {
    let words = pick_over_a_full_view();
    let mut labels = words.clone();
    assert_eq!(labels.take('w'), Some(PickStep::More));
    assert_eq!(labels.cells().count(), 6000);

    let mut group = c.benchmark_group("word_jump_key_over_6000_words");
    for (name, pick, key) in [("first_letter", &words, 'w'), ("label", &labels, 'a')] {
        group.bench_function(name, |b| {
            b.iter_batched_ref(
                || pick.clone(),
                |pick| black_box(pick.take(black_box(key))),
                BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

criterion_group!(benches, bench_keys_of_a_full_view);
criterion_main!(benches);
