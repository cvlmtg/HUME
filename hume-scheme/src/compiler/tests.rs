use super::*;
use crate::heap::PairHandle;
use crate::symbol::SymbolTable;
use crate::testing::{Compilation, MILLION, as_pair, at, compile_source, compile_unit};

/// The outcome of compiling the one datum of a source against fresh
/// globals.
struct Compiled {
    result: Result<Rc<Unit>, Error>,
    heap: Heap,
    datum: Value,
    globals: Globals,
    /// The span lookups compiling made.
    lookups: usize,
}

fn compile_sole(source: &str) -> Compiled {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let mut globals = Globals::default();
    let Compilation {
        datum,
        result,
        lookups,
    } = compile_source(source, &mut heap, &mut symbols, &mut globals);
    Compiled {
        result,
        heap,
        datum,
        globals,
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
    // a b a c a f a b d
    let compiled = compile_sole("(begin (define a b) (set! a c) (if a (f a b) d))");
    assert!(compiled.result.is_ok());
    assert_eq!(compiled.globals.resolutions, 9);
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

/// The unit `source`'s one datum compiles to against fresh globals. Panics
/// when it does not compile.
fn compiled_unit(source: &str) -> Rc<Unit> {
    compile_unit(
        source,
        &mut Heap::default(),
        &mut SymbolTable::default(),
        &mut Globals::default(),
    )
}

#[test]
fn captures_propagate_through_intermediate_lambdas() {
    let unit = compiled_unit("(lambda (a) (lambda () (lambda () a)))");
    let captures: Vec<&[CaptureSource]> =
        unit.codes.iter().map(|code| &code.captures[..]).collect();
    assert_eq!(
        captures,
        [
            &[][..],
            &[],
            &[CaptureSource::Local(0)],
            &[CaptureSource::Capture(0)],
        ]
    );
}

#[test]
fn boxed_only_when_captured_and_assigned() {
    let unit = compiled_unit(
        "(lambda (neither captured assigned both) \
           (lambda () captured both) (set! assigned 1) (set! both 2))",
    );
    let boxed: Vec<u32> = unit.codes[1]
        .instructions
        .iter()
        .filter_map(|&instr| match instr {
            Instr::BoxLocal(slot) => Some(slot),
            _ => None,
        })
        .collect();
    assert_eq!(boxed, [3]);
}

#[test]
fn tail_context_follows_section_3_5() {
    let unit = compiled_unit(
        "(f (lambda () (a) (if (b) (c (d)) (begin (e) (g)))) \
            (lambda () (set! z (h))) \
            (case-lambda (() (m)) ((x) (n) (o))))",
    );
    let calls: Vec<Vec<(&str, u32)>> = unit
        .codes
        .iter()
        .map(|code| {
            code.instructions
                .iter()
                .filter_map(|&instr| match instr {
                    Instr::Call(argc) => Some(("call", argc)),
                    Instr::TailCall(argc) => Some(("tail call", argc)),
                    _ => None,
                })
                .collect()
        })
        .collect();
    assert_eq!(
        calls,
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
fn the_unspecified_value_takes_no_constant() {
    for source in ["(if a b)", "(begin)", "(lambda () (if a b) (if c d))"] {
        assert!(compiled_unit(source).constants.is_empty(), "{source}");
    }
}
