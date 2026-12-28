//! What the labels of `g w` add to a frame at 200x60 with `word-jump-labels`
//! set to `first-letter`, which labels every word in view: a frame with no
//! read open, one with each word's first character marked (`gw`), and one
//! with a label on each word the first key left (`gw` and that key). The
//! `hand_to_render` rows time the part of those frames that hands the
//! labels to the render. Each runs on one-cluster words, the most a view
//! holds, and on prose. The `mid_view` rows open the read with the cursor
//! half way down the view: a pick lists its words nearest the cursor first,
//! so there its labels reach the render out of text order.

use criterion::{Criterion, criterion_group, criterion_main};
use hume_editor::testing::{WordLabelBench, WordLabelSample};

/// A sample's id, the key that keeps the most of its words, and the fewest
/// cells a frame labels on it.
const SAMPLES: [(&str, WordLabelSample, char, usize); 2] = [
    (
        "one_cluster_words",
        WordLabelSample::OneClusterWords,
        'w',
        5_000,
    ),
    ("prose", WordLabelSample::Prose, 't', 100),
];

/// Keys that move the cursor from the text's start to the middle of the view.
const TO_MID_VIEW: &str = "30j";

fn bench_word_labels(c: &mut Criterion) {
    let root = tempfile::tempdir().expect("a temp dir");
    let mut group = c.benchmark_group("word_labels");
    for (sample_name, sample, key, at_least) in SAMPLES {
        let mut bench = WordLabelBench::new(root.path(), sample, "");
        assert_eq!(bench.label_cells(), 0);
        group.bench_function(format!("frame/{sample_name}/no_read"), |b| {
            b.iter(|| bench.frame());
        });

        for (read_name, keys, at_least) in [
            ("first_characters", "gw".to_string(), at_least),
            ("labels", format!("gw{key}"), at_least / 20),
            (
                "first_characters_mid_view",
                format!("{TO_MID_VIEW}gw"),
                at_least,
            ),
            (
                "labels_mid_view",
                format!("{TO_MID_VIEW}gw{key}"),
                at_least / 20,
            ),
        ] {
            let mut bench = WordLabelBench::new(root.path(), sample, &keys);
            let cells = bench.label_cells();
            assert!(cells >= at_least, "{cells} label cells");
            println!("word_labels/{sample_name}/{read_name}: {cells} label cells");
            group.bench_function(format!("frame/{sample_name}/{read_name}"), |b| {
                b.iter(|| bench.frame());
            });
            group.bench_function(format!("hand_to_render/{sample_name}/{read_name}"), |b| {
                b.iter(|| bench.hand_labels_to_render());
            });
        }
    }
    group.finish();
}

criterion_group!(benches, bench_word_labels);
criterion_main!(benches);
