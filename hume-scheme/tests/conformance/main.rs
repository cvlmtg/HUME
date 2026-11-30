//! Runs the sections of chibi-scheme's R7RS test suite (`../r7rs/`) against
//! the public API of `hume-scheme`.
//!
//! A section file is read form by form. Each form is evaluated on its own,
//! through an interpreter that has `test`, `test-begin` and `test-end` as
//! natives and `test-values` and `test-error` as macros. `test` compares its
//! last two arguments and notes a mismatch, `test-assert` notes a mismatch
//! when its last argument is `#f`, `test-values` is `test` on the lists of
//! the values of its two expressions, and `test-error` notes a mismatch when
//! its expression returns instead of raising; a form that raises an error is
//! a failure too. The interpreter runs over a [`RunnerHost`] with a fixed
//! clock, command line and environment.
//!
//! Every form is evaluated, including the ones [`SKIPS`] names. A skipped form
//! must fail the way its entry states, by raising an error with the stated
//! message or by noting a mismatch without raising: one that passes or fails
//! another way fails the run, and so does an entry that matches no form. A
//! form the reader rejects cannot be named by its datum, so [`UNREADABLE`]
//! names it by its source text. The text must occur in the section file once,
//! is cut out before the file is read, and must be rejected by the reader
//! when read alone: a text that reads fails the run.

mod skips;

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::rc::Rc;
use std::time::Duration;

use hume_scheme::{
    Arity, Halt, Heap, Host, Interpreter, PrintMode, Reader, SymbolTable, Value, print,
};
use skips::{Failure, SKIPS, Skip, UNREADABLE, Unreadable};

/// The two sides of a `test` whose values differ, as `write` prints them.
struct Mismatch {
    expected: String,
    actual: String,
}

/// The relative difference below which `test` takes an inexact result for
/// the inexact value it expects, chibi's `current-test-epsilon`.
const EPSILON: f64 = 1e-5;

/// Whether `test` takes `actual` for `expected`, as chibi's `test-equal?`
/// does: `(or (equal? expect res) (and (inexact? expect) (real? res)
/// (approx-equal? expect res epsilon)))`.
fn test_equal(heap: &Heap, expected: Value, actual: Value) -> bool {
    if same_structure(heap, expected, actual) {
        return true;
    }
    let Value::Flonum(expected) = expected else {
        return false;
    };
    match actual {
        Value::Flonum(actual) => approx_equal(expected, actual),
        Value::Fixnum(actual) => approx_equal(expected, actual as f64),
        _ => false,
    }
}

/// chibi's `approx-equal?`: the difference relative to the larger magnitude,
/// or the larger magnitude itself when the smaller is zero, is below
/// [`EPSILON`].
fn approx_equal(a: f64, b: f64) -> bool {
    let (small, large) = if a.abs() > b.abs() { (b, a) } else { (a, b) };
    if small == 0.0 {
        large.abs() < EPSILON
    } else {
        ((small - large) / large).abs() < EPSILON
    }
}

/// Whether `a` and `b` have the same kind and the same contents: fixnums,
/// characters, booleans and symbols by value, flonums by their bits as
/// `eqv?` compares them, strings and bytevectors by text, pairs and vectors
/// element by element, procedures, records and record types by identity.
fn same_structure(heap: &Heap, a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Fixnum(a), Value::Fixnum(b)) => a == b,
        (Value::Flonum(a), Value::Flonum(b)) => a.to_bits() == b.to_bits(),
        (Value::Char(a), Value::Char(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Symbol(a), Value::Symbol(b)) => a == b,
        (Value::EmptyList, Value::EmptyList)
        | (Value::Unspecified, Value::Unspecified)
        | (Value::Eof, Value::Eof) => true,
        (Value::String(a), Value::String(b)) => heap.string(a) == heap.string(b),
        (Value::Bytevector(a), Value::Bytevector(b)) => heap.bytevector(a) == heap.bytevector(b),
        (Value::Pair(mut a), Value::Pair(mut b)) => loop {
            if !same_structure(heap, heap.car(a), heap.car(b)) {
                break false;
            }
            match (heap.cdr(a), heap.cdr(b)) {
                (Value::Pair(next_a), Value::Pair(next_b)) => {
                    a = next_a;
                    b = next_b;
                }
                (tail_a, tail_b) => break same_structure(heap, tail_a, tail_b),
            }
        },
        (Value::Vector(a), Value::Vector(b)) => {
            let (a, b) = (heap.vector(a), heap.vector(b));
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_structure(heap, *a, *b))
        }
        (Value::Native(a), Value::Native(b)) => a == b,
        (Value::Closure(a), Value::Closure(b)) => a == b,
        (Value::Record(a), Value::Record(b)) => a == b,
        (Value::RecordType(a), Value::RecordType(b)) => a == b,
        _ => false,
    }
}

fn written(heap: &Heap, symbols: &SymbolTable, value: Value) -> String {
    let mut text = String::new();
    print(heap, symbols, value, PrintMode::Write, &mut text);
    text
}

/// The host of the runner's interpreter: a fixed clock, a one-element
/// command line, an environment holding `PATH`, an empty input and an output
/// that discards what it receives.
struct RunnerHost;

impl Host for RunnerHost {
    fn output(&mut self) -> Box<dyn Write> {
        Box::new(io::sink())
    }

    fn error(&mut self) -> Box<dyn Write> {
        Box::new(io::sink())
    }

    fn input(&mut self) -> Box<dyn Read> {
        Box::new(io::empty())
    }

    fn current_second(&self) -> f64 {
        1_700_000_000.5
    }

    fn current_jiffy(&self) -> Duration {
        Duration::from_nanos(1_700_000_000_500_000_000)
    }

    fn command_line(&self) -> Vec<String> {
        vec!["scheme".to_owned()]
    }

    fn environment_variables(&self) -> Vec<(String, String)> {
        vec![("PATH".to_owned(), "/usr/local/bin:/usr/bin".to_owned())]
    }
}

/// Defines `test` (`(test expected actual)` or `(test name expected
/// actual)`), `test-assert` (`(test-assert value)` or `(test-assert name
/// value)`), `test-begin`, `test-end`, `test-values` and `test-error`.
/// Each mismatch `test` finds goes into `mismatches` as text, since a value
/// kept across a later evaluation could be freed by it.
fn define_test_forms(interpreter: &mut Interpreter, mismatches: &Rc<RefCell<Vec<Mismatch>>>) {
    let noted = Rc::clone(mismatches);
    interpreter.define_native(
        "test",
        Arity::Between { min: 2, max: 3 },
        move |heap, symbols, arguments| {
            let [.., expected, actual] = arguments else {
                unreachable!("the arity admits two or three arguments");
            };
            if !test_equal(heap, *expected, *actual) {
                noted.borrow_mut().push(Mismatch {
                    expected: written(heap, symbols, *expected),
                    actual: written(heap, symbols, *actual),
                });
            }
            Ok(Value::Unspecified)
        },
    );
    let noted = Rc::clone(mismatches);
    interpreter.define_native(
        "test-assert",
        Arity::Between { min: 1, max: 2 },
        move |heap, symbols, arguments| {
            let [.., value] = arguments else {
                unreachable!("the arity admits one or two arguments");
            };
            if matches!(value, Value::Bool(false)) {
                noted.borrow_mut().push(Mismatch {
                    expected: "a true value".to_owned(),
                    actual: written(heap, symbols, *value),
                });
            }
            Ok(Value::Unspecified)
        },
    );
    for name in ["test-begin", "test-end"] {
        interpreter.define_native(name, Arity::AtLeast(0), |_, _, _| Ok(Value::Unspecified));
    }
    for source in [TEST_VALUES, TEST_ERROR] {
        interpreter
            .eval("harness", source)
            .unwrap_or_else(|error| panic!("{source} does not evaluate: {error:?}"));
    }
}

/// `(test-values expected actual)`: `test` on the list of the values of each.
const TEST_VALUES: &str = "(define-syntax test-values \
   (syntax-rules () \
     ((_ expected actual) \
      (test (call-with-values (lambda () expected) list) \
            (call-with-values (lambda () actual) list)))))";

/// `(test-error expression)`: `test` of `#t` on whether `expression`
/// raises, which a handler that escapes with `#t` tells.
const TEST_ERROR: &str = "(define-syntax test-error \
   (syntax-rules () \
     ((_ expression) \
      (test #t \
            (call/cc \
              (lambda (k) \
                (with-exception-handler \
                  (lambda (x) (k #t)) \
                  (lambda () expression #f))))))))";

/// Whether `text` reads to the end without a read error.
fn text_reads(text: &str) -> bool {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let mut reader = Reader::new(text);
    loop {
        match reader.read(&mut heap, &mut symbols) {
            Ok(Some(_)) => {}
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

/// Evaluates every form of `source` and returns one entry per failure of
/// section `name`, as the module doc defines a failure.
fn section_failures(
    name: &str,
    source: &str,
    skips: &[Skip],
    unreadable: &[Unreadable],
) -> Vec<String> {
    let file = format!("{name}.scm");
    let mut failures = Vec::new();
    let mut source = source.to_owned();
    for entry in unreadable.iter().filter(|entry| entry.section == name) {
        let occurrences = source.matches(entry.source).count();
        if occurrences != 1 {
            failures.push(format!(
                "unreadable skip entry matches {occurrences} places of {file}, not one ({}): {}",
                entry.reason, entry.source
            ));
        }
        if text_reads(entry.source) {
            failures.push(format!(
                "unreadable skip entry text reads ({}): {}",
                entry.reason, entry.source
            ));
        }
        source = source.replace(entry.source, "");
    }
    let source = source.as_str();
    let mismatches = Rc::new(RefCell::new(Vec::new()));
    let mut interpreter = Interpreter::with_host(RunnerHost);
    define_test_forms(&mut interpreter, &mismatches);

    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let mut reader = Reader::new(source);
    let skips: Vec<&Skip> = skips.iter().filter(|skip| skip.section == name).collect();
    let mut matched = vec![false; skips.len()];
    while let Some((form, spans)) = reader
        .read(&mut heap, &mut symbols)
        .unwrap_or_else(|error| panic!("{file} does not read: {error:?}"))
    {
        let key = written(&heap, &symbols, form);
        let span = spans
            .get(form)
            .unwrap_or_else(|| panic!("{file}: the top-level form {key} has no source span"));
        let text = &source[span];

        let mut form_skip = None;
        for (skip, matched) in skips.iter().zip(&mut matched) {
            if skip.form == key {
                *matched = true;
                form_skip.get_or_insert(*skip);
            }
        }

        let (halt, raised) = match interpreter.eval(&file, text) {
            Ok(_) => (None, None),
            Err(halt) => match halt.get() {
                Halt::Exit(status) => (Some(format!("exit: {status:?}")), None),
                Halt::Error(error) => {
                    let irritants: Vec<String> = error
                        .irritants()
                        .iter()
                        .map(|irritant| written(halt.heap(), halt.symbols(), *irritant))
                        .collect();
                    let text = format!("error: {} {}", error.message(), irritants.join(" "));
                    (Some(text), Some(error.message().to_owned()))
                }
            },
        };
        let noted: Vec<Mismatch> = mismatches.borrow_mut().drain(..).collect();
        if let Some(skip) = form_skip {
            let fails_as_stated = match skip.failure {
                Failure::Raises(message) => raised.as_deref() == Some(message),
                Failure::Mismatch => halt.is_none() && !noted.is_empty(),
            };
            if halt.is_none() && noted.is_empty() {
                failures.push(format!("{text}\n  skipped form passed ({})", skip.reason));
            } else if !fails_as_stated {
                let actual = halt.unwrap_or_else(|| {
                    let noted: Vec<String> = noted
                        .iter()
                        .map(|mismatch| {
                            format!(
                                "mismatch, expected {} and got {}",
                                mismatch.expected, mismatch.actual
                            )
                        })
                        .collect();
                    noted.join("; ")
                });
                failures.push(format!(
                    "{text}\n  skipped form fails another way than its entry states ({})\n  \
                     stated failure: {:?}\n  actual failure: {actual}",
                    skip.reason, skip.failure
                ));
            }
            continue;
        }
        if let Some(halt) = halt {
            failures.push(format!("{text}\n  {halt}"));
        }
        failures.extend(noted.into_iter().map(|mismatch| {
            format!(
                "{text}\n  expected: {}\n  actual:   {}",
                mismatch.expected, mismatch.actual
            )
        }));
    }
    failures.extend(
        skips
            .iter()
            .zip(&matched)
            .filter(|(_, matched)| !**matched)
            .map(|(skip, _)| {
                format!(
                    "stale skip entry, no form of {file} prints as {} ({})",
                    skip.form, skip.reason
                )
            }),
    );
    failures
}

/// Panics with every failure of section `name`, or returns when there is
/// none.
fn run_section(name: &str, source: &str, skips: &[Skip]) {
    let failures = section_failures(name, source, skips, UNREADABLE);
    assert!(
        failures.is_empty(),
        "section {name}: {} failure(s)\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn section_4_1() {
    run_section("4.1", include_str!("../r7rs/4.1.scm"), SKIPS);
}

#[test]
fn section_4_2() {
    run_section("4.2", include_str!("../r7rs/4.2.scm"), SKIPS);
}

#[test]
fn section_4_3() {
    run_section("4.3", include_str!("../r7rs/4.3.scm"), SKIPS);
}

#[test]
fn section_5() {
    run_section("5", include_str!("../r7rs/5.scm"), SKIPS);
}

#[test]
fn section_6_1() {
    run_section("6.1", include_str!("../r7rs/6.1.scm"), SKIPS);
}

#[test]
fn section_6_2() {
    run_section("6.2", include_str!("../r7rs/6.2.scm"), SKIPS);
}

#[test]
fn section_6_3() {
    run_section("6.3", include_str!("../r7rs/6.3.scm"), SKIPS);
}

#[test]
fn section_6_4() {
    run_section("6.4", include_str!("../r7rs/6.4.scm"), SKIPS);
}

#[test]
fn section_6_5() {
    run_section("6.5", include_str!("../r7rs/6.5.scm"), SKIPS);
}

#[test]
fn section_6_6() {
    run_section("6.6", include_str!("../r7rs/6.6.scm"), SKIPS);
}

#[test]
fn section_6_7() {
    run_section("6.7", include_str!("../r7rs/6.7.scm"), SKIPS);
}

#[test]
fn section_6_8() {
    run_section("6.8", include_str!("../r7rs/6.8.scm"), SKIPS);
}

#[test]
fn section_6_9() {
    run_section("6.9", include_str!("../r7rs/6.9.scm"), SKIPS);
}

#[test]
fn section_6_10() {
    run_section("6.10", include_str!("../r7rs/6.10.scm"), SKIPS);
}

#[test]
fn section_6_11() {
    run_section("6.11", include_str!("../r7rs/6.11.scm"), SKIPS);
}

#[test]
fn section_6_12() {
    run_section("6.12", include_str!("../r7rs/6.12.scm"), SKIPS);
}

#[test]
fn section_6_13() {
    run_section("6.13", include_str!("../r7rs/6.13.scm"), SKIPS);
}

#[test]
fn section_6_14() {
    run_section("6.14", include_str!("../r7rs/6.14.scm"), SKIPS);
}

#[test]
fn skip_entries_match_a_form() {
    let skips = [
        Skip {
            section: "t",
            form: "(test 1 3)",
            failure: Failure::Mismatch,
            reason: "matches",
        },
        Skip {
            section: "t",
            form: "(no-such-form)",
            failure: Failure::Mismatch,
            reason: "stale",
        },
        Skip {
            section: "other",
            form: "(not-this-section)",
            failure: Failure::Mismatch,
            reason: "another section's entry",
        },
    ];
    let failures = section_failures("t", "(test 1 3)  (test 1 2)", &skips, &[]);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(failures[0].contains("(test 1 2)"), "{failures:?}");
    assert!(
        failures[1].contains("stale skip entry") && failures[1].contains("(no-such-form)"),
        "{failures:?}"
    );
}

#[test]
fn an_unreadable_form_is_cut_out_before_reading() {
    let unreadable = [Unreadable {
        section: "t",
        source: "(test 1 99999999999999999999)",
        reason: "bignum",
    }];
    let source = "(test 1 1) (test 1 99999999999999999999) (test 1 2)";
    let failures = section_failures("t", source, &[], &unreadable);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("(test 1 2)"), "{failures:?}");
}

#[test]
fn an_unreadable_entry_must_match_once() {
    let unreadable = [
        Unreadable {
            section: "t",
            source: "(absent 99999999999999999999)",
            reason: "matches nothing",
        },
        Unreadable {
            section: "t",
            source: "(test 1 99999999999999999999)",
            reason: "matches twice",
        },
    ];
    let source = "(test 1 99999999999999999999) (test 1 99999999999999999999)";
    let failures = section_failures("t", source, &[], &unreadable);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(
        failures[0].contains("0 places") && failures[0].contains("(absent 99999999999999999999)"),
        "{failures:?}"
    );
    assert!(failures[1].contains("2 places"), "{failures:?}");
}

#[test]
fn an_unreadable_entry_whose_text_reads_fails_the_run() {
    let unreadable = [
        Unreadable {
            section: "t",
            source: "(test 1 1)",
            reason: "reads",
        },
        Unreadable {
            section: "t",
            source: "(test 1 99999999999999999999)",
            reason: "bignum",
        },
    ];
    let source = "(test 1 1) (test 1 99999999999999999999)";
    let failures = section_failures("t", source, &[], &unreadable);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].contains("(test 1 1)") && failures[0].contains("text reads"),
        "{failures:?}"
    );
}

#[test]
fn a_skipped_form_that_passes_fails_the_run() {
    let skip = |form| Skip {
        section: "t",
        form,
        failure: Failure::Mismatch,
        reason: "excluded",
    };
    let skips = [skip("(test 1 1)"), skip("(test 1 2)")];
    let failures = section_failures("t", "(test 1 1) (test 1 2)", &skips, &[]);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].contains("(test 1 1)") && failures[0].contains("skipped form passed"),
        "{failures:?}"
    );
}

#[test]
fn a_skipped_form_that_fails_as_stated_counts_as_failed() {
    let skip = |form, failure| Skip {
        section: "t",
        form,
        failure,
        reason: "excluded",
    };
    let skips = [
        skip("(no-such-variable)", Failure::Raises("unbound variable")),
        skip("(test 1 2)", Failure::Mismatch),
    ];
    let failures = section_failures("t", "(no-such-variable) (test 1 2)", &skips, &[]);
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn a_skipped_form_that_fails_another_way_fails_the_run() {
    let skip = |form, failure| Skip {
        section: "t",
        form,
        failure,
        reason: "excluded",
    };
    let skips = [
        skip("(no-such-variable)", Failure::Raises("not a pair")),
        skip("(test 1 2)", Failure::Raises("unbound variable")),
        skip("(car 1)", Failure::Mismatch),
        skip("(exit 3)", Failure::Mismatch),
    ];
    let source = "(no-such-variable) (test 1 2) (car 1) (exit 3)";
    let failures = section_failures("t", source, &skips, &[]);
    assert_eq!(failures.len(), 4, "{failures:?}");
    let [unbound, mismatch, raised, exited] = &failures[..] else {
        unreachable!("the length is four");
    };
    for failure in &failures {
        assert!(failure.contains("fails another way"), "{failure}");
    }
    assert!(
        unbound.contains("stated failure: Raises(\"not a pair\")")
            && unbound.contains("actual failure: error: unbound variable no-such-variable"),
        "{unbound}"
    );
    assert!(
        mismatch.contains("stated failure: Raises(\"unbound variable\")")
            && mismatch.contains("actual failure: mismatch, expected 1 and got 2"),
        "{mismatch}"
    );
    assert!(
        raised.contains("stated failure: Mismatch") && raised.contains("actual failure: error: "),
        "{raised}"
    );
    assert!(
        exited.contains("stated failure: Mismatch") && exited.contains("actual failure: exit: "),
        "{exited}"
    );
}

#[test]
#[should_panic(expected = "stale skip entry")]
fn a_section_with_a_stale_skip_entry_panics() {
    let skips = [Skip {
        section: "t",
        form: "(no-such-form)",
        failure: Failure::Mismatch,
        reason: "stale",
    }];
    run_section("t", "(test 1 1)", &skips);
}

#[test]
fn errors_and_mismatches_are_reported_with_their_form() {
    let failures = section_failures("t", "(test 1 2) (no-such-variable)", &[], &[]);
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(
        failures[0].contains("expected: 1") && failures[0].contains("actual:   2"),
        "{failures:?}"
    );
    assert!(
        failures[1].starts_with("(no-such-variable)")
            && failures[1].contains("unbound variable no-such-variable"),
        "{failures:?}"
    );
}

#[test]
fn test_assert_fails_on_false_only() {
    let failures = section_failures("t", "(test-assert \"n\" #f)", &[], &[]);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].contains("expected: a true value") && failures[0].contains("actual:   #f"),
        "{failures:?}"
    );
    let passed = section_failures("t", "(test-assert #t) (test-assert \"n\" 0)", &[], &[]);
    assert!(passed.is_empty(), "{passed:?}");
}

#[test]
fn test_values_compares_the_value_lists() {
    let same = section_failures("t", "(test-values (values 1 2) (values 1 2))", &[], &[]);
    assert!(same.is_empty(), "{same:?}");
    let swapped = section_failures("t", "(test-values (values 1 2) (values 2 1))", &[], &[]);
    assert_eq!(swapped.len(), 1, "{swapped:?}");
    assert!(
        swapped[0].contains("expected: (1 2)") && swapped[0].contains("actual:   (2 1)"),
        "{swapped:?}"
    );
}

#[test]
fn test_error_passes_when_its_expression_raises() {
    let raised = section_failures("t", "(test-error (car 1))", &[], &[]);
    assert!(raised.is_empty(), "{raised:?}");
    let returned = section_failures("t", "(test-error 1)", &[], &[]);
    assert_eq!(returned.len(), 1, "{returned:?}");
    assert!(
        returned[0].contains("expected: #t") && returned[0].contains("actual:   #f"),
        "{returned:?}"
    );
}

#[test]
fn test_compares_structurally() {
    let mut heap = Heap::default();
    let mut symbols = SymbolTable::default();
    let mut nested = |last: i64, text: &str| {
        let text = heap.alloc_string(text.to_owned());
        let vector = heap.alloc_vector(vec![Value::Fixnum(last), Value::String(text)]);
        let tail = heap.alloc_pair(Value::Vector(vector), Value::EmptyList);
        Value::Pair(heap.alloc_pair(Value::Fixnum(1), Value::Pair(tail)))
    };
    let expected = nested(2, "x");
    let same = nested(2, "x");
    let other_number = nested(3, "x");
    let other_text = nested(2, "y");
    assert!(same_structure(&heap, expected, same));
    assert!(!same_structure(&heap, expected, other_number));
    assert!(!same_structure(&heap, expected, other_text));
    assert!(!same_structure(&heap, Value::Fixnum(1), Value::Flonum(1.0)));
    let a = Value::Symbol(symbols.intern("a"));
    assert!(same_structure(&heap, a, Value::Symbol(symbols.intern("a"))));
    assert!(!same_structure(
        &heap,
        Value::Flonum(0.0),
        Value::Flonum(-0.0)
    ));
}

#[test]
fn test_accepts_an_inexact_result_near_an_inexact_expected_value() {
    let mut heap = Heap::default();
    let flonum = Value::Flonum;
    assert!(test_equal(&heap, flonum(f64::NAN), flonum(f64::NAN)));
    // exp(3) is 20.085536923187668, which differs from the expected text
    // after its 14th digit.
    assert!(test_equal(
        &heap,
        flonum(20.0855369231877),
        flonum(3f64.exp())
    ));
    assert!(test_equal(&heap, flonum(1.0), Value::Fixnum(1)));
    assert!(test_equal(&heap, flonum(0.0), flonum(-0.0)));
    assert!(!test_equal(&heap, Value::Fixnum(1), flonum(1.0)));
    assert!(!test_equal(&heap, flonum(1.0), flonum(1.1)));
    assert!(!test_equal(&heap, flonum(0.0), flonum(1e-3)));
    let mut list = |element: f64| Value::Pair(heap.alloc_pair(flonum(element), Value::EmptyList));
    let (expected, actual) = (list(1.0), list(1.000_000_1));
    assert!(!test_equal(&heap, expected, actual));
}
