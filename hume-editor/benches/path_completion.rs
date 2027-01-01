//! What a typed `/` costs while `core:paths` is loaded: the menu of a folder
//! of 1,000 files, from plain text and from a Markdown link's destination,
//! and a `/` after text that names no folder, at the end of a short line and
//! of a 100,000-char one. The `/` is erased outside the timed span.

use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::PathCompletionBench;

/// The folder beside the file, and how many files it holds.
const LISTED_FOLDER: &str = "many";
const ENTRIES: usize = 1_000;

/// The chars of the lines that end in no path.
const LINES: [usize; 2] = [80, 100_000];

/// Prose of `chars` chars, ending in a word.
fn prose(chars: usize) -> String {
    "either way ".repeat(chars / 11) + "either"
}

fn bench_path_completion(c: &mut Criterion) {
    let mut cases = vec![
        (
            "folder/plain".to_owned(),
            "bench.txt",
            format!("see {LISTED_FOLDER}"),
            Some(ENTRIES),
        ),
        (
            "folder/link".to_owned(),
            "bench.md",
            format!("[see]({LISTED_FOLDER}"),
            Some(ENTRIES),
        ),
    ];
    for chars in LINES {
        cases.push((
            format!("none/plain/{chars}"),
            "bench.txt",
            prose(chars),
            None,
        ));
        cases.push((
            format!("none/markdown/{chars}"),
            "bench.md",
            prose(chars),
            None,
        ));
    }
    let mut group = c.benchmark_group("path_completion");
    for (name, file, line, listed) in cases {
        let root = tempfile::tempdir().expect("a temp dir");
        test_fixtures::install_fixture_grammars(
            &root.path().join("data/grammars"),
            &["markdown", "markdown.inline"],
        );
        if let Some(entries) = listed {
            let folder = root.path().join(LISTED_FOLDER);
            std::fs::create_dir(&folder).expect("the listed folder is made");
            for n in 0..entries {
                std::fs::write(folder.join(format!("entry-{n}.txt")), "")
                    .expect("a listed file is written");
            }
        }
        let mut bench = PathCompletionBench::new(root.path(), file, &line);
        bench.type_slash();
        assert_eq!(bench.listed(), listed, "{name}");
        bench.erase_slash();
        group.bench_function(name, |b| {
            b.iter_custom(|iters| {
                let mut total = Duration::ZERO;
                for _ in 0..iters {
                    let start = Instant::now();
                    bench.type_slash();
                    total += start.elapsed();
                    bench.erase_slash();
                }
                total
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench_path_completion);
criterion_main!(benches);
