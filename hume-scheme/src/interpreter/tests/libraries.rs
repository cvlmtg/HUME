use std::collections::BTreeSet;
use std::ops::Range;

use super::environments::environment_of;
use super::*;
use crate::embedding::Native;
use crate::features;
use crate::heap::EnvironmentHandle;
use crate::library::LibraryNamePart;
use crate::testing::{
    SOURCE_NAME, SRFI_128_NAMES, TestHost, assert_error, assert_raises, assert_values_of,
    compile_source_in, computed_op, halt_error, import_natives, recursion_at_depth,
    serve_libraries, serve_loads, span_of,
};

const LIST: &str = "'(1 2 3 4)";

/// A list of nested lists, on which each of `caaar`, `caadr`, `cadar` and
/// `caddr` gives another value.
const NESTED: &str = "'(((1 2) 3) (4 5) 6 7)";

/// An import declaration, the list the names it binds are called on, each
/// name it binds with the value of that call, and names it leaves unbound.
type ImportCase = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static [&'static str],
);

/// Asserts that evaluating `source` raises `message` about the values whose
/// `write` texts the data of `irritants` have, with one backtrace entry, at
/// the one occurrence of `located` in `source`.
fn assert_raises_at(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
    located: &str,
) {
    let error = eval_error(interpreter, source);
    assert_error(interpreter, &error, source, message, irritants);
    assert_eq!(
        error.backtrace(),
        [at(Some(span_of(source, located)))],
        "{source}"
    );
}

#[test]
fn import_sets_yield_the_names_the_report_says() {
    let cases: [ImportCase; 9] = [
        (
            "(import (prefix (only (scheme cxr) caddr cdddr) o:))",
            LIST,
            &[("o:caddr", "3"), ("o:cdddr", "(4)")],
            &["o:cadddr", "o:cddddr"],
        ),
        (
            "(import (prefix (except (scheme cxr) caddr) e:))",
            LIST,
            &[("e:cdddr", "(4)"), ("e:cadddr", "4")],
            &["e:caddr"],
        ),
        (
            "(import (prefix (rename (only (scheme cxr) caddr cdddr) (caddr third)) r:))",
            LIST,
            &[("r:third", "3"), ("r:cdddr", "(4)")],
            &["r:caddr"],
        ),
        (
            "(import (prefix (scheme cxr) p:))",
            LIST,
            &[("p:caddr", "3"), ("p:cadddr", "4")],
            &["p:car", "p:cdr"],
        ),
        (
            "(import (rename (prefix (only (scheme cxr) caddr cdddr) p-) (p-caddr z)))",
            LIST,
            &[("z", "3"), ("p-cdddr", "(4)")],
            &["p-caddr", "p-cadddr"],
        ),
        (
            "(import (prefix (rename (scheme cxr) \
               (caaar cdaar) (caadr cdadr) (cadar cddar) (caddr cdddr)) x:))",
            NESTED,
            &[
                ("x:cdaar", "1"),
                ("x:cdadr", "4"),
                ("x:cddar", "3"),
                ("x:cdddr", "6"),
            ],
            &["x:caaar", "x:caadr", "x:cadar", "x:caddr"],
        ),
        (
            "(import (prefix (only (rename (scheme cxr) (caddr cdddr)) cdddr) o:))",
            LIST,
            &[("o:cdddr", "3")],
            &["o:caddr"],
        ),
        (
            "(import (prefix (except (rename (scheme cxr) (caddr cdddr)) cdddr) e:))",
            LIST,
            &[("e:cadddr", "4")],
            &["e:cdddr", "e:caddr"],
        ),
        (
            "(import (prefix (rename (scheme cxr) (caddr cdddr) (cdddr caddr)) s:))",
            LIST,
            &[("s:caddr", "(4)"), ("s:cdddr", "3")],
            &[],
        ),
    ];
    for (import, list, kept, dropped) in cases {
        let mut interpreter = Interpreter::new();
        let value = eval(&mut interpreter, import);
        assert!(matches!(value, Value::Unspecified), "{import}: {value:?}");
        for &(name, expected) in kept {
            let call = format!("({name} {list})");
            assert_values(&mut interpreter, &[(&call, expected)]);
        }
        for &name in dropped {
            assert_raises(&mut interpreter, name, "unbound variable", &[name]);
        }
    }

    let mut interpreter = Interpreter::new();
    for (import, identifier, set, located) in [
        (
            "(import (only (scheme cxr) car))",
            "car",
            "(scheme cxr)",
            "(only (scheme cxr) car)",
        ),
        (
            "(import (except (scheme cxr) caddr car))",
            "car",
            "(scheme cxr)",
            "(except (scheme cxr) caddr car)",
        ),
        (
            "(import (rename (scheme cxr) (car first)))",
            "car",
            "(scheme cxr)",
            "(rename (scheme cxr) (car first))",
        ),
        (
            "(import (scheme base) (only (prefix (scheme cxr) p:) caddr))",
            "caddr",
            "(prefix (scheme cxr) p:)",
            "(only (prefix (scheme cxr) p:) caddr)",
        ),
    ] {
        assert_raises_at(
            &mut interpreter,
            import,
            "identifier not in import set",
            &[identifier, set],
            located,
        );
    }

    let mut interpreter = Interpreter::new();
    let value = eval(&mut interpreter, "(import (only (scheme cxr)))");
    assert!(matches!(value, Value::Unspecified), "{value:?}");
}

#[test]
fn malformed_import_sets_are_refused() {
    let mut interpreter = Interpreter::new();
    for (import, irritant) in [
        ("(import)", "(import)"),
        ("(import . 5)", "(import . 5)"),
        ("(import 5)", "5"),
        ("(import (prefix (scheme base)))", "(prefix (scheme base))"),
        (
            "(import (rename (scheme base) car))",
            "(rename (scheme base) car)",
        ),
        ("(import (only (scheme base) 5))", "(only (scheme base) 5)"),
        ("(import (scheme -1))", "(scheme -1)"),
        (
            "(import (rename (scheme base) (car x) (cdr x)))",
            "(rename (scheme base) (car x) (cdr x))",
        ),
        (
            "(import (rename (scheme base) (car x) (car y)))",
            "(rename (scheme base) (car x) (car y))",
        ),
    ] {
        let located = match irritant {
            "5" => import,
            set => set,
        };
        assert_raises_at(
            &mut interpreter,
            import,
            "malformed import",
            &[irritant],
            located,
        );
    }
    for import in ["(import #0=(scheme . #0#))", "(import #0=(only #0# car))"] {
        let error = eval_error(&mut interpreter, import);
        assert_eq!(error.message(), "malformed import", "{import}");
    }
}

#[test]
fn unknown_libraries_are_refused() {
    let mut interpreter = Interpreter::new();
    for name in ["(scheme complex)", "(no such)"] {
        assert_raises_at(
            &mut interpreter,
            &format!("(import (scheme base) {name})"),
            "unknown library",
            &[name],
            name,
        );
    }
}

#[test]
fn the_repl_rebinds_what_it_imports() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define car cdr) (define (f) (car '(1 2)))",
    );
    eval(&mut interpreter, "(import (only (scheme base) car))");
    assert_values(&mut interpreter, &[("(car '(1 2))", "1"), ("(f)", "(2)")]);
    assert_raises(
        &mut interpreter,
        "(set! car cdr)",
        "immutable binding",
        &["car"],
    );
    assert_values(
        &mut interpreter,
        &[("(define car 5) car", "5"), ("(f)", "(2)")],
    );
}

#[test]
fn every_definition_rebinds_an_imported_name() {
    for (definition, form, expected) in [
        ("(define-values (car) (values 5))", "car", "5"),
        (
            "(define-record-type point (car x) point? (x point-x))",
            "(point-x (car 7))",
            "7",
        ),
        (
            "(define-syntax car (syntax-rules () ((_ x) 'macro)))",
            "(car 1)",
            "macro",
        ),
    ] {
        let mut interpreter = Interpreter::new();
        eval(&mut interpreter, "(import (only (scheme base) car))");
        eval(&mut interpreter, definition);
        assert_values(&mut interpreter, &[(form, expected)]);
    }
}

#[test]
fn a_procedure_keeps_the_import_a_syntax_definition_rebinds() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (only (scheme base) car)) (define (g) (car '(1 2))) \
         (define-syntax car (syntax-rules () ((_ x) 'macro)))",
    );
    assert_values(&mut interpreter, &[("(car 1)", "macro"), ("(g)", "1")]);
}

#[test]
fn an_import_of_a_library_of_natives_rebinds_an_imported_name() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (only (scheme base) car)) (define (g) (car '(1 2)))",
    );
    import_natives(
        &mut interpreter,
        &mut (),
        &[Native::new("car", Arity::Exactly(1), |_, heap, _| {
            Ok(Value::Symbol(heap.intern("native")))
        })],
    );
    assert_values(
        &mut interpreter,
        &[("(car '(1 2))", "native"), ("(g)", "1")],
    );
}

#[test]
fn a_macro_neither_assigns_nor_redefines_an_import() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(import (only (scheme base) car)) \
         (define-syntax define-car \
           (syntax-rules () ((_) (begin (define car (lambda (x) 'mine)) car)))) \
         (define-syntax clobber (syntax-rules () ((_ v) (set! car v))))",
    );
    eval(&mut interpreter, "(define-car)");
    assert_values(&mut interpreter, &[("(car '(1 2))", "1")]);
    assert_raises(
        &mut interpreter,
        "(clobber cdr)",
        "immutable binding",
        &["car"],
    );
    assert_values(&mut interpreter, &[("(car '(1 2))", "1")]);
}

#[test]
fn prefixed_syntax_keeps_its_meaning() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (prefix (scheme base) b:))");
    eval(
        &mut interpreter,
        "(b:define-syntax collect \
           (b:syntax-rules () ((b:_ x b:...) (b:quote (x b:...)))))",
    );
    assert_values(
        &mut interpreter,
        &[("(b:cond (b:else 7))", "7"), ("(collect 1 2 3)", "(1 2 3)")],
    );
    assert_raises(
        &mut interpreter,
        "b:_",
        "keyword used as a variable",
        &["b:_"],
    );
}

#[test]
fn features_lists_the_feature_identifiers() {
    let mut interpreter = Interpreter::new();
    let list = eval(&mut interpreter, "(features)");
    let heap = interpreter.heap();
    let mut pairs = crate::lists::pairs(list);
    let mut names = BTreeSet::new();
    while let Some(pair) = pairs.next(heap) {
        let Value::Symbol(name) = heap.car(pair.expect("a proper list")) else {
            panic!("a feature is a symbol");
        };
        names.insert(interpreter.heap().symbol_name(name).to_owned());
    }
    let expected: BTreeSet<String> = features::all().into_iter().map(str::to_owned).collect();
    assert_eq!(names, expected);
    assert!(names.contains("r7rs"));
    assert!(names.contains("srfi-128"));
    assert!(names.contains("srfi-146"));
    assert!(names.contains("srfi-113"));
    assert!(names.contains("srfi-111"));
    assert!(names.contains("srfi-1"));
    assert!(names.contains("srfi-132"));
    assert!(names.contains("srfi-152"));
    assert_values(
        &mut interpreter,
        &[
            ("(cond-expand (srfi-1 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-111 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-128 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-132 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-152 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-146 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-113 'y) (else 'n))", "y"),
            ("(cond-expand (srfi-129 'y) (else 'n))", "n"),
            ("(cond-expand (srfi-2 'y) (else 'n))", "n"),
            ("(exact->inexact 1)", "1.0"),
            ("(inexact->exact 2.0)", "2"),
            ("(eq? exact->inexact inexact)", "#t"),
            ("(eq? inexact->exact exact)", "#t"),
        ],
    );
}

#[test]
fn cond_expand_sees_the_standard_libraries() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[
            ("(cond-expand ((library (scheme base)) 1) (else 2))", "1"),
            ("(cond-expand ((library (scheme write)) 1) (else 2))", "1"),
            ("(cond-expand ((library (scheme complex)) 1) (else 2))", "2"),
            ("(cond-expand ((library (no such)) 1) (else 2))", "2"),
        ],
    );
}

/// The value of the program `source`. Panics with the error when it fails.
fn run(interpreter: &mut Interpreter, source: &str) -> Value {
    *interpreter
        .run_program(&mut (), SOURCE_NAME, source)
        .unwrap_or_else(|error| panic!("{source:?} does not run: {error:?}"))
        .get()
}

/// The error the program `source` raises.
fn program_error(interpreter: &mut Interpreter, source: &str) -> Error {
    halt_error(
        detached(interpreter.run_program(&mut (), SOURCE_NAME, source)),
        source,
    )
}

/// Asserts that the program `source` raises `message` about the values whose
/// `write` texts the data of `irritants` have.
fn assert_program_raises(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    let error = program_error(interpreter, source);
    assert_error(interpreter, &error, source, message, irritants);
}

/// Asserts that each program of `cases` has the `write` text of its value.
pub(super) fn assert_programs(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    assert_values_of(interpreter, cases, run);
}

#[test]
fn standard_bindings_are_shared_between_libraries() {
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[
            ("(import (scheme base) (scheme r5rs)) (car '(1 2))", "1"),
            (
                "(import (scheme lazy) (scheme r5rs)) (force (delay 3))",
                "3",
            ),
            (
                "(import (scheme base) (scheme r5rs) (scheme eval) (scheme load)) \
                 (eval '(* 2 3) (environment '(scheme base)))",
                "6",
            ),
        ],
    );
}

#[test]
fn a_program_starts_empty() {
    let mut interpreter = Interpreter::new();
    let prefixed = "(import (prefix (scheme base) b:)) ";
    assert_programs(
        &mut interpreter,
        &[
            (&format!("{prefixed}(b:car (b:quote (1 2)))"), "1"),
            (&format!("{prefixed}(b:cond (b:else 7))"), "7"),
        ],
    );
    for (form, name) in [("(car 1)", "car"), ("'x", "quote")] {
        assert_program_raises(
            &mut interpreter,
            &format!("{prefixed}{form}"),
            "unbound variable",
            &[name],
        );
    }
    assert_program_raises(
        &mut interpreter,
        "(import (only (scheme base) car)) (if 1 2 3)",
        "unbound variable",
        &["if"],
    );
}

#[test]
fn imports_are_immutable_in_a_program() {
    let mut interpreter = Interpreter::new();
    for form in [
        "(set! car cdr)",
        "(define car 1)",
        "(define-syntax car (syntax-rules ()))",
    ] {
        assert_program_raises(
            &mut interpreter,
            &format!("(import (scheme base)) {form}"),
            "immutable binding",
            &["car"],
        );
    }
    for name in ["else", "_", "..."] {
        assert_program_raises(
            &mut interpreter,
            &format!("(import (scheme base)) {name}"),
            "keyword used as a variable",
            &[name],
        );
    }
}

/// R7RS §5.2: "it is an error ... to redefine or mutate an imported
/// binding with a definition or with set!, or to refer to an identifier
/// before it is imported". An import of a name a library already defined
/// or referenced raises an error of its own.
#[test]
fn an_import_of_a_name_used_before_it_raises() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(defined)",
                "(define-library (defined) (export) (import (only (scheme base) define)) \
                 (begin (define car 1)) (import (only (scheme base) car)))",
            ),
            (
                "(referenced)",
                "(define-library (referenced) (export) (import (only (scheme base) define)) \
                 (begin (define (f) car)) (import (only (scheme base) car)))",
            ),
        ],
    );
    for library in ["(defined)", "(referenced)"] {
        assert_program_raises(
            &mut interpreter,
            &format!("(import {library})"),
            "identifier used before its import",
            &["car"],
        );
    }
}

#[test]
fn an_identifier_is_imported_once() {
    let mut interpreter = Interpreter::new();
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (rename (only (scheme base) cdr) (cdr car)))",
        "identifier imported twice",
        &["car"],
    );
    run(
        &mut interpreter,
        "(import (scheme base) (only (scheme base) car))",
    );
    for set in [
        "(rename (scheme base) (- +))",
        "(only (rename (scheme base) (- +)) +)",
    ] {
        assert_program_raises(
            &mut interpreter,
            &format!("(import {set})"),
            "identifier imported twice",
            &["+"],
        );
    }
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (except (rename (scheme base) (- +)) +) (only (scheme base) car)) \
                 (car '(1 2))",
                "1",
            ),
            (
                "(import (rename (scheme base) (car cdr) (cdr car))) (car '(1 2))",
                "(2)",
            ),
        ],
    );
}

#[test]
fn rewrites_reach_standard_procedures_in_a_program() {
    let mut interpreter = Interpreter::new();
    let program = |imports: &str| {
        format!(
            "(import (only (scheme base) {imports})) \
             (define (cons a b) 'mine) `(1 ,(+ 0 2))"
        )
    };
    assert_programs(
        &mut interpreter,
        &[
            (&program("quasiquote unquote define quote +"), "(1 2)"),
            (
                &program("quasiquote define quote +"),
                "(1 (unquote (+ 0 2)))",
            ),
        ],
    );
}

#[test]
fn feature_requirements_need_no_imports() {
    let mut interpreter = Interpreter::new();
    let value = run(
        &mut interpreter,
        "(import (only (scheme base) cond-expand define +)) \
         (cond-expand ((not no-such-feature) (define a 1))) \
         (cond-expand ((library (scheme base)) (define b 2))) \
         (define library 1) (define not 2) \
         (cond-expand ((library (scheme base)) (define c 3))) \
         (cond-expand ((not no-such-feature) (define d 4))) \
         (+ a b c d)",
    );
    assert_eq!(written(&interpreter, value), "10");
}

#[test]
fn a_program_has_its_shape() {
    let mut interpreter = Interpreter::new();
    for source in [
        "",
        "   ; nothing\n",
        "(define x 1)",
        "1 (import (scheme base))",
    ] {
        assert_program_raises(
            &mut interpreter,
            source,
            "program has no import declaration",
            &[],
        );
    }
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base)) (define x 1) (import (scheme cxr))",
        "import declaration after the start of a program",
        &["(import (scheme cxr))"],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base)) 1 (import)",
        "malformed import",
        &["(import)"],
    );
    assert_programs(
        &mut interpreter,
        &[
            ("(import (scheme base)) 1 2 (+ 1 2)", "3"),
            (
                "(import (scheme base)) (import (scheme cxr)) (define x 1) x",
                "1",
            ),
        ],
    );
    let value = run(
        &mut interpreter,
        "(import (scheme base)) (import (scheme cxr))",
    );
    assert!(matches!(value, Value::Unspecified));
}

/// A form headed by `import` is an import declaration only where one may
/// be and while its environment binds no `import`. R7RS §7.1.6: "⟨program⟩
/// −→ ⟨import declaration⟩+ ⟨command or definition⟩+", and `import` is no
/// reserved identifier, so a program may call a procedure it names so.
#[test]
fn a_procedure_named_import_is_called() {
    const DEFINE: &str = "(define (import x) (list 'called x))";
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, DEFINE);
    assert_values(&mut interpreter, &[("(import 5)", "(called 5)")]);
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[(
            &format!("(import (scheme base)) {DEFINE} (import 5)"),
            "(called 5)",
        )],
    );
}

#[test]
fn a_program_keeps_its_definitions_to_itself() {
    let mut interpreter = Interpreter::new();
    run(
        &mut interpreter,
        "(import (scheme base)) (define mine 1) (define-syntax my-macro (syntax-rules () ((_) 2)))",
    );
    for (source, name) in [("mine", "mine"), ("(my-macro)", "my-macro")] {
        assert_raises(&mut interpreter, source, "unbound variable", &[name]);
        assert_program_raises(
            &mut interpreter,
            &format!("(import (scheme base)) {source}"),
            "unbound variable",
            &[name],
        );
    }
}

/// How many locations, closures and pairs are live after a collection.
fn live_counts(interpreter: &mut Interpreter) -> (usize, usize, usize) {
    interpreter.collect();
    let census = interpreter.heap.census();
    (
        interpreter.heap.locations().live(),
        census.closures.live,
        census.pairs.live,
    )
}

#[test]
fn a_program_leaves_nothing_behind() {
    let program = "(import (scheme base)) (define (double n) (* n 2)) (define items (list 1 2 3)) \
                   (double (car items))";
    let mut interpreter = Interpreter::new();
    run(&mut interpreter, program);
    let baseline = live_counts(&mut interpreter);
    for _ in 0..1000 {
        run(&mut interpreter, program);
    }
    assert_eq!(live_counts(&mut interpreter), baseline);

    let escaping = run(
        &mut interpreter,
        "(import (scheme base)) (define x (list 41)) (lambda () (car x))",
    );
    let escaping = interpreter.root(escaping);
    let held = live_counts(&mut interpreter);
    assert!(held > baseline);
    let value = *interpreter
        .call(&mut (), &escaping, &[])
        .expect("the procedure reads its variable")
        .get();
    assert_eq!(written(&interpreter, value), "41");
    drop(escaping);
    assert_eq!(live_counts(&mut interpreter), baseline);
}

#[test]
fn a_program_macro_survives_a_collection() {
    let mut interpreter = Interpreter::new();
    let collections = interpreter.heap.stats.collections;
    let value = run(
        &mut interpreter,
        "(import (scheme base)) \
         (define-syntax twice (syntax-rules () ((_ x) (list x x)))) \
         (define v 5) \
         (define (spin n) (if (= n 0) 'done (begin (make-vector 10000 0) (spin (- n 1))))) \
         (spin 500) \
         (twice v)",
    );
    assert!(interpreter.heap.stats.collections > collections);
    assert_eq!(written(&interpreter, value), "(5 5)");
}

/// `(example grid)` as R7RS §5.6.2 writes it.
const EXAMPLE_GRID: &str = "(define-library (example grid)
  (export make rows cols ref each
          (rename put! set!))
  (import (scheme base))
  (begin
    ;; Create an NxM grid.
    (define (make n m)
      (let ((grid (make-vector n)))
        (do ((i 0 (+ i 1)))
            ((= i n) grid)
          (let ((v (make-vector m #false)))
            (vector-set! grid i v)))))
    (define (rows grid)
      (vector-length grid))
    (define (cols grid)
      (vector-length (vector-ref grid 0)))
    ;; Return #false if out of range.
    (define (ref grid n m)
      (and (< -1 n (rows grid))
           (< -1 m (cols grid))
           (vector-ref (vector-ref grid n) m)))
    (define (put! grid n m v)
      (vector-set! (vector-ref grid n) m v))
    (define (each grid proc)
      (do ((j 0 (+ j 1)))
          ((= j (rows grid)))
        (do ((k 0 (+ k 1)))
            ((= k (cols grid)))
          (proc j k (ref grid j k)))))))";

/// `(example life)` as R7RS §5.6.2 writes it.
const EXAMPLE_LIFE: &str = r#"(define-library (example life)
  (export life)
  (import (except (scheme base) set!)
          (scheme write)
          (example grid))
  (begin
    (define (life-count grid i j)
      (define (count i j)
        (if (ref grid i j) 1 0))
      (+ (count (- i 1) (- j 1))
         (count (- i 1) j)
         (count (- i 1) (+ j 1))
         (count i (- j 1))
         (count i (+ j 1))
         (count (+ i 1) (- j 1))
         (count (+ i 1) j)
         (count (+ i 1) (+ j 1))))
    (define (life-alive? grid i j)
      (case (life-count grid i j)
        ((3) #true)
        ((2) (ref grid i j))
        (else #false)))
    (define (life-print grid)
      (display "\x1B;[1H\x1B;[J") ; clear vt100
      (each grid
       (lambda (i j v)
         (display (if v "*" " "))
         (when (= j (- (cols grid) 1))
           (newline)))))
    (define (life grid iterations)
      (do ((i 0 (+ i 1))
           (grid0 grid grid1)
           (grid1 (make (rows grid) (cols grid))
                  grid0))
          ((= i iterations))
        (each grid0
         (lambda (j k v)
           (let ((a (life-alive? grid0 j k)))
             (set! grid1 j k a))))
        (life-print grid1)))))"#;

#[test]
fn the_report_example_runs() {
    let host = TestHost::default();
    let mut interpreter = Interpreter::with_host(host.clone());
    serve_libraries(
        &mut interpreter,
        &[
            ("(example grid)", EXAMPLE_GRID),
            ("(example life)", EXAMPLE_LIFE),
        ],
    );
    let cells = run(
        &mut interpreter,
        ";; Main program.
         (import (scheme base)
                 (only (example life) life)
                 (rename (prefix (example grid) grid-)
                         (grid-make make-grid)))
         ;; Initialize a grid with a glider.
         (define grid (make-grid 24 24))
         (grid-set! grid 1 1 #true)
         (grid-set! grid 2 2 #true)
         (grid-set! grid 3 0 #true)
         (grid-set! grid 3 1 #true)
         (grid-set! grid 3 2 #true)
         (life grid 4)
         (define cells '())
         (do ((i 0 (+ i 1))) ((= i 24))
           (do ((j 0 (+ j 1))) ((= j 24))
             (if (grid-ref grid i j) (set! cells (cons (list i j) cells)))))
         (reverse cells)",
    );
    // `life` swaps its two grids each generation, so after an even count the
    // program's own grid holds the last one. Every four generations a
    // glider takes its first shape again, one row down and one column right:
    // the cells of `.X.`, `..X`, `XXX` at rows 1 to 3 and columns 0 to 2 move
    // to rows 2 to 4 and columns 1 to 3.
    assert_eq!(
        written(&interpreter, cells),
        "((2 2) (3 3) (4 1) (4 2) (4 3))"
    );
    // Conway's rule on the start `(1 1) (2 2) (3 0) (3 1) (3 2)`, one cell
    // list per generation, as (row column).
    let generations: [&[(usize, usize)]; 4] = [
        &[(2, 0), (2, 2), (3, 1), (3, 2), (4, 1)],
        &[(2, 2), (3, 0), (3, 2), (4, 1), (4, 2)],
        &[(2, 1), (3, 2), (3, 3), (4, 1), (4, 2)],
        &[(2, 2), (3, 3), (4, 1), (4, 2), (4, 3)],
    ];
    let expected: String = generations
        .iter()
        .map(|live| {
            let rows: String = (0..24)
                .map(|row| {
                    let line: String = (0..24)
                        .map(|column| {
                            if live.contains(&(row, column)) {
                                '*'
                            } else {
                                ' '
                            }
                        })
                        .collect();
                    format!("{line}\n")
                })
                .collect();
            format!("\x1B[1H\x1B[J{rows}")
        })
        .collect();
    assert_eq!(host.output.text(), expected);
}

#[test]
fn display_is_bound_by_scheme_write_only() {
    let host = TestHost::default();
    let mut interpreter = Interpreter::with_host(host.clone());
    run(&mut interpreter, "(import (scheme write)) (display \"x\")");
    assert_eq!(host.output.text(), "x");
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base)) (display \"x\")",
        "unbound variable",
        &["display"],
    );
    assert_eq!(host.output.text(), "x");
}

/// A library's exports are known once its import loads it, each under the
/// name an import binds it by.
#[test]
fn a_loaded_library_names_its_exports() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(put)",
            "(define-library (put) (export (rename put! set!) get) (import (scheme base)) \
             (begin (define box (list 0)) \
                    (define (put! v) (set-car! box v)) \
                    (define (get) (car box))))",
        )],
    );
    let name = [LibraryNamePart::Identifier("put".into())];
    assert!(
        interpreter.library_exports(&name).is_none(),
        "no import has loaded the library"
    );
    assert_programs(&mut interpreter, &[("(import (put)) (get)", "0")]);
    let exports: BTreeSet<&str> = interpreter
        .library_exports(&name)
        .expect("the import loaded the library")
        .collect();
    assert_eq!(exports, BTreeSet::from(["get", "set!"]));
}

#[test]
fn exports_can_be_renamed_and_reexported() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(put)",
                "(define-library (put) (export (rename put! set!) get) (import (scheme base)) \
                 (begin (define box (list 0)) \
                        (define (put! v) (set-car! box v)) \
                        (define (get) (car box))))",
            ),
            (
                "(undefined)",
                "(define-library (undefined) (export nowhere) (import (scheme base)))",
            ),
            (
                "(referenced)",
                "(define-library (referenced) (export later) (import (scheme base)) \
                 (begin (define (f) later)))",
            ),
            (
                "(recar)",
                "(define-library (recar) (export car) (import (scheme base)))",
            ),
            (
                "(owncar)",
                "(define-library (owncar) (export car) (import (only (scheme base) define)) \
                 (begin (define (car pair) pair)))",
            ),
            (
                "(twice)",
                "(define-library (twice) (export a (rename b a)) (import (scheme base)) \
                 (begin (define a 1) (define b 2)))",
            ),
            (
                "(aliased)",
                "(define-library (aliased) (export a (rename a b)) (import (scheme base)) \
                 (begin (define a 1)))",
            ),
        ],
    );
    assert_programs(
        &mut interpreter,
        &[
            ("(import (put)) (set! 5) (get)", "5"),
            ("(import (scheme base) (recar)) (car '(1 2))", "1"),
            ("(import (rename (aliased) (a b))) b", "1"),
        ],
    );
    for (library, identifier) in [("(undefined)", "nowhere"), ("(referenced)", "later")] {
        assert_program_raises(
            &mut interpreter,
            &format!("(import {library})"),
            "exported identifier not defined",
            &[identifier, library],
        );
    }
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (owncar))",
        "identifier imported twice",
        &["car"],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (twice))",
        "identifier exported twice",
        &["a"],
    );
}

#[test]
fn an_exported_variable_is_one_location() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(counter)",
            "(define-library (counter) (export count inc!) (import (scheme base)) \
             (begin (define count 0) (define (inc!) (set! count (+ count 1)))))",
        )],
    );
    assert_programs(
        &mut interpreter,
        &[(
            "(import (scheme base) (counter)) (define before count) (inc!) (inc!) \
             (list before count)",
            "(0 2)",
        )],
    );
}

#[test]
fn the_repl_redefines_an_import() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(L)",
            "(define-library (L) (export x get-x) (import (scheme base)) \
             (begin (define x 3) (define (get-x) x)))",
        )],
    );
    assert_values(&mut interpreter, &[("(import (only (L) x)) x", "3")]);
    assert_raises(&mut interpreter, "(set! x 1)", "immutable binding", &["x"]);
    assert_values(
        &mut interpreter,
        &[
            ("(define x 5) x", "5"),
            ("(import (only (L) get-x)) (get-x)", "3"),
        ],
    );
}

#[test]
fn a_library_macro_means_what_its_library_means() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(helped)",
                "(define-library (helped) (export double) (import (scheme base)) \
                 (begin (define (helper x) (* 2 x)) \
                        (define-syntax double (syntax-rules () ((_ e) (helper e))))))",
            ),
            (
                "(prefixed)",
                "(define-library (prefixed) (export choose) (import (prefix (scheme base) b:)) \
                 (begin (b:define-syntax choose \
                          (b:syntax-rules () ((_ c x y) (b:if c x y))))))",
            ),
            (
                "(tmp)",
                "(define-library (tmp) (export define-tmp tmp-value) (import (scheme base)) \
                 (begin (define tmp 0) \
                        (define-syntax define-tmp (syntax-rules () ((_) (define tmp 1)))) \
                        (define (tmp-value) tmp)))",
            ),
            (
                "(counted)",
                "(define-library (counted) (export bump! count-of) (import (scheme base)) \
                 (begin (define count 0) \
                        (define-syntax bump! \
                          (syntax-rules () ((_) (set! count (+ count 1))))) \
                        (define (count-of) count)))",
            ),
            (
                "(literal)",
                "(define-library (literal) (export foo?) (import (scheme base)) \
                 (begin (define-syntax foo? \
                          (syntax-rules (foo) ((_ foo) #t) ((_ x) #f)))))",
            ),
        ],
    );
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (only (helped) double)) \
                 (define (helper x) 0) (double 21)",
                "42",
            ),
            ("(import (prefixed)) (choose #f 1 2)", "2"),
            ("(import (scheme base) (tmp)) (define-tmp) (tmp-value)", "0"),
            (
                "(import (scheme base) (counted)) (bump!) (bump!) (count-of)",
                "2",
            ),
            (
                "(import (scheme base) (literal)) (define (f) foo) (foo? foo)",
                "#t",
            ),
            (
                "(import (scheme base) (literal)) (define foo 1) (foo? foo)",
                "#f",
            ),
        ],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (tmp)) (define-tmp) tmp",
        "unbound variable",
        &["tmp"],
    );
}

#[test]
fn inserted_definitions_keep_their_targets_across_environments() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(hare)",
                "(define-library (hare) (export outer inner) (import (scheme base)) \
                 (begin \
                   (define-syntax inner \
                     (syntax-rules () \
                       ((_ g) (begin (define (g) march-hare) (define march-hare 'from-inner))))) \
                   (define-syntax outer \
                     (syntax-rules () \
                       ((_ get-in get-out) \
                        (begin \
                          (inner get-in) \
                          (define (get-out) march-hare) \
                          (define march-hare 'from-outer)))))))",
            ),
            (
                "(secret)",
                "(define-library (secret) (export read-secret) (import (scheme base)) \
                 (begin \
                   (define-syntax make-secret \
                     (syntax-rules () \
                       ((_ getter) \
                        (begin (define secret 'from-library) \
                               (define-syntax getter (syntax-rules () ((_) secret))))))) \
                   (make-secret read-secret)))",
            ),
        ],
    );
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (hare)) (outer get-in get-out) \
                 (list (get-in) (get-out))",
                "(from-inner from-outer)",
            ),
            (
                "(import (scheme base) (secret)) \
                 (define-syntax shadow \
                   (syntax-rules () \
                     ((_ get) (begin (define (get) (read-secret)) (define secret 'from-program))))) \
                 (shadow get) \
                 (get)",
                "from-library",
            ),
        ],
    );
}

#[test]
fn a_library_loads_once_per_interpreter() {
    let mut interpreter = Interpreter::new();
    eval(
        &mut interpreter,
        "(define ticks 0) (define (tick!) (set! ticks (+ ticks 1)))",
    );
    let chain: Vec<(String, String)> = (0..50)
        .map(|index| {
            let import = if index == 49 {
                "(scheme base)".to_owned()
            } else {
                format!("(chain {})", index + 1)
            };
            (
                format!("(chain {index})"),
                format!("(define-library (chain {index}) (export) (import {import}))"),
            )
        })
        .collect();
    let mut libraries = vec![
        (
            "(L)",
            "(define-library (L) (export value) \
             (import (scheme base) (scheme eval) (scheme repl)) \
             (begin (eval '(tick!) (interaction-environment)) (define value 7)))",
        ),
        ("(ping)", "(define-library (ping) (export) (import (pong)))"),
        ("(pong)", "(define-library (pong) (export) (import (ping)))"),
        (
            "(flaky)",
            "(define-library (flaky) (export attempt) \
             (import (scheme base) (scheme eval) (scheme repl)) \
             (begin (define attempt \
                      (eval '(begin (set! attempts (+ attempts 1)) \
                                    (if (= attempts 1) (raise 'first) attempts)) \
                            (interaction-environment)))))",
        ),
        (
            "(broken)",
            "(define-library (broken) (export) (import (scheme base)) (begin (car 1)))",
        ),
    ];
    libraries.extend(
        chain
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str())),
    );
    let calls = serve_libraries(&mut interpreter, &libraries);

    assert_programs(
        &mut interpreter,
        &[("(import (L)) value", "7"), ("(import (L)) value", "7")],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(import (L)) value", "7"),
            ("(eval 'value (environment '(L)))", "7"),
            ("(eval 'value (environment '(L)))", "7"),
        ],
    );
    assert_eq!(*calls.borrow(), ["(L)"]);
    assert_values(&mut interpreter, &[("ticks", "1")]);

    calls.borrow_mut().clear();
    assert_raises(
        &mut interpreter,
        "(import (ping))",
        "library imports itself",
        &["(ping)"],
    );
    assert_eq!(*calls.borrow(), ["(ping)", "(pong)"]);

    calls.borrow_mut().clear();
    eval(&mut interpreter, "(define attempts 0)");
    assert_raises(
        &mut interpreter,
        "(import (flaky))",
        "uncaught exception",
        &["first"],
    );
    assert_values(&mut interpreter, &[("(import (flaky)) attempt", "2")]);
    assert_eq!(*calls.borrow(), ["(flaky)", "(flaky)"]);

    let error = eval_error(&mut interpreter, "(import (broken))");
    assert_eq!(error.message(), "not a pair");
    assert!(
        error
            .backtrace()
            .iter()
            .any(|location| location.source_name() == "(broken).sld"),
        "{:?}",
        error.backtrace()
    );

    calls.borrow_mut().clear();
    eval(&mut interpreter, "(import (chain 0))");
    let expected: Vec<String> = chain.into_iter().map(|(name, _)| name).collect();
    assert_eq!(*calls.borrow(), expected);
}

#[test]
fn unknown_and_mismatched_sources_are_refused() {
    let mut bare = Interpreter::new();
    assert_raises(&mut bare, "(import (L))", "unknown library", &["(L)"]);

    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(
        &mut interpreter,
        &[
            ("(scheme foo)", "(define-library (scheme foo) (export))"),
            (
                "(scheme complex)",
                "(define-library (scheme complex) (export))",
            ),
            ("(two)", "(define-library (two) (export)) (define x 1)"),
            ("(other)", "(define-library (another) (export))"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(import (L))",
        "unknown library",
        &["(L)", "\"no library (L)\""],
    );
    calls.borrow_mut().clear();
    for name in ["(scheme foo)", "(scheme complex)"] {
        assert_raises(
            &mut interpreter,
            &format!("(import {name})"),
            "unknown library",
            &[name],
        );
    }
    assert!(calls.borrow().is_empty(), "{:?}", calls.borrow());
    for name in ["(two)", "(other)"] {
        assert_raises(
            &mut interpreter,
            &format!("(import {name})"),
            "library source does not define it",
            &[name],
        );
    }
}

/// The backtrace entry at `range` of the source named `source`.
fn located(source: &str, range: Range<usize>) -> Location {
    Location::new(Source::new(source, ""), Some(range))
}

#[test]
fn raised_errors_keep_their_own_locations() {
    let mut interpreter = Interpreter::new();
    let bad_body = "(define-library (bad-body) (export) (import (scheme base)) \
                    (begin (define x (if))))";
    serve_libraries(
        &mut interpreter,
        &[
            ("(empty)", ""),
            ("(unreadable)", "(define-library (unreadable)"),
            ("(bad-body)", bad_body),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(import (empty))",
        "library source does not define it",
        &["(empty)"],
    );

    let source = "(import (unreadable))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(
        error.message(),
        ReadErrorKind::Unterminated(Construct::List).to_string()
    );
    // The unterminated construct is the library form, which opens at 0.
    assert_eq!(
        error.backtrace(),
        [
            located("(unreadable).sld", 0..0),
            at(Some(span_of(source, "(unreadable)"))),
        ]
    );

    let source = "(import (bad-body))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "malformed if");
    assert_eq!(
        error.backtrace(),
        [
            located("(bad-body).sld", span_of(bad_body, "(if)")),
            located("(bad-body).sld", span_of(bad_body, "(define x (if))")),
            at(Some(span_of(source, "(bad-body)"))),
        ]
    );
}

#[test]
fn an_import_set_with_no_span_is_placed_at_its_declaration() {
    let mut interpreter = Interpreter::new();
    let text = "(define-library (Bare) (import foo))";
    serve_libraries(&mut interpreter, &[("(Bare)", text)]);
    let error = eval_error(&mut interpreter, "(import (Bare))");
    assert_eq!(error.message(), "malformed import");
    assert_eq!(
        error.backtrace()[0],
        located("(Bare).sld", span_of(text, "(import foo)"))
    );
}

#[test]
fn an_error_about_a_library_item_places_it_once() {
    let mut interpreter = Interpreter::new();
    let missing = "(define-library (Missing) (include \"none.scm\"))";
    let unmatched = "(define-library (Unmatched) (cond-expand (nope 1)))";
    serve_libraries(
        &mut interpreter,
        &[("(Missing)", missing), ("(Unmatched)", unmatched)],
    );
    for (library, text, message, item) in [
        ("(Missing)", missing, "cannot include", "\"none.scm\""),
        (
            "(Unmatched)",
            unmatched,
            "no matching cond-expand clause",
            "(cond-expand (nope 1))",
        ),
    ] {
        let source = format!("(import {library})");
        let error = eval_error(&mut interpreter, &source);
        assert_eq!(error.message(), message, "{library}");
        assert_eq!(
            error.backtrace(),
            [
                located(&format!("{library}.sld"), span_of(text, item)),
                at(Some(span_of(&source, library))),
            ],
            "{library}"
        );
    }
}

#[test]
fn a_malformed_library_is_refused() {
    let mut interpreter = Interpreter::new();
    let bad_name = "(define-library (bad -1) (export))";
    serve_libraries(
        &mut interpreter,
        &[
            ("(bad)", bad_name),
            ("(unknown)", "(define-library (unknown) (frobnicate))"),
            ("(spec)", "(define-library (spec) (export (rename a)))"),
            ("(improper)", "(define-library (improper) . 1)"),
            ("(empty)", "(define-library (empty) (import))"),
        ],
    );
    for (library, irritant) in [
        ("(bad)", bad_name),
        ("(unknown)", "(frobnicate)"),
        ("(spec)", "(export (rename a))"),
        ("(improper)", "(define-library (improper) . 1)"),
    ] {
        assert_raises(
            &mut interpreter,
            &format!("(import {library})"),
            "malformed define-library",
            &[irritant],
        );
    }
    assert_raises(
        &mut interpreter,
        "(import (empty))",
        "malformed import",
        &["(import)"],
    );
}

#[test]
fn loading_runs_as_frames_of_the_running_vm() {
    let peaks = |depth: usize| {
        let mut interpreter = Interpreter::new();
        serve_libraries(
            &mut interpreter,
            &[(
                "(L)",
                "(define-library (L) (export) (import (scheme base)) \
                 (begin (define (f n) (if (= n 0) 0 (+ 1 (f (- n 1))))) (f 5)))",
            )],
        );
        eval(
            &mut interpreter,
            &recursion_at_depth(0, depth, "(begin (environment '(L)) 0)"),
        );
        (
            interpreter.vm.stats.frame_peak,
            interpreter.vm.stats.run_peak,
        )
    };
    let (shallow, deep) = (peaks(10), peaks(30));
    assert_eq!(deep.0 - shallow.0, 20);
    assert_eq!((shallow.1, deep.1), (1, 1));
}

/// The source of a library `name` whose first body form makes the next safe
/// point collect, and which exports `total`, defined by a later `begin` from
/// what the first one defined, and the macro `twice`.
fn churning_library(name: &str) -> String {
    format!(
        "(define-library {name} (export total twice) \
         (import (scheme base) (scheme eval) (scheme repl)) \
         (begin (eval '(churn) (interaction-environment)) (define xs (list 1 2 3))) \
         (begin (define total (apply + xs))) \
         (begin (define-syntax twice (syntax-rules () ((_ e) (list e e))))))"
    )
}

#[test]
fn a_load_survives_collections_between_its_rounds() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    let names = ["(imported)", "(environed)", "(first)"];
    let sources: Vec<String> = names.iter().map(|name| churning_library(name)).collect();
    let libraries: Vec<(&str, &str)> = names
        .iter()
        .zip(&sources)
        .map(|(&name, source)| (name, source.as_str()))
        .collect();
    serve_libraries(&mut interpreter, &libraries);
    for (source, expected) in [
        ("(import (imported)) (twice total)", "(6 6)"),
        ("(eval '(twice total) (environment '(environed)))", "(6 6)"),
        (
            "(import (first) (only (scheme cxr) caddr)) (caddr (cons 0 (twice total)))",
            "6",
        ),
    ] {
        let value = eval_collecting(&mut interpreter, source);
        assert_eq!(
            written(&interpreter, value),
            datum_text(expected),
            "{source}"
        );
    }
}

#[test]
fn a_load_cut_short_can_start_again() {
    let mut interpreter = Interpreter::new();
    let body = |name: &str, call: &str| {
        format!(
            "(define-library ({name}) (export value) \
             (import (scheme base) (scheme eval) (scheme repl)) \
             (begin (eval '({call}) (interaction-environment)) (define value '{name})))"
        )
    };
    let (escaping, failing) = (body("escaping", "escape-now"), body("failing", "fail-now"));
    serve_libraries(
        &mut interpreter,
        &[("(escaping)", &escaping), ("(failing)", &failing)],
    );
    assert_values(
        &mut interpreter,
        &[(
            "(define k #f) \
             (define escape? #t) \
             (define (escape-now) (if escape? (begin (set! escape? #f) (k 'escaped)))) \
             (define fail? #t) \
             (define (fail-now) (if fail? (begin (set! fail? #f) (raise 'failed)))) \
             (list (call/cc (lambda (c) (set! k c) (environment '(escaping)))) \
                   (eval 'value (environment '(escaping))) \
                   (guard (e (#t e)) (environment '(failing))) \
                   (eval 'value (environment '(failing))))",
            "(escaped escaping failed failing)",
        )],
    );
}

#[test]
fn cond_expand_asks_for_libraries() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(
        &mut interpreter,
        &[("(L)", "(define-library (L) (export))")],
    );
    let requirements = [
        ("(cond-expand ((library (L)) 1) (else 2))", "1"),
        (
            "(cond-expand ((and (library (L)) (library (L))) 1) (else 2))",
            "1",
        ),
        ("(cond-expand ((library (no such)) 1) (else 2))", "2"),
    ];
    assert_values(&mut interpreter, &requirements);
    assert_eq!(*calls.borrow(), ["(L)", "(no such)"]);
    assert_eq!(interpreter.top.libraries.stats.loads, 0);

    eval(&mut interpreter, "(import (L))");
    assert_eq!(*calls.borrow(), ["(L)", "(no such)"]);
    calls.borrow_mut().clear();
    assert_values(
        &mut interpreter,
        &[
            ("(cond-expand ((library (L)) 1) (else 2))", "1"),
            ("(cond-expand ((library (scheme base)) 1) (else 2))", "1"),
        ],
    );
    assert!(calls.borrow().is_empty(), "{:?}", calls.borrow());
}

#[test]
fn a_library_splices_conditional_declarations() {
    let mut interpreter = Interpreter::new();
    let none_chosen = "(cond-expand ((library (no such)) (export)))";
    let bad_clause = "(cond-expand (r7rs . 1))";
    let none = format!("(define-library (None) {none_chosen})");
    let bad = format!("(define-library (Bad) {bad_clause})");
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(L)",
                "(define-library (L) \
                 (cond-expand ((library (no such)) (export bad)) \
                   ((and r7rs (not (library (no such)))) \
                    (export answer) (import (scheme base)) \
                    (cond-expand (else (begin (define answer 42))))) \
                   (else (export worse))) \
                 (cond-expand ((library (scheme base)) (export (rename answer reply)))))",
            ),
            (
                "(Else)",
                "(define-library (Else) \
                 (cond-expand ((library (no such)) (export bad)) \
                   (else (export value) (import (scheme base)) (begin (define value 1)))))",
            ),
            ("(None)", &none),
            ("(Bad)", &bad),
        ],
    );
    assert_values(
        &mut interpreter,
        &[
            ("(import (L)) (list answer reply)", "(42 42)"),
            ("(import (Else)) value", "1"),
        ],
    );
    assert_raises(
        &mut interpreter,
        "(import (None))",
        "no matching cond-expand clause",
        &[none_chosen],
    );
    assert_raises(
        &mut interpreter,
        "(import (Bad))",
        "malformed define-library",
        &[bad_clause],
    );
}

#[test]
fn a_library_includes_files() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    let bad = "(define ok 1)\n(if)";
    let missing =
        "(define-library (Missing) (import (scheme base)) (include \"a.scm\" \"none.scm\"))";
    let calls = serve_loads(
        &mut interpreter,
        &[
            ("a.scm", "(define a 1)"),
            ("b.scm", "(define b (+ a 1))"),
            ("C.SCM", "(DEFINE Folded (+ b 1))"),
            ("bad.scm", bad),
            (
                "churn.scm",
                "(eval '(churn) (interaction-environment)) (define xs (list 1 2 3))",
            ),
            ("total.scm", "(define total (apply + xs))"),
            ("(Self).sld", "(define-library (Self))"),
        ],
    );
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(Files)",
                "(define-library (Files) (export a b folded) (import (scheme base)) \
                 (include \"a.scm\" \"b.scm\") (include-ci \"C.SCM\"))",
            ),
            (
                "(Bad)",
                "(define-library (Bad) (export ok) (import (scheme base)) (include \"bad.scm\"))",
            ),
            (
                "(Churn)",
                "(define-library (Churn) (export total) \
                 (import (scheme base) (scheme eval) (scheme repl)) \
                 (include \"churn.scm\" \"total.scm\"))",
            ),
            ("(Missing)", missing),
            ("(Self)", "(define-library (Self) (include \"(Self).sld\"))"),
            ("(Empty)", "(define-library (Empty) (include))"),
            ("(Name)", "(define-library (Name) (include 1))"),
        ],
    );
    assert_values(
        &mut interpreter,
        &[("(import (Files)) (list a b folded)", "(1 2 3)")],
    );
    assert_eq!(*calls.borrow(), vec![Some("(Files).sld".to_owned()); 3]);

    let source = "(import (Bad))";
    let error = eval_error(&mut interpreter, source);
    assert_eq!(error.message(), "malformed if");
    assert_eq!(
        error.backtrace()[0],
        located("bad.scm", span_of(bad, "(if)"))
    );

    let value = eval_collecting(&mut interpreter, "(import (Churn)) total");
    assert_eq!(written(&interpreter, value), "6");

    let error = eval_error(&mut interpreter, "(import (Missing))");
    assert_eq!(error.message(), "cannot include");
    assert_eq!(
        irritant_texts(&interpreter, &error),
        ["\"none.scm\"", "\"no none.scm\""]
    );
    assert_eq!(
        error.backtrace()[0],
        located("(Missing).sld", span_of(missing, "\"none.scm\""))
    );
    assert_eq!(error.kind(), ErrorKind::File);
    assert_raises(
        &mut interpreter,
        "(import (Self))",
        "cannot include",
        &["\"(Self).sld\"", "\"the file includes itself\""],
    );
    for library in ["(Empty)", "(Name)"] {
        let error = eval_error(&mut interpreter, &format!("(import {library})"));
        assert_eq!(error.message(), "malformed define-library", "{library}");
    }
}

#[test]
fn a_library_includes_declarations() {
    let mut interpreter = Interpreter::new();
    collecting_natives(&mut interpreter);
    let later = "(define-library (Later) (include-library-declarations \"more.sld\" \"none.sld\"))";
    serve_loads(
        &mut interpreter,
        &[
            (
                "exports.sld",
                "(import (scheme base)) (export x) (export (rename y why))",
            ),
            ("more.sld", "(export z)"),
            (
                "churn.sld",
                "(import (scheme base) (scheme eval) (scheme repl)) \
                 (begin (eval '(churn) (interaction-environment)) (define xs (list 1 2 3))) \
                 (export total) (begin (define total (apply + xs)))",
            ),
            ("loop.sld", "(include-library-declarations \"loop.sld\")"),
            ("body.sld", "(include \"body.sld\")"),
            (
                "twice.sld",
                "(include-library-declarations \"more.sld\" \"more.sld\")",
            ),
        ],
    );
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(D)",
                "(define-library (D) \
                 (include-library-declarations \"exports.sld\" \"more.sld\") \
                 (begin (define x 1) (define y 2) (define z 3)))",
            ),
            (
                "(Loop)",
                "(define-library (Loop) (include-library-declarations \"loop.sld\"))",
            ),
            (
                "(Body)",
                "(define-library (Body) (include-library-declarations \"body.sld\"))",
            ),
            (
                "(Twice)",
                "(define-library (Twice) (export z) (import (scheme base)) \
                 (include-library-declarations \"twice.sld\") (begin (define z 1)))",
            ),
            ("(Later)", later),
            (
                "(Churn)",
                "(define-library (Churn) (include-library-declarations \"churn.sld\"))",
            ),
        ],
    );
    assert_values(
        &mut interpreter,
        &[("(import (D)) (list x why z)", "(1 2 3)")],
    );
    for (library, file) in [("(Loop)", "loop.sld"), ("(Body)", "body.sld")] {
        assert_raises(
            &mut interpreter,
            &format!("(import {library})"),
            "cannot include",
            &[&format!("{file:?}"), "\"the file includes itself\""],
        );
    }
    assert_values(&mut interpreter, &[("(import (Twice)) z", "1")]);

    let error = eval_error(&mut interpreter, "(import (Later))");
    assert_eq!(error.message(), "cannot include");
    assert_eq!(
        error.backtrace()[0],
        located("(Later).sld", span_of(later, "\"none.sld\""))
    );

    let value = eval_collecting(&mut interpreter, "(import (Churn)) total");
    assert_eq!(written(&interpreter, value), "6");
}

/// A loop of `MILLION` iterations, each of which calls `<`, `car` and `+`.
fn inline_loop() -> String {
    format!(
        "(let ((p '(1 2))) \
           (let loop ((i 0)) \
             (if (< i {MILLION}) (begin (car p) (loop (+ i 1))) i)))"
    )
}

#[test]
fn only_a_call_through_a_standard_location_runs_inline() {
    let mut interpreter = Interpreter::new();
    let looped = inline_loop();
    let calls = |interpreter: &Interpreter| interpreter.vm.stats.native_calls;

    let before = calls(&interpreter);
    let value = run(
        &mut interpreter,
        &format!("(import (scheme base)) {looped}"),
    );
    assert_eq!(written(&interpreter, value), MILLION.to_string());
    assert_eq!(eval_written(&mut interpreter, &looped), MILLION.to_string());
    assert_eq!(calls(&interpreter), before);

    serve_libraries(
        &mut interpreter,
        &[(
            "(plus)",
            "(define-library (plus) (export plus flip!) (import (scheme base)) \
               (begin (define plus +) (define (flip!) (set! plus -))))",
        )],
    );
    let before = calls(&interpreter);
    let value = run(
        &mut interpreter,
        "(import (scheme base) (plus)) \
         (define a (plus 5 3)) (flip!) (list a (plus 5 3))",
    );
    assert_eq!(written(&interpreter, value), "(8 2)");
    // `plus` twice: the program's `list` is the standard one, which it
    // calls directly.
    assert_eq!(calls(&interpreter) - before, 2);
}

#[test]
fn global_references_cost_nothing_at_run_time_in_programs_and_libraries() {
    let countdown = |n: usize| {
        format!(
            "(define (loop n) (if (= n 0) 'done (loop (- n 1)))) \
             (define result (loop {n}))"
        )
    };
    let mut interpreter = Interpreter::new();
    let library = |name: &str, n: usize| {
        format!(
            "(define-library ({name}) (export result) (import (scheme base)) \
               (begin {}))",
            countdown(n)
        )
    };
    serve_libraries(
        &mut interpreter,
        &[
            ("(short)", &library("short", 1)),
            ("(long)", &library("long", MILLION)),
        ],
    );
    let resolved = |interpreter: &mut Interpreter, source: &str| {
        let before = interpreter.top.stats.resolutions;
        let value = run(interpreter, source);
        assert_eq!(written(interpreter, value), "done");
        interpreter.top.stats.resolutions - before
    };
    let program = |n: usize| format!("(import (scheme base)) {} result", countdown(n));
    assert_eq!(
        resolved(&mut interpreter, &program(1)),
        resolved(&mut interpreter, &program(MILLION)),
    );
    let import = |name: &str| format!("(import (scheme base) ({name})) 'done");
    assert_eq!(
        resolved(&mut interpreter, &import("short")),
        resolved(&mut interpreter, &import("long")),
    );
}

/// What compiling `source` in `environment` cost: the map searches of the
/// environments in `touched`, the resolutions, and the insertions in
/// `environment`.
fn compile_cost(
    interpreter: &mut Interpreter,
    source: &str,
    environment: EnvironmentHandle,
    touched: &[EnvironmentHandle],
) -> (usize, usize, usize) {
    let probes = |interpreter: &Interpreter| -> usize {
        touched
            .iter()
            .map(|&handle| interpreter.heap.environment(handle).stats.probes.get())
            .sum()
    };
    let (probes_before, resolutions_before) =
        (probes(interpreter), interpreter.top.stats.resolutions);
    let insertions_before = interpreter.heap.environment(environment).stats.insertions;
    let compilation = compile_source_in(
        source,
        &mut interpreter.heap,
        &mut interpreter.top,
        environment,
    );
    assert!(compilation.result.is_ok(), "{source}");
    (
        probes(interpreter) - probes_before,
        interpreter.top.stats.resolutions - resolutions_before,
        interpreter.heap.environment(environment).stats.insertions - insertions_before,
    )
}

#[test]
fn name_lookups_cost_the_same_in_every_environment() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[
            (
                "(a)",
                "(define-library (a) (export a) (import (scheme base)) (begin (define a 1)))",
            ),
            (
                "(b)",
                "(define-library (b) (export b) (import (scheme base)) (begin (define b 2)))",
            ),
            (
                "(c)",
                "(define-library (c) (export c) (import (scheme base)) (begin (define c 3)))",
            ),
            (
                "(m)",
                "(define-library (m) (export inc) (import (scheme base)) \
                   (begin (define-syntax inc (syntax-rules () ((_ x) (+ x 1))))))",
            ),
        ],
    );
    let standard = interpreter.heap.standard();
    let interaction = interpreter.top.interaction();
    let base = environment_of(&mut interpreter, "(environment '(scheme base))");
    let _base = interpreter.root(Value::Environment(base));
    let one = environment_of(&mut interpreter, "(environment '(scheme base) '(m))");
    let _one = interpreter.root(Value::Environment(one));
    let six = environment_of(
        &mut interpreter,
        "(environment '(scheme base) '(scheme char) '(scheme cxr) '(a) '(b) '(m))",
    );
    let _six = interpreter.root(Value::Environment(six));
    collect_once(&mut interpreter);
    let parts = [LibraryNamePart::Identifier("m".into())];
    let library = interpreter
        .top
        .libraries
        .loaded(&parts)
        .expect("(m) is loaded");
    let macros = library.environment();

    let cost = |interpreter: &mut Interpreter, source: &str, environment: EnvironmentHandle| {
        compile_cost(
            interpreter,
            source,
            environment,
            &[environment, macros, standard],
        )
    };
    let (at_repl, repl_resolutions, _) = cost(&mut interpreter, "(loop n)", interaction);
    assert_eq!(repl_resolutions, 2);
    // The combination's head is denoted once to see whether it is syntax,
    // and each reference once to be resolved, one map search each.
    assert_eq!(at_repl, repl_resolutions + 1);
    for environment in [base, six] {
        let (probes, resolutions, insertions) = cost(&mut interpreter, "(loop n)", environment);
        assert_eq!(probes, at_repl);
        assert_eq!(resolutions, 2);
        assert_eq!(insertions, 0);
    }

    let (probes_one, resolutions_one, _) = cost(&mut interpreter, "(inc n)", one);
    let (probes_six, resolutions_six, _) = cost(&mut interpreter, "(inc n)", six);
    // The inserted `+` also searches the hidden bindings of each link.
    assert!(probes_one > resolutions_one + 1);
    assert_eq!(probes_six, probes_one);
    assert_eq!(resolutions_six, resolutions_one);
}

#[test]
fn standard_calls_compile_inline_and_run_in_every_position() {
    let mut interpreter = Interpreter::new();
    let standard = environment_of(
        &mut interpreter,
        "(environment '(scheme base) '(scheme char))",
    );
    for (name, op) in variadic_ops().chain(fixed_arity_ops()) {
        let operands = operands(op);
        for source in [
            format!("(lambda ({operands}) ({name} {operands}))"),
            format!("(lambda ({operands}) (let ((v ({name} {operands}))) v))"),
        ] {
            let code = instructions(&mut interpreter, standard, &source);
            assert!(
                code.iter().any(|&instr| computed_op(instr) == Some(op)),
                "{source}: {code:?}"
            );
            assert!(
                !code
                    .iter()
                    .any(|instr| matches!(instr, Instr::Call { .. } | Instr::TailCall { .. })),
                "{source}: {code:?}"
            );
        }
    }
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base)) (define (second p) (car (cdr p))) (second '(1 2 3))",
                "2",
            ),
            (
                "(import (scheme base)) (define (f a b) (if (< a b) (+ a b) (- a b))) \
                 (list (f 1 2) (f 5 3))",
                "(3 2)",
            ),
        ],
    );
}

#[test]
fn a_loaded_library_survives_a_collection_when_nothing_else_holds_it() {
    let mut interpreter = Interpreter::new();
    serve_libraries(
        &mut interpreter,
        &[(
            "(kept)",
            "(define-library (kept) (export value) (import (scheme base)) \
             (begin (define value (list 1 2))))",
        )],
    );
    eval(&mut interpreter, "(eval 'value (environment '(kept)))");
    assert_eq!(interpreter.top.libraries.stats.loads, 1);
    let loaded: Vec<EnvironmentHandle> = interpreter.top.libraries.environments().collect();

    interpreter.collect();
    assert_values(
        &mut interpreter,
        &[("(eval 'value (environment '(kept)))", "(1 2)")],
    );
    assert_eq!(interpreter.top.libraries.stats.loads, 1);
    let again: Vec<EnvironmentHandle> = interpreter.top.libraries.environments().collect();
    assert_eq!(again, loaded);
}

#[test]
fn a_provided_library_never_reaches_the_resolver() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[
            ("(import (srfi 128)) (comparator? 1)", "#f"),
            ("(cond-expand ((library (srfi 128)) 'y) (else 'n))", "y"),
            ("(cond-expand ((library (srfi 129)) 'y) (else 'n))", "n"),
        ],
    );
    assert_eq!(*calls.borrow(), ["(srfi 129)"]);
    assert_program_raises(
        &mut interpreter,
        "(import (srfi 2))",
        "unknown library",
        &["(srfi 2)", "\"no library (srfi 2)\""],
    );
    assert_eq!(*calls.borrow(), ["(srfi 129)", "(srfi 2)"]);
    run(&mut interpreter, "(import (srfi 128))");
    assert_eq!(calls.borrow().len(), 2);
}

#[test]
fn importing_srfi_1_never_asks_the_resolver() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[("(cond-expand ((library (srfi 1)) 'y) (else 'n))", "y")],
    );
    assert_programs(
        &mut interpreter,
        &[("(import (scheme base) (srfi 1)) (iota 3)", "(0 1 2)")],
    );
    run(&mut interpreter, "(import (srfi 1))");
    assert!(calls.borrow().is_empty());
}

#[test]
fn the_procedures_of_srfi_1_are_bound_only_by_importing_it() {
    let mut interpreter = Interpreter::new();
    for name in ["first", "iota", "xcons", "take", "zip"] {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
        assert_program_raises(
            &mut interpreter,
            &format!("(import (scheme base)) {name}"),
            "unbound variable",
            &[name],
        );
        assert_programs(
            &mut interpreter,
            &[(
                &format!("(import (scheme base) (srfi 1)) (procedure? {name})"),
                "#t",
            )],
        );
    }
}

#[test]
fn srfi_1_exports_the_standard_bindings_it_shares() {
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (scheme cxr) (srfi 1)) (list (car '(1 2)) (caddr '(1 2 3)))",
                "(1 3)",
            ),
            (
                "(import (scheme base) (prefix (srfi 1) s:)) (list (eq? s:map map) (eq? s:car car))",
                "(#t #t)",
            ),
            (
                "(import (scheme base) (scheme cxr) (prefix (srfi 1) s:)) (eq? s:cdddar cdddar)",
                "#t",
            ),
        ],
    );
}

#[test]
fn a_shared_name_of_srfi_1_keeps_its_op_through_the_import() {
    let mut interpreter = Interpreter::new();
    let ops = |interpreter: &mut Interpreter, imports: &str, name: &str| {
        let environment = environment_of(interpreter, &format!("(environment {imports})"));
        let code = instructions(
            interpreter,
            environment,
            &format!("(lambda (p) ({name} p))"),
        );
        let ops: Vec<InlineOp> = code
            .iter()
            .filter_map(|&instr| computed_op(instr))
            .collect();
        assert!(
            !code
                .iter()
                .any(|instr| matches!(instr, Instr::Call { .. } | Instr::TailCall { .. })),
            "{name}: {code:?}"
        );
        ops
    };
    let direct = ops(&mut interpreter, "'(scheme base)", "car");
    assert_eq!(direct, [InlineOp::Unary(UnaryOp::Car)]);
    assert_eq!(
        ops(
            &mut interpreter,
            "'(only (scheme base) lambda) '(prefix (srfi 1) s:)",
            "s:car"
        ),
        direct
    );
    assert_eq!(
        ops(
            &mut interpreter,
            "'(only (scheme base) lambda) '(srfi 1)",
            "car"
        ),
        direct
    );
}

#[test]
fn a_provided_library_is_found_with_no_resolver() {
    let mut interpreter = Interpreter::new();
    assert_values(
        &mut interpreter,
        &[("(cond-expand ((library (srfi 128)) 'y) (else 'n))", "y")],
    );
    run(&mut interpreter, "(import (srfi 128))");
}

#[test]
fn provided_names_are_bound_only_by_importing_their_library() {
    let mut interpreter = Interpreter::new();
    let procedures: Vec<&str> = SRFI_128_NAMES
        .iter()
        .copied()
        .filter(|name| !["hash-bound", "hash-salt", "comparator-if<=>"].contains(name))
        .collect();
    for name in SRFI_128_NAMES {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
        assert_program_raises(
            &mut interpreter,
            &format!("(import (scheme base)) {name}"),
            "unbound variable",
            &[name],
        );
    }
    for name in &procedures {
        let source = format!("(import (scheme base) (srfi 128)) (procedure? {name})");
        assert_programs(&mut interpreter, &[(&source, "#t")]);
    }
    let only = format!("(only (srfi 128) {})", SRFI_128_NAMES.join(" "));
    assert_programs(
        &mut interpreter,
        &[(
            &format!("(import (scheme base) {only}) (list (hash-bound) (comparator? =?))"),
            "(4294967296 #f)",
        )],
    );
    eval(&mut interpreter, &format!("(import {only})"));
    for name in &procedures {
        assert_values(&mut interpreter, &[(&format!("(procedure? {name})"), "#t")]);
    }
}

#[test]
fn the_syntax_of_a_provided_library_imports_like_its_procedures() {
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (srfi 128)) (hash-bound)",
                "4294967296",
            ),
            (
                "(import (scheme base) (only (srfi 128) hash-salt)) (hash-salt)",
                "0",
            ),
            (
                "(import (scheme base) (prefix (srfi 128) s:)) (list (s:hash-bound) (s:hash-salt))",
                "(4294967296 0)",
            ),
            (
                "(import (scheme base) (rename (srfi 128) (hash-bound bound))) (bound)",
                "4294967296",
            ),
            (
                "(import (scheme base) (prefix (only (srfi 128) comparator-if<=>) s:)) \
                 (s:comparator-if<=> 1 2 'lt 'eq 'gt)",
                "lt",
            ),
        ],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (only (srfi 128) hash-salt)) (hash-bound)",
        "unbound variable",
        &["hash-bound"],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (except (srfi 128) hash-bound)) (hash-bound)",
        "unbound variable",
        &["hash-bound"],
    );
}

#[test]
fn a_provided_library_imports_like_any_other() {
    let mut interpreter = Interpreter::new();
    assert_programs(
        &mut interpreter,
        &[(
            "(import (scheme base) (srfi 128) (srfi 128)) (comparator? 1)",
            "#f",
        )],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (only (srfi 128) make-comparator)) (comparator? 1)",
        "unbound variable",
        &["comparator?"],
    );
    assert_programs(
        &mut interpreter,
        &[(
            "(import (scheme base) (rename (only (srfi 128) comparator?) (comparator? c?))) \
             (c? 1)",
            "#f",
        )],
    );
    assert_program_raises(
        &mut interpreter,
        "(import (scheme base) (only (srfi 128) no-such-name))",
        "identifier not in import set",
        &["no-such-name", "(srfi 128)"],
    );
}

#[test]
fn the_hashmap_library_is_provided_beside_the_other_two_that_share_a_name() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[
            (
                "(cond-expand ((library (srfi 146 hash)) 'y) (else 'n))",
                "y",
            ),
            ("(import (srfi 146 hash)) (hashmap? 1)", "#f"),
        ],
    );
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (srfi 128) (srfi 146) (srfi 146 hash))
                 (list (comparator? 1) (mapping? 1) (hashmap? 1))",
                "(#f #f #f)",
            ),
            (
                "(import (scheme base) (srfi 146 hash) (srfi 146) (srfi 128))
                 (hashmap-size (hashmap (make-default-comparator) 'a 1))",
                "1",
            ),
        ],
    );
    assert!(calls.borrow().is_empty());
}

#[test]
fn the_four_provided_libraries_import_together_with_no_resolver_call() {
    let mut interpreter = Interpreter::new();
    let calls = serve_libraries(&mut interpreter, &[]);
    assert_values(
        &mut interpreter,
        &[
            ("(cond-expand ((library (srfi 113)) 'y) (else 'n))", "y"),
            (
                "(cond-expand ((library (srfi 146 hash)) 'y) (else 'n))",
                "y",
            ),
        ],
    );
    assert_programs(
        &mut interpreter,
        &[
            (
                "(import (scheme base) (srfi 128) (srfi 146) (srfi 146 hash) (srfi 113))
                 (list (comparator? 1) (mapping? 1) (hashmap? 1) (set? 1) (bag? 1))",
                "(#f #f #f #f #f)",
            ),
            (
                "(import (scheme base) (srfi 113) (srfi 146 hash) (srfi 146) (srfi 128))
                 (bag-size (bag (make-default-comparator) 'a 'a))",
                "2",
            ),
        ],
    );
    assert!(calls.borrow().is_empty());
}

#[test]
fn a_fresh_evaluation_binds_none_of_the_provided_names() {
    let mut interpreter = Interpreter::new();
    for name in [
        "mapping",
        "set",
        "bag",
        "make-comparator",
        "comparator-if<=>",
        "bag-sum",
    ] {
        assert_raises(&mut interpreter, name, "unbound variable", &[name]);
    }
}
