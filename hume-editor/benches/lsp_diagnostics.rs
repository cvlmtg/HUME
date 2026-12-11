//! What a buffer's diagnostics cost `core:lsp` on a publish, one per line:
//! `read`, one `diagnostics-for-buffer` call from a script, and `publish`, the
//! `on-diagnostics-changed` hook that reads them and sets the end-of-line
//! summary and the gutter signs. The diagnostics are all errors, and on the
//! `mixed_publish` rows each severity in turn, which orders the signs.

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::{DiagnosticsBench, DiagnosticsMix};

const COUNTS: [usize; 3] = [100, 1_000, 10_000];

fn bench_lsp_diagnostics(c: &mut Criterion) {
    let mut group = c.benchmark_group("lsp_diagnostics");
    for count in COUNTS {
        let root = tempfile::tempdir().expect("a temp dir");
        let mut bench = DiagnosticsBench::new(root.path(), count, DiagnosticsMix::Errors);
        group.bench_function(format!("read/{count}"), |b| b.iter(|| bench.read()));
        group.bench_function(format!("publish/{count}"), |b| b.iter(|| bench.publish()));
        let mixed_root = tempfile::tempdir().expect("a temp dir");
        let mut mixed =
            DiagnosticsBench::new(mixed_root.path(), count, DiagnosticsMix::AllSeverities);
        group.bench_function(format!("mixed_publish/{count}"), |b| {
            b.iter(|| mixed.publish())
        });
    }
    group.finish();
}

criterion_group!(benches, bench_lsp_diagnostics);
criterion_main!(benches);
