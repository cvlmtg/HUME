use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editing::text::BufferText;
use hume_editing::word::WordChars;
use hume_ops::motion::{Narrowed, WordsByFirstLetter};
use hume_rope::line::ContentLine;

/// The words of a 200x60 view of one-cluster words that all start with `w`,
/// 100 to a line: the most a first letter can leave in a view of that size.
fn words_of_a_full_view() -> WordsByFirstLetter {
    let line = format!("{}\n", "w ".repeat(100));
    let text = BufferText::from(line.repeat(60).as_str());
    let shown = (0..60)
        .map(ContentLine::new)
        .map(|line| (line, text.lines().range(line)));
    let head = text.clusters().first();
    WordsByFirstLetter::in_view(&text, shown, head, WordChars::default())
}

/// One key of a read over the 6000 words: the first letter, which keeps them
/// all, then a label, which keeps one in 36.
fn bench_keys_of_a_full_view(c: &mut Criterion) {
    let words = words_of_a_full_view();
    let Some(Narrowed::Several(labels)) = words.starting_with('w') else {
        panic!("every word starts with `w`");
    };
    assert_eq!(labels.cells().count(), 6000);

    let mut group = c.benchmark_group("word_jump_key_over_6000_words");
    group.bench_function("first_letter", |b| {
        b.iter(|| black_box(words.starting_with(black_box('w'))));
    });
    group.bench_function("label", |b| {
        b.iter(|| black_box(labels.pick(black_box('a'))));
    });
    group.finish();
}

criterion_group!(benches, bench_keys_of_a_full_view);
criterion_main!(benches);
