use super::*;
use crate::code::Arity;
use crate::error::Span;
use crate::heap::Heap;
use crate::symbol::SymbolTable;
use crate::testing::{
    SOURCE_NAME, as_fixnum, as_pair, at, compile_unit, fill_to_the_floor, form_unit,
};

/// The compiled form `source` holds.
fn unit(source: &str, heap: &mut Heap, globals: &mut Globals) -> Rc<Unit> {
    compile_unit(source, heap, &mut SymbolTable::default(), globals)
}

#[test]
fn the_vm_stays_usable_after_an_error() {
    let (mut heap, mut symbols, mut globals, mut vm) = (
        Heap::default(),
        SymbolTable::default(),
        Globals::default(),
        Vm::default(),
    );
    let failing = unit("(1 2)", &mut heap, &mut globals);
    let error = vm
        .run_form(&mut heap, &mut symbols, &mut globals, failing)
        .expect_err("1 is not a procedure");
    assert_eq!(error.message(), "not a procedure");
    assert!(vm.stack.is_empty());
    assert!(vm.frames.is_empty());

    let succeeding = unit("(if #t 1 2)", &mut heap, &mut globals);
    let value = vm
        .run_form(&mut heap, &mut symbols, &mut globals, succeeding)
        .expect("the form runs");
    assert_eq!(as_fixnum(value), 1);
}

/// A native of `heap` named `sum` that adds its three fixnum arguments.
fn sum(heap: &mut Heap, symbols: &mut SymbolTable) -> Value {
    Value::Native(heap.alloc_native(
        symbols.intern("sum"),
        Arity::Exactly(3),
        None,
        |_, _, arguments| Ok(Value::Fixnum(arguments.iter().map(|&n| as_fixnum(n)).sum())),
    ))
}

#[test]
fn run_leaves_the_stack_empty() {
    let (mut heap, mut symbols, mut globals, mut vm) = (
        Heap::default(),
        SymbolTable::default(),
        Globals::default(),
        Vm::default(),
    );
    let form = unit("(if #t (begin 1 2) 3)", &mut heap, &mut globals);
    let value = vm
        .run_form(&mut heap, &mut symbols, &mut globals, form)
        .expect("the form runs");
    assert_eq!(as_fixnum(value), 2);
    assert_eq!(vm.stack.len(), 0);
    assert!(vm.frames.is_empty());

    let procedure = sum(&mut heap, &mut symbols);
    let arguments = [Value::Fixnum(1), Value::Fixnum(2), Value::Fixnum(4)];
    let value = vm
        .run(&mut heap, &mut symbols, &mut globals, procedure, &arguments)
        .expect("the native accepts three arguments");
    assert_eq!(as_fixnum(value), 7);
    assert_eq!(vm.stack.len(), 0);
    assert!(vm.frames.is_empty());

    let form = unit("(lambda (a b) b)", &mut heap, &mut globals);
    let procedure = vm
        .run_form(&mut heap, &mut symbols, &mut globals, form)
        .expect("the form runs");
    let value = vm
        .run(
            &mut heap,
            &mut symbols,
            &mut globals,
            procedure,
            &[Value::Fixnum(1), Value::Fixnum(2)],
        )
        .expect("the closure accepts two arguments");
    assert_eq!(as_fixnum(value), 2);
    assert_eq!(vm.stack.len(), 0);
    assert!(vm.frames.is_empty());
}

#[test]
fn a_native_error_gets_the_calling_frames_span() {
    let (mut heap, mut symbols, mut vm) = (Heap::default(), SymbolTable::default(), Vm::default());
    let failing = Value::Native(heap.alloc_native(
        symbols.intern("fail"),
        Arity::Exactly(1),
        None,
        |_, _, arguments| Err(Error::new("refused", [arguments[0]])),
    ));
    let unit = form_unit(
        vec![failing, Value::Fixnum(9)],
        vec![
            Instr::Constant(0),
            Instr::Constant(1),
            Instr::Call(1),
            Instr::Return,
        ],
        vec![(
            2,
            Span {
                source: SOURCE_NAME.into(),
                range: 5..12,
            },
        )],
    );
    let error = vm
        .run_form(&mut heap, &mut symbols, &mut Globals::default(), unit)
        .expect_err("the native refuses");
    assert_eq!(error.message(), "refused");
    assert_eq!(error.backtrace(), [at(Some(5..12))]);
}

#[test]
fn a_native_result_is_on_the_stack_before_the_safe_point() {
    let (mut heap, mut symbols, mut globals, mut vm) = (
        Heap::default(),
        SymbolTable::default(),
        Globals::default(),
        Vm::default(),
    );
    let fresh_pair = Value::Native(heap.alloc_native(
        symbols.intern("fresh-pair"),
        Arity::Exactly(0),
        None,
        |heap, _, _| {
            Ok(Value::Pair(
                heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2)),
            ))
        },
    ));
    fill_to_the_floor(&mut heap);

    let value = vm
        .run(&mut heap, &mut symbols, &mut globals, fresh_pair, &[])
        .expect("the native takes no arguments");
    assert_eq!(heap.collections, 1);
    let pair = as_pair(value);
    assert_eq!(as_fixnum(heap.car(pair)), 1);
    assert_eq!(as_fixnum(heap.cdr(pair)), 2);
}
