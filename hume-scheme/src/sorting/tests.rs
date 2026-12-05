use super::merge::Step;
use super::select::{Median, Select};
use super::sort::Sort;

/// A deterministic stream of numbers below `bound`.
fn pseudo_random(count: usize, bound: u64) -> Vec<u64> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound
        })
        .collect()
}

/// Sorts `items` by asking `precedes` what the engine asks, as the VM does
/// with an ordering: the sorted items and how many questions were asked.
fn drive<T: Copy>(items: &[T], mut precedes: impl FnMut(&T, &T) -> bool) -> (Vec<T>, usize) {
    let mut slots: Vec<T> = items.iter().chain(items).copied().collect();
    let mut sort = Sort::new(items.len());
    let mut answer = None;
    let mut questions = 0;
    loop {
        match sort.run(&mut slots, answer) {
            Step::Ask { subject, object } => {
                questions += 1;
                answer = Some(precedes(&slots[subject], &slots[object]));
            }
            Step::Done => return (slots[sort.sorted()].to_vec(), questions),
        }
    }
}

/// Each key with its place in the input: the places tell which of equal
/// keys came first.
fn keyed(keys: &[u64]) -> Vec<(u64, usize)> {
    keys.iter().copied().zip(0..).collect()
}

fn inputs(count: usize) -> Vec<Vec<u64>> {
    let ascending: Vec<u64> = (0..count as u64).collect();
    let descending: Vec<u64> = ascending.iter().rev().copied().collect();
    vec![
        ascending,
        descending,
        pseudo_random(count, 1_000_000),
        pseudo_random(count, 4),
        vec![7; count],
    ]
}

#[test]
fn a_sort_keeps_equal_keys_in_order_like_the_standard_stable_sort() {
    for count in 0..=40 {
        for keys in inputs(count) {
            let items = keyed(&keys);
            let mut expected = items.clone();
            expected.sort_by_key(|&(key, _)| key);
            let (sorted, _) = drive(&items, |a, b| a.0 < b.0);
            assert_eq!(sorted, expected, "{keys:?}");
        }
    }
}

#[test]
fn a_sort_asks_at_most_n_times_the_ceiling_of_log2_n_questions() {
    for count in [2, 3, 5, 64, 1000, 1025, 20_000] {
        let bound = count * (count as f64).log2().ceil() as usize;
        for keys in inputs(count) {
            let (_, questions) = drive(&keyed(&keys), |a, b| a.0 < b.0);
            assert!(questions <= bound, "{questions} questions for {count}");
        }
    }
}

#[test]
fn a_sort_of_ordered_or_reversed_items_asks_one_question_per_neighbouring_pair() {
    for count in [0, 1, 2, 3, 64, 1000, 20_000] {
        for keys in &inputs(count)[..2] {
            let (_, questions) = drive(&keyed(keys), |a, b| a.0 < b.0);
            assert_eq!(questions, count.saturating_sub(1), "{count} items");
        }
    }
}

#[test]
fn an_ordering_that_contradicts_itself_still_ends_in_a_permutation() {
    let items = pseudo_random(1000, 1000);
    let mut expected = items.clone();
    expected.sort_unstable();
    let bound = items.len() * (items.len() as f64).log2().ceil() as usize;
    let permuted = |name: &str, precedes: &mut dyn FnMut(&u64, &u64) -> bool| {
        let (mut sorted, questions) = drive(&items, precedes);
        sorted.sort_unstable();
        assert_eq!(sorted, expected, "{name}");
        assert!(questions <= bound, "{name}: {questions} questions");
    };
    permuted("always true", &mut |_, _| true);
    permuted("always false", &mut |_, _| false);
    let mut flip = false;
    permuted("alternating", &mut |_, _| {
        flip = !flip;
        flip
    });
}

/// Runs `run` with the answers `precedes` gives to its questions, and
/// returns how many it asked. `run` is an engine's own `run` over the items.
fn answer_questions<T>(
    items: &mut [T],
    mut run: impl FnMut(&mut [T], Option<bool>) -> Step,
    mut precedes: impl FnMut(&T, &T) -> bool,
) -> usize {
    let mut answer = None;
    let mut questions = 0;
    loop {
        match run(items, answer) {
            Step::Ask { subject, object } => {
                questions += 1;
                answer = Some(precedes(&items[subject], &items[object]));
            }
            Step::Done => return questions,
        }
    }
}

/// Selects the item of rank `k` of `items`, ordered by the key: the items
/// afterwards and how many questions were asked.
fn select(keys: &[u64], k: usize) -> (Vec<u64>, usize) {
    let mut items = keys.to_vec();
    let mut select = Select::new(0, items.len(), k);
    let questions = answer_questions(
        &mut items,
        |items, answer| select.run(items, answer),
        |a, b| a < b,
    );
    (items, questions)
}

fn median(keys: &[u64]) -> (Vec<u64>, usize) {
    let mut items = keys.to_vec();
    let mut median = Median::new(items.len());
    let questions = answer_questions(
        &mut items,
        |items, answer| median.run(items, answer),
        |a, b| a < b,
    );
    (items, questions)
}

fn sorted(keys: &[u64]) -> Vec<u64> {
    let mut sorted = keys.to_vec();
    sorted.sort_unstable();
    sorted
}

fn organ_pipe(count: usize) -> Vec<u64> {
    (0..count as u64)
        .map(|i| i.min(count as u64 - 1 - i))
        .collect()
}

fn select_inputs(count: usize) -> Vec<Vec<u64>> {
    let mut inputs = inputs(count);
    inputs.push(organ_pipe(count));
    inputs
}

/// The inputs the linear bound of a selection is stated for.
fn bounded_inputs(count: usize) -> Vec<Vec<u64>> {
    let ascending: Vec<u64> = (0..count as u64).collect();
    let descending: Vec<u64> = ascending.iter().rev().copied().collect();
    vec![
        ascending,
        descending,
        organ_pipe(count),
        pseudo_random(count, 1_000_000),
        vec![7; count],
    ]
}

#[test]
fn a_selection_places_the_item_of_rank_k_between_what_precedes_and_what_follows() {
    for count in (1..=40).chain([200, 1001]) {
        for keys in select_inputs(count) {
            let expected = sorted(&keys);
            for k in [0, count / 3, count / 2, count - 1] {
                let (items, _) = select(&keys, k);
                assert_eq!(items[k], expected[k], "{keys:?} at {k}");
                assert!(items[..k].iter().all(|&x| x <= items[k]), "{keys:?} at {k}");
                assert!(items[k..].iter().all(|&x| x >= items[k]), "{keys:?} at {k}");
                assert_eq!(sorted(&items), expected);
            }
        }
    }
}

#[test]
fn a_selection_over_a_range_leaves_the_items_outside_it_alone() {
    let keys = pseudo_random(100, 50);
    let mut items = keys.clone();
    let mut select = Select::new(20, 70, 45);
    answer_questions(
        &mut items,
        |items, answer| select.run(items, answer),
        |a, b| a < b,
    );
    assert_eq!(items[..20], keys[..20]);
    assert_eq!(items[70..], keys[70..]);
    assert_eq!(items[45], sorted(&keys[20..70])[25]);
}

#[test]
fn a_median_finds_the_middle_items_of_an_odd_and_an_even_run() {
    for count in 0..=40 {
        for keys in select_inputs(count) {
            let expected = sorted(&keys);
            let (items, _) = median(&keys);
            if count % 2 == 1 {
                assert_eq!(items[count / 2], expected[count / 2], "{keys:?}");
            } else if count > 0 {
                assert_eq!(items[count / 2 - 1], expected[count / 2 - 1], "{keys:?}");
                assert_eq!(items[count / 2], expected[count / 2], "{keys:?}");
            }
        }
    }
}

#[test]
fn an_even_median_scans_the_upper_half_for_its_minimum() {
    for count in [2, 10, 100, 1000] {
        for keys in select_inputs(count) {
            let lower = select(&keys, count / 2 - 1).1;
            assert_eq!(median(&keys).1, lower + count / 2 - 1, "{keys:?}");
        }
    }
}

type Measure = fn(&[u64]) -> usize;
type Precedes = dyn FnMut(&u64, &u64) -> bool;

#[test]
fn a_selection_asks_a_number_of_questions_linear_in_the_items() {
    let measures: [(&str, Measure); 3] = [
        ("select", |keys| select(keys, keys.len() / 2).1),
        ("separate", |keys| select(keys, keys.len() / 7).1),
        ("median", |keys| median(keys).1),
    ];
    for (name, measure) in measures {
        for (shape, small, large) in bounded_inputs(100_000)
            .iter()
            .zip(bounded_inputs(1_000_000))
            .enumerate()
            .map(|(shape, (small, large))| (shape, small, large))
        {
            let (few, many) = (measure(small), measure(&large));
            assert!(
                many <= 11 * few,
                "{name}, input {shape}: {many} against {few}"
            );
        }
    }
}

#[test]
fn a_selection_asks_a_few_questions_per_item_of_random_or_ordered_items() {
    let count = 100_000;
    let ascending: Vec<u64> = (0..count as u64).collect();
    let descending: Vec<u64> = ascending.iter().rev().copied().collect();
    for (shape, keys) in [
        ("random", pseudo_random(count, 1_000_000)),
        ("ascending", ascending),
        ("descending", descending),
    ] {
        let questions = select(&keys, count / 2).1;
        assert!(questions <= 4 * count, "{shape}: {questions}");
    }
}

/// Selects the item of rank `k` of `count` items under an ordering that
/// McIlroy's adversary fixes as it is asked: an item stays "gas", above
/// every frozen item, until it meets another gas item, and the one of the
/// two that is not the likely pivot freezes below every later one. The
/// ordering is a consistent total preorder, built to make each pivot that
/// a sample chooses a bad one. Returns the items' frozen values in their
/// final places and how many questions were asked.
fn select_against_adversary(count: usize, k: usize) -> (Vec<usize>, usize) {
    let gas = count;
    let mut value = vec![gas; count];
    let mut frozen = 0;
    let mut candidate = 0;
    let mut items: Vec<usize> = (0..count).collect();
    let mut select = Select::new(0, count, k);
    let questions = answer_questions(
        &mut items,
        |items, answer| select.run(items, answer),
        |&x, &y| {
            if value[x] == gas && value[y] == gas {
                let freezing = if x == candidate { x } else { y };
                value[freezing] = frozen;
                frozen += 1;
            }
            if value[x] == gas {
                candidate = x;
            } else if value[y] == gas {
                candidate = y;
            }
            value[x] < value[y]
        },
    );
    (items.iter().map(|&item| value[item]).collect(), questions)
}

#[test]
fn an_adversary_that_spoils_each_sampled_pivot_still_meets_a_linear_number_of_questions() {
    let measure = |count: usize| {
        let (values, questions) = select_against_adversary(count, count / 2);
        let k = count / 2;
        assert!(values[..k].iter().all(|&v| v <= values[k]), "{count}");
        assert!(values[k..].iter().all(|&v| v >= values[k]), "{count}");
        questions
    };
    let (few, many) = (measure(100_000), measure(1_000_000));
    assert!(many <= 11 * few, "{many} against {few}");
    assert!(many <= 15 * 1_000_000, "{many}");
}

#[test]
fn an_ordering_that_contradicts_itself_still_ends_a_selection_in_a_permutation() {
    let keys = pseudo_random(1000, 1000);
    let expected = sorted(&keys);
    let always = |_: &u64, _: &u64| true;
    let never = |_: &u64, _: &u64| false;
    let mut flip = false;
    let mut alternating = move |_: &u64, _: &u64| {
        flip = !flip;
        flip
    };
    let orderings: [(&str, &mut Precedes); 3] = [
        ("always true", &mut { always }),
        ("always false", &mut { never }),
        ("alternating", &mut alternating),
    ];
    for (name, precedes) in orderings {
        for k in [0, 499, 999] {
            let mut items = keys.clone();
            let mut select = Select::new(0, 1000, k);
            answer_questions(
                &mut items,
                |items, answer| select.run(items, answer),
                &mut *precedes,
            );
            assert_eq!(sorted(&items), expected, "{name} at {k}");
        }
        let mut items = keys.clone();
        let mut median = Median::new(1000);
        answer_questions(
            &mut items,
            |items, answer| median.run(items, answer),
            &mut *precedes,
        );
        assert_eq!(sorted(&items), expected, "{name} median");
    }
}

/// A Scheme expression for the vector of `keys`.
fn vector_source(keys: &[u64]) -> String {
    let elements: Vec<String> = keys.iter().map(u64::to_string).collect();
    format!("(vector {})", elements.join(" "))
}

#[test]
fn the_procedures_call_their_ordering_as_often_as_the_engines_ask() {
    let keys = pseudo_random(1000, 300);
    let mut interpreter = crate::testing::defined(&format!(
        "(import (srfi 132)) \
         (define calls 0) \
         (define (counting a b) (set! calls (+ calls 1)) (< a b)) \
         (define keys {})",
        vector_source(&keys)
    ));
    let mut calls = |source: &str| {
        let source = format!("(begin (set! calls 0) {source} calls)");
        crate::testing::as_fixnum(crate::testing::eval(&mut interpreter, &source)) as usize
    };
    for k in [0, 1, 333, 500, 999] {
        let expected = select(&keys, k).1;
        assert_eq!(
            calls(&format!("(vector-select! counting (vector-copy keys) {k})")),
            expected,
            "vector-select! at {k}"
        );
        assert_eq!(
            calls(&format!(
                "(vector-separate! counting (vector-copy keys) {k})"
            )),
            if k == 0 { 0 } else { expected },
            "vector-separate! at {k}"
        );
    }
    let expected = median(&keys).1;
    assert_eq!(calls("(vector-find-median counting keys 0)"), expected);
    let odd = &keys[..999];
    assert_eq!(
        calls("(vector-find-median counting (vector-copy keys 0 999) 0)"),
        median(odd).1
    );
}
