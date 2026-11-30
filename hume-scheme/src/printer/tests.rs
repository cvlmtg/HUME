use rustc_hash::FxHashSet;

use super::*;
use crate::compiler::Environment;
use crate::heap::{Heap, HeapRef};
use crate::interpreter::Interpreter;
use crate::lists;
use crate::symbol::{Symbol, SymbolTable};
use crate::testing::{
    MILLION, as_pair, car_chain, caught, eval, printed, read_sole, singleton, vector_chain,
};

const MODES: [PrintMode; 4] = [
    PrintMode::Display,
    PrintMode::Write,
    PrintMode::WriteShared,
    PrintMode::WriteSimple,
];

/// The pairs and vectors of an original value matched with those of a value
/// read back, each as (original, read).
type Correspondence = FxHashSet<(HeapRef, HeapRef)>;

fn mismatch(original: Value, read: Value) -> ! {
    panic!("{original:?} read back as {read:?}")
}

/// Walks `original` and `read` in lockstep and asserts they are equal in
/// structure, flonum bits, text and symbol identity. Each pair of containers
/// is compared once, so the walk ends on cyclic data, and the pairs it
/// compared are returned.
fn same_datum(heap: &Heap, original: Value, read: Value) -> Correspondence {
    let mut compared = Correspondence::default();
    let mut pending = vec![(original, read)];
    while let Some((original, read)) = pending.pop() {
        match original {
            Value::Fixnum(a) => {
                let Value::Fixnum(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Flonum(a) => {
                let Value::Flonum(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a.to_bits(), b.to_bits(), "{a:?} read back as {b:?}");
            }
            Value::Char(a) => {
                let Value::Char(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Bool(a) => {
                let Value::Bool(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::EmptyList => {
                let Value::EmptyList = read else {
                    mismatch(original, read)
                };
            }
            Value::Unspecified => {
                let Value::Unspecified = read else {
                    mismatch(original, read)
                };
            }
            Value::Eof => {
                let Value::Eof = read else {
                    mismatch(original, read)
                };
            }
            Value::Symbol(a) => {
                let Value::Symbol(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::String(a) => {
                let Value::String(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(heap.string(a), heap.string(b));
            }
            Value::Bytevector(a) => {
                let Value::Bytevector(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(heap.bytevector(a), heap.bytevector(b));
            }
            Value::Native(a) => {
                let Value::Native(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Closure(a) => {
                let Value::Closure(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Record(a) => {
                let Value::Record(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::RecordType(a) => {
                let Value::RecordType(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::ErrorObject(a) => {
                let Value::ErrorObject(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Promise(a) => {
                let Value::Promise(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Environment(a) => {
                let Value::Environment(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Port(a) => {
                let Value::Port(b) = read else {
                    mismatch(original, read)
                };
                assert_eq!(a, b);
            }
            Value::Pair(a) => {
                let Value::Pair(b) = read else {
                    mismatch(original, read)
                };
                if compared.insert((a.into(), b.into())) {
                    pending.push((heap.cdr(a), heap.cdr(b)));
                    pending.push((heap.car(a), heap.car(b)));
                }
            }
            Value::Vector(a) => {
                let Value::Vector(b) = read else {
                    mismatch(original, read)
                };
                if compared.insert((a.into(), b.into())) {
                    let (from, to) = (heap.vector(a), heap.vector(b));
                    assert_eq!(from.len(), to.len());
                    pending.extend(from.iter().copied().zip(to.iter().copied()));
                }
            }
        }
    }
    compared
}

/// Asserts that no original container and no read container takes part in
/// two pairs of `correspondence`.
fn assert_one_to_one(correspondence: &Correspondence) {
    let originals: FxHashSet<HeapRef> = correspondence.iter().map(|&(from, _)| from).collect();
    let reads: FxHashSet<HeapRef> = correspondence.iter().map(|&(_, to)| to).collect();
    assert_eq!(originals.len(), correspondence.len());
    assert_eq!(reads.len(), correspondence.len());
}

/// Prints `value` in `mode`, reads the text back and compares the two.
fn round_trip(
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    value: Value,
    mode: PrintMode,
) -> Correspondence {
    let text = printed(heap, symbols, value, mode);
    let (read, _) = read_sole(&text, heap, symbols);
    same_datum(heap, value, read)
}

fn symbol(symbols: &mut SymbolTable, name: &str) -> Value {
    Value::Symbol(symbols.intern(name))
}

fn string(heap: &mut Heap, text: &str) -> Value {
    Value::String(heap.alloc_string(text.to_owned()))
}

/// `#0=(1 . #0#)`.
fn one_pair_cycle(heap: &mut Heap) -> Value {
    let pair = singleton(heap, Value::Fixnum(1));
    heap.init_cdr(pair, Value::Pair(pair));
    Value::Pair(pair)
}

/// `(X Y)` where X is `(Y)` and Y is `(X)`.
fn crossed_pair(heap: &mut Heap) -> Value {
    let x = singleton(heap, Value::EmptyList);
    let y = singleton(heap, Value::Pair(x));
    heap.init_car(x, Value::Pair(y));
    lists::from_slice(heap, &[Value::Pair(x), Value::Pair(y)])
}

/// `((1) (1) "s" "s")` with one `(1)` and one string.
fn shared_list_and_string(heap: &mut Heap) -> Value {
    let shared = Value::Pair(singleton(heap, Value::Fixnum(1)));
    let text = string(heap, "s");
    lists::from_slice(heap, &[shared, shared, text, text])
}

/// `((1) (1))` with one `(1)`.
fn shared_list(heap: &mut Heap) -> Value {
    let shared = Value::Pair(singleton(heap, Value::Fixnum(1)));
    lists::from_slice(heap, &[shared, shared])
}

#[test]
fn write_labels_cycles() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();

    let pair_cycle = one_pair_cycle(&mut heap);

    let vector = heap.alloc_vector(vec![Value::EmptyList]);
    heap.init_vector_set(vector, 0, Value::Vector(vector));

    let names = ["a", "b", "c"].map(|name| symbol(&mut symbols, name));
    let three = lists::from_slice(&mut heap, &names);
    let last = as_pair(heap.cdr(as_pair(heap.cdr(as_pair(three)))));
    heap.init_cdr(last, three);

    let car_cycle = heap.alloc_pair(Value::EmptyList, Value::Fixnum(1));
    heap.init_car(car_cycle, Value::Pair(car_cycle));

    let b = symbol(&mut symbols, "b");
    let tail_cycle = singleton(&mut heap, b);
    heap.init_cdr(tail_cycle, Value::Pair(tail_cycle));
    let a = symbol(&mut symbols, "a");
    let labelled_tail = Value::Pair(heap.alloc_pair(a, Value::Pair(tail_cycle)));

    let inner = singleton(&mut heap, Value::EmptyList);
    heap.init_car(inner, Value::Pair(inner));
    let outer = heap.alloc_pair(Value::Pair(inner), Value::EmptyList);
    heap.init_cdr(outer, Value::Pair(outer));

    let crossed = crossed_pair(&mut heap);

    let values = [
        pair_cycle,
        Value::Vector(vector),
        three,
        Value::Pair(car_cycle),
        labelled_tail,
        Value::Pair(outer),
        crossed,
    ];
    let lines: Vec<String> = values
        .iter()
        .map(|&value| printed(&heap, &symbols, value, PrintMode::Write))
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    #0=(1 . #0#)
    #0=#(#0#)
    #0=(a b c . #0#)
    #0=(#0# . 1)
    (a . #0=(b . #0#))
    #0=(#1=(#1#) . #0#)
    (#0=((#0#)) (#0#))
    ");
    for value in values {
        round_trip(&mut heap, &mut symbols, value, PrintMode::Write);
    }
}

#[test]
fn write_repeats_shared_acyclic_structure() {
    let mut heap = Heap::default();
    let symbols = SymbolTable::default();
    let value = shared_list(&mut heap);
    let two = lists::from_slice(&mut heap, &[Value::Fixnum(1), Value::Fixnum(2)]);
    let shared_two = lists::from_slice(&mut heap, &[two, two]);
    let with_tail = Value::Pair(heap.alloc_pair(Value::Fixnum(0), two));
    let shared_tail = lists::from_slice(&mut heap, &[with_tail, two]);

    let lines = [value, shared_two, shared_tail]
        .map(|value| printed(&heap, &symbols, value, PrintMode::Write));
    insta::assert_snapshot!(lines.join("\n"), @r"
    ((1) (1))
    ((1 2) (1 2))
    ((0 1 2) (1 2))
    ");
}

#[test]
fn write_references_a_cycle_after_its_label() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let cycle = one_pair_cycle(&mut heap);
    let value = lists::from_slice(&mut heap, &[cycle, cycle]);

    let text = printed(&heap, &symbols, value, PrintMode::Write);
    insta::assert_snapshot!(text, @"(#0=(1 . #0#) #0#)");

    let read = as_pair(read_sole(&text, &mut heap, &mut symbols).0);
    let first = as_pair(heap.car(read));
    let second = as_pair(heap.car(as_pair(heap.cdr(read))));
    assert_eq!(first, second);
    assert_eq!(as_pair(heap.cdr(first)), first);
}

#[test]
fn display_prints_text_raw() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let text = string(&mut heap, "a b");
    let names = ["abc", "odd sym", "λ"].map(|name| symbol(&mut symbols, name));
    let x = symbol(&mut symbols, "x");
    let quoted = lists::from_slice(&mut heap, &[Value::Symbol(Symbol::QUOTE), x]);
    let value = lists::from_slice(
        &mut heap,
        &[
            text,
            Value::Char('c'),
            names[0],
            names[1],
            names[2],
            Value::Flonum(1.5),
            Value::Bool(true),
            quoted,
        ],
    );
    let cycle = one_pair_cycle(&mut heap);

    let lines = [value, cycle].map(|value| printed(&heap, &symbols, value, PrintMode::Display));
    insta::assert_snapshot!(lines.join("\n"), @r"
    (a b c abc odd sym λ 1.5 #t (quote x))
    #0=(1 . #0#)
    ");
}

#[test]
fn write_shared_labels_repeated_pairs_and_vectors() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();

    let list_and_string = shared_list_and_string(&mut heap);

    let vector = Value::Vector(heap.alloc_vector(vec![Value::Fixnum(1)]));
    let shared_vector = lists::from_slice(&mut heap, &[vector, vector]);

    let a = Value::Pair(singleton(&mut heap, Value::Fixnum(1)));
    let b = Value::Pair(singleton(&mut heap, Value::Fixnum(2)));
    let abba = lists::from_slice(&mut heap, &[a, b, b, a]);

    let crossed = crossed_pair(&mut heap);

    let values = [list_and_string, shared_vector, abba, crossed];
    let lines: Vec<String> = values
        .iter()
        .map(|&value| printed(&heap, &symbols, value, PrintMode::WriteShared))
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r#"
    (#0=(1) #0# "s" "s")
    (#0=#(1) #0#)
    (#0=(1) #1=(2) #1# #0#)
    (#0=(#1=(#0#)) #1#)
    "#);
    for value in values {
        let correspondence = round_trip(&mut heap, &mut symbols, value, PrintMode::WriteShared);
        assert_one_to_one(&correspondence);
    }
}

#[test]
fn write_simple_never_labels() {
    let mut heap = Heap::default();
    let symbols = SymbolTable::default();
    let values = [shared_list(&mut heap), shared_list_and_string(&mut heap)];

    let lines = values.map(|value| printed(&heap, &symbols, value, PrintMode::WriteSimple));
    insta::assert_snapshot!(lines.join("\n"), @r#"
    ((1) (1))
    ((1) (1) "s" "s")
    "#);
}

/// The flonums whose written form the layout fixes, with their names.
fn named_flonums() -> [(&'static str, f64); 24] {
    [
        ("0.0", 0.0),
        ("-0.0", -0.0),
        ("1.0", 1.0),
        ("100.0", 100.0),
        ("0.1", 0.1),
        ("1/3", 1.0 / 3.0),
        ("1e15", 1e15),
        ("1e16", 1e16),
        ("1e17", 1e17),
        ("1.2345678901234568e17", 1.234_567_890_123_456_8e17),
        ("1e21", 1e21),
        ("1e-4", 1e-4),
        ("1e-5", 1e-5),
        ("1e-7", 1e-7),
        ("5e-324", 5e-324),
        ("f64::MIN_POSITIVE", f64::MIN_POSITIVE),
        ("f64::MAX", f64::MAX),
        ("2^53", 9_007_199_254_740_992.0),
        ("2^53+2", 9_007_199_254_740_994.0),
        ("-1.5", -1.5),
        ("+inf", f64::INFINITY),
        ("-inf", f64::NEG_INFINITY),
        ("+nan", f64::NAN.copysign(1.0)),
        ("-nan", f64::NAN.copysign(-1.0)),
    ]
}

#[test]
fn flonum_layout() {
    let heap = Heap::default();
    let symbols = SymbolTable::default();
    let lines: Vec<String> = named_flonums()
        .iter()
        .map(|&(name, x)| {
            let text = printed(&heap, &symbols, Value::Flonum(x), PrintMode::Write);
            format!("{name} => {text}")
        })
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    0.0 => 0.0
    -0.0 => -0.0
    1.0 => 1.0
    100.0 => 100.0
    0.1 => 0.1
    1/3 => 0.3333333333333333
    1e15 => 1000000000000000.0
    1e16 => 1.0e16
    1e17 => 1.0e17
    1.2345678901234568e17 => 1.2345678901234568e17
    1e21 => 1.0e21
    1e-4 => 0.0001
    1e-5 => 1.0e-5
    1e-7 => 1.0e-7
    5e-324 => 5.0e-324
    f64::MIN_POSITIVE => 2.2250738585072014e-308
    f64::MAX => 1.7976931348623157e308
    2^53 => 9007199254740992.0
    2^53+2 => 9007199254740994.0
    -1.5 => -1.5
    +inf => +inf.0
    -inf => -inf.0
    +nan => +nan.0
    -nan => +nan.0
    ");
}

/// The significant digits of the decimal `text`, leading and trailing zeros
/// removed, and the power of ten the last of them counts.
fn significant_digits(text: &str) -> (String, i32) {
    let unsigned = text.trim_start_matches('-');
    let (mantissa, exponent) = match unsigned.split_once('e') {
        Some((mantissa, exponent)) => (mantissa, exponent.parse().expect("a decimal exponent")),
        None => (unsigned, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').expect("a decimal point");
    let digits = format!("{whole}{fraction}");
    let kept = digits.trim_end_matches('0');
    let trailing = i32::try_from(digits.len() - kept.len()).expect("a short text");
    let fraction_len = i32::try_from(fraction.len()).expect("a short text");
    (
        kept.trim_start_matches('0').to_owned(),
        exponent - fraction_len + trailing,
    )
}

/// `digits`, a decimal numeral, plus one.
fn increment(digits: &str) -> String {
    let mut bytes = digits.as_bytes().to_vec();
    for byte in bytes.iter_mut().rev() {
        if *byte == b'9' {
            *byte = b'0';
        } else {
            *byte += 1;
            return String::from_utf8(bytes).expect("ASCII digits");
        }
    }
    format!("1{}", String::from_utf8(bytes).expect("ASCII digits"))
}

/// Asserts that the written form of the finite `x` has a point, uses
/// exponent form iff `x` is nonzero and outside `1e-4 <= |x| < 1e16`, reads
/// back to the same bits, and has no digit to spare: neither decimal with
/// one fewer significant digit that is nearest `x` from below or above
/// parses to `x`.
fn assert_shortest(heap: &mut Heap, symbols: &mut SymbolTable, x: f64) {
    let (text, read) = written_flonum(heap, symbols, x);
    assert!(text.contains('.'), "{text} has no point");
    let positional = x == 0.0 || (1e-4..1e16).contains(&x.abs());
    assert_eq!(text.contains('e'), !positional, "{text} for {x:e}");
    assert_eq!(read.to_bits(), x.to_bits(), "{text} for {x:e}");

    let (digits, scale) = significant_digits(&text);
    if digits.len() > 1 {
        let shorter = &digits[..digits.len() - 1];
        for candidate in [shorter.to_owned(), increment(shorter)] {
            let parsed: f64 = format!("{candidate}e{}", scale + 1)
                .parse()
                .expect("a decimal");
            assert_ne!(
                parsed.to_bits(),
                x.abs().to_bits(),
                "{candidate}e{} is shorter than {text}",
                scale + 1
            );
        }
    }
}

/// The text `x` writes as, and the flonum that text reads back as.
fn written_flonum(heap: &mut Heap, symbols: &mut SymbolTable, x: f64) -> (String, f64) {
    let text = printed(heap, symbols, Value::Flonum(x), PrintMode::Write);
    let Value::Flonum(read) = read_sole(&text, heap, symbols).0 else {
        panic!("{text} reads back as another kind")
    };
    (text, read)
}

/// Asserts that `x` reads back from its written form: a finite `x` as
/// [`assert_shortest`] checks, an infinity to the same bits, a NaN as a NaN
/// with the same sign.
fn assert_reads_back(heap: &mut Heap, symbols: &mut SymbolTable, x: f64) {
    if x.is_finite() {
        assert_shortest(heap, symbols, x);
        return;
    }
    let (text, read) = written_flonum(heap, symbols, x);
    if x.is_nan() {
        assert!(read.is_nan(), "{text}");
    } else {
        assert_eq!(read.to_bits(), x.to_bits(), "{text}");
    }
}

#[test]
fn flonums_are_shortest_and_read_back() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    for (_, x) in named_flonums() {
        assert_reads_back(&mut heap, &mut symbols, x);
    }

    // xorshift64 from a fixed seed.
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut checked = 0;
    while checked < 10_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let x = f64::from_bits(state);
        if !x.is_nan() {
            assert_reads_back(&mut heap, &mut symbols, x);
            checked += 1;
        }
    }
}

#[test]
fn fixnums() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let cases = [
        ("i64::MIN", i64::MIN),
        ("i64::MAX", i64::MAX),
        ("0", 0),
        ("-1", -1),
    ];
    let lines = cases.map(|(name, n)| {
        let text = printed(&heap, &symbols, Value::Fixnum(n), PrintMode::Write);
        format!("{name} => {text}")
    });
    insta::assert_snapshot!(lines.join("\n"), @r"
    i64::MIN => -9223372036854775808
    i64::MAX => 9223372036854775807
    0 => 0
    -1 => -1
    ");
    for (_, n) in cases {
        round_trip(&mut heap, &mut symbols, Value::Fixnum(n), PrintMode::Write);
    }
}

#[test]
fn symbols() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let names = [
        "abc",
        "+",
        "-",
        "...",
        "->x",
        ".",
        "1+",
        "+inf.0",
        "+i",
        "a b",
        "a|b",
        "a\\b",
        "",
        "#foo",
        "λ",
        "café",
        "a\tb",
        "a\u{1}b",
        "a\"b",
        "a\u{200B}b",
        "a\u{3000}b",
    ];
    let values = names.map(|name| symbol(&mut symbols, name));
    let lines = values.map(|value| printed(&heap, &symbols, value, PrintMode::Write));
    insta::assert_snapshot!(lines.join("\n"), @r#"
    abc
    +
    -
    ...
    ->x
    |.|
    |1+|
    |+inf.0|
    |+i|
    |a b|
    |a\|b|
    |a\x5c;b|
    ||
    |#foo|
    |λ|
    |café|
    |a\tb|
    |a\x1;b|
    |a"b|
    |a\x200b;b|
    |a\x3000;b|
    "#);
    for value in values {
        round_trip(&mut heap, &mut symbols, value, PrintMode::Write);
    }
}

#[test]
fn strings() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let cases = [
        ("quote", "\""),
        ("backslash", "\\"),
        ("alarm", "\u{7}"),
        ("backspace", "\u{8}"),
        ("CR", "\r"),
        ("LF", "\n"),
        ("tab", "\t"),
        ("NUL", "\0"),
        ("U+0085", "\u{85}"),
        ("U+007F", "\u{7f}"),
        ("bar", "a|b"),
        ("letter", "é"),
        ("U+00A0", "a\u{A0}b"),
        ("U+00AD", "a\u{AD}b"),
        ("U+200B", "a\u{200B}b"),
        ("U+202E", "a\u{202E}b"),
        ("U+2028", "a\u{2028}b"),
        ("U+2029", "a\u{2029}b"),
        ("U+3000", "a\u{3000}b"),
        ("guillemet", "\u{AB}a\u{BB}"),
    ];
    let values = cases.map(|(_, text)| string(&mut heap, text));
    let lines: Vec<String> = cases
        .iter()
        .zip(values)
        .map(|(&(name, _), value)| {
            let text = printed(&heap, &symbols, value, PrintMode::Write);
            format!("{name} => {text}")
        })
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r#"
    quote => "\""
    backslash => "\\"
    alarm => "\a"
    backspace => "\b"
    CR => "\r"
    LF => "\n"
    tab => "\t"
    NUL => "\x0;"
    U+0085 => "\x85;"
    U+007F => "\x7f;"
    bar => "a|b"
    letter => "é"
    U+00A0 => "a\xa0;b"
    U+00AD => "a\xad;b"
    U+200B => "a\x200b;b"
    U+202E => "a\x202e;b"
    U+2028 => "a\x2028;b"
    U+2029 => "a\x2029;b"
    U+3000 => "a\x3000;b"
    guillemet => "«a»"
    "#);
    for value in values {
        round_trip(&mut heap, &mut symbols, value, PrintMode::Write);
    }
}

#[test]
fn characters() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let cases = [
        ("U+0007", '\u{7}'),
        ("U+0008", '\u{8}'),
        ("U+007F", '\u{7f}'),
        ("U+001B", '\u{1b}'),
        ("LF", '\n'),
        ("NUL", '\0'),
        ("CR", '\r'),
        ("space", ' '),
        ("tab", '\t'),
        ("a", 'a'),
        ("open", '('),
        ("U+0001", '\u{1}'),
        ("U+0085", '\u{85}'),
        ("é", 'é'),
        ("U+0301", '\u{301}'),
        ("U+00A0", '\u{A0}'),
        ("U+00AD", '\u{AD}'),
        ("U+200B", '\u{200B}'),
        ("U+202E", '\u{202E}'),
        ("U+2028", '\u{2028}'),
        ("U+2029", '\u{2029}'),
        ("U+3000", '\u{3000}'),
        ("«", '\u{AB}'),
    ];
    let lines = cases.map(|(name, c)| {
        let text = printed(&heap, &symbols, Value::Char(c), PrintMode::Write);
        format!("{name} => {text}")
    });
    insta::assert_snapshot!(lines.join("\n"), @r"
    U+0007 => #\alarm
    U+0008 => #\backspace
    U+007F => #\delete
    U+001B => #\escape
    LF => #\newline
    NUL => #\null
    CR => #\return
    space => #\space
    tab => #\tab
    a => #\a
    open => #\(
    U+0001 => #\x1
    U+0085 => #\x85
    é => #\é
    U+0301 => #\́
    U+00A0 => #\xa0
    U+00AD => #\xad
    U+200B => #\x200b
    U+202E => #\x202e
    U+2028 => #\x2028
    U+2029 => #\x2029
    U+3000 => #\x3000
    « => #\«
    ");
    for (_, c) in cases {
        round_trip(&mut heap, &mut symbols, Value::Char(c), PrintMode::Write);
    }
}

#[test]
fn layout() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let dotted = Value::Pair(heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2)));
    let two = Value::Pair(heap.alloc_pair(Value::Fixnum(2), Value::Fixnum(3)));
    let improper = Value::Pair(heap.alloc_pair(Value::Fixnum(1), two));
    let empty_vector = Value::Vector(heap.alloc_vector(Vec::new()));
    let inner_vector = Value::Vector(heap.alloc_vector(vec![Value::Fixnum(2)]));
    let nested_vector = Value::Vector(heap.alloc_vector(vec![Value::Fixnum(1), inner_vector]));
    let empty_bytes = Value::Bytevector(heap.alloc_bytevector(Vec::new()));
    let bytes = Value::Bytevector(heap.alloc_bytevector(vec![0, 255]));
    let x = symbol(&mut symbols, "x");
    let quote_forms = [
        Symbol::QUOTE,
        Symbol::QUASIQUOTE,
        Symbol::UNQUOTE,
        Symbol::UNQUOTE_SPLICING,
    ]
    .map(|head| lists::from_slice(&mut heap, &[Value::Symbol(head), x]));
    let mut values = vec![
        Value::EmptyList,
        dotted,
        improper,
        empty_vector,
        nested_vector,
        empty_bytes,
        bytes,
        Value::Bool(true),
        Value::Bool(false),
        Value::Unspecified,
        Value::Eof,
    ];
    values.extend(quote_forms);

    let lines: Vec<String> = values
        .iter()
        .map(|&value| printed(&heap, &symbols, value, PrintMode::Write))
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    ()
    (1 . 2)
    (1 2 . 3)
    #()
    #(1 #(2))
    #u8()
    #u8(0 255)
    #t
    #f
    #<unspecified>
    #<eof>
    (quote x)
    (quasiquote x)
    (unquote x)
    (unquote-splicing x)
    ");
}

#[test]
fn write_and_write_shared_read_back() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let shared = lists::from_slice(&mut heap, &[Value::Fixnum(7), Value::Fixnum(8)]);
    let vector = heap.alloc_vector(vec![Value::EmptyList]);
    let through_vector = heap.alloc_pair(Value::Fixnum(1), Value::Vector(vector));
    heap.init_vector_set(vector, 0, Value::Pair(through_vector));
    let name = symbol(&mut symbols, "odd sym");
    let text = string(&mut heap, "a \"b\"\n");
    let bytes = Value::Bytevector(heap.alloc_bytevector(vec![1, 2, 3]));
    let value = lists::from_slice(
        &mut heap,
        &[
            Value::Fixnum(-42),
            Value::Flonum(-0.0),
            Value::Flonum(6.02e23),
            Value::Char('\n'),
            Value::Bool(false),
            Value::EmptyList,
            name,
            text,
            bytes,
            shared,
            Value::Vector(vector),
            shared,
        ],
    );

    round_trip(&mut heap, &mut symbols, value, PrintMode::Write);
    let correspondence = round_trip(&mut heap, &mut symbols, value, PrintMode::WriteShared);
    assert_one_to_one(&correspondence);
}

#[test]
fn deep_values_print_in_constant_stack() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let in_car = car_chain(&mut heap, MILLION);
    let long = lists::from_slice(&mut heap, &vec![Value::Fixnum(0); MILLION]);
    let in_vector = vector_chain(&mut heap, MILLION);

    for value in [in_car, long, in_vector] {
        let written = printed(&heap, &symbols, value, PrintMode::Write);
        for mode in MODES {
            assert!(printed(&heap, &symbols, value, mode) == written, "{mode:?}");
        }
        round_trip(&mut heap, &mut symbols, value, PrintMode::Write);
    }
}

#[test]
fn records_print_with_their_type_name() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define-record-type <pare> (kons x y) pare? (x kar set-kar!) (y kdr))",
    );
    let values = ["(kons 1 2)", "<pare>", "kar"].map(|source| eval(&mut interpreter, source));
    let lines: Vec<String> = [PrintMode::Write, PrintMode::Display]
        .into_iter()
        .flat_map(|mode| {
            values.map(|value| printed(interpreter.heap(), interpreter.symbols(), value, mode))
        })
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    #<record <pare>>
    #<record-type <pare>>
    #<procedure kar>
    #<record <pare>>
    #<record-type <pare>>
    #<procedure kar>
    ");
}

#[test]
fn error_objects_print_their_message() {
    let mut interpreter = Interpreter::new();
    let boom = caught(&mut interpreter, "(error \"BOOM!\" 1)");
    let _boom = interpreter.root(boom);
    let quoted = caught(&mut interpreter, r#"(error "say \"hi\"")"#);
    let _quoted = interpreter.root(quoted);
    let symbol = caught(&mut interpreter, "(error 'oops 1)");
    let lines: Vec<String> = [PrintMode::Write, PrintMode::Display]
        .into_iter()
        .flat_map(|mode| {
            [boom, quoted, symbol]
                .map(|value| printed(interpreter.heap(), interpreter.symbols(), value, mode))
        })
        .collect();
    insta::assert_snapshot!(lines.join("\n"), @r#"
    #<error-object "BOOM!">
    #<error-object "say \"hi\"">
    #<error-object>
    #<error-object "BOOM!">
    #<error-object "say \"hi\"">
    #<error-object>
    "#);
}

#[test]
fn a_promise_prints_as_a_promise() {
    let mut interpreter = Interpreter::new();
    let promises = eval(&mut interpreter, "(list (delay 1) (make-promise 1))");
    let lines: Vec<String> = [PrintMode::Write, PrintMode::Display]
        .map(|mode| printed(interpreter.heap(), interpreter.symbols(), promises, mode))
        .into();
    insta::assert_snapshot!(lines.join("\n"), @r"
    (#<promise> #<promise>)
    (#<promise> #<promise>)
    ");
}

#[test]
fn an_environment_prints_as_an_opaque_object() {
    let mut heap = Heap::default();
    let symbols = SymbolTable::default();
    let environment = Value::Environment(heap.alloc_environment(Environment::standard([])));
    let lines: Vec<String> = [PrintMode::Write, PrintMode::Display]
        .map(|mode| printed(&heap, &symbols, environment, mode))
        .into();
    insta::assert_snapshot!(lines.join("\n"), @r"
    #<environment>
    #<environment>
    ");
}

#[test]
fn a_parameter_prints_without_a_name() {
    let mut interpreter = Interpreter::new();
    let parameter = eval(&mut interpreter, "(make-parameter 1)");
    let text = printed(
        interpreter.heap(),
        interpreter.symbols(),
        parameter,
        PrintMode::Write,
    );
    insta::assert_snapshot!(text, @"#<procedure>");
}

#[test]
fn an_escape_procedure_prints_without_a_name() {
    let mut interpreter = Interpreter::new();
    let escape = eval(&mut interpreter, "(call/cc (lambda (k) k))");
    let text = printed(
        interpreter.heap(),
        interpreter.symbols(),
        escape,
        PrintMode::Write,
    );
    insta::assert_snapshot!(text, @"#<procedure>");
}
