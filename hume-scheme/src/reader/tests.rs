use super::*;
use crate::printer::{PrintMode, print};
use crate::testing::{MILLION, as_pair, as_vector, nth, read_sole};

/// A read value as a plain Rust tree, built without the reader.
#[derive(Debug, PartialEq)]
enum Tree {
    Exact(i64),
    Inexact(Bits),
    Bool(bool),
    Char(char),
    String(String),
    Bytevector(Vec<u8>),
    Symbol(String),
    Keyword(String),
    Nil,
    Pair(Box<Tree>, Box<Tree>),
    Vector(Vec<Tree>),
}

/// A flonum that equals another only with the same bits, so signed zeros and
/// NaNs compare by their representation.
#[derive(Debug)]
struct Bits(f64);

impl PartialEq for Bits {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

fn exact(value: i64) -> Tree {
    Tree::Exact(value)
}

fn inexact(value: f64) -> Tree {
    Tree::Inexact(Bits(value))
}

fn string(text: &str) -> Tree {
    Tree::String(text.to_owned())
}

fn bytes<const N: usize>(bytes: [u8; N]) -> Tree {
    Tree::Bytevector(bytes.into())
}

fn sym(name: &str) -> Tree {
    Tree::Symbol(name.to_owned())
}

fn keyword(name: &str) -> Tree {
    Tree::Keyword(name.to_owned())
}

fn list<const N: usize>(elements: [Tree; N]) -> Tree {
    dotted(elements, Tree::Nil)
}

fn dotted<const N: usize>(elements: [Tree; N], tail: Tree) -> Tree {
    elements.into_iter().rev().fold(tail, |rest, element| {
        Tree::Pair(Box::new(element), Box::new(rest))
    })
}

fn vector<const N: usize>(elements: [Tree; N]) -> Tree {
    Tree::Vector(elements.into())
}

fn mirror(heap: &Heap, value: Value) -> Tree {
    match value {
        Value::Fixnum(value) => Tree::Exact(value),
        Value::Flonum(value) => Tree::Inexact(Bits(value)),
        Value::Bool(value) => Tree::Bool(value),
        Value::Char(value) => Tree::Char(value),
        Value::String(string) => Tree::String(heap.string(string).to_str().into_owned()),
        Value::Bytevector(bytes) => Tree::Bytevector(heap.bytevector(bytes).to_vec()),
        Value::Symbol(symbol) => Tree::Symbol(heap.symbol_name(symbol).to_owned()),
        Value::Keyword(symbol) => Tree::Keyword(heap.symbol_name(symbol).to_owned()),
        Value::EmptyList => Tree::Nil,
        Value::Pair(pair) => Tree::Pair(
            Box::new(mirror(heap, heap.car(pair))),
            Box::new(mirror(heap, heap.cdr(pair))),
        ),
        Value::Vector(vector) => Tree::Vector(
            heap.vector(vector)
                .iter()
                .map(|&element| mirror(heap, element))
                .collect(),
        ),
        Value::Unspecified
        | Value::Eof
        | Value::Native(_)
        | Value::Closure(_)
        | Value::Record(_)
        | Value::RecordType(_)
        | Value::Opaque(_)
        | Value::ErrorObject(_)
        | Value::Promise(_)
        | Value::Comparator(_)
        | Value::Mapping(_)
        | Value::Hashmap(_)
        | Value::Set(_)
        | Value::Bag(_)
        | Value::Environment(_)
        | Value::Port(_)
        | Value::Box(_) => {
            panic!("unexpected value {value:?}")
        }
    }
}

/// Every datum `source` holds, in order. Panics on a read error.
fn read_all(source: &str) -> Vec<Tree> {
    let mut heap = Heap::default();
    let mut reader = Reader::new(source);
    let mut trees = Vec::new();
    while let Some((value, _)) = reader
        .read(&mut heap)
        .unwrap_or_else(|error| panic!("{source:?}: {error:?}"))
    {
        trees.push(mirror(&heap, value));
    }
    trees
}

/// The one datum `source` holds.
fn read_one(source: &str) -> Tree {
    let mut trees = read_all(source);
    assert_eq!(trees.len(), 1, "{source:?}");
    trees.remove(0)
}

/// The first error reading `source` meets.
fn read_error(source: &str) -> ReadError {
    let mut heap = Heap::default();
    let mut reader = Reader::new(source);
    loop {
        match reader.read(&mut heap) {
            Ok(Some(_)) => {}
            Ok(None) => panic!("{source:?} read without an error"),
            Err(error) => return error,
        }
    }
}

fn assert_errors(cases: &[(&str, ReadErrorKind, usize)]) {
    for &(source, kind, offset) in cases {
        assert_eq!(read_error(source), kind.at(offset), "{source:?}");
    }
}

/// Reads the only datum of `source` and returns it with its heap, symbol
/// table and reader.
fn read_value(source: &str) -> (Heap, SpanTable, Value) {
    let mut heap = Heap::default();
    let (value, spans) = read_sole(source, &mut heap);
    (heap, spans, value)
}

#[test]
fn reads_datums_in_order_then_end_of_input() {
    assert_eq!(
        read_all("1 (a b) \"s\""),
        [exact(1), list([sym("a"), sym("b")]), string("s")]
    );
    for source in ["", "  \n\t", "; c\n", "#| c |#", "#; 1"] {
        assert_eq!(read_all(source), [], "{source:?}");
    }
}

#[test]
fn reads_lists_vectors_abbreviations_and_booleans() {
    assert_eq!(read_one("(a . b)"), dotted([sym("a")], sym("b")));
    assert_eq!(
        read_one("(a b . c)"),
        dotted([sym("a"), sym("b")], sym("c"))
    );
    assert_eq!(read_one("()"), Tree::Nil);
    assert_eq!(
        read_one("#(1 #(2))"),
        vector([exact(1), vector([exact(2)])])
    );
    assert_eq!(read_one("'x"), list([sym("quote"), sym("x")]));
    assert_eq!(
        read_one("`(a ,b ,@c)"),
        list([
            sym("quasiquote"),
            list([
                sym("a"),
                list([sym("unquote"), sym("b")]),
                list([sym("unquote-splicing"), sym("c")]),
            ]),
        ])
    );
    assert_eq!(
        read_all("#t #f #true #false #T"),
        [
            Tree::Bool(true),
            Tree::Bool(false),
            Tree::Bool(true),
            Tree::Bool(false),
            Tree::Bool(true),
        ]
    );
}

#[test]
fn reads_identifiers_and_peculiar_identifiers() {
    assert_eq!(
        read_all("+ - ... ->x .foo .."),
        [
            sym("+"),
            sym("-"),
            sym("..."),
            sym("->x"),
            sym(".foo"),
            sym("..")
        ]
    );
    assert_errors(&[
        ("@x", ReadErrorKind::InvalidIdentifier, 0),
        ("a'b", ReadErrorKind::InvalidIdentifier, 0),
    ]);
}

#[test]
fn non_ascii_identifier_characters_follow_their_general_category() {
    assert_eq!(
        read_all("\u{3BB} a\u{664} \u{E9}t\u{E9} a\u{301} \u{301}a a\u{200D}b"),
        [
            sym("\u{3BB}"),
            sym("a\u{664}"),
            sym("\u{E9}t\u{E9}"),
            sym("a\u{301}"),
            sym("\u{301}a"),
            sym("a\u{200D}b"),
        ]
    );
    assert_errors(&[
        ("\u{664}a", ReadErrorKind::InvalidIdentifier, 0),
        ("+\u{664}", ReadErrorKind::InvalidIdentifier, 0),
        ("\u{903}", ReadErrorKind::InvalidIdentifier, 0),
        ("\u{20DD}", ReadErrorKind::InvalidIdentifier, 0),
        ("a\u{A0}b", ReadErrorKind::InvalidIdentifier, 0),
        ("a\u{2028}", ReadErrorKind::InvalidIdentifier, 0),
        ("\u{FEFF}(a)", ReadErrorKind::InvalidIdentifier, 0),
        ("\u{AB}a\u{BB}", ReadErrorKind::InvalidIdentifier, 0),
        ("a\u{378}", ReadErrorKind::InvalidIdentifier, 0),
    ]);
    assert_eq!(
        read_all("|\u{AB}\u{A0}| \"\u{FEFF}\" #\\\u{A0}"),
        [
            sym("\u{AB}\u{A0}"),
            string("\u{FEFF}"),
            Tree::Char('\u{A0}')
        ]
    );
}

#[test]
fn an_infnan_followed_by_no_number_syntax_is_an_identifier() {
    assert_eq!(
        read_all(
            "+inf.0x -nan.0foo +inf.0abc +inf.0+x +inf.0ix -INF.0Q +inf.0+1e- +inf.0@ -nan.0+"
        ),
        [
            sym("+inf.0x"),
            sym("-nan.0foo"),
            sym("+inf.0abc"),
            sym("+inf.0+x"),
            sym("+inf.0ix"),
            sym("-INF.0Q"),
            sym("+inf.0+1e-"),
            sym("+inf.0@"),
            sym("-nan.0+"),
        ]
    );
}

#[test]
fn structure_errors_report_kind_and_offset() {
    assert_errors(&[
        ("( . a)", ReadErrorKind::UnexpectedDot, 2),
        ("(a .)", ReadErrorKind::MissingDatum, 3),
        ("(a . b c)", ReadErrorKind::DatumAfterTail, 7),
        (")", ReadErrorKind::UnexpectedClose(Bracket::Parenthesis), 0),
        ("(a", ReadErrorKind::Unterminated(Construct::List), 0),
        ("((a", ReadErrorKind::Unterminated(Construct::List), 1),
        ("#(a", ReadErrorKind::Unterminated(Construct::Vector), 0),
        ("(')", ReadErrorKind::MissingDatum, 1),
        ("(a #;)", ReadErrorKind::MissingDatum, 3),
        ("#(a . b)", ReadErrorKind::UnexpectedDot, 4),
        ("{a}", ReadErrorKind::ReservedCharacter, 0),
        ("#t1", ReadErrorKind::UnknownHashSyntax, 0),
        ("#q", ReadErrorKind::UnknownHashSyntax, 0),
        ("1+", ReadErrorKind::InvalidNumber, 0),
        (
            "(a #| b",
            ReadErrorKind::Unterminated(Construct::BlockComment),
            3,
        ),
    ]);
}

#[test]
fn square_brackets_read_as_parentheses() {
    assert_eq!(read_one("[a b]"), list([sym("a"), sym("b")]));
    assert_eq!(read_one("[]"), Tree::Nil);
    assert_eq!(read_one("[a . b]"), dotted([sym("a")], sym("b")));
    assert_eq!(
        read_one("(let ([x 1] [y 2]) x)"),
        list([
            sym("let"),
            list([list([sym("x"), exact(1)]), list([sym("y"), exact(2)])]),
            sym("x"),
        ])
    );
    assert_eq!(read_one("'[a]"), list([sym("quote"), list([sym("a")])]));
    assert_eq!(read_one("#(a [b])"), vector([sym("a"), list([sym("b")])]));
    assert_eq!(
        read_one("(a[b]c)"),
        list([sym("a"), list([sym("b")]), sym("c")])
    );
    assert_eq!(
        read_all("[1] [#t] [#\\a] [#:k] [\"s\"] [#\\[ #\\]]"),
        [
            list([exact(1)]),
            list([Tree::Bool(true)]),
            list([Tree::Char('a')]),
            list([keyword("k")]),
            list([string("s")]),
            list([Tree::Char('['), Tree::Char(']')]),
        ]
    );

    let (heap, _, list) = read_value("#0=[a . #0#]");
    assert_eq!(as_pair(cdr_of(&heap, list)), as_pair(list));
}

#[test]
fn a_list_closes_with_the_bracket_that_opened_it() {
    assert_errors(&[
        ("(a]", ReadErrorKind::MismatchedClose(Bracket::Square), 2),
        (
            "[a)",
            ReadErrorKind::MismatchedClose(Bracket::Parenthesis),
            2,
        ),
        ("#(a]", ReadErrorKind::MismatchedClose(Bracket::Square), 3),
        ("#u8(1]", ReadErrorKind::MismatchedClose(Bracket::Square), 5),
        (
            "[a . )",
            ReadErrorKind::MismatchedClose(Bracket::Parenthesis),
            5,
        ),
        ("]", ReadErrorKind::UnexpectedClose(Bracket::Square), 0),
        ("[a", ReadErrorKind::Unterminated(Construct::List), 0),
        ("[a . ]", ReadErrorKind::MissingDatum, 3),
        ("[']", ReadErrorKind::MissingDatum, 1),
        ("#u8(1 [", ReadErrorKind::NotAByte, 6),
        ("#[a]", ReadErrorKind::UnknownHashSyntax, 0),
        ("#u8[1]", ReadErrorKind::UnknownHashSyntax, 0),
    ]);
}

#[test]
fn braces_stay_reserved() {
    assert_errors(&[
        ("}", ReadErrorKind::ReservedCharacter, 0),
        ("(a {", ReadErrorKind::ReservedCharacter, 3),
        ("a{b", ReadErrorKind::InvalidIdentifier, 0),
    ]);
}

#[test]
fn block_comments_nest() {
    assert_eq!(read_one("#| a #| nested |# b |# 1"), exact(1));
    assert_errors(&[
        (
            "#| #| |#",
            ReadErrorKind::Unterminated(Construct::BlockComment),
            0,
        ),
        (
            "#| a #| b",
            ReadErrorKind::Unterminated(Construct::BlockComment),
            5,
        ),
    ]);
}

#[test]
fn datum_comments_skip_one_datum() {
    assert_eq!(read_one("(a #;b c)"), list([sym("a"), sym("c")]));
    assert_eq!(read_one("(a #;b)"), list([sym("a")]));
    assert_eq!(read_one("(a . #;b c)"), dotted([sym("a")], sym("c")));
    assert_eq!(read_one("#;#;1 2 3"), exact(3));
    assert_errors(&[("#;", ReadErrorKind::MissingDatum, 0)]);
}

#[test]
fn reads_numbers_in_every_radix_and_exactness() {
    let cases = [
        ("#x-ff", exact(-255)),
        ("#b101", exact(5)),
        ("#o17", exact(15)),
        ("#X1A", exact(26)),
        ("#e#x10", exact(16)),
        ("#x#e10", exact(16)),
        ("#x1e", exact(30)),
        ("#e1e3", exact(1000)),
        ("#e1.1e1", exact(11)),
        ("1e3", inexact(1000.0)),
        (".5", inexact(0.5)),
        ("5.", inexact(5.0)),
        ("#i3", inexact(3.0)),
        ("#i#x10", inexact(16.0)),
        ("-0.0", inexact(-0.0)),
        ("#e1.0", exact(1)),
        ("#e0.0", exact(0)),
        ("#e1.00000000000000000000", exact(1)),
        ("#e100000000000000000000e-10", exact(10_000_000_000)),
    ];
    for (source, expected) in cases {
        assert_eq!(read_one(source), expected, "{source:?}");
    }
}

#[test]
fn reads_infinities_and_signed_nans() {
    let Tree::Vector(elements) = read_one("#(+inf.0 -inf.0 +nan.0 -nan.0)") else {
        panic!("a vector reads as a vector");
    };
    let flonums: Vec<f64> = elements
        .into_iter()
        .map(|element| match element {
            Tree::Inexact(Bits(value)) => value,
            other => panic!("{other:?} is not a flonum"),
        })
        .collect();
    let [infinity, negative_infinity, nan, negative_nan] = flonums[..] else {
        panic!("four flonums read");
    };
    assert_eq!(infinity, f64::INFINITY);
    assert_eq!(negative_infinity, f64::NEG_INFINITY);
    assert!(nan.is_nan());
    assert!(!nan.is_sign_negative());
    assert!(negative_nan.is_nan());
    assert!(negative_nan.is_sign_negative());
}

/// The flonum `source` reads as.
fn read_flonum(source: &str) -> f64 {
    match read_one(source) {
        Tree::Inexact(Bits(value)) => value,
        other => panic!("{source:?} reads as {other:?}"),
    }
}

/// The decimal digits of `2^power`, most significant first, by repeated
/// doubling.
fn power_of_two_digits(power: u32) -> String {
    let mut digits = vec![1u8];
    for _ in 0..power {
        let mut carry = 0;
        for digit in &mut digits {
            let doubled = *digit * 2 + carry;
            *digit = doubled % 10;
            carry = doubled / 10;
        }
        if carry > 0 {
            digits.push(carry);
        }
    }
    digits
        .iter()
        .rev()
        .map(|&digit| char::from(b'0' + digit))
        .collect()
}

#[test]
fn ratio_parts_past_f64_max_keep_their_value() {
    let zeros = |count| "0".repeat(count);
    let f64_max_digits = format!("{:.0}", f64::MAX);
    assert_eq!(f64_max_digits.len(), 309);
    for (source, expected) in [
        (format!("#b#i1/1{}", zeros(1074)), f64::from_bits(1)),
        (format!("#x#i1/1{}", zeros(256)), f64::from_bits(1 << 50)),
        (format!("#b#i1/1{}", zeros(3000)), 0.0),
        (format!("#b#i1{}/1{}", zeros(1100), zeros(1099)), 2.0),
        (format!("#i{f64_max_digits}"), f64::MAX),
        (format!("#i#b1{}11", zeros(52)), 18_014_398_509_481_988.0),
        (
            format!("#i#b1{}1{}1", zeros(52), zeros(11)),
            36_893_488_147_419_111_424.0,
        ),
    ] {
        assert_eq!(read_one(&source), inexact(expected), "{source:?}");
    }
    // Each part rounds, then the quotient and its scaling, half an ulp each.
    for (source, near) in [
        (format!("#i1{}/1{}", zeros(400), zeros(399)), 10.0),
        (
            format!(
                "#i{}/{}",
                power_of_two_digits(1100),
                power_of_two_digits(1099)
            ),
            2.0,
        ),
    ] {
        let value = read_flonum(&source);
        let ulps = value.to_bits().abs_diff(f64::to_bits(near));
        assert!(ulps <= 4, "{source:?} reads as {value}");
    }
}

#[test]
fn ratios_of_u64_parts_round_once() {
    // Each value is the quotient rounded once, computed with exact rationals.
    for (source, expected) in [
        ("1740410960734034221/501", 3_473_874_173_121_825.0),
        ("-17574817022551298708/298", -5.897_589_604_882_986_4e16),
        (
            "5258986265376043509/7408596316092197599",
            0.709_849_213_130_024_4,
        ),
        (
            "#i5258986265376043509/7408596316092197599",
            0.709_849_213_130_024_4,
        ),
    ] {
        assert_eq!(read_one(source), inexact(expected), "{source:?}");
    }
}

#[test]
fn inexact_integers_round_once_at_the_overflow_threshold() {
    // 2^1024 - 2^970, halfway between f64::MAX and 2^1024, rounds to the even
    // 2^1024, past f64::MAX.
    let halfway = "179769313486231580793728971405303415079934132710037826936173778980444968292764750946649017977587207096330286416692887910946555547851940402630657488671505820681908902000708383676273854845817711531764475730270069855571366959622842914819860834936475292719074168444365510704342711559699508093042880177904174497792";
    let below = format!("{}1", &halfway[..halfway.len() - 1]);
    assert_eq!(read_one(&format!("#i{halfway}")), inexact(f64::INFINITY));
    assert_eq!(read_one(&format!("#i{below}")), inexact(f64::MAX));
}

#[test]
fn number_errors_and_exact_limits() {
    let mut cases = Vec::new();
    for source in [
        "#x1.5",
        "#e#i1",
        "#x#x1",
        "1+2i",
        "+i",
        "#e+inf.0",
        "1/0",
        "#i1/0",
        "+inf.0i",
        "-nan.0+2i",
        "+inf.0-inf.0i",
        "+inf.0+i",
        "+inf.0@1",
        "+inf.0@-nan.0",
        "+inf.0@1/0",
        "+inf.0+1e-2i",
        "+inf.0+inf.0i",
        "-nan.0@+inf.0",
        "#x1e+2i",
        "-i",
    ] {
        cases.push((source, ReadErrorKind::InvalidNumber, 0));
    }
    for source in [
        "#e1e400",
        "#e1e9999999999",
        "9223372036854775808",
        "#e9223372036854775808.0",
        "0/18446744073709551616",
        "18446744073709551617/2",
        "-36893488147419103232/8",
    ] {
        cases.push((source, ReadErrorKind::UnrepresentableExact, 0));
    }
    assert_errors(&cases);

    let reads = [
        ("9223372036854775807", exact(i64::MAX)),
        ("-9223372036854775808", exact(i64::MIN)),
        ("#i9223372036854775808", inexact(2f64.powi(63))),
        ("4/2", exact(2)),
        ("#x10/2", exact(8)),
        ("#i1/2", inexact(0.5)),
        ("-6/3", exact(-2)),
        ("1/2", inexact(0.5)),
        ("-1/2", inexact(-0.5)),
        ("#e1/3", inexact(1.0 / 3.0)),
        ("#x1/3", inexact(1.0 / 3.0)),
        ("#e1.5", inexact(1.5)),
        ("#e-12.5e-1", inexact(-1.25)),
        (
            "#e123456789012345678901e-1",
            inexact(12_345_678_901_234_567_890.1),
        ),
    ];
    for (source, expected) in reads {
        assert_eq!(read_one(source), expected, "{source:?}");
    }
}

#[test]
fn an_error_stops_the_reader() {
    let mut heap = Heap::default();
    let mut reader = Reader::new(") 1");
    let expected = ReadErrorKind::UnexpectedClose(Bracket::Parenthesis).at(0);
    assert_eq!(reader.read(&mut heap).err(), Some(expected));
    assert_eq!(reader.read(&mut heap).err(), Some(expected));
}

/// Walks `depth` levels of one-element containers down from `value`,
/// returning what the innermost one holds. `element` gives a container's
/// only element, or `None` when `value` is not such a container.
fn descend(
    heap: &Heap,
    mut value: Value,
    depth: usize,
    element: impl Fn(&Heap, Value) -> Option<Value>,
) -> Value {
    for level in 0..depth {
        value = element(heap, value)
            .unwrap_or_else(|| panic!("level {level} is not a one-element container"));
    }
    value
}

fn only_list_element(heap: &Heap, value: Value) -> Option<Value> {
    let Value::Pair(pair) = value else {
        return None;
    };
    matches!(heap.cdr(pair), Value::EmptyList).then(|| heap.car(pair))
}

#[test]
fn reads_a_million_deep_nest_and_a_million_element_list() {
    let lists = "(".repeat(MILLION) + &")".repeat(MILLION);
    let (heap, _, value) = read_value(&lists);
    let innermost = descend(&heap, value, MILLION - 1, only_list_element);
    assert!(matches!(innermost, Value::EmptyList));

    let vectors = "#(".repeat(MILLION) + &")".repeat(MILLION);
    let (heap, _, value) = read_value(&vectors);
    let innermost = descend(&heap, value, MILLION - 1, |heap, value| match value {
        Value::Vector(vector) => match heap.vector(vector) {
            &[element] => Some(element),
            _ => None,
        },
        _ => None,
    });
    assert!(heap.vector(as_vector(innermost)).is_empty());

    let quotes = "'".repeat(MILLION) + "x";
    let (heap, _, value) = read_value(&quotes);
    let innermost = descend(&heap, value, MILLION, |heap, value| {
        let Value::Pair(pair) = value else {
            return None;
        };
        let Value::Symbol(head) = heap.car(pair) else {
            return None;
        };
        if heap.symbol_name(head) != "quote" {
            return None;
        }
        only_list_element(heap, heap.cdr(pair))
    });
    assert_eq!(mirror(&heap, innermost), sym("x"));

    let long = "(".to_owned() + &"0 ".repeat(MILLION) + ")";
    let (heap, _, mut value) = read_value(&long);
    let mut length = 0;
    while let Value::Pair(pair) = value {
        assert!(matches!(heap.car(pair), Value::Fixnum(0)));
        length += 1;
        value = heap.cdr(pair);
    }
    assert!(matches!(value, Value::EmptyList));
    assert_eq!(length, MILLION);
}

#[test]
fn reads_vertical_line_identifiers() {
    assert_eq!(
        read_all(r"|foo bar| |a\x41;b| |\|| ||"),
        [sym("foo bar"), sym("aAb"), sym("|"), sym("")]
    );
    assert_eq!(read_one(r"|a\tb\n|"), sym("a\tb\n"));
    assert_eq!(read_all(r#"|a\\b| |\"|"#), [sym(r"a\b"), sym("\"")]);
    assert_errors(&[
        ("|a", ReadErrorKind::Unterminated(Construct::Identifier), 0),
        (r"|\q|", ReadErrorKind::UnknownEscape, 1),
        ("|a\\\nb|", ReadErrorKind::UnknownEscape, 2),
    ]);
}

#[test]
fn reads_characters() {
    assert_eq!(
        read_all(r"#\a #\( #\  #\space #\x #\x41 #\x3bb #\alarm #\null"),
        ['a', '(', ' ', ' ', 'x', 'A', '\u{3bb}', '\u{7}', '\0'].map(Tree::Char)
    );
    assert_eq!(read_one(r"#\X41"), Tree::Char('A'));
    assert_eq!(read_one(r"(#\a)"), list([Tree::Char('a')]));
    assert_eq!(read_one(r"(#\()"), list([Tree::Char('(')]));
    assert_eq!(
        read_one(r"(#\( #\))"),
        list([Tree::Char('('), Tree::Char(')')])
    );
    let names = [
        ("alarm", '\u{7}'),
        ("backspace", '\u{8}'),
        ("delete", '\u{7f}'),
        ("escape", '\u{1b}'),
        ("newline", '\n'),
        ("null", '\0'),
        ("return", '\r'),
        ("space", ' '),
        ("tab", '\t'),
    ];
    for (name, expected) in names {
        assert_eq!(
            read_one(&format!(r"#\{name}")),
            Tree::Char(expected),
            "{name}"
        );
    }
}

#[test]
fn character_errors() {
    assert_errors(&[
        (r"#\spaces", ReadErrorKind::UnknownCharacterName, 0),
        (r"#\xZZ", ReadErrorKind::UnknownCharacterName, 0),
        (r"#\xD800", ReadErrorKind::NotAScalarValue, 0),
        (r"#\x110000", ReadErrorKind::NotAScalarValue, 0),
        (r"#\", ReadErrorKind::UnknownHashSyntax, 0),
    ]);
}

#[test]
fn reads_string_escapes_and_line_continuations() {
    assert_eq!(read_one(r#""a\tb\x41;\\\"\|""#), string("a\tbA\\\"|"));
    assert_eq!(read_one("\"a\\   \n   b\""), string("ab"));
    assert_eq!(read_one("\"a\\\r\n\tb\""), string("ab"));
    assert_eq!(read_one(r#""\X41;""#), string("A"));
    assert_eq!(read_one(r#""\a\b\r\n""#), string("\u{7}\u{8}\r\n"));
    assert_eq!(read_one("\"a\r\nb\rc\""), string("a\nb\nc"));
    assert_eq!(read_one("\"\""), string(""));
}

#[test]
fn string_errors_report_the_escape_offset() {
    assert_errors(&[
        (r#""\q""#, ReadErrorKind::UnknownEscape, 1),
        (r#""\x41""#, ReadErrorKind::MalformedHexEscape, 1),
        (r#""\x;""#, ReadErrorKind::MalformedHexEscape, 1),
        (r#""\xD800;""#, ReadErrorKind::NotAScalarValue, 1),
        (r#""\x110000;""#, ReadErrorKind::NotAScalarValue, 1),
        ("\"a\\ b\"", ReadErrorKind::UnknownEscape, 2),
        ("\"abc", ReadErrorKind::Unterminated(Construct::String), 0),
        ("\"abc\\", ReadErrorKind::Unterminated(Construct::String), 0),
        ("\"\\x41", ReadErrorKind::Unterminated(Construct::String), 0),
        ("x \"abc", ReadErrorKind::Unterminated(Construct::String), 2),
        ("\"\u{3bb}\\q\"", ReadErrorKind::UnknownEscape, 3),
    ]);
}

#[test]
fn reads_bytevectors() {
    assert_eq!(read_one("#u8(0 255 #xff)"), bytes([0, 255, 255]));
    assert_eq!(read_one("#U8(1)"), bytes([1]));
    assert_eq!(read_one("#u8()"), bytes([]));
    assert_eq!(read_one("#u8(1 #;a ; c\n #| d |# 2)"), bytes([1, 2]));
    assert_eq!(read_one("#u8(1 #;(a \"s\") 2)"), bytes([1, 2]));
    assert_errors(&[
        ("#u8(256)", ReadErrorKind::NotAByte, 4),
        ("#u8(-1)", ReadErrorKind::NotAByte, 4),
        ("#u8(1.0)", ReadErrorKind::NotAByte, 4),
        ("#u8(a)", ReadErrorKind::NotAByte, 4),
        ("#u8(1 . 2)", ReadErrorKind::NotAByte, 6),
        ("#u8(\"s\")", ReadErrorKind::NotAByte, 4),
        (r"#u8(#\a)", ReadErrorKind::NotAByte, 4),
        ("#u8(#t)", ReadErrorKind::NotAByte, 4),
        ("#u8((1))", ReadErrorKind::NotAByte, 4),
        ("#u8(#(1))", ReadErrorKind::NotAByte, 4),
        ("#u8(#u8())", ReadErrorKind::NotAByte, 4),
        ("#u8('1)", ReadErrorKind::NotAByte, 4),
        ("#u8(1+)", ReadErrorKind::InvalidNumber, 4),
        (
            "#u8(1",
            ReadErrorKind::Unterminated(Construct::Bytevector),
            0,
        ),
        ("#u", ReadErrorKind::UnknownHashSyntax, 0),
        ("#u9(", ReadErrorKind::UnknownHashSyntax, 0),
    ]);
}

fn cdr_of(heap: &Heap, value: Value) -> Value {
    heap.cdr(as_pair(value))
}

fn car_of(heap: &Heap, value: Value) -> Value {
    heap.car(as_pair(value))
}

/// Forgetting the spans of a datum costs what the datum read, not the
/// largest datum before it.
#[test]
fn a_small_datum_after_a_large_one_has_a_small_span_table() {
    let mut heap = Heap::default();
    let source = format!("({}) (a) (b)", "x ".repeat(MILLION));
    let mut reader = Reader::new(&source);
    let (_, large) = next_datum(&mut reader, &mut heap);
    assert!(large.capacity() >= MILLION);
    next_datum(&mut reader, &mut heap);
    let (_, small) = next_datum(&mut reader, &mut heap);
    assert!(small.capacity() < 64, "{}", small.capacity());
}

#[test]
fn spans_are_half_open_byte_ranges() {
    let source = "(f x\n  (g y))";
    let (heap, spans, list) = read_value(source);
    assert_eq!(spans.get(list), Some(0..13));
    let tail = cdr_of(&heap, list);
    assert_eq!(spans.get(tail), Some(3..13));
    let inner = car_of(&heap, cdr_of(&heap, tail));
    assert_eq!(spans.get(inner), Some(7..12));

    let mut heap = Heap::default();
    let mut reader = Reader::new("\"\u{3bb}\" (a)");
    let (string, spans) = next_datum(&mut reader, &mut heap);
    assert_eq!(spans.get(string), Some(0..4));
    let (list, spans) = next_datum(&mut reader, &mut heap);
    assert_eq!(spans.get(list), Some(5..8));

    let (heap, spans, quoted) = read_value("'z");
    assert_eq!(spans.get(quoted), Some(0..2));
    assert_eq!(spans.get(cdr_of(&heap, quoted)), Some(1..2));

    let (_, spans, vector) = read_value("#(1)");
    assert_eq!(spans.get(vector), Some(0..4));

    let (_, spans, bytevector) = read_value("#u8(1)");
    assert_eq!(spans.get(bytevector), Some(0..6));

    let (heap, spans, list) = read_value("(a #;b c)");
    assert_eq!(spans.get(cdr_of(&heap, list)), Some(7..9));

    let (heap, spans, list) = read_value("(a b . c)");
    assert_eq!(spans.get(list), Some(0..9));
    assert_eq!(spans.get(cdr_of(&heap, list)), Some(3..9));

    let (heap, spans, list) = read_value("(1)");
    assert_eq!(spans.get(car_of(&heap, list)), None);
}

#[test]
fn an_abbreviation_inside_a_list_starts_its_pair_at_the_prefix() {
    let (heap, spans, list) = read_value("(a 'b)");
    let tail = cdr_of(&heap, list);
    assert_eq!(spans.get(tail), Some(3..6));
    let quoted = car_of(&heap, tail);
    assert_eq!(spans.get(quoted), Some(3..5));
}

/// The next datum `reader` reads, with its spans. Panics when there is none.
fn next_datum(reader: &mut Reader, heap: &mut Heap) -> (Value, SpanTable) {
    reader
        .read(heap)
        .expect("source reads")
        .expect("source holds a datum")
}

#[test]
fn a_span_table_holds_its_own_datums_spans() {
    let mut heap = Heap::default();
    let mut reader = Reader::new("(a) (b) #;(c) ");
    let (first, _) = next_datum(&mut reader, &mut heap);
    let (second, spans) = next_datum(&mut reader, &mut heap);
    assert_eq!(spans.get(first), None);
    assert_eq!(spans.get(second), Some(4..7));

    assert!(matches!(reader.read(&mut heap), Ok(None)));
    assert_eq!(spans.get(second), Some(4..7));
}

#[test]
fn a_reused_slot_reports_no_span() {
    let (mut heap, spans, list) = read_value("(a b)");
    assert_eq!(spans.get(list), Some(0..5));
    heap.collect([]);
    let fresh = Value::Pair(heap.alloc_pair(Value::EmptyList, Value::EmptyList));
    assert_eq!(spans.get(fresh), None);
}

#[test]
fn every_pair_of_a_million_element_list_has_its_span() {
    let source = "(".to_owned() + &"0 ".repeat(MILLION) + ")";
    let (heap, spans, mut value) = read_value(&source);
    let end = source.len();
    let mut index = 0;
    while let Value::Pair(pair) = value {
        let expected = if index == 0 {
            0..end
        } else {
            (1 + 2 * index)..end
        };
        assert_eq!(spans.get(value), Some(expected), "pair {index}");
        index += 1;
        value = heap.cdr(pair);
    }
    assert_eq!(index, MILLION);
    assert_eq!(spans.stats.records, MILLION);
}

#[test]
fn labels_share_and_close_cycles() {
    assert_eq!(read_one("#0=(a #;#0# b)"), list([sym("a"), sym("b")]));
    assert_eq!(read_one("(#;#0=a #0=b)"), list([sym("b")]));
    assert_eq!(read_one("(#;(#0=a) #;#0=b c)"), list([sym("c")]));

    let (heap, _, list) = read_value("#0=(a . #0#)");
    assert_eq!(as_pair(cdr_of(&heap, list)), as_pair(list));

    let (heap, _, value) = read_value("#0=#(a #0#)");
    let vector = as_vector(value);
    assert_eq!(as_vector(heap.vector(vector)[1]), vector);

    let (heap, _, list) = read_value("(#0=\"s\" #0#)");
    let (Value::String(first), Value::String(second)) = (nth(&heap, list, 0), nth(&heap, list, 1))
    else {
        panic!("the elements are not strings");
    };
    assert_eq!(first, second);
    assert_eq!(heap.string(first).to_str(), "s");

    let (heap, _, list) = read_value("(#1=(x) #1#)");
    assert_eq!(as_pair(nth(&heap, list, 0)), as_pair(nth(&heap, list, 1)));

    let (heap, _, list) = read_value("#0=(a '#0#)");
    let quoted = nth(&heap, list, 1);
    assert_eq!(as_pair(nth(&heap, quoted, 1)), as_pair(list));

    let (heap, _, list) = read_value("#1=(a #0=#1# #0#)");
    assert_eq!(as_pair(nth(&heap, list, 1)), as_pair(list));
    assert_eq!(as_pair(nth(&heap, list, 2)), as_pair(list));

    let (heap, _, list) = read_value("#1=(#0=#;(#0#) #1#)");
    assert_eq!(as_pair(nth(&heap, list, 0)), as_pair(list));
    assert!(matches!(cdr_of(&heap, list), Value::EmptyList));
}

#[test]
fn a_cycle_through_a_vector_and_a_pair_reads_back_as_written() {
    for source in ["#0=#(1 (2 . #0#))", "#0=(1 #(2 #0#))"] {
        let (heap, _, value) = read_value(source);
        let mut written = String::new();
        print(&heap, value, PrintMode::Write, &mut written, usize::MAX);
        assert_eq!(written, source);
    }
    let (heap, _, value) = read_value("#0=#(1 (2 . #0#))");
    let vector = as_vector(value);
    let pair = heap.vector(vector)[1];
    assert_eq!(as_vector(cdr_of(&heap, pair)), vector);
}

#[test]
fn label_errors() {
    assert_errors(&[
        ("#0#", ReadErrorKind::UndefinedLabel, 0),
        ("#0=#0#", ReadErrorKind::LabelReferencesItself, 3),
        ("#;#0=1 #0#", ReadErrorKind::UndefinedLabel, 7),
        ("(#;#0=a #0#)", ReadErrorKind::UndefinedLabel, 8),
        ("(#0=a #;#0=b)", ReadErrorKind::DuplicateLabel, 8),
        ("(#0=a #0=b)", ReadErrorKind::DuplicateLabel, 6),
        ("(#0=a #00=b)", ReadErrorKind::DuplicateLabel, 6),
        ("#0=(#u8(#0#))", ReadErrorKind::NotAByte, 8),
        ("(#0=1 #u8(#0#))", ReadErrorKind::NotAByte, 10),
        ("(#0=)", ReadErrorKind::MissingDatum, 1),
        ("#0=", ReadErrorKind::MissingDatum, 0),
        ("#12x", ReadErrorKind::UnknownHashSyntax, 0),
    ]);

    let mut heap = Heap::default();
    let mut reader = Reader::new("#0=1 #0#");
    let first = reader
        .read(&mut heap)
        .expect("first datum reads")
        .map(|(datum, _)| datum);
    assert!(matches!(first, Some(Value::Fixnum(1))), "{first:?}");
    assert_eq!(
        reader.read(&mut heap).err(),
        Some(ReadErrorKind::UndefinedLabel.at(5))
    );
}

#[test]
fn labelled_object_spans() {
    let (heap, spans, list) = read_value("(a #0=(x) #0#)");
    let tail = cdr_of(&heap, list);
    assert_eq!(spans.get(tail), Some(3..14));
    assert_eq!(spans.get(car_of(&heap, tail)), Some(6..9));
}

#[test]
fn label_resolution_writes_once_per_forward_reference() {
    const LENGTH: usize = 100_000;
    let references = [
        0, 1, 999, 10_000, 31_415, 50_000, 65_536, 77_777, 99_998, 99_999,
    ];
    let mut source = "#0=(".to_owned();
    for index in 0..LENGTH {
        source += if references.contains(&index) {
            "#0# "
        } else {
            "0 "
        };
    }
    source.push(')');
    let mut heap = Heap::default();
    let mut reader = Reader::new(&source);
    let (list, _) = next_datum(&mut reader, &mut heap);
    assert_eq!(reader.state.stats.label_accesses, references.len());

    let mut found = Vec::new();
    let mut rest = list;
    let mut index = 0;
    while let Value::Pair(pair) = rest {
        if let Value::Pair(element) = heap.car(pair) {
            assert_eq!(element, as_pair(list), "element {index}");
            found.push(index);
        }
        index += 1;
        rest = heap.cdr(pair);
    }
    assert_eq!(index, LENGTH);
    assert_eq!(found, references);
}

#[test]
fn keyword_objects_are_named_by_an_identifier() {
    assert_eq!(
        read_all("#:in-scope #:resolved? #:ok-exit-codes"),
        [
            keyword("in-scope"),
            keyword("resolved?"),
            keyword("ok-exit-codes")
        ]
    );
    assert_eq!(
        read_all("#:|a b| #:|ABC| #:|a\\x42;c| #:||"),
        [keyword("a b"), keyword("ABC"), keyword("aBc"), keyword("")]
    );
    assert_eq!(
        read_all("(#:a #:b)'#:c"),
        [
            list([keyword("a"), keyword("b")]),
            list([sym("quote"), keyword("c")])
        ]
    );
    assert_eq!(
        read_all("name: #:+ #:..."),
        [sym("name:"), keyword("+"), keyword("...")]
    );
}

#[test]
fn keyword_objects_fold_case_as_identifiers_do() {
    assert_eq!(
        read_all("#!fold-case #:ABC #:|ABC| #!no-fold-case #:ABC"),
        [keyword("abc"), keyword("ABC"), keyword("ABC")]
    );
}

#[test]
fn a_keyword_mark_without_an_identifier_is_an_error() {
    assert_errors(&[
        ("#:", ReadErrorKind::UnknownHashSyntax, 0),
        ("#:1", ReadErrorKind::UnknownHashSyntax, 0),
        ("#:(", ReadErrorKind::UnknownHashSyntax, 0),
        ("#: a", ReadErrorKind::UnknownHashSyntax, 0),
        ("#:.", ReadErrorKind::UnknownHashSyntax, 0),
        ("(a #:\"b\")", ReadErrorKind::UnknownHashSyntax, 3),
        (
            "#:|a",
            ReadErrorKind::Unterminated(Construct::Identifier),
            2,
        ),
        ("#u8(#:a)", ReadErrorKind::NotAByte, 4),
    ]);
}

#[test]
fn fold_case_directives() {
    assert_eq!(
        read_all(r"#!fold-case ABC #\SPACE #\A |Foo| #!no-fold-case ABC |Foo|"),
        [
            sym("abc"),
            Tree::Char(' '),
            Tree::Char('A'),
            sym("Foo"),
            sym("ABC"),
            sym("Foo"),
        ]
    );
    assert_eq!(
        read_all("#!fold-case STRASSE Straße ΣΑΣ"),
        [sym("strasse"), sym("strasse"), sym("σασ")]
    );
    assert_eq!(
        read_all("#!FOLD-CASE A #!No-Fold-Case A"),
        [sym("a"), sym("A")]
    );
    assert_eq!(read_all("#!fold-case"), []);
}

#[test]
fn fold_case_applies_to_identifiers_without_vertical_lines_and_character_names() {
    assert_eq!(
        read_all(r"#!fold-case (+AB -INF . Z)"),
        [dotted([sym("+ab"), sym("-inf")], sym("z"))]
    );
    assert_eq!(
        read_all(r"#!fold-case (#\NEWLINE #\X41 #\K #\x3A3 #\ß)"),
        [list([
            Tree::Char('\n'),
            Tree::Char('A'),
            Tree::Char('K'),
            Tree::Char('\u{3A3}'),
            Tree::Char('ß'),
        ])]
    );
    assert_eq!(
        read_all(r#"#!fold-case "ABC" 1E2 #T"#),
        [string("ABC"), inexact(100.0), Tree::Bool(true)]
    );
    assert_eq!(read_all("#u8(#!fold-case 1) A"), [bytes([1]), sym("a")]);
}

#[test]
fn fold_case_leaves_an_identifier_in_vertical_lines_as_written() {
    assert_eq!(
        read_all(r"#!fold-case '|ABC| 'ABC |Ab C| |A\x42;c| ||"),
        [
            list([sym("quote"), sym("ABC")]),
            list([sym("quote"), sym("abc")]),
            sym("Ab C"),
            sym("ABc"),
            sym(""),
        ]
    );
}

#[test]
fn a_fold_case_reader_folds_from_its_first_token() {
    let mut heap = Heap::default();
    let mut reader = Reader::new("ABC #!no-fold-case ABC").folding_case();
    let mut trees = Vec::new();
    while let Some((value, _)) = reader
        .read(&mut heap)
        .unwrap_or_else(|error| panic!("{error:?}"))
    {
        trees.push(mirror(&heap, value));
    }
    assert_eq!(trees, [sym("abc"), sym("ABC")]);
}

#[test]
fn the_fold_state_holds_across_reads_of_one_reader_only() {
    assert_eq!(read_all("#!fold-case A B"), [sym("a"), sym("b")]);
    assert_eq!(read_all("B"), [sym("B")]);
}

#[test]
fn unknown_directives_are_errors() {
    assert_errors(&[
        ("#!fold-casex", ReadErrorKind::UnknownDirective, 0),
        ("#!other", ReadErrorKind::UnknownDirective, 0),
        ("#!", ReadErrorKind::UnknownDirective, 0),
        ("a #!(", ReadErrorKind::UnknownDirective, 2),
    ]);
}

#[test]
fn every_read_error_kind_has_a_message() {
    let kinds = [
        ReadErrorKind::UnexpectedClose(Bracket::Parenthesis),
        ReadErrorKind::UnexpectedClose(Bracket::Square),
        ReadErrorKind::MismatchedClose(Bracket::Parenthesis),
        ReadErrorKind::MismatchedClose(Bracket::Square),
        ReadErrorKind::UnexpectedDot,
        ReadErrorKind::DatumAfterTail,
        ReadErrorKind::MissingDatum,
        ReadErrorKind::Unterminated(Construct::List),
        ReadErrorKind::Unterminated(Construct::Vector),
        ReadErrorKind::Unterminated(Construct::Bytevector),
        ReadErrorKind::Unterminated(Construct::String),
        ReadErrorKind::Unterminated(Construct::Identifier),
        ReadErrorKind::Unterminated(Construct::BlockComment),
        ReadErrorKind::ReservedCharacter,
        ReadErrorKind::UnknownHashSyntax,
        ReadErrorKind::InvalidIdentifier,
        ReadErrorKind::InvalidNumber,
        ReadErrorKind::UnrepresentableExact,
        ReadErrorKind::UnknownEscape,
        ReadErrorKind::MalformedHexEscape,
        ReadErrorKind::NotAScalarValue,
        ReadErrorKind::UnknownCharacterName,
        ReadErrorKind::NotAByte,
        ReadErrorKind::UnknownDirective,
        ReadErrorKind::UndefinedLabel,
        ReadErrorKind::LabelReferencesItself,
        ReadErrorKind::DuplicateLabel,
    ];
    let lines: Vec<String> = kinds.iter().map(ReadErrorKind::to_string).collect();
    insta::assert_snapshot!(lines.join("\n"), @r"
    unexpected closing parenthesis
    unexpected closing bracket
    mismatched closing parenthesis
    mismatched closing bracket
    unexpected dot
    datum after a dotted tail
    missing datum
    unterminated list
    unterminated vector
    unterminated bytevector
    unterminated string
    unterminated identifier
    unterminated block comment
    reserved character
    unknown # syntax
    invalid identifier
    invalid number
    unrepresentable exact number
    unknown escape
    malformed hex escape
    not a unicode scalar value
    unknown character name
    not a byte
    unknown directive
    undefined label
    label references itself
    duplicate label
    ");
}

/// A source whose text arrives `step` bytes at a time, each arrival ending
/// at a character boundary. It starts with no text.
struct Pieces<'a> {
    whole: &'a str,
    step: usize,
    arrived: usize,
}

impl<'a> Pieces<'a> {
    fn new(whole: &'a str, step: usize) -> Self {
        Self {
            whole,
            step,
            arrived: 0,
        }
    }
}

impl Source for Pieces<'_> {
    fn text(&self) -> &str {
        &self.whole[..self.arrived]
    }

    fn more(&mut self) -> bool {
        if self.arrived == self.whole.len() {
            return false;
        }
        self.arrived = (self.arrived + self.step).min(self.whole.len());
        while !self.whole.is_char_boundary(self.arrived) {
            self.arrived += 1;
        }
        true
    }
}

/// Reads from a reader made by `Reader::over` until it reports an error or
/// the end of the text, and returns where it stopped.
fn position_after_reading(text: &str) -> usize {
    let mut heap = Heap::default();
    let mut source = Pieces::new(text, text.len());
    let mut reader = Reader::over(Input::Stream(&mut source), false, Stacks::default());
    while let Ok(Some(_)) = reader.read(&mut heap) {}
    reader.position()
}

#[test]
fn a_reader_over_a_port_text_records_no_span() {
    let source = "((a \"b\") #(c) #u8(1))";
    let mut heap = Heap::default();
    let mut pieces = Pieces::new(source, source.len());
    let mut reader = Reader::over(Input::Stream(&mut pieces), false, Stacks::default());
    let (_, spans) = reader
        .read(&mut heap)
        .expect("reads")
        .expect("holds a datum");
    assert_eq!(spans.stats.records, 0);
    assert_eq!(reader.position(), source.len());
}

#[test]
fn a_reader_over_a_port_text_starts_with_the_ports_fold_case() {
    let mut heap = Heap::default();
    let mut pieces = Pieces::new("ABC #!no-fold-case", 18);
    let mut reader = Reader::over(Input::Stream(&mut pieces), true, Stacks::default());
    let Ok(Some((Value::Symbol(symbol), _))) = reader.read(&mut heap) else {
        panic!("a symbol");
    };
    assert_eq!(heap.symbol_name(symbol), "abc");
    assert_eq!((reader.position(), reader.folds_case()), (3, true));
    assert!(matches!(reader.read(&mut heap), Ok(None)));
    assert!(!reader.folds_case());
}

#[test]
fn a_failed_read_stops_past_the_token_it_rejected() {
    let cases = [
        ("{ y", 1),
        ("#12x y", 4),
        ("#ux y", 3),
        (") y", 1),
        (r#""a\qb" y"#, 6),
        (r#""a\x4g;" y"#, 8),
        (r"|a\qb| y", 6),
        (r#""a\"#, 3),
        (r#""abc"#, 4),
        ("(1", 2),
        ("#| open", 7),
        ("#| a |# #| b", 12),
        (r"x #\", 4),
    ];
    for (text, stops) in cases {
        assert_eq!(position_after_reading(text), stops, "{text:?}");
    }
}

/// Texts that between them hold every kind of token and every kind of read
/// error, and the lookaheads a reader decides only with the next bytes.
const PIECE_CORPUS: &[&str] = &[
    "(a (b . c) d) #(1 2.5 \"x\") #u8(1 2 255)",
    "#u8(1 #;2 3)",
    "#u8(1 #;(2 3) 4)",
    "\"a\\n\\t\\\\\\\"b\\a\\b\\r\" \"\\x3bb;\\X41;\"",
    "\"a\rb\" \"c\r\nd\" \"e\nf\"",
    "\"line \\\n    continued\" \"line \\   \t\n   x\" \"line \\\r\n   x\" \"a\\\rb\"",
    "|a b| |c\\x41;d| |\\t\\|x|",
    "#\\a #\\space #\\x41 #\\( #\\) #\\\u{3bb} #\\\u{1f600} #\\x",
    "#;(1 2) 3 #;4 5",
    "#| a #| nested |# b |# 6 ; line\n7 ;last",
    "'a `b ,c ,@d (,x ,@x) ,x ,@x",
    "#0=(1 . #0#) #1=(a #2=(b #1# #2#)) #3=#4=5 (#5=a #5#)",
    "#!fold-case ABC #!no-fold-case ABC #!FOLD-CASE Def",
    "1 -2 +3 1.5 .5 1e3 #x1F #e1.5 #i1/2 1/2 +inf.0 -nan.0 #b101 #o17 #d9",
    "#t #true #f #false #T #FALSE (#t) (#true) (#f) (#false)",
    "#t",
    "#true",
    "#f",
    "#false",
    "#x1F",
    "#e1.5",
    "(a . b) (a . .5) (...) (a b . c) . ",
    "\"\u{3bb}\u{20ac}\u{1f600}\" \u{3bb}x (\u{1f600}) \u{e9}",
    ")",
    "(1 . )",
    "(1 . 2 3)",
    "(1 . 2 . 3)",
    "'",
    ",@",
    ",",
    "(",
    "(1 (2",
    "#(1",
    "#u8(1",
    "[",
    "[a [b . c] d] (a[b]c) #\\[ #\\] (#t] [#t)",
    "]",
    "(a]",
    "{a}",
    "#",
    "#\\",
    "#z",
    "#12",
    "#12x",
    "#u",
    "#ux",
    "#u8",
    "#tru",
    "1+",
    "\"\\q\"",
    "\"\\x\"",
    "\"\\xg;\"",
    "\"\\x41",
    "\"\\xD800;\"",
    "\"\\",
    "\"abc",
    "\"a\\ \tb\"",
    "|abc",
    "|a\\qb|",
    "#\\foo",
    "#u8(a)",
    "#u8(256)",
    "#!foo",
    "#!",
    "#1#",
    "#1=#1#",
    "(#1=1 #1=2)",
    "#| open",
    "#| a #| b |#",
    "#;",
    "(a #;)",
    "x #\\",
];

/// What reading `reader` to its first error or its end gives: each datum as
/// `write` prints it, then the error if one stopped the read.
fn outcomes(reader: &mut Reader<'_>) -> Vec<Result<String, ReadError>> {
    let mut heap = Heap::default();
    let mut outcomes = Vec::new();
    loop {
        match reader.read(&mut heap) {
            Ok(Some((datum, _))) => {
                let mut text = String::new();
                print(&heap, datum, PrintMode::Write, &mut text, usize::MAX);
                outcomes.push(Ok(text));
            }
            Ok(None) => return outcomes,
            Err(error) => {
                outcomes.push(Err(error));
                return outcomes;
            }
        }
    }
}

#[test]
fn text_that_arrives_in_pieces_reads_as_text_that_is_there() {
    for &text in PIECE_CORPUS {
        let expected = outcomes(&mut Reader::new(text));
        for step in [1, 2, 3, 7] {
            let mut pieces = Pieces::new(text, step);
            let got = outcomes(&mut Reader::over(
                Input::Stream(&mut pieces),
                false,
                Stacks::default(),
            ));
            assert_eq!(got, expected, "{text:?} in pieces of {step}");
        }
    }
}

#[test]
fn a_datum_in_pieces_of_one_byte_reads_as_its_text() {
    let text = "(a \"b\\nc\" #u8(1 2) ,@x #\\x41 #0=(1 . #0#))";
    let mut pieces = Pieces::new(text, 1);
    let got = outcomes(&mut Reader::over(
        Input::Stream(&mut pieces),
        false,
        Stacks::default(),
    ));
    let expected = "(a \"b\\nc\" #u8(1 2) (unquote-splicing x) #\\A #0=(1 . #0#))";
    assert_eq!(got, [Ok(expected.to_owned())]);
}

/// A source that holds its text from the start and panics when the reader
/// asks for more.
struct Complete<'a>(&'a str);

impl Source for Complete<'_> {
    fn text(&self) -> &str {
        self.0
    }

    fn more(&mut self) -> bool {
        panic!("the reader asked for input past {:?}", self.0);
    }
}

#[test]
fn a_datum_that_ends_at_a_closing_delimiter_is_read_without_looking_past_it() {
    for text in [
        "(a)",
        "[a]",
        "#(a)",
        "#u8(1)",
        "\"s\"",
        "|s|",
        "'(a)",
        "#0=(a)",
        "#;1 (a)",
        "(#t)",
        "#u8(1 #;2)",
    ] {
        let mut heap = Heap::default();
        let mut source = Complete(text);
        let mut reader = Reader::over(Input::Stream(&mut source), false, Stacks::default());
        let datum = reader.read(&mut heap);
        assert!(matches!(datum, Ok(Some(_))), "{text:?}");
        assert_eq!(reader.position(), text.len(), "{text:?}");
    }
}

#[test]
fn a_scan_that_runs_out_of_text_goes_on_from_where_the_text_ended() {
    let long = "x".repeat(100_000);
    let texts = [
        format!("\"{long}\""),
        format!("|{long}|"),
        format!("\"{long}\\x41;{long}\""),
        format!("#| {long} #| {long} |# |# 1"),
        format!("; {long}\n1"),
        format!("#u8({})", "255 ".repeat(20_000)),
        format!("({})", "(a . 1) ".repeat(20_000)),
        long.clone(),
        format!("#\\{long}"),
        format!("#{}= 1", "7".repeat(100_000)),
        format!("\"a \\ {long}\n{long}\""),
    ];
    for text in &texts {
        let mut heap = Heap::default();
        let mut whole = Reader::new(text);
        let whole_result = whole.read(&mut heap);
        let mut pieces = Pieces::new(text, 1);
        let mut reader = Reader::over(Input::Stream(&mut pieces), false, Stacks::default());
        let pieces_result = reader.read(&mut heap);
        assert_eq!(pieces_result.is_ok(), whole_result.is_ok(), "{:.20}", text);
        assert!(
            reader.stats().examined <= 2 * whole.stats().examined,
            "{} of {} for {:.20}",
            reader.stats().examined,
            whole.stats().examined,
            text
        );
    }
}

#[test]
fn datum_ends_gives_the_offset_after_each_top_level_datum() {
    // `(a b)` is bytes 0..5, `c` 6..7, and `"s"` 12..15 after the comment line.
    let ends: Result<Vec<_>, _> = datum_ends("(a b) c ; x\n\"s\"").collect();
    assert_eq!(ends.expect("the text reads"), [5, 7, 15]);
}

#[test]
fn datum_ends_reads_no_further_than_the_datums_taken() {
    let mut ends = datum_ends("(a), the count )");
    assert_eq!(ends.next().map(|end| end.expect("`(a)` reads")), Some(3));
}

#[test]
fn datum_ends_stops_after_an_error() {
    let ends: Vec<_> = datum_ends("(a) ) b").take(3).collect();
    assert_eq!(ends.len(), 2, "{ends:?}");
    assert!(ends[1].is_err(), "{ends:?}");
}
