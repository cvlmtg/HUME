use super::*;
use crate::compiler::Environment;
use crate::heap::Heap;
use crate::symbol::SymbolTable;

#[test]
fn value_is_sixteen_bytes() {
    assert_eq!(std::mem::size_of::<Value>(), 16);
}

#[test]
fn eqv_key_follows_section_6_1() {
    let (mut heap, mut symbols) = (Heap::default(), SymbolTable::default());
    let same = |a: Value, b: Value| EqvKey::of(a) == EqvKey::of(b);
    assert!(same(Value::Fixnum(1), Value::Fixnum(1)));
    assert!(!same(Value::Fixnum(1), Value::Fixnum(2)));
    assert!(!same(Value::Fixnum(1), Value::Flonum(1.0)));
    assert!(same(Value::Flonum(1.5), Value::Flonum(1.5)));
    assert!(!same(Value::Flonum(0.0), Value::Flonum(-0.0)));
    assert!(same(Value::Char('a'), Value::Char('a')));
    assert!(!same(Value::Char('a'), Value::Char('b')));
    assert!(same(Value::Bool(true), Value::Bool(true)));
    assert!(!same(Value::Bool(true), Value::Bool(false)));
    let (a, b) = (symbols.intern("a"), symbols.intern("b"));
    assert!(same(Value::Symbol(a), Value::Symbol(a)));
    assert!(!same(Value::Symbol(a), Value::Symbol(b)));
    assert!(same(Value::EmptyList, Value::EmptyList));
    assert!(!same(Value::EmptyList, Value::Bool(false)));

    let pair = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    let other = heap.alloc_pair(Value::Fixnum(1), Value::EmptyList);
    assert!(same(Value::Pair(pair), Value::Pair(pair)));
    assert!(!same(Value::Pair(pair), Value::Pair(other)));
    let text = heap.alloc_string("text".to_owned());
    let copy = heap.alloc_string("text".to_owned());
    assert!(same(Value::String(text), Value::String(text)));
    assert!(!same(Value::String(text), Value::String(copy)));
}

#[test]
fn an_environment_is_eqv_to_itself_only() {
    let mut heap = Heap::default();
    let [environment, other] =
        [(); 2].map(|()| Value::Environment(heap.alloc_environment(Environment::standard([]))));
    assert!(eqv(environment, environment));
    assert!(!eqv(environment, other));
}
