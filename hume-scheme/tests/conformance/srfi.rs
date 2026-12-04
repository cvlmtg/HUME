//! Runs the SRFI test files of `../srfi/` against the public API of
//! `hume-scheme`.
//!
//! Each file is one `define-library` form. The runner evaluates it in the
//! interaction environment of one interpreter: the library's imports, but the
//! ones the runner supplies, then the runner's definitions, then each form of
//! the library's `begin` but the definition of `run-tests`, then the body of
//! `run-tests` with its `test-group` forms flattened. A group's name joins
//! the section of the forms it holds, and its definitions are top-level
//! definitions.
//!
//! The runner's `test`, `test-assert` and `test-error` evaluate under a
//! handler, and each reports its test under its own datum, so a test nested
//! in another form is judged alone and the forms after it run. A form that
//! raises outside a test is reported under its datum. A skip entry names an
//! outcome by its section, which is the file's name followed by the names of
//! the enclosing groups, joined by `" > "`, and by that datum.

use std::ops::Range;

use hume_scheme::{Arity, Error, Heap, Interpreter, Native, Reader, SpanTable, Value};

use crate::skips::Skip;
use crate::{
    Judgement, Mismatch, Note, Notes, Report, Runner, RunnerHost, TEST_DELIMITERS, error_text,
    evaluate, harness, import_runner_library, outcomes, test_equal, written,
};

/// The import sets the runner supplies in place of the library's own.
const SUPPLIED_IMPORTS: [&str; 3] = ["(chibi test)", "(srfi 8)", "(chibi)"];

/// The runner's definitions: the test forms over the reporting natives, the
/// parameter `test` compares with, and SRFI 8's `receive`.
const RUNNER_DEFINITIONS: &str = "
(define current-test-comparator (make-parameter %test-equal?))
(define (%report-raised datum e)
  (if (error-object? e)
      (%note-raised datum (error-object-message e) (error-object-irritants e))
      (%note-raised datum #f (list e))))
(define (%test datum expected actual)
  (guard (e (#t (%report-raised datum e)))
    (let* ((want (expected)) (got (actual)))
      (if ((current-test-comparator) want got)
          (%note-passed datum)
          (%note-mismatch datum want got)))))
(define (%test-assert datum thunk)
  (guard (e (#t (%report-raised datum e)))
    (let ((value (thunk)))
      (if value
          (%note-passed datum)
          (%note-mismatch datum #t value)))))
(define (%test-error datum thunk)
  (let ((returned (guard (e (#t #f)) (list (thunk)))))
    (if returned
        (%note-mismatch datum 'error (car returned))
        (%note-passed datum))))
(define-syntax test
  (syntax-rules ()
    ((_ expected actual)
     (%test '(test expected actual) (lambda () expected) (lambda () actual)))
    ((_ name expected actual)
     (%test '(test name expected actual) (lambda () expected) (lambda () actual)))))
(define-syntax test-assert
  (syntax-rules ()
    ((_ expression)
     (%test-assert '(test-assert expression) (lambda () expression)))
    ((_ name expression)
     (%test-assert '(test-assert name expression) (lambda () expression)))))
(define-syntax test-error
  (syntax-rules ()
    ((_ expression)
     (%test-error '(test-error expression) (lambda () expression)))
    ((_ name expression)
     (%test-error '(test-error name expression) (lambda () expression)))))
(define-syntax test-values
  (syntax-rules ()
    ((_ expected actual)
     (%test '(test-values expected actual)
            (lambda () (call-with-values (lambda () expected) list))
            (lambda () (call-with-values (lambda () actual) list))))))
(define-syntax receive
  (syntax-rules ()
    ((_ formals expression body ...)
     (call-with-values (lambda () expression) (lambda formals body ...)))))
";

/// The comparator variables `128/test.sld` uses and does not define, built
/// from SRFI 128's constructors.
const COMPARATOR_VARIABLES: &str = "
(define default-comparator (make-default-comparator))
(define boolean-comparator
  (make-comparator boolean? boolean=? (lambda (x y) (and (not x) y)) boolean-hash))
(define char-comparator (make-comparator char? char=? char<? char-hash))
(define char-ci-comparator (make-comparator char? char-ci=? char-ci<? char-ci-hash))
(define string-comparator (make-comparator string? string=? string<? string-hash))
(define string-ci-comparator
  (make-comparator string? string-ci=? string-ci<? string-ci-hash))
(define real-comparator (make-comparator real? = < number-hash))
(define eq-comparator (make-eq-comparator))
(define eqv-comparator (make-eqv-comparator))
(define equal-comparator (make-equal-comparator))
";

/// `(%test-equal? expected actual)`: whether `test` takes `actual` for
/// `expected`.
fn is_test_equal(_: &mut Notes, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let [expected, actual] = arguments else {
        unreachable!("the arity admits two arguments");
    };
    Ok(Value::Bool(test_equal(heap, *expected, *actual)))
}

/// `(%note-passed datum)`: notes that the test `datum` passed.
fn note_passed(notes: &mut Notes, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let [datum] = arguments else {
        unreachable!("the arity admits one argument");
    };
    notes.push(Note {
        datum: Some(written(heap, *datum)),
        report: Report::Passed,
    });
    Ok(Value::Unspecified)
}

/// `(%note-mismatch datum expected actual)`: notes that the test `datum`
/// gave `actual` where it expected `expected`.
fn note_mismatch(notes: &mut Notes, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let [datum, expected, actual] = arguments else {
        unreachable!("the arity admits three arguments");
    };
    notes.push(Note {
        datum: Some(written(heap, *datum)),
        report: Report::Mismatch(Mismatch {
            expected: written(heap, *expected),
            actual: written(heap, *actual),
        }),
    });
    Ok(Value::Unspecified)
}

/// `(%note-raised datum message irritants)`: notes that the test `datum`
/// raised an error object of `message` and `irritants`, or, when `message`
/// is no string, that it raised the irritants.
fn note_raised(notes: &mut Notes, heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let [datum, message, irritants] = arguments else {
        unreachable!("the arity admits three arguments");
    };
    let irritants: Vec<String> = list_items(heap, *irritants)
        .into_iter()
        .map(|irritant| written(heap, irritant))
        .collect();
    let (message, text) = match message {
        Value::String(message) => {
            let message: String = heap.string(*message).chars().collect();
            let text = error_text(&message, &irritants);
            (Some(message), text)
        }
        _ => (None, format!("raised: {}", irritants.join(" "))),
    };
    notes.push(Note {
        datum: Some(written(heap, *datum)),
        report: Report::Raised { message, text },
    });
    Ok(Value::Unspecified)
}

/// Imports the natives the runner's test forms report through, with
/// `test-begin` and `test-end`.
fn import_reporters(interpreter: &mut Interpreter<Runner>) {
    let [begin, end] = TEST_DELIMITERS;
    import_runner_library(
        interpreter,
        "reporters",
        &[
            Native::<Runner>::new("%test-equal?", Arity::Exactly(2), is_test_equal),
            Native::<Runner>::new("%note-passed", Arity::Exactly(1), note_passed),
            Native::<Runner>::new("%note-mismatch", Arity::Exactly(3), note_mismatch),
            Native::<Runner>::new("%note-raised", Arity::Exactly(3), note_raised),
            begin,
            end,
        ],
    );
}

/// The elements of the proper list `list`.
fn list_items(heap: &Heap, list: Value) -> Vec<Value> {
    let mut items = Vec::new();
    let mut rest = list;
    while let Value::Pair(pair) = rest {
        items.push(heap.car(pair));
        rest = heap.cdr(pair);
    }
    items
}

/// Whether `form` is a list headed by the symbol `name`.
fn headed_by(heap: &Heap, form: Value, name: &str) -> bool {
    match form {
        Value::Pair(pair) => {
            matches!(heap.car(pair), Value::Symbol(head) if heap.symbol_name(head) == name)
        }
        _ => false,
    }
}

/// A form of a library to evaluate, with the groups that enclose it.
struct Form {
    groups: Vec<String>,
    /// The form as `write` prints it.
    key: String,
    /// The form's source text.
    text: String,
}

/// What the runner takes from a library's source.
struct Library {
    imports: Vec<Form>,
    definitions: Vec<Form>,
    tests: Vec<Form>,
}

impl Library {
    /// Reads the one `define-library` form of `source`, named `file`.
    fn read(file: &str, source: &str) -> Self {
        let mut heap = Heap::default();
        let (library, spans) = Reader::new(source)
            .read(&mut heap)
            .unwrap_or_else(|error| panic!("{file} does not read: {error:?}"))
            .unwrap_or_else(|| panic!("{file} holds no form"));
        assert!(headed_by(&heap, library, "define-library"), "{file}");
        let reader = FormReader {
            file,
            source,
            heap: &heap,
            spans: &spans,
        };
        let mut result = Self {
            imports: Vec::new(),
            definitions: Vec::new(),
            tests: Vec::new(),
        };
        for declaration in list_items(&heap, library).into_iter().skip(2) {
            let items = list_items(&heap, declaration);
            if headed_by(&heap, declaration, "import") {
                for set in &items[1..] {
                    let form = reader.form(Vec::new(), *set);
                    if !SUPPLIED_IMPORTS.contains(&form.key.as_str()) {
                        result.imports.push(Form {
                            text: format!("(import {})", form.text),
                            ..form
                        });
                    }
                }
            } else if headed_by(&heap, declaration, "begin") {
                for form in &items[1..] {
                    let parts = list_items(&heap, *form);
                    let defines_run_tests = headed_by(&heap, *form, "define")
                        && matches!(parts.get(1), Some(head) if headed_by(&heap, *head, "run-tests"));
                    if defines_run_tests {
                        reader.flatten(&parts[2..], &[], &mut result.tests);
                    } else {
                        result.definitions.push(reader.form(Vec::new(), *form));
                    }
                }
            }
        }
        result
    }
}

/// Where the forms of one library are read from.
struct FormReader<'a> {
    file: &'a str,
    source: &'a str,
    heap: &'a Heap,
    spans: &'a SpanTable,
}

impl FormReader<'_> {
    fn form(&self, groups: Vec<String>, form: Value) -> Form {
        let key = written(self.heap, form);
        let span: Range<usize> = self
            .spans
            .get(form)
            .unwrap_or_else(|| panic!("{}: the form {key} has no source span", self.file));
        Form {
            groups,
            key,
            text: self.source[span].to_owned(),
        }
    }

    /// Appends `forms` to `into` in order, each `test-group` replaced by its
    /// own forms, which its name joins to `groups`.
    fn flatten(&self, forms: &[Value], groups: &[String], into: &mut Vec<Form>) {
        for form in forms {
            if headed_by(self.heap, *form, "test-group") {
                let parts = list_items(self.heap, *form);
                let Some(Value::String(name)) = parts.get(1) else {
                    panic!(
                        "{}: {} has no group name",
                        self.file,
                        written(self.heap, *form)
                    );
                };
                let mut inner = groups.to_owned();
                inner.push(self.heap.string(*name).chars().collect());
                self.flatten(&parts[2..], &inner, into);
            } else {
                into.push(self.form(groups.to_owned(), *form));
            }
        }
    }
}

/// Whether skip entry `section` names a part of the file `file`.
fn belongs_to(section: &str, file: &str) -> bool {
    section == file
        || section
            .strip_prefix(file)
            .is_some_and(|rest| rest.starts_with(" > "))
}

/// The evaluation of one library file.
struct FileRun<'a> {
    file: &'a str,
    interpreter: Interpreter<Runner>,
    judgement: Judgement<'a>,
}

impl FileRun<'_> {
    /// Evaluates `form` and judges what it and the tests in it report.
    fn run(&mut self, form: &Form) {
        let section = std::iter::once(self.file)
            .chain(form.groups.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" > ");
        let mut notes = Notes::new();
        let halted = evaluate(&mut self.interpreter, &mut notes, self.file, &form.text);
        for mut outcome in outcomes(&form.key, &form.key, halted, notes) {
            outcome.text = format!("{section}: {}", outcome.key);
            self.judgement.judge(&section, outcome);
        }
    }

    /// Evaluates the runner's own `source`, which must not fail.
    fn define(&mut self, source: &str) {
        harness(&mut self.interpreter, source);
    }
}

/// Evaluates the library `source`, which `file` names, and returns one entry
/// per failure.
pub fn file_failures(file: &str, source: &str, skips: &[Skip]) -> Vec<String> {
    let mut interpreter = Interpreter::with_host(RunnerHost);
    import_reporters(&mut interpreter);
    let library = Library::read(file, source);
    let skips = skips
        .iter()
        .filter(|skip| belongs_to(skip.section, file))
        .collect();
    let mut run = FileRun {
        file,
        interpreter,
        judgement: Judgement::new(skips),
    };
    for import in &library.imports {
        run.run(import);
    }
    run.define(RUNNER_DEFINITIONS);
    if file == "128/test.sld" {
        run.define(COMPARATOR_VARIABLES);
    }
    for form in library.definitions.iter().chain(&library.tests) {
        run.run(form);
    }
    run.judgement.finish(file)
}

#[cfg(test)]
mod tests {
    use hume_scheme::{Interpreter, Value};

    use super::*;
    use crate::skips::{Failure, SKIPS};
    use crate::test_equal;

    fn library(body: &str) -> String {
        format!(
            "(define-library (t test) (export run-tests) \
               (import (scheme base) (srfi 128) (chibi test)) \
               (begin (define (run-tests) {body})))"
        )
    }

    fn failures(body: &str, skips: &[Skip]) -> Vec<String> {
        file_failures("t.sld", &library(body), skips)
    }

    fn mismatch_skip(section: &'static str, form: &'static str) -> Skip {
        Skip {
            section,
            form,
            failure: Failure::Mismatch,
            reason: "excluded",
        }
    }

    #[test]
    fn a_groups_definitions_are_top_level_for_later_forms_and_groups() {
        let failures = failures(
            "(test-group \"outer\" (define x 5) (test 5 x) \
               (test-group \"inner\" (test 6 (+ x 1)))) \
             (test 1 x)",
            &[],
        );
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].contains("expected: 1") && failures[0].contains("actual:   5"),
            "{failures:?}"
        );
    }

    #[test]
    fn a_definition_that_raises_is_reported_under_its_datum() {
        let failures = failures(
            "(test-group \"a\" (define x 1)) \
             (test-group \"b\" (define x (car 1)) (test 2 x))",
            &[],
        );
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(
            failures[0].starts_with("t.sld > b: (define x (car 1))"),
            "{failures:?}"
        );
        assert!(
            failures[1].contains("expected: 2") && failures[1].contains("actual:   1"),
            "{failures:?}"
        );
    }

    #[test]
    fn test_compares_with_the_current_test_comparator() {
        let body = "(test-group \"g\" \
               (define ci (make-comparator string? string-ci=? string-ci<? string-ci-hash)) \
               (define (same-ci? a b) (=? ci a b)) \
               (parameterize ((current-test-comparator same-ci?)) (test \"a\" \"A\")) \
               (test \"a\" \"A\"))";
        let failures = failures(body, &[]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].starts_with("t.sld > g: (test \"a\" \"A\")")
                && failures[0].contains("actual:   \"A\""),
            "{failures:?}"
        );
    }

    #[test]
    fn test_compares_two_distinct_sets_with_set_equality_when_the_parameter_says_so() {
        let source = "(define-library (t test) (export run-tests) \
               (import (scheme base) (srfi 113) (srfi 128) (chibi test)) \
               (begin (define (run-tests) \
                 (test-group \"g\" \
                   (define c (make-eqv-comparator)) \
                   (define a (set c 1 2)) \
                   (define b (set c 2 1)) \
                   (parameterize ((current-test-comparator set=?)) (test a b)) \
                   (test a b)))))";
        let failures = file_failures("t.sld", source, &[]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].starts_with("t.sld > g: (test a b)")
                && failures[0].contains("expected: #<set"),
            "{failures:?}"
        );
    }

    #[test]
    fn the_named_forms_of_test_and_test_error_are_judged() {
        let failures = failures(
            "(test \"n\" 1 1) (test \"n\" 1 2) \
             (test-error \"e\" (car 1)) (test-error \"e\" 1) \
             (test-error (raise 'x)) (test-assert \"a\" #f)",
            &[],
        );
        assert_eq!(failures.len(), 3, "{failures:?}");
        assert!(failures[0].contains("(test \"n\" 1 2)"), "{failures:?}");
        assert!(failures[1].contains("(test-error \"e\" 1)"), "{failures:?}");
        assert!(
            failures[2].contains("(test-assert \"a\" #f)"),
            "{failures:?}"
        );
    }

    #[test]
    fn receive_and_test_values_are_supplied() {
        let failures = failures(
            "(test '(1 2) (receive (a . rest) (values 1 2) (cons a rest))) \
             (test-values (values 1 2) (values 1 2)) (test-values (values 1 2) (values 1 3))",
            &[],
        );
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].contains("(test-values (values 1 2) (values 1 3))"),
            "{failures:?}"
        );
    }

    fn srfi_1_failures(body: &str) -> Vec<String> {
        let source = format!(
            "(define-library (t fold) (export run-tests) \
               (import (scheme base) (chibi) (chibi test) (srfi 1)) \
               (begin (define (run-tests) {body})))"
        );
        file_failures("t.sld", &source, &[])
    }

    #[test]
    fn a_library_importing_chibi_and_srfi_1_folds_two_lists_with_the_crates_fold() {
        let failures = srfi_1_failures("(test 21 (fold + 0 '(1 2 3) '(4 5 6)))");
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn a_srfi_1_result_is_judged_against_the_expected_value() {
        let failures = srfi_1_failures("(test 20 (fold + 0 '(1 2 3) '(4 5 6)))");
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].contains("expected: 20") && failures[0].contains("actual:   21"),
            "{failures:?}"
        );
    }

    #[test]
    fn a_test_nested_in_a_let_is_judged_alone() {
        let failures = failures("(let ((x 1)) (test 2 x) (test 1 x) (test 3 x))", &[]);
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(failures[0].contains("(test 2 x)"), "{failures:?}");
        assert!(failures[1].contains("(test 3 x)"), "{failures:?}");
    }

    #[test]
    fn a_skip_entry_is_matched_by_group_path_and_datum() {
        let skips = [mismatch_skip("t.sld > a > b", "(test 1 2)")];
        let failures = failures(
            "(test-group \"a\" (test-group \"b\" (test 1 2))) (test-group \"c\" (test 1 2))",
            &skips,
        );
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].starts_with("t.sld > c: (test 1 2)"),
            "{failures:?}"
        );
    }

    #[test]
    fn a_skipped_test_that_passes_fails_the_run() {
        let skips = [mismatch_skip("t.sld > a", "(test 1 1)")];
        let failures = failures("(test-group \"a\" (test 1 1))", &skips);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains("skipped form passed"), "{failures:?}");
    }

    #[test]
    fn a_skipped_test_under_another_group_is_stale() {
        let skips = [mismatch_skip("t.sld > b", "(test 1 2)")];
        let failures = failures("(test-group \"a\" (test 1 2))", &skips);
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(
            failures[0].starts_with("t.sld > a: (test 1 2)"),
            "{failures:?}"
        );
        assert!(failures[1].contains("stale skip entry"), "{failures:?}");
    }

    #[test]
    fn a_skip_entry_of_another_file_is_not_this_files() {
        let skips = [mismatch_skip("u.sld > a", "(test 1 2)")];
        let failures = failures("(test 1 1)", &skips);
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn the_list_test_file_runs_to_its_end() {
        let failures = file_failures("1/test.sld", include_str!("../srfi/1/test.sld"), SKIPS);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_comparator_test_file_runs_to_its_end() {
        let failures = file_failures("128/test.sld", include_str!("../srfi/128/test.sld"), SKIPS);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_sorting_test_file_runs_to_its_end() {
        let failures = file_failures("132/test.sld", include_str!("../srfi/132/test.sld"), SKIPS);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_mapping_test_file_runs_to_its_end() {
        let failures = file_failures("146/test.sld", include_str!("../srfi/146/test.sld"), SKIPS);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_set_and_bag_test_file_runs_to_its_end() {
        let failures = file_failures("113/test.sld", include_str!("../srfi/113/test.sld"), SKIPS);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn the_hashmap_test_file_runs_to_its_end() {
        let failures = file_failures(
            "146/hash-test.sld",
            include_str!("../srfi/146/hash-test.sld"),
            SKIPS,
        );
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn an_interpreter_that_imports_srfi_128_lacks_the_runners_variables() {
        let mut interpreter = Interpreter::new();
        interpreter
            .eval(&mut (), "t", "(import (srfi 128))")
            .unwrap_or_else(|halt| panic!("import: {:?}", halt.get()));
        for name in ["default-comparator", "real-comparator", "comparator-max"] {
            let message = match interpreter.eval(&mut (), "t", name) {
                Ok(_) => panic!("{name} is bound"),
                Err(halt) => match halt.get() {
                    hume_scheme::Halt::Error(error) => error.message().to_owned(),
                    other => panic!("{name}: {other:?}"),
                },
            };
            assert_eq!(message, "unbound variable", "{name}");
        }
    }

    #[test]
    fn test_compares_mappings_by_identity() {
        let mut interpreter = Interpreter::new();
        let result = interpreter
            .eval(
                &mut (),
                "t",
                "(import (srfi 128) (srfi 146)) \
                 (let* ((c (make-default-comparator)) (m (mapping c 'a 1))) \
                   (list m m (mapping c 'a 1)))",
            )
            .unwrap_or_else(|halt| panic!("{:?}", halt.get()));
        let heap = result.heap();
        let mut items = Vec::new();
        let mut rest = *result.get();
        while let Value::Pair(pair) = rest {
            items.push(heap.car(pair));
            rest = heap.cdr(pair);
        }
        assert!(test_equal(heap, items[0], items[1]));
        assert!(!test_equal(heap, items[0], items[2]));
    }

    #[test]
    fn test_compares_hashmaps_by_identity() {
        let mut interpreter = Interpreter::new();
        let result = interpreter
            .eval(
                &mut (),
                "t",
                "(import (srfi 128) (srfi 146 hash)) \
                 (let* ((c (make-default-comparator)) (h (hashmap c 'a 1))) \
                   (list h h (hashmap c 'a 1)))",
            )
            .unwrap_or_else(|halt| panic!("{:?}", halt.get()));
        let heap = result.heap();
        let mut items = Vec::new();
        let mut rest = *result.get();
        while let Value::Pair(pair) = rest {
            items.push(heap.car(pair));
            rest = heap.cdr(pair);
        }
        assert!(test_equal(heap, items[0], items[1]));
        assert!(!test_equal(heap, items[0], items[2]));
    }

    #[test]
    fn test_compares_comparators_by_identity() {
        let mut interpreter = Interpreter::new();
        let result = interpreter
            .eval(
                &mut (),
                "t",
                "(import (srfi 128)) \
                 (let ((c (make-comparator (lambda (x) #t) equal? #f #f))) \
                   (list c c (make-comparator (lambda (x) #t) equal? #f #f)))",
            )
            .unwrap_or_else(|halt| panic!("{:?}", halt.get()));
        let heap = result.heap();
        let mut items = Vec::new();
        let mut rest = *result.get();
        while let Value::Pair(pair) = rest {
            items.push(heap.car(pair));
            rest = heap.cdr(pair);
        }
        assert!(test_equal(heap, items[0], items[1]));
        assert!(!test_equal(heap, items[0], items[2]));
    }
}
