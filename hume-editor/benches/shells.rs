//! What a `Tab` on the `|` prompt costs to find the word under the cursor:
//! each shipped shell dialect's `parse` of a long pipeline, the cursor at
//! its end, called from a command.

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::{SHELL_DIALECTS, ShellWordBench};

fn bench_shells(c: &mut Criterion) {
    let root = tempfile::tempdir().expect("a temp dir");
    let mut bench = ShellWordBench::new(root.path());
    let mut group = c.benchmark_group("shells");
    for dialect in SHELL_DIALECTS {
        group.bench_function(format!("parse/{dialect}"), |b| {
            b.iter(|| bench.parse(dialect))
        });
    }
    group.finish();
}

criterion_group!(benches, bench_shells);
criterion_main!(benches);
