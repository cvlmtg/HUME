use super::*;
use crate::testing::{assert_raises, import_natives};

fn symbol(heap: &mut Heap, name: &str) -> Value {
    Value::Symbol(heap.intern(name))
}

fn string(heap: &mut Heap, text: &str) -> Value {
    Value::String(heap.alloc_string(text.to_owned()))
}

/// `(triple)`: the list `(1 2 3)`.
fn triple(_: &mut (), heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(heap.alloc_list(&[Value::Fixnum(1), Value::Fixnum(2), Value::Fixnum(3)]))
}

/// `(sum list)`: the sum of the fixnums of `list`.
fn sum(_: &mut (), heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let elements = heap.list(arguments[0])?;
    Ok(Value::Fixnum(elements.into_iter().map(as_fixnum).sum()))
}

/// `(result)`: a hashmap of `exit` to 0, `stdout` to `"out"` and the string
/// `"key"` to 2.
fn result(_: &mut (), heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let entries = [
        (symbol(heap, "exit"), Value::Fixnum(0)),
        (symbol(heap, "stdout"), string(heap, "out")),
        (string(heap, "key"), Value::Fixnum(2)),
    ];
    Ok(heap.alloc_hashmap(&entries))
}

/// `(twice)`: a hashmap built from two entries of the key `a`, and two of
/// the string `"a"`.
fn twice(_: &mut (), heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    let entries = [
        (symbol(heap, "a"), Value::Fixnum(1)),
        (string(heap, "a"), Value::Fixnum(3)),
        (symbol(heap, "a"), Value::Fixnum(2)),
        (string(heap, "a"), Value::Fixnum(4)),
    ];
    Ok(heap.alloc_hashmap(&entries))
}

/// `(numbered n)`: a hashmap of the symbols `k0` to `k<n-1>`, each to its
/// number.
fn numbered(_: &mut (), heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let entries: Vec<(Value, Value)> = (0..as_fixnum(arguments[0]))
        .map(|n| (symbol(heap, &format!("k{n}")), Value::Fixnum(n)))
        .collect();
    Ok(heap.alloc_hashmap(&entries))
}

/// `(entries hashmap)`: a list of a pair of each key and its value.
fn entries(_: &mut (), heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let read: Vec<(Value, Value)> = heap.hashmap_entries(arguments[0])?.collect();
    let pairs: Vec<Value> = read
        .into_iter()
        .map(|(key, value)| Value::Pair(heap.alloc_pair(key, value)))
        .collect();
    Ok(heap.alloc_list(&pairs))
}

/// `(keyed-by-number)`: a hashmap whose key is a number.
fn keyed_by_number(_: &mut (), heap: &mut Heap, _: &[Value]) -> Result<Value, Error> {
    Ok(heap.alloc_hashmap(&[(Value::Fixnum(1), Value::Fixnum(2))]))
}

fn data_interpreter() -> Interpreter {
    let mut interpreter = Interpreter::new();
    import_natives(
        &mut interpreter,
        &mut (),
        &[
            Native::<()>::new("triple", Arity::Exactly(0), triple),
            Native::<()>::new("sum", Arity::Exactly(1), sum),
            Native::<()>::new("result", Arity::Exactly(0), result),
            Native::<()>::new("twice", Arity::Exactly(0), twice),
            Native::<()>::new("numbered", Arity::Exactly(1), numbered),
            Native::<()>::new("entries", Arity::Exactly(1), entries),
            Native::<()>::new("keyed-by-number", Arity::Exactly(0), keyed_by_number),
        ],
    );
    eval(&mut interpreter, "(import (srfi 128) (srfi 146 hash))");
    interpreter
}

#[test]
fn a_native_builds_a_list_and_reads_a_proper_one() {
    let mut interpreter = data_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("(triple)", "(1 2 3)"),
            ("(sum '(1 2 3))", "6"),
            ("(sum '())", "0"),
        ],
    );
}

#[test]
fn a_native_that_reads_an_improper_or_circular_list_raises() {
    let mut interpreter = data_interpreter();
    assert_raises(
        &mut interpreter,
        "(sum '(1 2 . 3))",
        "not a list",
        &["(1 2 . 3)"],
    );
    assert_raises(&mut interpreter, "(sum 5)", "not a list", &["5"]);
    eval(
        &mut interpreter,
        "(define ring (list 1 2)) (set-cdr! (cdr ring) ring)",
    );
    let error = eval_error(&mut interpreter, "(sum ring)");
    assert_eq!(error.message(), "circular list");
}

#[test]
fn a_hashmap_a_native_builds_is_one_of_the_default_comparator() {
    let mut interpreter = data_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-ref (result) 'exit)", "0"),
            ("(hashmap-ref (result) 'stdout)", "\"out\""),
            ("(hashmap-ref (result) (string #\\k #\\e #\\y))", "2"),
            ("(hashmap-size (result))", "3"),
            (
                "(eq? (hashmap-key-comparator (result)) (make-default-comparator))",
                "#t",
            ),
            (
                "(equal? (result) \
                         (hashmap (make-default-comparator) \"key\" 2 'stdout \"out\" 'exit 0))",
                "#t",
            ),
            ("(hashmap-ref (hashmap-set (result) 'more 1) 'more)", "1"),
            ("(hashmap-size (numbered 0))", "0"),
        ],
    );
}

#[test]
fn of_two_entries_with_equal_keys_a_native_built_hashmap_keeps_the_later() {
    let mut interpreter = data_interpreter();
    assert_values(
        &mut interpreter,
        &[
            ("(hashmap-size (twice))", "2"),
            ("(hashmap-ref (twice) 'a)", "2"),
            ("(hashmap-ref (twice) \"a\")", "4"),
        ],
    );
}

#[test]
fn a_native_built_hashmap_of_many_keys_finds_each() {
    let mut interpreter = data_interpreter();
    let source = "
        (define big (numbered 2000))
        (let loop ((i 0) (found 0))
          (if (= i 2000)
              (list (hashmap-size big) found)
              (let ((key (string->symbol (string-append \"k\" (number->string i)))))
                (loop (+ i 1)
                      (if (eqv? (hashmap-ref/default big key #f) i) (+ found 1) found)))))";
    assert_eq!(eval_written(&mut interpreter, source), "(2000 2000)");
}

#[test]
fn a_native_walks_the_entries_of_a_hashmap_of_any_comparator() {
    let mut interpreter = data_interpreter();
    eval(
        &mut interpreter,
        "(define colliding (make-comparator symbol? eq? #f (lambda (key) 7)))",
    );
    assert_values(
        &mut interpreter,
        &[
            (
                "(let ((m (hashmap (make-default-comparator) 'a 1 \"b\" 2 'c 3)))
                   (equal? (entries m) (hashmap->alist m)))",
                "#t",
            ),
            (
                "(let ((m (hashmap colliding 'a 1 'b 2 'c 3)))
                   (list (length (entries m)) (equal? (entries m) (hashmap->alist m))))",
                "(3 #t)",
            ),
            ("(entries (numbered 0))", "()"),
            (
                "(let ((m (result))) (equal? (entries m) (hashmap->alist m)))",
                "#t",
            ),
        ],
    );
}

#[test]
fn a_native_that_reads_the_entries_of_no_hashmap_raises() {
    let mut interpreter = data_interpreter();
    assert_raises(
        &mut interpreter,
        "(entries '(a 1))",
        "not a hashmap",
        &["(a 1)"],
    );
}

#[test]
fn a_native_built_hashmap_with_a_key_that_is_no_symbol_or_string_panics() {
    let mut interpreter = data_interpreter();
    let message = panic_message(|| {
        let _ = interpreter.eval(&mut (), SOURCE_NAME, "(keyed-by-number)");
    });
    assert_eq!(
        message,
        "a native builds a hashmap with a key that is no symbol or string"
    );
}
