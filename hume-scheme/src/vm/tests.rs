use super::*;
use crate::code::{Arity, Reg, Takes};
use crate::error::Span;
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::testing::{
    SOURCE_NAME, as_fixnum, as_pair, at, compile_form, fill_to_the_floor, form_unit, halt_error,
    top_level,
};
use crate::toplevel::TopLevel;

/// The compiled form `source` holds.
fn compiled_form(
    source: &str,
    heap: &mut Heap,
    symbols: &mut SymbolTable,
    top: &mut TopLevel,
) -> Value {
    Value::Closure(compile_form(source, heap, symbols, top))
}

#[test]
fn the_vm_stays_usable_after_an_error() {
    let (mut heap, mut symbols, mut top) = top_level();
    let mut vm = Vm::default();
    let failing = compiled_form("(1 2)", &mut heap, &mut symbols, &mut top);
    let failing = heap.root(failing);
    let error = halt_error(
        vm.run(&mut heap, &mut symbols, &mut top, &failing, &[]),
        "1 is not a procedure",
    );
    assert_eq!(error.message(), "not a procedure");
    assert!(vm.stacks.is_empty());

    let succeeding = compiled_form("(if #t 1 2)", &mut heap, &mut symbols, &mut top);
    let succeeding = heap.root(succeeding);
    let value = vm
        .run(&mut heap, &mut symbols, &mut top, &succeeding, &[])
        .expect("the form runs");
    assert_eq!(as_fixnum(value), 1);
}

/// A native of `heap` named `sum` that adds its three fixnum arguments.
fn sum(heap: &mut Heap, symbols: &mut SymbolTable) -> Value {
    Value::Native(heap.alloc_native(
        symbols.intern("sum"),
        Arity::Exactly(3),
        |_, _, arguments| Ok(Value::Fixnum(arguments.iter().map(|&n| as_fixnum(n)).sum())),
    ))
}

#[test]
fn run_leaves_the_stack_empty() {
    let (mut heap, mut symbols, mut top) = top_level();
    let mut vm = Vm::default();
    let form = compiled_form("(if #t (begin 1 2) 3)", &mut heap, &mut symbols, &mut top);
    let form = heap.root(form);
    let value = vm
        .run(&mut heap, &mut symbols, &mut top, &form, &[])
        .expect("the form runs");
    assert_eq!(as_fixnum(value), 2);
    assert!(vm.stacks.is_empty());

    let procedure = sum(&mut heap, &mut symbols);
    let procedure = heap.root(procedure);
    let arguments = [1, 2, 4].map(|n| heap.root(Value::Fixnum(n)));
    let value = vm
        .run(
            &mut heap,
            &mut symbols,
            &mut top,
            &procedure,
            &arguments.each_ref(),
        )
        .expect("the native accepts three arguments");
    assert_eq!(as_fixnum(value), 7);
    assert!(vm.stacks.is_empty());

    let form = compiled_form("(lambda (a b) b)", &mut heap, &mut symbols, &mut top);
    let form = heap.root(form);
    let procedure = vm
        .run(&mut heap, &mut symbols, &mut top, &form, &[])
        .expect("the form runs");
    let procedure = heap.root(procedure);
    let arguments = [1, 2].map(|n| heap.root(Value::Fixnum(n)));
    let value = vm
        .run(
            &mut heap,
            &mut symbols,
            &mut top,
            &procedure,
            &arguments.each_ref(),
        )
        .expect("the closure accepts two arguments");
    assert_eq!(as_fixnum(value), 2);
    assert!(vm.stacks.is_empty());
}

#[test]
fn a_native_error_gets_the_calling_frames_span() {
    let (mut heap, mut symbols, mut top) = top_level();
    let mut vm = Vm::default();
    let failing = Value::Native(heap.alloc_native(
        symbols.intern("fail"),
        Arity::Exactly(1),
        |_, _, arguments| Err(Error::new("refused", [arguments[0]])),
    ));
    let unit = form_unit(
        vec![failing, Value::Fixnum(9)],
        vec![
            Instr::Constant {
                dst: Reg::new(0),
                constant: 0,
            },
            Instr::Constant {
                dst: Reg::new(1),
                constant: 1,
            },
            Instr::Call {
                base: Reg::new(0),
                argc: 1,
                takes: Takes::One,
            },
            Instr::Return { src: Reg::new(0) },
        ],
        2,
        vec![(
            2,
            Span {
                source: SOURCE_NAME.into(),
                range: 5..12,
            },
        )],
    );
    let unit = Value::Closure(heap.alloc_form(unit));
    let unit = heap.root(unit);
    let error = halt_error(
        vm.run(&mut heap, &mut symbols, &mut top, &unit, &[]),
        "the native refuses",
    );
    assert_eq!(error.message(), "refused");
    assert_eq!(error.backtrace(), [at(Some(5..12))]);
}

#[test]
fn a_native_result_is_on_the_stack_before_the_safe_point() {
    let (mut heap, mut symbols, mut top) = top_level();
    let mut vm = Vm::default();
    let fresh_pair = Value::Native(heap.alloc_native(
        symbols.intern("fresh-pair"),
        Arity::Exactly(0),
        |heap, _, _| {
            Ok(Value::Pair(
                heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2)),
            ))
        },
    ));
    let fresh_pair = heap.root(fresh_pair);
    fill_to_the_floor(&mut heap);

    let value = vm
        .run(&mut heap, &mut symbols, &mut top, &fresh_pair, &[])
        .expect("the native takes no arguments");
    assert_eq!(heap.stats.collections, 1);
    let pair = as_pair(value);
    assert_eq!(as_fixnum(heap.car(pair)), 1);
    assert_eq!(as_fixnum(heap.cdr(pair)), 2);
}

#[test]
fn a_tail_call_raises_with_its_callers_slots() {
    for call in [
        "(call-with-values 1 list)",
        "(dynamic-wind 1 2 3)",
        "(with-exception-handler 1 2)",
        "(error)",
        "(map 1 '(2))",
        "(string-for-each char? 5)",
    ] {
        let (mut heap, mut symbols, mut top) = top_level();
        let mut vm = Vm::default();
        let define = format!("(define (f a b) {call})");
        let define = Value::Closure(compile_form(&define, &mut heap, &mut symbols, &mut top));
        let define = heap.root(define);
        vm.run(&mut heap, &mut symbols, &mut top, &define, &[])
            .expect("the definition runs");
        let form = compile_form("(f 7 8)", &mut heap, &mut symbols, &mut top);
        vm.stacks.push(Value::Closure(form));
        vm.call(&mut heap, &mut symbols, 0, Place::Above)
            .expect("the form starts");
        let stop = loop {
            if let Err(stop) = vm.step(&mut heap, &mut symbols, &mut top) {
                break stop;
            }
        };
        assert!(matches!(stop, Stop::Raise(_)), "{call}");
        let base = vm.stacks.top().expect("f's frame is running").base;
        let slots: [Value; 2] = vm.values(base);
        assert!(
            matches!(slots, [Value::Fixnum(7), Value::Fixnum(8)]),
            "{call}: f's slots are {slots:?}"
        );
    }
}
