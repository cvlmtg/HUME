use rustc_hash::FxHashSet;

use super::*;
use crate::code::CodeIndex;
use crate::globals::GlobalSlot;
use crate::heap::PairHandle;
use crate::testing::{
    Compilation, MILLION, as_pair, at, compile_form, compile_source, form_unit, top_level, unit_of,
};
use crate::toplevel::TopLevel;

const CELL_0: CellIndex = CellIndex::new(0);
const CAPTURE_0: CaptureIndex = CaptureIndex::new(0);
const CAPTURE_1: CaptureIndex = CaptureIndex::new(1);
const CODE_2: CodeIndex = CodeIndex::new(2);
const CODE_3: CodeIndex = CodeIndex::new(3);

/// The outcome of compiling the one datum of a source in a fresh
/// interaction environment.
struct Compiled {
    result: Result<ClosureHandle, Error>,
    heap: Heap,
    datum: Value,
    top: TopLevel,
    /// The span lookups compiling made.
    lookups: usize,
}

fn compile_sole(source: &str) -> Compiled {
    let (mut heap, mut top) = top_level();
    let Compilation {
        datum,
        result,
        lookups,
    } = compile_source(source, &mut heap, &mut top);
    Compiled {
        result,
        heap,
        datum,
        top,
        lookups,
    }
}

/// The error compiling `compiled` returned. Panics when it compiled.
fn compile_error(compiled: &Compiled) -> &Error {
    let Err(error) = &compiled.result else {
        panic!("the source compiles");
    };
    error
}

/// `(f (f (... (f x))))`, `MILLION` applications deep.
fn deep_application() -> String {
    "(f ".repeat(MILLION) + "x" + &")".repeat(MILLION)
}

#[test]
fn global_references_resolve_once_at_compile_time() {
    let at_construction = top_level().1.stats.resolutions;
    // a b a c a f a b d
    let compiled = compile_sole("(begin (define a b) (set! a c) (if a (f a b) d))");
    assert!(compiled.result.is_ok());
    assert_eq!(compiled.top.stats.resolutions - at_construction, 9);
}

#[test]
fn a_unit_lists_every_location_its_code_names() {
    let (mut heap, mut top) = top_level();
    let form = compile_form(
        "(begin (define a b) (set! a c) (lambda () d))",
        &mut heap,
        &mut top,
    );
    let unit = unit_of(&heap, form);
    let held: FxHashSet<GlobalSlot> = heap.environment(top.interaction()).locations().collect();
    assert!(unit.locations().iter().all(|slot| held.contains(slot)));
    let mut names: Vec<&str> = unit
        .locations()
        .iter()
        .map(|&slot| heap.symbol_name(heap.locations().name(slot)))
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["a", "b", "c", "d"]);

    let [read, assigned, defined] = ["r", "s", "t"].map(|name| {
        let name = heap.intern(name);
        heap.locations_mut().mint(name)
    });
    let r0 = Reg::new(0);
    let unit = form_unit(
        Vec::new(),
        vec![
            Instr::Global {
                dst: r0,
                slot: read,
            },
            Instr::SetGlobal {
                slot: assigned,
                src: r0,
            },
            Instr::DefineGlobal {
                slot: defined,
                src: r0,
            },
            Instr::Global {
                dst: r0,
                slot: read,
            },
            Instr::Return { src: r0 },
        ],
        1,
        Vec::new(),
    );
    let listed: FxHashSet<GlobalSlot> = unit.locations().iter().copied().collect();
    assert_eq!(unit.locations().len(), 3);
    assert_eq!(listed, FxHashSet::from_iter([read, assigned, defined]));
}

/// `(begin (g) (g) ... (g))`, `MILLION` list forms wide.
fn wide_begin() -> String {
    "(begin ".to_owned() + &"(g) ".repeat(MILLION) + ")"
}

/// Compilation is slowest on deep nesting and on a wide list whose elements
/// are lists.
#[test]
fn a_million_deep_application_compiles() {
    assert!(compile_sole(&deep_application()).result.is_ok());
}

#[test]
fn a_million_wide_begin_of_applications_compiles() {
    assert!(compile_sole(&wide_begin()).result.is_ok());
}

#[test]
fn compiling_looks_up_each_pair_span_at_most_once() {
    let compiled = compile_sole(&deep_application());
    assert!(compiled.result.is_ok());
    assert!(compiled.lookups <= MILLION + 1, "{}", compiled.lookups);
}

#[test]
fn syntax_errors_name_the_form_and_its_span() {
    let compiled = compile_sole("(if)");
    let error = compile_error(&compiled);
    assert_eq!(error.message(), "malformed if");
    let [Value::Pair(form)] = *error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    assert_eq!(form, as_pair(compiled.datum));
    assert_eq!(error.backtrace(), [at(Some(0..4))]);

    let compiled = compile_sole("(f (if))");
    let error = compile_error(&compiled);
    assert_eq!(error.message(), "malformed if");
    let operand = compiled
        .heap
        .car(as_pair(compiled.heap.cdr(as_pair(compiled.datum))));
    let [Value::Pair(form)] = *error.irritants() else {
        panic!("irritants {:?}", error.irritants());
    };
    assert_eq!(form, as_pair(operand));
    assert_eq!(error.backtrace(), [at(Some(3..7))]);
}

/// Asserts that `source` is a malformed application whose irritant is the
/// pair `form` picks out of the datum.
fn assert_circular_application(source: &str, form: fn(&Heap, PairHandle) -> PairHandle) {
    let compiled = compile_sole(source);
    let error = compile_error(&compiled);
    assert_eq!(error.message(), "malformed application", "{source}");
    let [Value::Pair(irritant)] = *error.irritants() else {
        panic!("{source}: irritants {:?}", error.irritants());
    };
    assert_eq!(
        irritant,
        form(&compiled.heap, as_pair(compiled.datum)),
        "{source}"
    );
}

#[test]
fn a_circular_form_is_a_syntax_error() {
    // The `if`'s test, the second element of the form.
    fn test(heap: &Heap, form: PairHandle) -> PairHandle {
        as_pair(heap.car(as_pair(heap.cdr(form))))
    }

    assert_circular_application("#0=(f #0#)", |_, form| form);
    assert_circular_application("(if #0=(g . #0#) 1 2)", test);
    // The cdr cycle starts after a tail and has a period above 1.
    assert_circular_application("(if (g a . #0=(b c . #0#)) 1 2)", test);
    // The cycle runs through a car and a cdr.
    assert_circular_application("(f . #0=(g #0#))", |heap, form| as_pair(heap.cdr(form)));
}

#[test]
fn shared_forms_compile() {
    for source in ["(f #0=(g) #0#)", "(f #0=(g . #1=(h)) . #1#)"] {
        assert!(compile_sole(source).result.is_ok(), "{source}");
    }
}

/// The unit `source`'s one datum compiles to in a fresh interaction
/// environment. Panics when it does not compile.
fn compiled_unit(source: &str) -> Rc<Unit> {
    let (mut heap, mut top) = top_level();
    let form = compile_form(source, &mut heap, &mut top);
    unit_of(&heap, form)
}

#[test]
fn an_or_test_binds_its_variable_only_for_a_second_test_that_names_it() {
    let operands = " b".repeat(40);
    let unit = compiled_unit(&format!("(lambda (a b) (if (or a (list{operands})) 1 2))"));
    let binds_false = |unit: &Unit| {
        unit.constants
            .iter()
            .any(|constant| matches!(constant, Value::Bool(false)))
    };
    assert!(!binds_false(&unit), "{:?}", unit.codes[1].instructions);
    let unit = compiled_unit("(lambda (a b) (if ((lambda (x) (if x x (list b x))) a) 1 2))");
    assert!(binds_false(&unit));
}

#[test]
fn captures_propagate_through_intermediate_lambdas() {
    let unit = compiled_unit("(lambda (a) (lambda () (lambda () a)))");
    let captures: Vec<&[Option<CaptureSource>]> =
        unit.codes.iter().map(|code| &code.captures[..]).collect();
    assert_eq!(
        captures,
        [
            &[][..],
            &[],
            &[Some(CaptureSource::Local(Reg::new(0)))],
            &[Some(CaptureSource::Capture(CAPTURE_0))],
        ]
    );
}

#[test]
fn boxed_only_when_captured_and_assigned() {
    let unit = compiled_unit(
        "(lambda (neither captured assigned both) \
           (lambda () captured both) (set! assigned 1) (set! both 2))",
    );
    let boxed: Vec<Reg> = unit.codes[1]
        .instructions
        .iter()
        .filter_map(|&instr| match instr {
            Instr::InitBox { src, .. } => Some(src),
            _ => None,
        })
        .collect();
    assert_eq!(boxed, [Reg::new(3)]);
}

/// The calls and tail calls of each code of `unit`, in order, each with
/// its argument count.
fn calls(unit: &Unit) -> Vec<Vec<(&'static str, u32)>> {
    unit.codes
        .iter()
        .map(|code| {
            code.instructions
                .iter()
                .filter_map(|&instr| match instr {
                    Instr::Call { argc, .. } => Some(("call", argc)),
                    Instr::TailCall { argc, .. } => Some(("tail call", argc)),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

#[test]
fn tail_context_follows_section_3_5() {
    let unit = compiled_unit(
        "(f (lambda () (a) (if (b) (c (d)) (begin (e) (g)))) \
            (lambda () (set! z (h))) \
            (case-lambda (() (m)) ((x) (n) (o))))",
    );
    assert_eq!(
        calls(&unit),
        [
            vec![("call", 3)],
            vec![
                ("call", 0),
                ("call", 0),
                ("call", 0),
                ("tail call", 1),
                ("call", 0),
                ("tail call", 0),
            ],
            vec![("call", 0)],
            vec![("tail call", 0), ("call", 0), ("tail call", 0)],
        ]
    );
}

#[test]
fn derived_forms_put_section_3_5_tails_in_tail_calls() {
    let call = ("call", 0);
    let tail = ("tail call", 0);
    // Each form is the body of a lambda, so its tail positions are the
    // lambda's. The codes after the top-level form's are those of that
    // lambda and of the lambdas the expansion makes inside it, in order. A
    // binding form shares the frame it is in, so it makes no code.
    for (source, expected) in [
        ("(lambda () (and (a) (b)))", vec![vec![call, tail]]),
        // `((lambda (x) (if x x (or (b)))) (a))`.
        ("(lambda () (or (a) (b)))", vec![vec![call, tail]]),
        ("(lambda () (when (a) (b)))", vec![vec![call, tail]]),
        ("(lambda () (unless (a) (b)))", vec![vec![call, tail]]),
        // `((lambda (x) (b)) (a))`.
        ("(lambda () (let ((x (a))) (b)))", vec![vec![call, tail]]),
        ("(lambda () (let* ((x (a))) (b)))", vec![vec![call, tail]]),
        // `letrec*` is `((lambda () (define x (a)) ((lambda () (b)))))`.
        // `letrec` also defines a temporary, which makes no call.
        ("(lambda () (letrec ((x (a))) (b)))", vec![vec![call, tail]]),
        (
            "(lambda () (letrec* ((x (a))) (b)))",
            vec![vec![call, tail]],
        ),
        // `(((lambda () (define loop (lambda (i) (loop (b)))) loop)) (a))`:
        // the loop runs in the frame of its entry, which calls `(a)`, and
        // jumps back once its body has called `(b)`.
        (
            "(lambda () (let loop ((i (a))) (loop (b))))",
            vec![vec![call, call]],
        ),
        // `(if (a) (begin (b)) (begin (c)))`.
        (
            "(lambda () (cond ((a) (b)) (else (c))))",
            vec![vec![call, tail, tail]],
        ),
        // `((lambda (x) (if x (f x) (begin (c)))) (a))`.
        (
            "(lambda () (cond ((a) => f) (else (c))))",
            vec![vec![call, ("tail call", 1), tail]],
        ),
        // `((lambda (x) (if (memv x '(1)) (begin (b)) (begin (c)))) (a))`,
        // where the standard `memv` runs without a call.
        (
            "(lambda () (case (a) ((1) (b)) (else (c))))",
            vec![vec![call, tail, tail]],
        ),
        // `((lambda (x) (if (memv x '(1)) (f x) (g x))) (a))`.
        (
            "(lambda () (case (a) ((1) => f) (else => g)))",
            vec![vec![call, ("tail call", 1), ("tail call", 1)]],
        ),
        // `(let loop ((i (a))) (if (c) (begin (d)) (begin (loop (b)))))`.
        (
            "(lambda () (do ((i (a) (b))) ((c) (d))))",
            vec![vec![call, call, tail, call]],
        ),
        // The scope that binds the keywords shares the frame too.
        (
            "(lambda () (let-syntax () (a) (b)))",
            vec![vec![call, tail]],
        ),
        (
            "(lambda () (letrec-syntax ((m (syntax-rules () ((_) (b))))) (a) (m)))",
            vec![vec![call, tail]],
        ),
    ] {
        let unit = compiled_unit(source);
        assert_eq!(calls(&unit)[1..], expected, "{source}");
    }
}

/// How many closures the codes of `unit` make.
fn closures_made(unit: &Unit) -> usize {
    unit.codes
        .iter()
        .flat_map(|code| &code.instructions)
        .filter(|instr| matches!(instr, Instr::MakeClosure { .. }))
        .count()
}

/// The steps the analyses after expansion take on the form `source`.
fn analysis_steps(source: &str) -> usize {
    let (mut heap, mut top) = top_level();
    compile_form(source, &mut heap, &mut top);
    top.stats.analysis_steps
}

/// A lambda of `n + 1` named `let`s, each in the body of the one before,
/// the innermost looping on itself. The body of each but the outermost
/// jumps to the `let` of the level `exit` gives for its own when `i`
/// reaches `n`, and else enters the next.
fn nested_lets(n: usize, exit: fn(usize) -> usize) -> String {
    let mut form = String::from("(lambda (n) (let a0 ((i 0)) (if (= i n) i (let a1 ((i 0)) ");
    for level in 1..n {
        form.push_str(&format!(
            "(if (= i n) (a{} (+ i 1)) (let a{} ((i 0)) ",
            exit(level),
            level + 1
        ));
    }
    form.push_str(&format!(
        "(if (= i n) (a{} (+ i 1)) (a{n} (+ i 1)))",
        exit(n)
    ));
    form.push_str(&"))".repeat(n - 1));
    form.push_str("))))");
    form
}

/// A lambda of `n` named `let`s, each but the first in a lambda the one
/// before returns when `i` reaches `n`.
fn alternating_loops_and_lambdas(n: usize) -> String {
    let mut form = String::from("(lambda (n) ");
    for level in 0..n {
        form.push_str(&format!("(let l{level} ((i 0)) (if (= i n) (lambda () "));
    }
    form.push('n');
    for level in (0..n).rev() {
        form.push_str(&format!(") (l{level} (+ i 1))))"));
    }
    form.push(')');
    form
}

/// A shape of form, by its name and the form of it that has a given
/// number of parts.
type Shape = (&'static str, fn(usize) -> String);

#[test]
fn the_passes_after_expansion_cost_in_proportion() {
    // Each shape, with the form of it that has `n` parts. Four times the
    // parts take less than six times the steps.
    const N: usize = 500;
    let shapes: &[Shape] = &[
        ("a body of one definition and calls", |n| {
            format!("(lambda (f) (define x 0) {} x)", "(f) ".repeat(n))
        }),
        ("a body of definitions", |n| {
            let definitions: String = (0..n).map(|i| format!("(define x{i} {i}) ")).collect();
            format!("(lambda () {definitions} x0)")
        }),
        ("a body of procedure definitions", |n| {
            let definitions: String = (0..n).map(|i| format!("(define (g{i}) {i}) ")).collect();
            format!("(lambda () {definitions} g0)")
        }),
        ("a loop whose jump rotates its parameters", |n| {
            let parameters: String = (0..n).map(|i| format!("(a{i} {i}) ")).collect();
            let rotated: String = (1..n).chain([0]).map(|i| format!("a{i} ")).collect();
            format!(
                "(lambda () (let loop ({parameters} (k 0)) (if (= k 1) a0 (loop {rotated} (+ k 1)))))"
            )
        }),
        ("sibling named lets", |n| {
            let loops: String = (0..n)
                .map(|i| format!("(let l{i} ((i 0)) (if (= i n) i (l{i} (+ i 1)))) "))
                .collect();
            format!("(lambda (n) {loops})")
        }),
        (
            "named lets nested, each jumping to the one around it",
            |n| nested_lets(n, |level| level - 1),
        ),
        ("named lets nested, each jumping to the outermost", |n| {
            nested_lets(n, |_| 0)
        }),
        (
            "named lets and lambdas nested alternately",
            alternating_loops_and_lambdas,
        ),
    ];
    for &(shape, form) in shapes {
        let (small, large) = (analysis_steps(&form(N)), analysis_steps(&form(4 * N)));
        assert!(
            large < 6 * small,
            "{shape}: {small} steps for {N} parts, {large} for {}",
            4 * N
        );
    }
}

#[test]
fn a_loop_makes_no_closure() {
    // Each source with the closures its code makes, the top-level form's
    // lambda among them.
    for (source, closures) in [
        (
            "(lambda (n) (let loop ((i 0)) (if (= i n) i (loop (+ i 1)))))",
            1,
        ),
        ("(lambda (n) (do ((i 0 (+ i 1))) ((= i n) i)))", 1),
        (
            "(lambda (n) (define (loop i) (if (= i n) i (loop (+ i 1)))) (loop 0))",
            1,
        ),
        (
            "(lambda (n) (let outer ((i 0)) (let inner ((j 0)) \
               (cond ((= i n) i) ((= j n) (outer (+ i 1))) (else (inner (+ j 1)))))))",
            1,
        ),
        (
            "(lambda (n) (+ 1 (let loop ((i 0)) (if (= i n) i (loop (+ i 1))))))",
            1,
        ),
        // The loop's variable is a value, a call's operand in no tail
        // position, an operator inside another lambda, assigned, called
        // twice from outside, called with another argument count, or
        // called before its definition.
        (
            "(lambda (n) (let loop ((i 0)) (if (= i n) loop (loop (+ i 1)))))",
            2,
        ),
        (
            "(lambda (n) (let loop ((i 0)) (if (= i n) 0 (+ 1 (loop (+ i 1))))))",
            2,
        ),
        (
            "(lambda (n l) (let loop ((i 0)) (if (= i n) i (for-each (lambda (x) (loop x)) l))))",
            3,
        ),
        ("(lambda (n) (let loop ((i 0)) (set! loop #f) i))", 2),
        (
            "(lambda (n) (define (loop i) (if (= i n) i (loop (+ i 1)))) (+ (loop 0) (loop 1)))",
            2,
        ),
        (
            "(lambda (n) (define (loop i) (if (= i n) i (loop (+ i 1) 2))) (loop 0))",
            2,
        ),
        ("(lambda (n) (define x (loop 0)) (define (loop i) i) x)", 2),
        // A procedure called once, from a loop that runs in the frame,
        // runs there too, in whichever order the two are defined and
        // however deep they nest.
        ("(lambda (n) (define (a) (b)) (define (b) n) (a))", 1),
        ("(lambda (n) (define (b) n) (define (a) (b)) (a))", 1),
        (
            "(lambda (n) (define (x) (define (m) (define (c) n) (c)) (m)) (x))",
            1,
        ),
        (
            "(lambda (n) (let loop ((i 0)) (define (next) (loop (+ i 1))) \
               (if (= i n) i (next))))",
            1,
        ),
        (
            "(lambda (n) (let a ((i 0)) (let b ((j 0)) (let c ((k 0)) \
               (cond ((= i n) i) ((= j n) (a (+ i 1))) ((= k n) (b (+ j 1))) \
                     (else (c (+ k 1))))))))",
            1,
        ),
        // Two procedures that call each other are each called from the
        // other's frame. A procedure entered from a loop that runs before
        // its definition, and a loop whose body calls it from no tail
        // position, are closures.
        (
            "(lambda (n) (define (step i) (lp (+ i 1))) \
               (define (lp i) (if (= i n) i (step i))) (lp 0))",
            3,
        ),
        (
            "(lambda (n) (define (a) (b)) (define z (a)) (define (b) n) z)",
            2,
        ),
        (
            "(lambda (n) (let loop ((i 0)) (define (h) (loop (+ i 1))) \
               (if (= i n) i (+ 1 (h)))))",
            2,
        ),
    ] {
        assert_eq!(closures_made(&compiled_unit(source)), closures, "{source}");
    }
    for exit in [|level| level - 1, |_| 0] {
        let source = nested_lets(20, exit);
        assert_eq!(closures_made(&compiled_unit(&source)), 1, "{source}");
    }
}

#[test]
fn a_definition_no_code_can_read_early_needs_no_check() {
    // Each source with whether its codes read or assign a variable through
    // a checked instruction, and how many boxes they make.
    for (source, checked, boxes) in [
        (
            "(lambda (n) (define (down k) (if (= k 0) 'done (step k))) \
               (define (step k) (down (- k 1))) (down n))",
            false,
            0,
        ),
        (
            "(lambda (n) (define v (make-vector n 0)) (vector-fill! v 1) v)",
            false,
            0,
        ),
        (
            "(lambda () (letrec ((ev? (lambda (k) (if (= k 0) #t (od? (- k 1))))) \
                                 (od? (lambda (k) (if (= k 0) #f (ev? (- k 1)))))) \
               (ev? 10)))",
            false,
            0,
        ),
        (
            "(lambda () (define (inc!) (set! count (+ count 1)) count) (define count 0) \
               (inc!) (inc!))",
            false,
            1,
        ),
        // `(h)` runs before `y` is defined: `h` is a loop, so `y` is a
        // checked cell, and a box when `h` is a closure that holds it.
        (
            "(lambda () (define (h) y) (define z (h)) (define y 2) z)",
            true,
            0,
        ),
        (
            "(lambda () (define (h) y) (define z (list (h) (h))) (define y 2) z)",
            true,
            1,
        ),
        // `h` runs where it is entered, after `y` is defined, so `(f)`
        // running code before that definition reaches no read of `y`.
        (
            "(lambda (f) (define (h) y) (define w (f)) (define y 2) (h))",
            false,
            0,
        ),
    ] {
        let unit = compiled_unit(source);
        let instructions: Vec<Instr> = unit
            .codes
            .iter()
            .flat_map(|code| code.instructions.iter().copied())
            .collect();
        let checks = instructions.iter().any(|instr| {
            matches!(
                instr,
                Instr::CheckedCell { .. }
                    | Instr::CheckedSetCell { .. }
                    | Instr::CheckedCapture { .. }
                    | Instr::CheckedSetCapture { .. }
            )
        });
        let made = instructions
            .iter()
            .filter(|instr| matches!(instr, Instr::InitBox { .. } | Instr::BoxCell { .. }))
            .count();
        assert_eq!(
            (checks, made),
            (checked, boxes),
            "{source}: {instructions:?}"
        );
    }
}

#[test]
fn a_directly_applied_lambda_makes_no_closure() {
    // Each source with the closures its code makes: the lambda the
    // top-level form makes, and each lambda the source writes that is not
    // applied where it stands.
    for (source, closures) in [
        ("(lambda (a) ((lambda (x y) (x y)) a 1))", 1),
        ("(lambda (a) (let ((x a)) (lambda () x)))", 2),
        ("(lambda (a) (let* ((x a) (y x)) (set! y 2) y))", 1),
        ("(lambda (a) (or a (a) (a)))", 1),
        ("(lambda (a) (case a ((1) 'one) (else 'other)))", 1),
        ("(lambda (a) (cond ((a) => a) (else 1)))", 1),
        ("(lambda (a) (letrec ((f (lambda () (f)))) (f)))", 2),
        (
            "(lambda (a) (let-syntax ((m (syntax-rules () ((_) a)))) (m)))",
            1,
        ),
    ] {
        let unit = compiled_unit(source);
        let made: usize = unit
            .codes
            .iter()
            .map(|code| {
                code.instructions
                    .iter()
                    .filter(|instr| matches!(instr, Instr::MakeClosure { .. }))
                    .count()
            })
            .sum();
        assert_eq!(made, closures, "{source}");
    }
    // A parameter only a lambda inside the scope reaches is captured, and
    // nothing the scope's own body reads is. It is assigned, so it lives in
    // a cell, the scope's first.
    let unit = compiled_unit("(lambda (a) (let ((x a)) (set! x 2) (lambda () x)))");
    assert_eq!(unit.codes[1].captures, []);
    assert_eq!(unit.codes[2].captures, [Some(CaptureSource::Cell(CELL_0))]);
}

#[test]
fn a_million_deep_or_wide_derived_form_compiles() {
    let sources = [
        // Each level's init reads the outermost variable.
        "(let ((a 1)) ".to_owned()
            + &"(let ((b a)) ".repeat(MILLION)
            + "b"
            + &")".repeat(MILLION + 1),
        "(and ".repeat(MILLION) + "x" + &")".repeat(MILLION),
        "(begin ".to_owned() + &"(when (g) (g)) ".repeat(MILLION) + ")",
        "(and ".to_owned() + &"(g) ".repeat(MILLION) + ")",
        "(let* (".to_owned() + &"(x 1) ".repeat(MILLION) + ") x)",
        "(cond ".to_owned() + &"((g) (g)) ".repeat(MILLION) + ")",
        "(case (g) ".to_owned()
            + &(0..MILLION)
                .map(|datum| format!("(({datum}) (g)) "))
                .collect::<String>()
            + ")",
        "`(".to_owned() + &",(g) ".repeat(MILLION) + ")",
        "`".to_owned() + &"(".repeat(MILLION) + ",(g)" + &")".repeat(MILLION),
    ];
    for source in sources {
        let compiled = compile_sole(&source);
        assert!(compiled.result.is_ok(), "{:?}", &source[..20]);
    }
}

#[test]
fn a_million_deep_transformer_spec_compiles_and_drops() {
    let list = |inner: &str| "(".repeat(MILLION) + inner + &")".repeat(MILLION);
    let vector = |inner: &str| "#(".repeat(MILLION) + inner + &")".repeat(MILLION);
    let patterns = [list("x"), vector("x")].map(|deep| format!("(syntax-rules () ((_ {deep}) 1))"));
    let templates = [list("1"), vector("1")].map(|deep| format!("(syntax-rules () ((_) '{deep}))"));
    // A top-level keyword drops with its environment, a local one when its
    // scope closes, and a use's expansion once it is expanded.
    let sources = patterns
        .iter()
        .chain(&templates)
        .flat_map(|spec| {
            [
                format!("(define-syntax m {spec})"),
                format!("(let-syntax ((m {spec})) 1)"),
            ]
        })
        .chain(
            templates
                .iter()
                .map(|spec| format!("(let-syntax ((m {spec})) (m))")),
        );
    for source in sources {
        let compiled = compile_sole(&source);
        assert!(compiled.result.is_ok(), "{:?}", compile_error(&compiled));
    }
    // The template the spec's last rule had built so far drops with the
    // error.
    let failing = format!(
        "(define-syntax m (syntax-rules () ((_) ({} ...))))",
        list("1")
    );
    let compiled = compile_sole(&failing);
    assert_eq!(compile_error(&compiled).message(), "malformed syntax-rules");
}

#[test]
fn a_million_deep_macro_nest_compiles() {
    let wrap = "(define-syntax wrap (syntax-rules () ((_ e) (let ((v 1)) e))))";
    // The innermost operand reads the variable bound outside every level.
    let nest = format!(
        "(begin {wrap} (let ((x 1)) {}x{}))",
        "(wrap ".repeat(MILLION),
        ")".repeat(MILLION)
    );
    let compiled = compile_sole(&nest);
    let Ok(form) = compiled.result else {
        panic!("the nest does not compile: {:?}", compile_error(&compiled));
    };
    let unit = unit_of(&compiled.heap, form);
    // Every `let` shares the top-level form's frame, which holds the outer
    // `x` and each level's `v` at once.
    assert_eq!(unit.codes.len(), 1);
    assert_eq!(unit.codes[0].registers as usize, MILLION + 1);

    let spread = format!(
        "(begin \
           (define-syntax spread (syntax-rules () ((_ a ... b c) (f a ... b c)))) \
           (spread {}))",
        "(g) ".repeat(MILLION)
    );
    let compiled = compile_sole(&spread);
    assert!(compiled.result.is_ok(), "{:?}", compile_error(&compiled));

    let groups = format!(
        "(begin \
           (define-syntax regroup (syntax-rules () ((_ (a b ...) ...) (f (g b ... a) ...)))) \
           (regroup {}))",
        format!("(a {}) ", "b ".repeat(1000)).repeat(1000)
    );
    let compiled = compile_sole(&groups);
    assert!(compiled.result.is_ok(), "{:?}", compile_error(&compiled));
}

/// A macro whose template splices its operands into a derived form builds
/// that form's list, so its rewrites read their remainders from a built list.
#[test]
fn a_million_operand_macro_built_derived_form_compiles() {
    let clause = "((g) (g)) ".repeat(MILLION);
    let datum_clauses = (0..MILLION)
        .map(|datum| format!("(({datum}) (g)) "))
        .collect::<String>();
    let bindings = "(x 1) ".repeat(MILLION);
    let operands = "(g) ".repeat(MILLION);
    for (rule, use_site) in [
        ("((_ e ...) (and e ...))", format!("(m {operands})")),
        ("((_ e ...) (or e ...))", format!("(m {operands})")),
        ("((_ c ...) (cond c ...))", format!("(m {clause})")),
        (
            "((_ k c ...) (case k c ...))",
            format!("(m (g) {datum_clauses})"),
        ),
        (
            "((_ (b ...) x) (let* (b ...) x))",
            format!("(m ({bindings}) x)"),
        ),
    ] {
        let source = format!("(begin (define-syntax m (syntax-rules () {rule})) {use_site})");
        let compiled = compile_sole(&source);
        assert!(
            compiled.result.is_ok(),
            "{rule}: {:?}",
            compile_error(&compiled)
        );
    }
}

#[test]
fn the_unspecified_value_takes_no_constant() {
    for source in ["(if a b)", "(begin)", "(lambda () (if a b) (if c d))"] {
        assert!(compiled_unit(source).constants.is_empty(), "{source}");
    }
}

#[test]
fn a_clause_boxes_a_captured_definition_before_any_init_runs() {
    let unit =
        compiled_unit("(lambda (p) (define a (p (lambda () b))) (define b 2) (lambda () b))");
    let instructions = &unit.codes[1].instructions[..];
    // `a`'s init passes `p` a closure that reads `b`, so `b` takes cell 0
    // and is captured, and its box is made before that init runs. `a` is
    // read only after its definition, in register 1, past `p`'s.
    assert!(
        matches!(
            instructions,
            [
                Instr::BoxCell { cell: CELL_0 },
                Instr::Move { .. },
                Instr::MakeClosure { code: CODE_2, .. },
                Instr::Call { .. },
                Instr::Move { dst, .. },
                Instr::Constant { .. },
                Instr::SetCell { cell: CELL_0, .. },
                Instr::MakeClosure { code: CODE_3, .. },
                Instr::Return { .. },
            ] if *dst == Reg::new(1)
        ),
        "{instructions:?}"
    );
    let Clauses::Lambda(clause) = unit.codes[1].clauses else {
        panic!("a lambda has one clause");
    };
    assert_eq!(clause.cells, 1);
}

#[test]
fn only_a_defined_variable_is_read_and_assigned_checked() {
    let (mut heap, mut top) = top_level();
    let form = compile_form(
        "(lambda (p) (define e (p (lambda () d))) (define d 1) \
           p d (set! d 2) (lambda () p d (set! d 3)))",
        &mut heap,
        &mut top,
    );
    let unit = unit_of(&heap, form);
    let outer = &unit.codes[1].instructions[..];
    // `e`'s init passes `p` a closure that reads `d` before its definition
    // runs. A read of `p` for its effect is no instruction, as a read of a
    // capture that needs no check is.
    let [
        Instr::BoxCell { cell: CELL_0 },
        Instr::Move { .. },
        Instr::MakeClosure { code: CODE_2, .. },
        Instr::Call { .. },
        Instr::Move { .. },
        Instr::Constant { .. },
        Instr::SetCell { cell: CELL_0, .. },
        Instr::CheckedCell {
            cell: CELL_0,
            name: read,
            ..
        },
        Instr::Constant { .. },
        Instr::CheckedSetCell {
            cell: CELL_0,
            name: assigned,
            ..
        },
        Instr::MakeClosure { code: CODE_3, .. },
        Instr::Return { .. },
    ] = *outer
    else {
        panic!("{outer:?}");
    };
    let inner = &unit.codes[3].instructions[..];
    let [
        Instr::CheckedCapture {
            capture: CAPTURE_1,
            name: captured_read,
            ..
        },
        Instr::Constant { .. },
        Instr::CheckedSetCapture {
            capture: CAPTURE_1,
            name: captured_assigned,
            ..
        },
        Instr::Unspecified { .. },
        Instr::Return { .. },
    ] = *inner
    else {
        panic!("{inner:?}");
    };
    // The unit holds the variable's name once.
    assert_eq!([assigned, captured_read, captured_assigned], [read; 3]);
    let Value::Symbol(name) = unit.constants[read.index()] else {
        panic!("constant {read:?} is {:?}", unit.constants[read.index()]);
    };
    assert_eq!(heap.symbol_name(name), "d");
}

#[test]
fn a_jump_stages_an_argument_only_when_an_operand_still_uses_its_parameter() {
    use Passed::{Direct, Kept, Staged};
    let read = |operand, parameter| Use {
        operand,
        parameter,
        assigns: false,
    };
    // `(loop (+ i 1) (+ acc i))`: the second operand reads the first
    // parameter.
    let later_reads = [read(1, 0)];
    assert_eq!(
        passing(2, |_| false, &later_reads, false),
        [(0, Staged), (1, Direct)]
    );
    assert_eq!(
        passing(2, |_| false, &later_reads, true),
        [(1, Direct), (0, Direct)]
    );
    // `(loop b a)`: each operand reads the other's parameter.
    let swap = [read(0, 1), read(1, 0)];
    assert_eq!(
        passing(2, |_| false, &swap, true),
        [(0, Staged), (1, Direct)]
    );
    // `(loop b c a)`: one temporary opens the ring. Once the first operand
    // has read `b`, the second may write it, and then the third `c`.
    let ring = [read(0, 1), read(1, 2), read(2, 0)];
    assert_eq!(
        passing(3, |_| false, &ring, true),
        [(0, Staged), (1, Direct), (2, Direct)]
    );
    // `(loop i (+ acc i))`: the first operand is its parameter, which a
    // read leaves as it is and an assignment does not.
    assert_eq!(
        passing(2, |position| position == 0, &later_reads, false),
        [(0, Kept), (1, Direct)]
    );
    let later_assigns = [Use {
        operand: 1,
        parameter: 0,
        assigns: true,
    }];
    assert_eq!(
        passing(2, |position| position == 0, &later_assigns, false),
        [(0, Staged), (1, Direct)]
    );
}
