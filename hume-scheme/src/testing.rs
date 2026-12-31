//! Helpers the crate's test modules share.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use std::{env, fs, process};

use crate::code::{
    Arithmetic, Arity, BinaryOp, Clause, Clauses, Code, FormalsShape, InlineOp, Instr, NumericOp,
    TernaryOp, UnaryOp, Unit,
};
use crate::compiler::{Origin, compile};
use crate::embedding::{Embedding, Native};
use crate::error::{Error, Halt, Location, Source, Span};
use crate::heap::{
    BytevectorHandle, Census, ClosureHandle, Count, EnvironmentHandle, Freezable, Heap, PairHandle,
    PortHandle, Rooted, VectorHandle, Writable,
};
use crate::host::Host;
use crate::interpreter::{Fresh, Interpreter};
use crate::library::{Found, Library, LibraryName, LibraryNamePart};
use crate::lists;
use crate::printer::{PrintMode, Printed, print};
use crate::reader::{Reader, SpanTable};
use crate::toplevel::TopLevel;
use crate::value::{Value, eqv};

/// The names SRFI 111 lists under "Specification" (srfi-111.html:73-89): the
/// exports of `(srfi 111)`.
pub(crate) const SRFI_111_NAMES: &[&str] = &["box", "box?", "unbox", "set-box!"];

/// The SRFI 1 names that call no procedure back and that `(srfi 1)` does not
/// share with the standard libraries.
pub(crate) const SRFI_1_CALLBACK_FREE_NAMES: &[&str] = &[
    "xcons",
    "cons*",
    "circular-list",
    "iota",
    "proper-list?",
    "circular-list?",
    "dotted-list?",
    "not-pair?",
    "null-list?",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "car+cdr",
    "take",
    "drop",
    "take-right",
    "drop-right",
    "take!",
    "drop-right!",
    "split-at",
    "split-at!",
    "last",
    "last-pair",
    "length+",
    "concatenate",
    "concatenate!",
    "append!",
    "reverse!",
    "append-reverse",
    "append-reverse!",
    "zip",
    "unzip1",
    "unzip2",
    "unzip3",
    "unzip4",
    "unzip5",
    "alist-cons",
    "alist-copy",
];

/// The SRFI 1 names that fold, count, unfold or tabulate by calling a
/// procedure back.
pub(crate) const SRFI_1_FOLD_NAMES: &[&str] = &[
    "list-tabulate",
    "count",
    "fold",
    "fold-right",
    "pair-fold",
    "pair-fold-right",
    "reduce",
    "reduce-right",
    "unfold",
    "unfold-right",
];

/// The SRFI 1 names that map, filter or partition by calling a procedure
/// back.
pub(crate) const SRFI_1_MAP_NAMES: &[&str] = &[
    "append-map",
    "append-map!",
    "map!",
    "pair-for-each",
    "filter-map",
    "map-in-order",
    "filter",
    "filter!",
    "partition",
    "partition!",
    "remove",
    "remove!",
];

/// The SRFI 1 names that search a list by calling a procedure back.
pub(crate) const SRFI_1_SEARCH_NAMES: &[&str] = &[
    "find",
    "find-tail",
    "any",
    "every",
    "list-index",
    "take-while",
    "take-while!",
    "drop-while",
    "span",
    "span!",
    "break",
    "break!",
];

/// The SRFI 1 names that delete from a list, and `list=`.
pub(crate) const SRFI_1_DELETE_NAMES: &[&str] = &[
    "delete",
    "delete!",
    "delete-duplicates",
    "delete-duplicates!",
    "alist-delete",
    "alist-delete!",
    "list=",
];

/// The names in the procedure index of SRFI 1 (srfi-1.html:308-420), with
/// the compositions of `car` and `cdr` it abbreviates as a range: the exports
/// of `(srfi 1)` together with the standard names it shares.
pub(crate) const SRFI_1_NAMES: &[&str] = &[
    "cons",
    "list",
    "xcons",
    "cons*",
    "make-list",
    "list-tabulate",
    "list-copy",
    "circular-list",
    "iota",
    "pair?",
    "null?",
    "proper-list?",
    "circular-list?",
    "dotted-list?",
    "not-pair?",
    "null-list?",
    "list=",
    "car",
    "cdr",
    "list-ref",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "car+cdr",
    "take",
    "drop",
    "take-right",
    "drop-right",
    "take!",
    "drop-right!",
    "split-at",
    "split-at!",
    "last",
    "last-pair",
    "length",
    "length+",
    "append",
    "concatenate",
    "reverse",
    "append!",
    "concatenate!",
    "reverse!",
    "append-reverse",
    "append-reverse!",
    "zip",
    "unzip1",
    "unzip2",
    "unzip3",
    "unzip4",
    "unzip5",
    "count",
    "map",
    "for-each",
    "fold",
    "unfold",
    "pair-fold",
    "reduce",
    "fold-right",
    "unfold-right",
    "pair-fold-right",
    "reduce-right",
    "append-map",
    "append-map!",
    "map!",
    "pair-for-each",
    "filter-map",
    "map-in-order",
    "filter",
    "partition",
    "remove",
    "filter!",
    "partition!",
    "remove!",
    "member",
    "memq",
    "memv",
    "find",
    "find-tail",
    "any",
    "every",
    "list-index",
    "take-while",
    "drop-while",
    "take-while!",
    "span",
    "break",
    "span!",
    "break!",
    "delete",
    "delete-duplicates",
    "delete!",
    "delete-duplicates!",
    "assoc",
    "assq",
    "assv",
    "alist-cons",
    "alist-copy",
    "alist-delete",
    "alist-delete!",
    "lset<=",
    "lset=",
    "lset-adjoin",
    "lset-union",
    "lset-union!",
    "lset-intersection",
    "lset-intersection!",
    "lset-difference",
    "lset-difference!",
    "lset-xor",
    "lset-xor!",
    "lset-diff+intersection",
    "lset-diff+intersection!",
    "set-car!",
    "set-cdr!",
    "caar",
    "cadr",
    "cdar",
    "cddr",
    "caaar",
    "caadr",
    "cadar",
    "caddr",
    "cdaar",
    "cdadr",
    "cddar",
    "cdddr",
    "caaaar",
    "caaadr",
    "caadar",
    "caaddr",
    "cadaar",
    "cadadr",
    "caddar",
    "cadddr",
    "cdaaar",
    "cdaadr",
    "cdadar",
    "cdaddr",
    "cddaar",
    "cddadr",
    "cdddar",
    "cddddr",
];

/// The names `(srfi 152)` provides in a table of its own: its procedures that
/// call no procedure back.
pub(crate) const SRFI_152_CALLBACK_FREE_NAMES: &[&str] = &[
    "string-null?",
    "reverse-list->string",
    "string-take",
    "string-take-right",
    "string-drop",
    "string-drop-right",
    "string-pad",
    "string-pad-right",
    "string-replace",
    "string-prefix-length",
    "string-suffix-length",
    "string-prefix?",
    "string-suffix?",
    "string-contains",
    "string-contains-right",
    "string-concatenate",
    "string-concatenate-reverse",
    "string-join",
    "string-replicate",
    "string-segment",
    "string-split",
];

/// The names `(srfi 152)` provides in a table of its own that call a procedure
/// on the characters of a string: the predicate walks, the folds and the
/// filters.
pub(crate) const SRFI_152_SCAN_NAMES: &[&str] = &[
    "string-every",
    "string-any",
    "string-index",
    "string-index-right",
    "string-skip",
    "string-skip-right",
    "string-take-while",
    "string-take-while-right",
    "string-drop-while",
    "string-drop-while-right",
    "string-span",
    "string-break",
    "string-trim",
    "string-trim-right",
    "string-trim-both",
    "string-count",
    "string-fold",
    "string-fold-right",
    "string-filter",
    "string-remove",
];

/// The names `(srfi 152)` provides in a table of its own that build a string
/// by calling a procedure.
pub(crate) const SRFI_152_BUILDER_NAMES: &[&str] =
    &["string-tabulate", "string-unfold", "string-unfold-right"];

/// The names in the procedure index of SRFI 152 (srfi-152.html:236-357),
/// without the two in a comment, `string-map-index` and
/// `string-for-each-index`: the exports of `(srfi 152)` together with the
/// standard names it shares.
pub(crate) const SRFI_152_NAMES: &[&str] = &[
    "string?",
    "string-null?",
    "string-every",
    "string-any",
    "make-string",
    "string",
    "string-tabulate",
    "string-unfold",
    "string-unfold-right",
    "string->vector",
    "string->list",
    "vector->string",
    "list->string",
    "reverse-list->string",
    "string-length",
    "string-ref",
    "substring",
    "string-copy",
    "string-take",
    "string-take-right",
    "string-drop",
    "string-drop-right",
    "string-pad",
    "string-pad-right",
    "string-trim",
    "string-trim-right",
    "string-trim-both",
    "string-replace",
    "string=?",
    "string-ci=?",
    "string<?",
    "string-ci<?",
    "string>?",
    "string-ci>?",
    "string<=?",
    "string-ci<=?",
    "string>=?",
    "string-ci>=?",
    "string-prefix-length",
    "string-suffix-length",
    "string-prefix?",
    "string-suffix?",
    "string-index",
    "string-index-right",
    "string-skip",
    "string-skip-right",
    "string-contains",
    "string-contains-right",
    "string-take-while",
    "string-take-while-right",
    "string-drop-while",
    "string-drop-while-right",
    "string-break",
    "string-span",
    "string-append",
    "string-concatenate",
    "string-concatenate-reverse",
    "string-join",
    "string-fold",
    "string-fold-right",
    "string-map",
    "string-for-each",
    "string-count",
    "string-filter",
    "string-remove",
    "string-replicate",
    "string-segment",
    "string-split",
    "read-string",
    "write-string",
    "string-set!",
    "string-fill!",
    "string-copy!",
];

/// The names `(srfi 152)` exports as the standard bindings of `(scheme base)`
/// and `(scheme char)`.
pub(crate) const SRFI_152_SHARED_NAMES: &[&str] = &[
    "string?",
    "make-string",
    "string",
    "string->vector",
    "string->list",
    "vector->string",
    "list->string",
    "string-length",
    "string-ref",
    "substring",
    "string-copy",
    "string=?",
    "string<?",
    "string>?",
    "string<=?",
    "string>=?",
    "string-ci=?",
    "string-ci<?",
    "string-ci>?",
    "string-ci<=?",
    "string-ci>=?",
    "string-append",
    "string-map",
    "string-for-each",
    "read-string",
    "write-string",
    "string-set!",
    "string-fill!",
    "string-copy!",
];

/// The SRFI 132 names that sort and check an order.
pub(crate) const SRFI_132_SORT_NAMES: &[&str] = &[
    "list-sorted?",
    "vector-sorted?",
    "list-sort",
    "list-stable-sort",
    "list-sort!",
    "list-stable-sort!",
    "vector-sort",
    "vector-stable-sort",
    "vector-sort!",
    "vector-stable-sort!",
];

/// The SRFI 132 names that merge and delete neighbor duplicates.
pub(crate) const SRFI_132_MERGE_NAMES: &[&str] = &[
    "list-merge",
    "list-merge!",
    "vector-merge",
    "vector-merge!",
    "list-delete-neighbor-dups",
    "list-delete-neighbor-dups!",
    "vector-delete-neighbor-dups",
    "vector-delete-neighbor-dups!",
];

/// The SRFI 132 names that select from a vector and find its median.
pub(crate) const SRFI_132_SELECT_NAMES: &[&str] = &[
    "vector-select!",
    "vector-separate!",
    "vector-find-median",
    "vector-find-median!",
];

/// The names `(srfi 132)` exports, in the order of the index of the SRFI.
pub(crate) const SRFI_132_NAMES: &[&str] = &[
    "list-sorted?",
    "vector-sorted?",
    "list-sort",
    "list-stable-sort",
    "list-sort!",
    "list-stable-sort!",
    "vector-sort",
    "vector-stable-sort",
    "vector-sort!",
    "vector-stable-sort!",
    "list-merge",
    "list-merge!",
    "vector-merge",
    "vector-merge!",
    "list-delete-neighbor-dups",
    "list-delete-neighbor-dups!",
    "vector-delete-neighbor-dups",
    "vector-delete-neighbor-dups!",
    "vector-find-median",
    "vector-find-median!",
    "vector-select!",
    "vector-separate!",
];

/// The SRFI 1 names that treat lists as sets.
pub(crate) const SRFI_1_SET_NAMES: &[&str] = &[
    "lset<=",
    "lset=",
    "lset-adjoin",
    "lset-union",
    "lset-union!",
    "lset-intersection",
    "lset-intersection!",
    "lset-difference",
    "lset-difference!",
    "lset-xor",
    "lset-xor!",
    "lset-diff+intersection",
    "lset-diff+intersection!",
];

/// The names SRFI 128 lists under "Specification" and "Implementation"
/// (srfi-128.txt:49-56): the exports of `(srfi 128)`.
pub(crate) const SRFI_128_NAMES: &[&str] = &[
    "comparator?",
    "comparator-ordered?",
    "comparator-hashable?",
    "make-comparator",
    "make-pair-comparator",
    "make-list-comparator",
    "make-vector-comparator",
    "make-eq-comparator",
    "make-eqv-comparator",
    "make-equal-comparator",
    "boolean-hash",
    "char-hash",
    "char-ci-hash",
    "string-hash",
    "string-ci-hash",
    "symbol-hash",
    "number-hash",
    "hash-bound",
    "hash-salt",
    "make-default-comparator",
    "default-hash",
    "comparator-register-default!",
    "comparator-type-test-predicate",
    "comparator-equality-predicate",
    "comparator-ordering-predicate",
    "comparator-hash-function",
    "comparator-test-type",
    "comparator-check-type",
    "comparator-hash",
    "=?",
    "<?",
    ">?",
    "<=?",
    ">=?",
    "comparator-if<=>",
];

/// The names SRFI 146 lists in its index (srfi-146.txt:67-77), and the ones
/// only its body describes (:254-255, :264-265, :285): the exports of
/// `(srfi 146)`.
pub(crate) const SRFI_146_NAMES: &[&str] = &[
    "mapping",
    "mapping-unfold",
    "mapping/ordered",
    "mapping-unfold/ordered",
    "mapping?",
    "mapping-contains?",
    "mapping-empty?",
    "mapping-disjoint?",
    "mapping-ref",
    "mapping-ref/default",
    "mapping-key-comparator",
    "mapping-adjoin",
    "mapping-adjoin!",
    "mapping-set",
    "mapping-set!",
    "mapping-replace",
    "mapping-replace!",
    "mapping-delete",
    "mapping-delete!",
    "mapping-delete-all",
    "mapping-delete-all!",
    "mapping-intern",
    "mapping-intern!",
    "mapping-update",
    "mapping-update!",
    "mapping-update/default",
    "mapping-update!/default",
    "mapping-pop",
    "mapping-pop!",
    "mapping-search",
    "mapping-search!",
    "mapping-size",
    "mapping-find",
    "mapping-count",
    "mapping-any?",
    "mapping-every?",
    "mapping-keys",
    "mapping-values",
    "mapping-entries",
    "mapping-map",
    "mapping-map->list",
    "mapping-for-each",
    "mapping-fold",
    "mapping-filter",
    "mapping-filter!",
    "mapping-remove",
    "mapping-remove!",
    "mapping-partition",
    "mapping-partition!",
    "mapping-copy",
    "mapping->alist",
    "alist->mapping",
    "alist->mapping!",
    "mapping=?",
    "mapping<?",
    "mapping>?",
    "mapping<=?",
    "mapping>=?",
    "mapping-union",
    "mapping-intersection",
    "mapping-difference",
    "mapping-xor",
    "mapping-union!",
    "mapping-intersection!",
    "mapping-difference!",
    "mapping-xor!",
    "mapping-min-key",
    "mapping-max-key",
    "mapping-min-value",
    "mapping-max-value",
    "mapping-key-predecessor",
    "mapping-key-successor",
    "mapping-range=",
    "mapping-range<",
    "mapping-range>",
    "mapping-range<=",
    "mapping-range>=",
    "mapping-range=!",
    "mapping-range<!",
    "mapping-range>!",
    "mapping-range<=!",
    "mapping-range>=!",
    "mapping-split",
    "mapping-catenate",
    "mapping-catenate!",
    "mapping-map/monotone",
    "mapping-map/monotone!",
    "mapping-fold/reverse",
    "comparator?",
    "mapping-comparator",
    "make-mapping-comparator",
    "alist->mapping/ordered",
    "alist->mapping/ordered!",
    "mapping-min-entry",
    "mapping-max-entry",
    "mapping-split!",
];

/// The names of `(srfi 146)` that SRFI 146 describes for mappings with
/// ordered keys only (srfi-146.txt:250-296), and that `(srfi 146 hash)`
/// leaves out.
pub(crate) const SRFI_146_ORDERED_ONLY: &[&str] = &[
    "mapping/ordered",
    "mapping-unfold/ordered",
    "alist->mapping/ordered",
    "alist->mapping/ordered!",
    "mapping-min-key",
    "mapping-max-key",
    "mapping-min-value",
    "mapping-max-value",
    "mapping-min-entry",
    "mapping-max-entry",
    "mapping-key-predecessor",
    "mapping-key-successor",
    "mapping-range=",
    "mapping-range<",
    "mapping-range>",
    "mapping-range<=",
    "mapping-range>=",
    "mapping-range=!",
    "mapping-range<!",
    "mapping-range>!",
    "mapping-range<=!",
    "mapping-range>=!",
    "mapping-split",
    "mapping-split!",
    "mapping-catenate",
    "mapping-catenate!",
    "mapping-map/monotone",
    "mapping-map/monotone!",
    "mapping-fold/reverse",
];

/// The exports of `(srfi 146 hash)`: those of `(srfi 146)` but the ones for
/// ordered keys, each with its prefix `mapping` replaced by `hashmap`
/// (srfi-146.txt:64-65).
pub(crate) fn srfi_146_hash_names() -> Vec<String> {
    SRFI_146_NAMES
        .iter()
        .filter(|name| !SRFI_146_ORDERED_ONLY.contains(name))
        .map(|name| name.replace("mapping", "hashmap"))
        .collect()
}

/// The names SRFI 113 lists in its index for sets (srfi-113.txt:67-75):
/// the ones `(srfi 113)` exports for sets, each of which has a bag
/// counterpart (:194).
pub(crate) const SRFI_113_SET_NAMES: &[&str] = &[
    "set",
    "set-unfold",
    "set?",
    "set-contains?",
    "set-empty?",
    "set-disjoint?",
    "set-member",
    "set-element-comparator",
    "set-adjoin",
    "set-adjoin!",
    "set-replace",
    "set-replace!",
    "set-delete",
    "set-delete!",
    "set-delete-all",
    "set-delete-all!",
    "set-search!",
    "set-size",
    "set-find",
    "set-count",
    "set-any?",
    "set-every?",
    "set-map",
    "set-for-each",
    "set-fold",
    "set-filter",
    "set-filter!",
    "set-remove",
    "set-remove!",
    "set-partition",
    "set-partition!",
    "set-copy",
    "set->list",
    "list->set",
    "list->set!",
    "set=?",
    "set<?",
    "set>?",
    "set<=?",
    "set>=?",
    "set-union",
    "set-intersection",
    "set-difference",
    "set-xor",
    "set-union!",
    "set-intersection!",
    "set-difference!",
    "set-xor!",
    "set-comparator",
];

/// The names `(srfi 113)` exports that have no set counterpart: the
/// additional bag procedures of the index (srfi-113.txt:76), `bag-unique-size`
/// (:209), `bag->alist` and `alist->bag` (:224-225).
pub(crate) const SRFI_113_BAG_NAMES: &[&str] = &[
    "bag-sum",
    "bag-sum!",
    "bag-product",
    "bag-product!",
    "bag-element-count",
    "bag-for-each-unique",
    "bag-fold-unique",
    "bag-increment!",
    "bag-decrement!",
    "bag->set",
    "set->bag",
    "set->bag!",
    "bag-unique-size",
    "bag->alist",
    "alist->bag",
];

/// The exports of `(srfi 113)`: the set names, the bag counterpart of each
/// (`set` replaced by `bag`) and the names only bags have.
pub(crate) fn srfi_113_names() -> Vec<String> {
    SRFI_113_SET_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .chain(
            SRFI_113_SET_NAMES
                .iter()
                .map(|name| name.replace("set", "bag")),
        )
        .chain(SRFI_113_BAG_NAMES.iter().map(|name| (*name).to_owned()))
        .collect()
}

/// The source name the tests evaluate and compile under.
pub(crate) const SOURCE_NAME: &str = "test";

/// An interpreter that has imported `(srfi 128)` and defined two comparators
/// of real numbers: `natives`, whose procedures are natives, and `closures`,
/// whose procedures are closures that call the same natives.
pub(crate) fn real_comparators() -> Interpreter {
    defined(
        "(import (srfi 128))
         (define natives (make-comparator real? = < abs))
         (define closures
           (make-comparator (lambda (x) (real? x)) (lambda (a b) (= a b))
                            (lambda (a b) (< a b)) (lambda (x) (abs x))))",
    )
}

/// Defines the comparators of lib_srfi_128_test.sld over a comparator of
/// real numbers, `real`, and one of booleans, `bools`, and the vector
/// procedures that test uses.
pub(crate) const CONSTRUCTED: &str = "
    (define real (make-comparator real? = < abs))
    (define bools (make-comparator boolean? eq? (lambda (x y) (and (not x) y))
                                   (lambda (x) (if x 1 0))))
    (define degenerate (make-comparator (lambda (x) #t) equal? #f #f))
    (define bool-pair (make-pair-comparator bools bools))
    (define num-list (make-list-comparator real list? null? car cdr))
    (define num-vector (make-vector-comparator real vector? vector-length vector-ref))
    (define (vector-cdr vec)
      (let* ((len (vector-length vec)) (result (make-vector (- len 1))))
        (let loop ((n 1))
          (cond ((= n len) result)
                (else (vector-set! result (- n 1) (vector-ref vec n)) (loop (+ n 1)))))))
    (define vector-as-list
      (make-list-comparator real vector? (lambda (vec) (= 0 (vector-length vec)))
                            (lambda (vec) (vector-ref vec 0)) vector-cdr))
    (define list-as-vector (make-vector-comparator real list? length list-ref))";

/// An interpreter that has imported `(srfi 128)` and defined [`CONSTRUCTED`].
pub(crate) fn constructed_comparators() -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (srfi 128))");
    eval(&mut interpreter, CONSTRUCTED);
    interpreter
}

/// The pair `value` names. Panics when `value` is not a pair.
pub(crate) fn as_pair(value: Value) -> PairHandle {
    let Value::Pair(pair) = value else {
        panic!("expected a pair, got {value:?}");
    };
    pair
}

/// The vector `value` names. Panics when `value` is not a vector.
pub(crate) fn as_vector(value: Value) -> VectorHandle {
    let Value::Vector(vector) = value else {
        panic!("expected a vector, got {value:?}");
    };
    vector
}

/// The bytevector `value` names. Panics when `value` is not a bytevector.
pub(crate) fn as_bytevector(value: Value) -> BytevectorHandle {
    let Value::Bytevector(bytevector) = value else {
        panic!("expected a bytevector, got {value:?}");
    };
    bytevector
}

/// The port `value` names. Panics when `value` is not a port.
pub(crate) fn as_port(value: Value) -> PortHandle {
    let Value::Port(port) = value else {
        panic!("expected a port, got {value:?}");
    };
    port
}

/// The integer `value` holds. Panics when `value` is not a fixnum.
pub(crate) fn as_fixnum(value: Value) -> i64 {
    let Value::Fixnum(n) = value else {
        panic!("expected a fixnum, got {value:?}");
    };
    n
}

/// The integers `vector` holds. Panics on an element that is not a fixnum.
pub(crate) fn fixnums(heap: &Heap, vector: VectorHandle) -> Vec<i64> {
    heap.vector(vector)
        .iter()
        .map(|&value| as_fixnum(value))
        .collect()
}

/// `handle`, to write through, for an object no freeze has reached.
pub(crate) fn writable<H: Freezable>(heap: &Heap, handle: H) -> Writable<H> {
    heap.writable(handle)
        .expect("a new object is no literal constant")
}

/// The depth and length the crate's tests build to show a walk keeps its
/// nesting off the Rust stack.
pub(crate) const MILLION: usize = 1_000_000;

/// Every Unicode scalar value, in code point order.
pub(crate) fn scalar_values() -> impl Iterator<Item = char> {
    (0..=0x10FFFF).filter_map(char::from_u32)
}

/// The pair `(car)`, the head of a one-element list.
pub(crate) fn singleton(heap: &mut Heap, car: Value) -> PairHandle {
    heap.alloc_pair(car, Value::EmptyList)
}

/// The circular list of `items`, its last pair's cdr its first pair.
pub(crate) fn cycle(heap: &mut Heap, items: &[Value]) -> Value {
    let list = lists::from_slice(heap, items);
    let Value::Pair(first) = list else {
        panic!("a cycle has an element");
    };
    let mut last = first;
    while let Value::Pair(next) = heap.cdr(last) {
        last = next;
    }
    heap.store_cdr(writable(heap, last), list);
    list
}

/// `depth` pairs, each the car of the one before it, the last holding `()`:
/// `(((())))` for a depth of 3.
pub(crate) fn car_chain(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Pair(heap.alloc_pair(next, Value::EmptyList))
    })
}

/// `depth` one-element vectors, each the element of the one before it, the
/// last holding `()`: `#(#(#(())))` for a depth of 3.
pub(crate) fn vector_chain(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Vector(heap.alloc_vector(vec![next]))
    })
}

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap`, and returns the datum with its spans.
pub(crate) fn read_sole(source: &str, heap: &mut Heap) -> (Value, SpanTable) {
    let mut reader = Reader::new(source);
    let read = reader
        .read(heap)
        .unwrap_or_else(|error| panic!("{source:?} does not read: {error:?}"))
        .unwrap_or_else(|| panic!("{source:?} holds no datum"));
    assert!(
        matches!(reader.read(heap), Ok(None)),
        "{source:?} holds more than one datum"
    );
    read
}

/// A fresh heap, with the top-level state built in it.
pub(crate) fn top_level() -> (Heap, TopLevel) {
    let mut heap = Heap::default();
    let top = TopLevel::new(&mut heap, None);
    (heap, top)
}

/// The standard library `source` names, found in `top`.
pub(crate) fn library<'t>(heap: &mut Heap, top: &'t mut TopLevel, source: &str) -> &'t Library {
    let (datum, _) = read_sole(source, heap);
    let name = LibraryName::parse(heap, datum).expect("a library name");
    match top.find_library(heap, &name) {
        Ok(Found::Library(library)) => library,
        Ok(Found::Source { .. }) => panic!("{source} is no standard library"),
        Err(error) => panic!("{source}: {error:?}"),
    }
}

/// The outcome of compiling the one datum of a source.
pub(crate) struct Compilation {
    pub(crate) datum: Value,
    pub(crate) result: Result<ClosureHandle, Error>,
    /// The span lookups compiling made.
    pub(crate) lookups: usize,
}

/// Reads `source`, which must hold one datum and nothing after it, into
/// `heap`, and compiles the datum under [`SOURCE_NAME`] in
/// `top`'s interaction environment.
pub(crate) fn compile_source(source: &str, heap: &mut Heap, top: &mut TopLevel) -> Compilation {
    let environment = top.interaction();
    compile_source_in(source, heap, top, environment)
}

/// As [`compile_source`], in `environment`.
pub(crate) fn compile_source_in(
    source: &str,
    heap: &mut Heap,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
) -> Compilation {
    let (datum, spans) = read_sole(source, heap);
    let result = compile(
        heap,
        datum,
        Origin::Text {
            spans: &spans,
            source: &Source::new(SOURCE_NAME, source),
        },
        top,
        environment,
    );
    Compilation {
        datum,
        result,
        lookups: spans.stats.lookups.get(),
    }
}

/// The procedure `source`'s one datum compiles to, as [`compile_source`]
/// compiles it. Panics when it does not compile.
pub(crate) fn compile_form(source: &str, heap: &mut Heap, top: &mut TopLevel) -> ClosureHandle {
    compile_source(source, heap, top)
        .result
        .unwrap_or_else(|error| panic!("{source:?} does not compile: {error:?}"))
}

/// The unit the form `form` compiled from runs.
pub(crate) fn unit_of(heap: &Heap, form: ClosureHandle) -> Rc<Unit> {
    Rc::clone(&heap.closure(form).code.unit)
}

/// The text `print` gives `value` in `mode`, which it prints whole.
pub(crate) fn printed(heap: &Heap, value: Value, mode: PrintMode) -> String {
    let mut text = String::new();
    assert_eq!(
        print(heap, value, mode, &mut text, usize::MAX),
        Printed::Whole
    );
    text
}

/// `depth` pairs, each holding the one after it as its car and its cdr, the
/// last holding `()`: a value of `depth` objects whose unfolding has
/// 2^`depth` leaves.
pub(crate) fn shared_tower(heap: &mut Heap, depth: usize) -> Value {
    (0..depth).fold(Value::EmptyList, |next, _| {
        Value::Pair(heap.alloc_pair(next, next))
    })
}

/// The backtrace entry at `span` of [`SOURCE_NAME`].
pub(crate) fn at(span: Option<Range<usize>>) -> Location {
    Location::new(Source::new(SOURCE_NAME, ""), span)
}

/// The op `instr` computes, when it computes one: in a register, or to
/// choose where a jump goes.
pub(crate) fn computed_op(instr: Instr) -> Option<InlineOp> {
    let numeric = |op| InlineOp::Binary(BinaryOp::Numeric(op));
    Some(match instr {
        Instr::Add { .. } | Instr::AddI { .. } => numeric(NumericOp::Arithmetic(Arithmetic::Add)),
        Instr::Subtract { .. } | Instr::SubtractI { .. } => {
            numeric(NumericOp::Arithmetic(Arithmetic::Subtract))
        }
        Instr::Multiply { .. } => numeric(NumericOp::Arithmetic(Arithmetic::Multiply)),
        Instr::Compare { relation, .. }
        | Instr::CompareI { relation, .. }
        | Instr::JumpUnless { relation, .. }
        | Instr::JumpUnlessI { relation, .. } => numeric(NumericOp::Compare(relation)),
        Instr::Eq { .. } | Instr::JumpUnlessEq { .. } => InlineOp::Binary(BinaryOp::Eq),
        Instr::Cons { .. } => InlineOp::Binary(BinaryOp::Cons),
        Instr::Car { .. } => InlineOp::Unary(UnaryOp::Car),
        Instr::Cdr { .. } => InlineOp::Unary(UnaryOp::Cdr),
        Instr::IsNull { .. } | Instr::JumpUnlessNull { .. } => InlineOp::Unary(UnaryOp::IsNull),
        Instr::IsPair { .. } | Instr::JumpUnlessPair { .. } => InlineOp::Unary(UnaryOp::IsPair),
        Instr::Not { .. } => InlineOp::Unary(UnaryOp::Not),
        Instr::VectorLength { .. } => InlineOp::Unary(UnaryOp::VectorLength),
        Instr::StringLength { .. } => InlineOp::Unary(UnaryOp::StringLength),
        Instr::VectorRef { .. } => InlineOp::Binary(BinaryOp::VectorRef),
        Instr::StringRef { .. } => InlineOp::Binary(BinaryOp::StringRef),
        Instr::VectorSet { .. } => InlineOp::Ternary(TernaryOp::VectorSet),
        Instr::CharIs { class, .. } => InlineOp::Unary(UnaryOp::CharIs(class)),
        Instr::CompareChars { relation, .. }
        | Instr::JumpUnlessChars { relation, .. }
        | Instr::JumpUnlessCharsI { relation, .. } => {
            InlineOp::Binary(BinaryOp::CompareChars(relation))
        }
        _ => return None,
    })
}

/// A top-level form's unit: one code that takes no arguments and runs
/// `instructions` in a frame of `registers` registers.
pub(crate) fn form_unit(
    constants: Vec<Value>,
    instructions: Vec<Instr>,
    registers: u32,
    spans: Vec<(u32, Span)>,
) -> Rc<Unit> {
    Rc::new(Unit::new(
        Source::new(SOURCE_NAME, ""),
        constants,
        Vec::new(),
        vec![Code {
            clauses: Clauses::Lambda(Clause {
                shape: FormalsShape::NONE,
                entry: 0,
                cells: 0,
            }),
            captures: Vec::new(),
            name: None,
            instructions,
            registers,
            spans,
        }],
    ))
}

/// Allocates the floor's bytes in a string nothing holds, so the next safe
/// point collects.
pub(crate) fn fill_to_the_floor(heap: &mut Heap) {
    heap.alloc_string(" ".repeat(Heap::FLOOR));
    assert!(heap.needs_collection());
}

/// Each name of `texts` with its text, owned.
fn owned_texts(texts: &[(&str, &str)]) -> HashMap<String, String> {
    texts
        .iter()
        .map(|&(name, text)| (name.to_owned(), text.to_owned()))
        .collect()
}

/// Sets `interpreter`'s library resolver to supply the libraries of
/// `libraries`, each a library name as it is written, such as `(example
/// grid)`, with its source text, and returns the written name of each
/// library the resolver is asked for, in order. The source name of a
/// library is its written name followed by `.sld`, and the reason for a
/// library it does not supply is `no library` and its written name.
pub(crate) fn serve_libraries(
    interpreter: &mut Interpreter,
    libraries: &[(&str, &str)],
) -> Rc<RefCell<Vec<String>>> {
    let libraries = owned_texts(libraries);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&calls);
    interpreter.set_library_resolver(move |parts| {
        let written: Vec<String> = parts
            .iter()
            .map(|part| match part {
                LibraryNamePart::Identifier(name) => name.to_string(),
                LibraryNamePart::Integer(integer) => integer.to_string(),
            })
            .collect();
        let name = format!("({})", written.join(" "));
        recorded.borrow_mut().push(name.clone());
        match libraries.get(&name) {
            Some(text) => Ok((format!("{name}.sld"), text.clone())),
            None => Err(format!("no library {name}")),
        }
    });
    calls
}

/// Installs a load resolver over `files`, each a name and its text, which
/// resolves each to its own name, and returns the including sources it
/// receives.
pub(crate) fn serve_loads(
    interpreter: &mut Interpreter,
    files: &[(&str, &str)],
) -> Rc<RefCell<Vec<Option<String>>>> {
    let files = owned_texts(files);
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&calls);
    interpreter.set_include_resolver(move |name, including| {
        recorded.borrow_mut().push(including.map(str::to_owned));
        files
            .get(name)
            .map(|text| (name.to_owned(), text.clone()))
            .ok_or_else(|| format!("no {name}"))
    });
    calls
}

/// The value of evaluating `source` under [`SOURCE_NAME`]. Panics with the
/// error when evaluation fails.
pub(crate) fn eval(interpreter: &mut Interpreter, source: &str) -> Value {
    eval_in(interpreter, &mut (), source)
}

/// A fresh interpreter that has evaluated `source`.
pub(crate) fn defined(source: &str) -> Interpreter {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, source);
    interpreter
}

/// The `write` text of [`eval`]'s value.
pub(crate) fn eval_written(interpreter: &mut Interpreter, source: &str) -> String {
    let value = eval(interpreter, source);
    written(interpreter, value)
}

/// [`eval`]'s value, and a holder that roots it until the holder drops, so
/// the value stays live across later runs.
pub(crate) fn eval_rooted(interpreter: &mut Interpreter, source: &str) -> (Value, Rooted) {
    let value = eval(interpreter, source);
    (value, interpreter.root(value))
}

/// `outcome`'s value or halt, apart from the interpreter it borrows.
pub(crate) fn detached(outcome: Result<Fresh<'_, Value>, Fresh<'_, Halt>>) -> Result<Value, Halt> {
    outcome.map(Fresh::into_inner).map_err(Fresh::into_inner)
}

/// The outcome of calling `procedure` with `arguments`, each rooted for the
/// call.
pub(crate) fn call_outcome(
    interpreter: &mut Interpreter,
    procedure: Value,
    arguments: &[Value],
) -> Result<Value, Halt> {
    let procedure = interpreter.root(procedure);
    let arguments: Vec<Rooted> = arguments
        .iter()
        .map(|&argument| interpreter.root(argument))
        .collect();
    let arguments: Vec<&Rooted> = arguments.iter().collect();
    detached(interpreter.call(&mut (), &procedure, &arguments))
}

/// The source of a new string of `n` characters, `λ` then `a`s.
pub(crate) fn wide_string_source(n: usize) -> String {
    format!(r#"(string-append "λ" (make-string {} #\a))"#, n - 1)
}

/// The text of the string `value`. Panics when `value` is not a string.
pub(crate) fn string_text(interpreter: &Interpreter, value: Value) -> String {
    let Value::String(string) = value else {
        panic!("{value:?} is no string");
    };
    interpreter.heap().string(string).to_str().into_owned()
}

/// The `write` text of the datum `source` holds, read on a heap of its own.
pub(crate) fn datum_text(source: &str) -> String {
    let mut heap = Heap::default();
    let (datum, _) = read_sole(source, &mut heap);
    printed(&heap, datum, PrintMode::Write)
}

/// Asserts that each source evaluates to the value whose `write` text the
/// datum beside it has.
pub(crate) fn assert_values(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    assert_values_of(interpreter, cases, eval);
}

/// Asserts that `run` gives each source the value whose `write` text the
/// datum beside it has.
pub(crate) fn assert_values_of(
    interpreter: &mut Interpreter,
    cases: &[(&str, &str)],
    run: fn(&mut Interpreter, &str) -> Value,
) {
    for &(source, expected) in cases {
        let value = run(interpreter, source);
        assert_eq!(
            written(interpreter, value),
            datum_text(expected),
            "{source}"
        );
    }
}

/// The `write` text of `value`.
pub(crate) fn written<E: Embedding>(interpreter: &Interpreter<E>, value: Value) -> String {
    printed(interpreter.heap(), value, PrintMode::Write)
}

/// The `write` text of each irritant of `error`.
pub(crate) fn irritant_texts(interpreter: &Interpreter, error: &Error) -> Vec<String> {
    error
        .irritants()
        .iter()
        .map(|&irritant| written(interpreter, irritant))
        .collect()
}

/// Asserts that evaluating `source` raises `message` about the values whose
/// `write` texts the data of `irritants` have.
pub(crate) fn assert_raises(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    let error = eval_error(interpreter, source);
    assert_error(interpreter, &error, source, message, irritants);
}

/// Asserts that evaluating `source` raises `message` about the values whose
/// `write` texts are `irritants`. Each text is compared as given, where
/// [`assert_raises`] reads it as a datum first, so an irritant no datum
/// writes as, such as `#<comparator>`, can be named.
pub(crate) fn assert_raises_texts(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    let error = eval_error(interpreter, source);
    assert_eq!(error.message(), message, "{source}");
    assert_eq!(irritant_texts(interpreter, &error), irritants, "{source}");
}

/// Asserts that evaluating `source` raises `message` about a port, which
/// `write` prints as `#<port>`, then the irritants whose `write` texts are
/// `rest`.
pub(crate) fn assert_port_raises(
    interpreter: &mut Interpreter,
    source: &str,
    message: &str,
    rest: &[&str],
) {
    let irritants: Vec<&str> = ["#<port>"]
        .into_iter()
        .chain(rest.iter().copied())
        .collect();
    assert_raises_texts(interpreter, source, message, &irritants);
}

/// `text` as the source of a Scheme string literal.
pub(crate) fn string_literal(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Asserts that `error`, which `source` raised, is `message` about the
/// values whose `write` texts the data of `irritants` have.
pub(crate) fn assert_error(
    interpreter: &Interpreter,
    error: &Error,
    source: &str,
    message: &str,
    irritants: &[&str],
) {
    assert_eq!(error.message(), message, "{source}");
    let expected: Vec<String> = irritants.iter().map(|&datum| datum_text(datum)).collect();
    assert_eq!(irritant_texts(interpreter, error), expected, "{source}");
}

/// The error evaluating `source` under [`SOURCE_NAME`] stops with. Panics
/// when it returns a value or exits.
pub(crate) fn eval_error(interpreter: &mut Interpreter, source: &str) -> Error {
    halt_error(
        detached(interpreter.eval(&mut (), SOURCE_NAME, source)),
        source,
    )
}

/// Asserts that each source raises the message beside it.
pub(crate) fn assert_messages(interpreter: &mut Interpreter, cases: &[(&str, &str)]) {
    for &(source, message) in cases {
        assert_eq!(
            eval_error(interpreter, source).message(),
            message,
            "{source}"
        );
    }
}

/// The error `outcome` stopped with. Panics, naming `what`, when it is a
/// value or an exit.
pub(crate) fn halt_error(outcome: Result<Value, Halt>, what: &str) -> Error {
    match outcome {
        Err(Halt::Error(error)) => error,
        outcome => panic!("{what}: no error: {outcome:?}"),
    }
}

/// Asserts that `error` is `inactive continuation` about the escape
/// procedure in the global `saved`.
pub(crate) fn assert_inactive(interpreter: &mut Interpreter, error: &Error, source: &str) {
    let saved = eval(interpreter, "saved");
    assert_eq!(error.message(), "inactive continuation", "{source}");
    assert!(
        matches!(error.irritants(), [irritant] if eqv(*irritant, saved)),
        "{source}: {:?}",
        error.irritants()
    );
}

/// The source of a recursion through a named `let` whose counter runs from
/// `start` and that evaluates `at_bottom` once the counter is `depth`,
/// adding one to each value on its way back.
pub(crate) fn recursion_at_depth(start: usize, depth: usize, at_bottom: &str) -> String {
    format!("(let f ((n {start})) (if (= n {depth}) {at_bottom} (+ 1 (f (+ n 1)))))")
}

/// The object a handler took when `source` raised it with `raise`, under a
/// handler that stores it in the global `caught` and returns, after
/// asserting that the handler's return raised `exception handler returned`
/// about that object.
pub(crate) fn caught(interpreter: &mut Interpreter, source: &str) -> Value {
    eval(interpreter, "(define caught #f)");
    let error = eval_error(
        interpreter,
        &format!("(with-exception-handler (lambda (e) (set! caught e)) (lambda () {source}))"),
    );
    let object = eval(interpreter, "caught");
    assert_eq!(error.message(), "exception handler returned", "{source}");
    assert!(
        matches!(error.irritants(), [irritant] if eqv(*irritant, object)),
        "{source}"
    );
    object
}

/// An embedding whose context is a `T` the test owns, which its natives
/// read and change.
pub(crate) struct Owned<T>(PhantomData<T>);

impl<T: 'static> Embedding for Owned<T> {
    type Context<'c> = T;
}

/// Defines `natives` as a library of natives of `interpreter` with a name
/// of its own, and imports it into the interaction environment with
/// `context`, so each native's name names it there.
pub(crate) fn import_natives<E: Embedding>(
    interpreter: &mut Interpreter<E>,
    context: &mut E::Context<'_>,
    natives: &[Native<E>],
) {
    let number = interpreter.natives_defined();
    let name = [
        LibraryNamePart::Identifier("test".into()),
        LibraryNamePart::Identifier("natives".into()),
        LibraryNamePart::Integer(number.try_into().expect("a small count")),
    ];
    interpreter.define_library(&name, natives);
    eval_in(
        interpreter,
        context,
        &format!("(import (test natives {number}))"),
    );
}

/// Asserts that a native that returns `foreign`, a value of another
/// interpreter, and one that raises it as an irritant, each panic with
/// `message` when called, and that the interpreter evaluates normally
/// after each panic.
pub(crate) fn assert_foreign_native_panics(mut foreign: Value, message: &str) {
    let mut interpreter = Interpreter::<Owned<Value>>::default();
    import_natives(
        &mut interpreter,
        &mut foreign,
        &[
            Native::<Owned<Value>>::new("value", Arity::Exactly(0), |foreign, _, _| Ok(*foreign)),
            Native::<Owned<Value>>::new("irritant", Arity::Exactly(0), |foreign, _, _| {
                Err(Error::new("failed", [*foreign]))
            }),
        ],
    );
    for source in ["(value)", "(irritant)"] {
        let panicked = panic_message(|| {
            let _ = interpreter.eval(&mut foreign, SOURCE_NAME, source);
        });
        assert_eq!(panicked, message, "{source}");
        let sum = eval_in(&mut interpreter, &mut foreign, "(+ 1 2)");
        assert_eq!(as_fixnum(sum), 3, "{source}");
    }
}

/// The value of evaluating `source` under [`SOURCE_NAME`] with `context`.
/// Panics with the error when evaluation fails.
pub(crate) fn eval_in<E: Embedding>(
    interpreter: &mut Interpreter<E>,
    context: &mut E::Context<'_>,
    source: &str,
) -> Value {
    *interpreter
        .eval(context, SOURCE_NAME, source)
        .unwrap_or_else(|error| panic!("{source:?} does not evaluate: {error:?}"))
        .get()
}

/// Imports a native `add1` that adds one to its fixnum argument and returns
/// the procedure.
pub(crate) fn add1(interpreter: &mut Interpreter) -> Value {
    import_natives(
        interpreter,
        &mut (),
        &[Native::new(
            "add1",
            Arity::Exactly(1),
            |_, _, arguments| match arguments[0] {
                Value::Fixnum(n) => Ok(Value::Fixnum(n + 1)),
                other => Err(Error::new("not a fixnum", [other])),
            },
        )],
    );
    eval(interpreter, "add1")
}

/// The growth of each heap arena while `source` runs.
fn heap_growth(interpreter: &mut Interpreter, source: &str) -> Census {
    let before = interpreter.heap().census();
    eval(interpreter, source);
    interpreter.heap().census().since(&before)
}

/// The value of `procedure` called with `arguments`, and the growth of each
/// heap arena while it runs.
pub(crate) fn call_growth(
    interpreter: &mut Interpreter,
    procedure: Value,
    arguments: &[Value],
) -> (Value, Census) {
    let before = interpreter.heap().census();
    let value =
        call_outcome(interpreter, procedure, arguments).unwrap_or_else(|error| panic!("{error:?}"));
    (value, interpreter.heap().census().since(&before))
}

/// The growth of `count` objects allocated into new slots of one arena.
pub(crate) fn new_objects(count: usize) -> Count {
    Count {
        live: count,
        slots: count,
    }
}

/// The growth of `count` pairs allocated into new slots.
pub(crate) fn new_pairs(count: usize) -> Census {
    Census {
        pairs: new_objects(count),
        ..Census::default()
    }
}

/// Asserts that 1000 runs of `call` grow the heap as much as 10 do, so a
/// run keeps nothing it allocates.
pub(crate) fn assert_allocation_independent_of_count(interpreter: &mut Interpreter, call: &str) {
    let mut growth = |count: usize| {
        heap_growth(
            interpreter,
            &format!("(do ((i 0 (+ i 1))) ((= i {count})) {call})"),
        )
    };
    let few = growth(10);
    let many = growth(1000);
    assert_eq!(many, few, "{call}");
}

/// Asserts that each of `names` is bound to a native procedure, in a new
/// interpreter and in a default one.
pub(crate) fn assert_bound(names: &[&str]) {
    for mut interpreter in [Interpreter::new(), Interpreter::default()] {
        for name in names {
            let value = eval(&mut interpreter, name);
            assert!(matches!(value, Value::Native(_)), "{name}: {value:?}");
        }
    }
}

/// The byte range of `part`, which occurs once in `source`.
pub(crate) fn span_of(source: &str, part: &str) -> Range<usize> {
    let start = source.find(part).expect("the part is in the source");
    assert_eq!(source.rfind(part), Some(start), "{part:?} occurs once");
    start..start + part.len()
}

/// The `index`th element of the list `list`.
pub(crate) fn nth(heap: &Heap, list: Value, index: usize) -> Value {
    let pair = (0..index).fold(as_pair(list), |pair, _| as_pair(heap.cdr(pair)));
    heap.car(pair)
}

/// A path in the temporary directory that names a test and the process. No
/// file is there when the guard is made, and none is left when it is dropped.
pub(crate) struct TempFile(PathBuf);

impl TempFile {
    pub(crate) fn new(test: &str) -> Self {
        let path = env::temp_dir().join(format!("hume-scheme-{test}-{}", process::id()));
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                panic!("{}: {error}", path.display())
            }
            _ => Self(path),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// The path as text.
    pub(crate) fn text(&self) -> &str {
        self.0.to_str().expect("the temporary directory is UTF-8")
    }

    /// The path as a Scheme string literal.
    pub(crate) fn literal(&self) -> String {
        string_literal(self.text())
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// What a test stream received: the bytes, how many `write` and `flush`
/// calls brought them, and whether the stream was dropped. While `fail` is
/// set, every `write` and `flush` fails.
#[derive(Default)]
pub(crate) struct StreamLog {
    bytes: RefCell<Vec<u8>>,
    writes: Cell<usize>,
    flushes: Cell<usize>,
    dropped: Cell<bool>,
    failing: Cell<bool>,
}

impl StreamLog {
    /// A new stream that records into this log.
    pub(crate) fn stream(self: &Rc<Self>) -> Box<dyn Write> {
        Box::new(LoggedStream(Rc::clone(self)))
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.bytes.borrow().clone()).expect("the stream received UTF-8")
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.bytes.borrow().clone()
    }

    pub(crate) fn writes(&self) -> usize {
        self.writes.get()
    }

    pub(crate) fn flushes(&self) -> usize {
        self.flushes.get()
    }

    pub(crate) fn is_dropped(&self) -> bool {
        self.dropped.get()
    }

    /// Makes every later `write` and `flush` of the stream fail, or succeed
    /// again.
    pub(crate) fn set_failing(&self, failing: bool) {
        self.failing.set(failing);
    }
}

/// The stream of a [`StreamLog`].
struct LoggedStream(Rc<StreamLog>);

impl Write for LoggedStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.failing.get() {
            return Err(io::Error::other("disk full"));
        }
        self.0.writes.set(self.0.writes.get() + 1);
        self.0.bytes.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.0.failing.get() {
            return Err(io::Error::other("disk full"));
        }
        self.0.flushes.set(self.0.flushes.get() + 1);
        Ok(())
    }
}

impl Drop for LoggedStream {
    fn drop(&mut self) {
        self.0.dropped.set(true);
    }
}

/// What a test input stream delivers: the bytes it was given, at most a
/// given count of them per `read` call. It counts every `read` call, and
/// records when it is dropped. While `failing` is set, every `read` fails,
/// and while `fails_when_drained` is set, the next `read` with no bytes to
/// deliver fails and clears it.
#[derive(Default)]
pub(crate) struct InputLog {
    pending: RefCell<VecDeque<u8>>,
    per_read: Cell<usize>,
    reads: Cell<usize>,
    failing: Cell<bool>,
    fails_when_drained: Cell<bool>,
    dropped: Cell<bool>,
}

impl InputLog {
    /// Gives the stream `bytes` to deliver, `per_read` at most per `read`
    /// call, after what it holds already.
    pub(crate) fn provide(&self, bytes: &[u8], per_read: usize) {
        self.pending.borrow_mut().extend(bytes);
        self.per_read.set(per_read);
    }

    /// A new stream that delivers from this log.
    pub(crate) fn stream(self: &Rc<Self>) -> Box<dyn Read> {
        Box::new(LoggedInput(Rc::clone(self)))
    }

    pub(crate) fn reads(&self) -> usize {
        self.reads.get()
    }

    pub(crate) fn is_dropped(&self) -> bool {
        self.dropped.get()
    }

    /// Makes every later `read` of the stream fail, or succeed again.
    pub(crate) fn set_failing(&self, failing: bool) {
        self.failing.set(failing);
    }

    /// Makes the next `read` that finds no bytes to deliver fail, once.
    pub(crate) fn fail_once_when_drained(&self) {
        self.fails_when_drained.set(true);
    }
}

/// The stream of an [`InputLog`].
struct LoggedInput(Rc<InputLog>);

impl Read for LoggedInput {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.reads.set(self.0.reads.get() + 1);
        if self.0.failing.get() {
            return Err(io::Error::other("broken pipe"));
        }
        let mut pending = self.0.pending.borrow_mut();
        if pending.is_empty() && self.0.fails_when_drained.replace(false) {
            return Err(io::Error::other("broken pipe"));
        }
        let count = buffer.len().min(self.0.per_read.get()).min(pending.len());
        for (slot, byte) in buffer.iter_mut().zip(pending.drain(..count)) {
            *slot = byte;
        }
        Ok(count)
    }
}

impl Drop for LoggedInput {
    fn drop(&mut self) {
        self.0.dropped.set(true);
    }
}

/// A [`Host`] a test steers: it sets the clock, gives the input stream its
/// bytes and reads what the output and error streams received through its
/// own copy, which shares them with the one the interpreter owns.
#[derive(Clone, Default)]
pub(crate) struct TestHost {
    pub(crate) second: Rc<Cell<f64>>,
    pub(crate) jiffy: Rc<Cell<Duration>>,
    pub(crate) input: Rc<InputLog>,
    pub(crate) output: Rc<StreamLog>,
    pub(crate) error: Rc<StreamLog>,
    /// Why the host refuses every change to the files, when it does.
    pub(crate) file_changes: Rc<RefCell<Option<String>>>,
}

impl Host for TestHost {
    fn input(&mut self) -> Box<dyn Read> {
        self.input.stream()
    }

    fn output(&mut self) -> Box<dyn Write> {
        self.output.stream()
    }

    fn error(&mut self) -> Box<dyn Write> {
        self.error.stream()
    }

    fn current_second(&self) -> f64 {
        self.second.get()
    }

    fn current_jiffy(&self) -> Duration {
        self.jiffy.get()
    }

    fn command_line(&self) -> Vec<String> {
        ["hume", "--flag", "x y"].map(str::to_owned).to_vec()
    }

    fn environment_variables(&self) -> Vec<(String, String)> {
        [("HOME", "/home/test"), ("EDITOR", "hume")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .to_vec()
    }

    fn permit_file_change(&self) -> Result<(), String> {
        self.file_changes.borrow().clone().map_or(Ok(()), Err)
    }
}

/// The message `run` panics with. Fails if it returns.
pub(crate) fn panic_message(run: impl FnOnce()) -> String {
    let payload: Box<dyn Any + Send> =
        panic::catch_unwind(AssertUnwindSafe(run)).expect_err("the run panics");
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => payload
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .expect("the panic carries a message"),
    }
}
