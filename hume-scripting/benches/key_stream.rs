//! Printing a recorded macro as key-stream text, once per `Q` that ends a
//! recording, and reading it back, once per `q` that replays it. Budget: a
//! 10 000-key macro each way in at most 1 ms (median).

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use hume_scripting::{CanonicalKey, key_stream_text, parse_key_stream};
use termina::event::{KeyCode, KeyEvent, MediaKeyCode, Modifiers};

const KEYS: usize = 10_000;

/// `KEYS` keys cycling through plain characters, a multi-byte one, `<`,
/// named keys and modified keys.
fn mixed_macro() -> Vec<CanonicalKey> {
    let pattern = [
        KeyEvent::from(KeyCode::Char('w')),
        KeyEvent::from(KeyCode::Char('b')),
        KeyEvent::from(KeyCode::Char('c')),
        KeyEvent::from(KeyCode::Char('é')),
        KeyEvent::from(KeyCode::Char(' ')),
        KeyEvent::from(KeyCode::Char('<')),
        KeyEvent::from(KeyCode::Escape),
        KeyEvent::from(KeyCode::Enter),
        KeyEvent::new(KeyCode::Char('x'), Modifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('>'), Modifiers::ALT),
        KeyEvent::new(KeyCode::Function(5), Modifiers::CONTROL | Modifiers::SHIFT),
        KeyEvent::new(KeyCode::BackTab, Modifiers::SHIFT),
        KeyEvent::from(KeyCode::Media(MediaKeyCode::PlayPause)),
    ];
    pattern
        .into_iter()
        .map(CanonicalKey::from)
        .cycle()
        .take(KEYS)
        .collect()
}

fn bench_key_stream(c: &mut Criterion) {
    let keys = mixed_macro();
    let text = key_stream_text(&keys);
    assert_eq!(parse_key_stream(&text).map(|read| read.len()), Ok(KEYS));

    let mut group = c.benchmark_group("key_stream_10000_keys");
    group.bench_function("print", |b| b.iter(|| key_stream_text(black_box(&keys))));
    group.bench_function("parse", |b| b.iter(|| parse_key_stream(black_box(&text))));
    group.finish();
}

criterion_group!(benches, bench_key_stream);
criterion_main!(benches);
