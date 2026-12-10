//! What one tick of `core:buffer-words`'s walk costs on the main thread at
//! the plugin's default `'chars` budget: a file of long lines, where a tick
//! reads few lines of many words, and a file of short ones. Each timed
//! iteration restarts the walk from the cursor, on the middle line, and so
//! runs its first tick, a window of lines on each side of it.
//!
//! The walk schedules its next tick on a 16 ms timer. A settle outside the
//! timed span runs any tick that came due, so a timed restart runs only its
//! own.

use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::BufferWordsBench;

/// Lines and chars per line of each file.
const FILES: [(usize, usize); 2] = [(600, 2_000), (5_000, 70)];

fn bench_buffer_words(c: &mut Criterion) {
    let mut group = c.benchmark_group("buffer_words");
    for (lines, chars) in FILES {
        let root = tempfile::tempdir().expect("a temp dir");
        let mut bench = BufferWordsBench::new(root.path(), lines, chars);
        group.bench_function(format!("restart/{lines}x{chars}"), |b| {
            b.iter_custom(|iters| {
                let mut total = Duration::ZERO;
                for _ in 0..iters {
                    bench.settle();
                    let start = Instant::now();
                    bench.restart();
                    total += start.elapsed();
                }
                total
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_buffer_words);
criterion_main!(benches);
