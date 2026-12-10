//! What a buffer's diagnostics cost `core:lsp` on a publish, one error per
//! line: `read`, one `diagnostics-for-buffer` call from a script, and
//! `publish`, the `on-diagnostics-changed` hook that reads them and sets the
//! end-of-line summary and the gutter signs.

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::DiagnosticsBench;

const COUNTS: [usize; 3] = [100, 1_000, 10_000];

fn bench_lsp_diagnostics(c: &mut Criterion) {
    let mut group = c.benchmark_group("lsp_diagnostics");
    for count in COUNTS {
        let root = tempfile::tempdir().expect("a temp dir");
        let mut bench = DiagnosticsBench::new(root.path(), count);
        group.bench_function(format!("read/{count}"), |b| b.iter(|| bench.read()));
        group.bench_function(format!("publish/{count}"), |b| b.iter(|| bench.publish()));
    }
    group.finish();
}

criterion_group!(benches, bench_lsp_diagnostics);
criterion_main!(benches);
