use super::*;
use crate::code::{Arity, Reg, Takes};
use crate::embedding::{Calls, NativeFn, Signature};
use crate::error::{Source, Span};
use crate::heap::Heap;
use crate::testing::{
    SOURCE_NAME, as_fixnum, as_pair, at, compile_form, fill_to_the_floor, form_unit, halt_error,
    top_level,
};
use crate::toplevel::TopLevel;

/// Calls `procedure` with `arguments` on `vm`, with the natives
/// `functions` and no context.
fn run_with(
    vm: &mut Vm,
    heap: &mut Heap,
    top: &mut TopLevel,
    functions: &[NativeFn<()>],
    procedure: &Rooted,
    arguments: &[&Rooted],
) -> Result<Value, Halt> {
    let mut natives = Calls::<()> {
        functions,
        bound: &[],
        context: &mut (),
    };
    vm.run(heap, top, &mut natives, procedure, arguments)
}

/// The compiled form `source` holds.
fn compiled_form(source: &str, heap: &mut Heap, top: &mut TopLevel) -> Value {
    Value::Closure(compile_form(source, heap, top))
}

#[test]
fn the_vm_stays_usable_after_an_error() {
    let (mut heap, mut top) = top_level();
    let mut vm = Vm::default();
    let failing = compiled_form("(1 2)", &mut heap, &mut top);
    let failing = heap.root(failing);
    let error = halt_error(
        run_with(&mut vm, &mut heap, &mut top, &[], &failing, &[]),
        "1 is not a procedure",
    );
    assert_eq!(error.message(), "not a procedure");
    assert!(vm.stacks.is_empty());

    let succeeding = compiled_form("(if #t 1 2)", &mut heap, &mut top);
    let succeeding = heap.root(succeeding);
    let value =
        run_with(&mut vm, &mut heap, &mut top, &[], &succeeding, &[]).expect("the form runs");
    assert_eq!(as_fixnum(value), 1);
}

/// Adds its three fixnum arguments.
fn sum(_: &mut (), _: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    Ok(Value::Fixnum(arguments.iter().map(|&n| as_fixnum(n)).sum()))
}

/// A native of `heap` named `name` that accepts `arity` argument counts and
/// runs the native at `index` among a run's natives.
fn library_native(heap: &mut Heap, name: &str, arity: Arity, index: usize) -> Value {
    let name = heap.intern(name);
    Value::Native(heap.alloc_library_native(name, Signature::Counts(arity), index))
}

#[test]
fn run_leaves_the_stack_empty() {
    let (mut heap, mut top) = top_level();
    let mut vm = Vm::default();
    let form = compiled_form("(if #t (begin 1 2) 3)", &mut heap, &mut top);
    let form = heap.root(form);
    let value = run_with(&mut vm, &mut heap, &mut top, &[], &form, &[]).expect("the form runs");
    assert_eq!(as_fixnum(value), 2);
    assert!(vm.stacks.is_empty());

    let procedure = library_native(&mut heap, "sum", Arity::Exactly(3), 0);
    let procedure = heap.root(procedure);
    let arguments = [1, 2, 4].map(|n| heap.root(Value::Fixnum(n)));
    let value = run_with(
        &mut vm,
        &mut heap,
        &mut top,
        &[sum],
        &procedure,
        &arguments.each_ref(),
    )
    .expect("the native accepts three arguments");
    assert_eq!(as_fixnum(value), 7);
    assert!(vm.stacks.is_empty());

    let form = compiled_form("(lambda (a b) b)", &mut heap, &mut top);
    let form = heap.root(form);
    let procedure = run_with(&mut vm, &mut heap, &mut top, &[], &form, &[]).expect("the form runs");
    let procedure = heap.root(procedure);
    let arguments = [1, 2].map(|n| heap.root(Value::Fixnum(n)));
    let value = run_with(
        &mut vm,
        &mut heap,
        &mut top,
        &[],
        &procedure,
        &arguments.each_ref(),
    )
    .expect("the closure accepts two arguments");
    assert_eq!(as_fixnum(value), 2);
    assert!(vm.stacks.is_empty());
}

#[test]
fn a_native_error_gets_the_calling_frames_span() {
    let (mut heap, mut top) = top_level();
    let mut vm = Vm::default();
    let failing = library_native(&mut heap, "fail", Arity::Exactly(1), 0);
    let unit = form_unit(
        vec![failing, Value::Fixnum(9)],
        vec![
            Instr::Constant {
                dst: Reg::new(0),
                constant: ConstantIndex::new(0),
            },
            Instr::Constant {
                dst: Reg::new(1),
                constant: ConstantIndex::new(1),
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
                source: Source::new(SOURCE_NAME, ""),
                range: 5..12,
            },
        )],
    );
    let unit = Value::Closure(heap.alloc_form(unit));
    let unit = heap.root(unit);
    let error = halt_error(
        run_with(
            &mut vm,
            &mut heap,
            &mut top,
            &[|_, _, arguments| Err(Error::new("refused", [arguments[0]]))],
            &unit,
            &[],
        ),
        "the native refuses",
    );
    assert_eq!(error.message(), "refused");
    assert_eq!(error.backtrace(), [at(Some(5..12))]);
}

#[test]
fn a_native_result_is_on_the_stack_before_the_safe_point() {
    let (mut heap, mut top) = top_level();
    let mut vm = Vm::default();
    let fresh_pair = library_native(&mut heap, "fresh-pair", Arity::Exactly(0), 0);
    let fresh_pair = heap.root(fresh_pair);
    fill_to_the_floor(&mut heap);

    let value = run_with(
        &mut vm,
        &mut heap,
        &mut top,
        &[|_, heap, _| {
            Ok(Value::Pair(
                heap.alloc_pair(Value::Fixnum(1), Value::Fixnum(2)),
            ))
        }],
        &fresh_pair,
        &[],
    )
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
        let (mut heap, mut top) = top_level();
        let mut vm = Vm::default();
        let define = format!("(define (f a b) {call})");
        let define = Value::Closure(compile_form(&define, &mut heap, &mut top));
        let define = heap.root(define);
        run_with(&mut vm, &mut heap, &mut top, &[], &define, &[]).expect("the definition runs");
        let form = compile_form("(f 7 8)", &mut heap, &mut top);
        vm.stacks.push(Value::Closure(form));
        let mut natives = Calls::<()> {
            functions: &[],
            bound: &[],
            context: &mut (),
        };
        vm.call(&mut heap, &mut natives, 0, Place::Above)
            .expect("the form starts");
        let stop = loop {
            let frame = vm.stacks.top().expect("a frame runs until the raise");
            if let Err(stop) = vm.step(&mut heap, &mut top, &mut natives, frame) {
                break stop;
            }
        };
        assert!(matches!(stop, Stop::Raise(_)), "{call}");
        let base = vm.stacks.top().expect("f's frame is running").base;
        let slots = [vm.stacks[base], vm.stacks[base + 1]];
        assert!(
            matches!(slots, [Value::Fixnum(7), Value::Fixnum(8)]),
            "{call}: f's slots are {slots:?}"
        );
    }
}
