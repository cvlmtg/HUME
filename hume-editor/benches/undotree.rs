//! What an undo or a redo costs with `core:undotree`'s drawer open on a
//! linear history: the edit, and the drawer rendering the tree again with
//! the revision it moved to.

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::UndotreeBench;

const REVISIONS: [usize; 2] = [100, 1_000];

fn bench_undotree(c: &mut Criterion) {
    let mut group = c.benchmark_group("undotree");
    for revisions in REVISIONS {
        let root = tempfile::tempdir().expect("a temp dir");
        let mut bench = UndotreeBench::new(root.path(), revisions);
        group.bench_function(format!("undo_redo/{revisions}"), |b| {
            b.iter(|| bench.undo_or_redo());
        });
    }
    group.finish();
}

criterion_group!(benches, bench_undotree);
criterion_main!(benches);
