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
//! The SRFI test files of `../srfi/` run through [`srfi`], which flattens
//! each library's `test-group` forms into top-level forms and gives each test
//! its own outcome. Both kinds of source are judged by one [`Judgement`].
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
mod srfi;

use std::io::{self, Read, Write};
use std::time::Duration;

use hume_scheme::{
    Arity, Embedding, Error, Halt, Heap, Host, Interpreter, LibraryNamePart, Native, PrintMode,
    Reader, Value, print,
};
use skips::{Failure, SKIPS, Skip, UNREADABLE, Unreadable};

/// The two sides of a `test` whose values differ, as `write` prints them.
struct Mismatch {
    expected: String,
    actual: String,
}

/// What a test form reports about one test.
enum Report {
    Passed,
    Mismatch(Mismatch),
    /// The test's evaluation raised. `message` is the message of the error
    /// object raised, and `text` describes the raise as a halt is described.
    Raised {
        message: Option<String>,
        text: String,
    },
}

/// A [`Report`] and the test it is about. A test form of the SRFI files
/// names its test by its datum as `write` prints it; the R7RS forms have no
/// datum, and their reports belong to the top-level form being evaluated.
struct Note {
    datum: Option<String>,
    report: Report,
}

/// The reports of the evaluation in progress, text only, since a value kept
/// across a later evaluation could be freed by it.
type Notes = Vec<Note>;

/// The runner's embedding: its natives note their reports in the notes of
/// the evaluation in progress.
struct Runner;

impl Embedding for Runner {
    type Context<'c> = Notes;
}

/// Defines the library of natives `(runner name)`, which exports `natives`,
/// and imports it.
fn import_runner_library(
    interpreter: &mut Interpreter<Runner>,
    name: &str,
    natives: &[Native<Runner>],
) {
    let parts = ["runner", name].map(|part| LibraryNamePart::Identifier(part.into()));
    interpreter.define_library(&parts, natives);
    harness(interpreter, &format!("(import (runner {name}))"));
}

/// Evaluates the runner's own `source`, which must not fail.
fn harness(interpreter: &mut Interpreter<Runner>, source: &str) {
    interpreter
        .eval(&mut Notes::new(), "harness", source)
        .unwrap_or_else(|halt| panic!("{source} does not evaluate: {:?}", halt.get()));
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
/// element by element, procedures, records, record types, comparators and
/// mappings by identity.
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
        (Value::Comparator(a), Value::Comparator(b)) => a == b,
        (Value::Mapping(a), Value::Mapping(b)) => a == b,
        (Value::Hashmap(a), Value::Hashmap(b)) => a == b,
        _ => false,
    }
}

fn written(heap: &Heap, value: Value) -> String {
    let mut text = String::new();
    print(heap, value, PrintMode::Write, &mut text, usize::MAX);
    text
}

/// The host of the runner's interpreter: a fixed clock, a one-element
/// command line, an environment holding `PATH`, an empty input, an output
/// that discards what it receives, and leave to change any file.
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

    /// The suite's file tests create and delete their own files.
    fn permit_file_change(&self) -> Result<(), String> {
        Ok(())
    }
}

/// `(test expected actual)` or `(test name expected actual)`: notes a
/// mismatch unless `actual` is what `expected` is.
fn test(notes: &mut Notes, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let [.., expected, actual] = arguments else {
        unreachable!("the arity admits two or three arguments");
    };
    if !test_equal(heap, *expected, *actual) {
        notes.push(Note {
            datum: None,
            report: Report::Mismatch(Mismatch {
                expected: written(heap, *expected),
                actual: written(heap, *actual),
            }),
        });
    }
    Ok(Value::Unspecified)
}

/// `(test-assert value)` or `(test-assert name value)`: notes a mismatch
/// when `value` is false.
fn test_assert(notes: &mut Notes, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let [.., value] = arguments else {
        unreachable!("the arity admits one or two arguments");
    };
    if matches!(value, Value::Bool(false)) {
        notes.push(Note {
            datum: None,
            report: Report::Mismatch(Mismatch {
                expected: "a true value".to_owned(),
                actual: written(heap, *value),
            }),
        });
    }
    Ok(Value::Unspecified)
}

/// `test-begin` and `test-end`, which do nothing.
const TEST_DELIMITERS: [Native<Runner>; 2] = [
    Native::<Runner>::new("test-begin", Arity::AtLeast(0), |_, _, _| {
        Ok(Value::Unspecified)
    }),
    Native::<Runner>::new("test-end", Arity::AtLeast(0), |_, _, _| {
        Ok(Value::Unspecified)
    }),
];

/// Imports `test`, `test-assert`, `test-begin` and `test-end`, and defines
/// `test-values` and `test-error`. Each mismatch a test finds goes into the
/// notes of the evaluation in progress.
fn define_test_forms(interpreter: &mut Interpreter<Runner>) {
    let [begin, end] = TEST_DELIMITERS;
    import_runner_library(
        interpreter,
        "tests",
        &[
            Native::<Runner>::new("test", Arity::Between { min: 2, max: 3 }, test),
            Native::<Runner>::new(
                "test-assert",
                Arity::Between { min: 1, max: 2 },
                test_assert,
            ),
            begin,
            end,
        ],
    );
    for source in [TEST_VALUES, TEST_ERROR] {
        harness(interpreter, source);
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
    let mut reader = Reader::new(text);
    loop {
        match reader.read(&mut heap) {
            Ok(Some(_)) => {}
            Ok(None) => return true,
            Err(_) => return false,
        }
    }
}

/// The text of an error: its message, then its irritants.
fn error_text(message: &str, irritants: &[String]) -> String {
    format!("error: {message} {}", irritants.join(" "))
}

/// How an evaluation that did not return ended.
struct Halted {
    /// The halt as a failure report shows it.
    text: String,
    /// The message of the error, when an error ended it.
    raised: Option<String>,
}

/// Evaluates `text` and returns how it ended, or `None` when it returned.
fn evaluate(
    interpreter: &mut Interpreter<Runner>,
    notes: &mut Notes,
    file: &str,
    text: &str,
) -> Option<Halted> {
    match interpreter.eval(notes, file, text) {
        Ok(_) => None,
        Err(halt) => Some(match halt.get() {
            Halt::Exit(status) => Halted {
                text: format!("exit: {status:?}"),
                raised: None,
            },
            Halt::Interrupted => Halted {
                text: "interrupted".to_owned(),
                raised: None,
            },
            Halt::Error(error) => {
                let irritants: Vec<String> = error
                    .irritants()
                    .iter()
                    .map(|irritant| written(halt.heap(), *irritant))
                    .collect();
                Halted {
                    text: error_text(error.message(), &irritants),
                    raised: Some(error.message().to_owned()),
                }
            }
        }),
    }
}

/// What happened to one form, or to one test a form ran: what a skip entry
/// states and judges.
struct Outcome {
    /// The form or test as `write` prints it, which a skip entry names.
    key: String,
    /// What a failure report shows of it.
    text: String,
    halt: Option<String>,
    raised: Option<String>,
    mismatches: Vec<Mismatch>,
}

impl Outcome {
    fn new(key: &str, text: &str) -> Self {
        Self {
            key: key.to_owned(),
            text: text.to_owned(),
            halt: None,
            raised: None,
            mismatches: Vec::new(),
        }
    }

    fn halt(&mut self, text: String, raised: Option<String>) {
        if self.halt.is_none() {
            self.halt = Some(text);
            self.raised = raised;
        }
    }
}

/// The outcomes of evaluating the top-level form `key`, whose failures
/// report as `text`: one for each test the notes name, one for each form the
/// notes belong to, and one for the form itself when it halted or made no
/// note. A note with no datum belongs to the form.
fn outcomes(key: &str, text: &str, halted: Option<Halted>, notes: Vec<Note>) -> Vec<Outcome> {
    fn outcome_of<'a>(outcomes: &'a mut Vec<Outcome>, key: &str, text: &str) -> &'a mut Outcome {
        let index = outcomes
            .iter()
            .position(|outcome| outcome.key == key)
            .unwrap_or_else(|| {
                outcomes.push(Outcome::new(key, text));
                outcomes.len() - 1
            });
        &mut outcomes[index]
    }

    let mut outcomes = Vec::new();
    for note in notes {
        let outcome = match &note.datum {
            Some(datum) => outcome_of(&mut outcomes, datum, datum),
            None => outcome_of(&mut outcomes, key, text),
        };
        match note.report {
            Report::Passed => {}
            Report::Mismatch(mismatch) => outcome.mismatches.push(mismatch),
            Report::Raised { message, text } => outcome.halt(text, message),
        }
    }
    match halted {
        Some(halted) => outcome_of(&mut outcomes, key, text).halt(halted.text, halted.raised),
        None if outcomes.is_empty() => outcomes.push(Outcome::new(key, text)),
        None => {}
    }
    outcomes
}

/// Judges outcomes against the skip entries of one source and collects its
/// failures.
struct Judgement<'a> {
    skips: Vec<&'a Skip>,
    matched: Vec<bool>,
    failures: Vec<String>,
}

impl<'a> Judgement<'a> {
    /// A judgement under `skips`, the entries of the source.
    fn new(skips: Vec<&'a Skip>) -> Self {
        Self {
            matched: vec![false; skips.len()],
            skips,
            failures: Vec::new(),
        }
    }

    /// Judges `outcome` of the part of the source named `section`: a skip
    /// entry for it needs the failure it states, and anything else needs
    /// none.
    fn judge(&mut self, section: &str, outcome: Outcome) {
        let mut skip = None;
        for (candidate, matched) in self.skips.iter().zip(&mut self.matched) {
            if candidate.section == section && candidate.form == outcome.key {
                *matched = true;
                skip.get_or_insert(*candidate);
            }
        }
        let Outcome {
            text,
            halt,
            raised,
            mismatches,
            ..
        } = outcome;
        if let Some(skip) = skip {
            let fails_as_stated = match skip.failure {
                Failure::Raises(message) => raised.as_deref() == Some(message),
                Failure::Mismatch => halt.is_none() && !mismatches.is_empty(),
            };
            if halt.is_none() && mismatches.is_empty() {
                self.failures
                    .push(format!("{text}\n  skipped form passed ({})", skip.reason));
            } else if !fails_as_stated {
                let actual = halt.unwrap_or_else(|| {
                    let noted: Vec<String> = mismatches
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
                self.failures.push(format!(
                    "{text}\n  skipped form fails another way than its entry states ({})\n  \
                     stated failure: {:?}\n  actual failure: {actual}",
                    skip.reason, skip.failure
                ));
            }
            return;
        }
        if let Some(halt) = halt {
            self.failures.push(format!("{text}\n  {halt}"));
        }
        self.failures.extend(mismatches.into_iter().map(|mismatch| {
            format!(
                "{text}\n  expected: {}\n  actual:   {}",
                mismatch.expected, mismatch.actual
            )
        }));
    }

    /// The failures, and one for each entry no outcome matched, which names a
    /// form or test the file named `file` does not have.
    fn finish(mut self, file: &str) -> Vec<String> {
        self.failures.extend(
            self.skips
                .iter()
                .zip(&self.matched)
                .filter(|(_, matched)| !**matched)
                .map(|(skip, _)| {
                    format!(
                        "stale skip entry, no form of {file} prints as {} ({})",
                        skip.form, skip.reason
                    )
                }),
        );
        self.failures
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
    let mut interpreter = Interpreter::with_host(RunnerHost);
    define_test_forms(&mut interpreter);

    let mut heap = Heap::default();
    let mut reader = Reader::new(source);
    let mut judgement = Judgement::new(skips.iter().filter(|skip| skip.section == name).collect());
    while let Some((form, spans)) = reader
        .read(&mut heap)
        .unwrap_or_else(|error| panic!("{file} does not read: {error:?}"))
    {
        let key = written(&heap, form);
        let span = spans
            .get(form)
            .unwrap_or_else(|| panic!("{file}: the top-level form {key} has no source span"));
        let text = &source[span];
        let mut notes = Notes::new();
        let halted = evaluate(&mut interpreter, &mut notes, &file, text);
        for outcome in outcomes(&key, text, halted, notes) {
            judgement.judge(name, outcome);
        }
    }
    failures.extend(judgement.finish(&file));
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
    let a = Value::Symbol(heap.intern("a"));
    let again = Value::Symbol(heap.intern("a"));
    assert!(same_structure(&heap, a, again));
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
