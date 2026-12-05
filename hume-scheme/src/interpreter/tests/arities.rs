use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::heap::NativeHandle;
use crate::testing::{
    SRFI_1_CALLBACK_FREE_NAMES, SRFI_1_DELETE_NAMES, SRFI_1_FOLD_NAMES, SRFI_1_MAP_NAMES,
    SRFI_1_SEARCH_NAMES, SRFI_1_SET_NAMES, SRFI_111_NAMES, SRFI_132_MERGE_NAMES,
    SRFI_132_SELECT_NAMES, SRFI_132_SORT_NAMES, SRFI_152_BUILDER_NAMES,
    SRFI_152_CALLBACK_FREE_NAMES, SRFI_152_SCAN_NAMES,
};

/// The argument counts R7RS gives each procedure the standard environment
/// binds: the fewest, and the most or `None` for any number more.
const ARITIES: &[(&str, usize, Option<usize>)] = &[
    // 4.2.7, 6.10: control
    ("apply", 2, None),
    ("values", 0, None),
    ("call-with-values", 2, Some(2)),
    ("with-exception-handler", 2, Some(2)),
    ("raise", 1, Some(1)),
    ("raise-continuable", 1, Some(1)),
    ("error", 1, None),
    ("call-with-current-continuation", 1, Some(1)),
    ("call/cc", 1, Some(1)),
    ("dynamic-wind", 3, Some(3)),
    ("map", 2, None),
    ("for-each", 2, None),
    ("string-map", 2, None),
    ("string-for-each", 2, None),
    ("vector-map", 2, None),
    ("vector-for-each", 2, None),
    ("procedure?", 1, Some(1)),
    ("error-object?", 1, Some(1)),
    ("error-object-message", 1, Some(1)),
    ("error-object-irritants", 1, Some(1)),
    ("read-error?", 1, Some(1)),
    ("file-error?", 1, Some(1)),
    ("make-parameter", 1, Some(2)),
    ("promise?", 1, Some(1)),
    ("make-promise", 1, Some(1)),
    ("force", 1, Some(1)),
    // 6.12, 6.14: environments and system interface
    ("eval", 2, Some(2)),
    ("environment", 0, None),
    ("interaction-environment", 0, Some(0)),
    ("scheme-report-environment", 1, Some(1)),
    ("null-environment", 1, Some(1)),
    ("load", 1, Some(2)),
    ("exit", 0, Some(1)),
    ("emergency-exit", 0, Some(1)),
    ("features", 0, Some(0)),
    ("command-line", 0, Some(0)),
    ("get-environment-variable", 1, Some(1)),
    ("get-environment-variables", 0, Some(0)),
    ("current-second", 0, Some(0)),
    ("current-jiffy", 0, Some(0)),
    ("jiffies-per-second", 0, Some(0)),
    ("file-exists?", 1, Some(1)),
    ("delete-file", 1, Some(1)),
    // 6.2: numbers
    ("number?", 1, Some(1)),
    ("complex?", 1, Some(1)),
    ("real?", 1, Some(1)),
    ("rational?", 1, Some(1)),
    ("integer?", 1, Some(1)),
    ("exact?", 1, Some(1)),
    ("inexact?", 1, Some(1)),
    ("exact-integer?", 1, Some(1)),
    ("finite?", 1, Some(1)),
    ("infinite?", 1, Some(1)),
    ("nan?", 1, Some(1)),
    ("=", 2, None),
    ("<", 2, None),
    (">", 2, None),
    ("<=", 2, None),
    (">=", 2, None),
    ("zero?", 1, Some(1)),
    ("positive?", 1, Some(1)),
    ("negative?", 1, Some(1)),
    ("odd?", 1, Some(1)),
    ("even?", 1, Some(1)),
    ("max", 1, None),
    ("min", 1, None),
    ("+", 0, None),
    ("*", 0, None),
    ("-", 1, None),
    ("/", 1, None),
    ("abs", 1, Some(1)),
    ("floor/", 2, Some(2)),
    ("floor-quotient", 2, Some(2)),
    ("floor-remainder", 2, Some(2)),
    ("truncate/", 2, Some(2)),
    ("truncate-quotient", 2, Some(2)),
    ("truncate-remainder", 2, Some(2)),
    ("quotient", 2, Some(2)),
    ("remainder", 2, Some(2)),
    ("modulo", 2, Some(2)),
    ("gcd", 0, None),
    ("lcm", 0, None),
    ("numerator", 1, Some(1)),
    ("denominator", 1, Some(1)),
    ("floor", 1, Some(1)),
    ("ceiling", 1, Some(1)),
    ("truncate", 1, Some(1)),
    ("round", 1, Some(1)),
    ("rationalize", 2, Some(2)),
    ("exp", 1, Some(1)),
    ("log", 1, Some(2)),
    ("sin", 1, Some(1)),
    ("cos", 1, Some(1)),
    ("tan", 1, Some(1)),
    ("asin", 1, Some(1)),
    ("acos", 1, Some(1)),
    ("atan", 1, Some(2)),
    ("square", 1, Some(1)),
    ("sqrt", 1, Some(1)),
    ("exact-integer-sqrt", 1, Some(1)),
    ("expt", 2, Some(2)),
    ("inexact", 1, Some(1)),
    ("exact", 1, Some(1)),
    ("exact->inexact", 1, Some(1)),
    ("inexact->exact", 1, Some(1)),
    ("number->string", 1, Some(2)),
    ("string->number", 1, Some(2)),
    // 6.1, 6.3, 6.5: equivalence, booleans, symbols
    ("eq?", 2, Some(2)),
    ("eqv?", 2, Some(2)),
    ("equal?", 2, Some(2)),
    ("not", 1, Some(1)),
    ("boolean?", 1, Some(1)),
    ("boolean=?", 2, None),
    ("symbol?", 1, Some(1)),
    ("symbol=?", 2, None),
    ("symbol->string", 1, Some(1)),
    ("string->symbol", 1, Some(1)),
    // 6.4: pairs and lists
    ("pair?", 1, Some(1)),
    ("cons", 2, Some(2)),
    ("car", 1, Some(1)),
    ("cdr", 1, Some(1)),
    ("set-car!", 2, Some(2)),
    ("set-cdr!", 2, Some(2)),
    ("caar", 1, Some(1)),
    ("cadr", 1, Some(1)),
    ("cdar", 1, Some(1)),
    ("cddr", 1, Some(1)),
    ("caaar", 1, Some(1)),
    ("caadr", 1, Some(1)),
    ("cadar", 1, Some(1)),
    ("caddr", 1, Some(1)),
    ("cdaar", 1, Some(1)),
    ("cdadr", 1, Some(1)),
    ("cddar", 1, Some(1)),
    ("cdddr", 1, Some(1)),
    ("caaaar", 1, Some(1)),
    ("caaadr", 1, Some(1)),
    ("caadar", 1, Some(1)),
    ("caaddr", 1, Some(1)),
    ("cadaar", 1, Some(1)),
    ("cadadr", 1, Some(1)),
    ("caddar", 1, Some(1)),
    ("cadddr", 1, Some(1)),
    ("cdaaar", 1, Some(1)),
    ("cdaadr", 1, Some(1)),
    ("cdadar", 1, Some(1)),
    ("cdaddr", 1, Some(1)),
    ("cddaar", 1, Some(1)),
    ("cddadr", 1, Some(1)),
    ("cdddar", 1, Some(1)),
    ("cddddr", 1, Some(1)),
    ("null?", 1, Some(1)),
    ("list?", 1, Some(1)),
    ("make-list", 1, Some(2)),
    ("list", 0, None),
    ("length", 1, Some(1)),
    ("append", 0, None),
    ("reverse", 1, Some(1)),
    ("list-tail", 2, Some(2)),
    ("list-ref", 2, Some(2)),
    ("list-set!", 3, Some(3)),
    ("memq", 2, Some(2)),
    ("memv", 2, Some(2)),
    ("member", 2, Some(3)),
    ("assq", 2, Some(2)),
    ("assv", 2, Some(2)),
    ("assoc", 2, Some(3)),
    ("list-copy", 1, Some(1)),
    // 6.6: characters
    ("char?", 1, Some(1)),
    ("char=?", 2, None),
    ("char<?", 2, None),
    ("char>?", 2, None),
    ("char<=?", 2, None),
    ("char>=?", 2, None),
    ("char-ci=?", 2, None),
    ("char-ci<?", 2, None),
    ("char-ci>?", 2, None),
    ("char-ci<=?", 2, None),
    ("char-ci>=?", 2, None),
    ("char-alphabetic?", 1, Some(1)),
    ("char-numeric?", 1, Some(1)),
    ("char-whitespace?", 1, Some(1)),
    ("char-upper-case?", 1, Some(1)),
    ("char-lower-case?", 1, Some(1)),
    ("digit-value", 1, Some(1)),
    ("char->integer", 1, Some(1)),
    ("integer->char", 1, Some(1)),
    ("char-upcase", 1, Some(1)),
    ("char-downcase", 1, Some(1)),
    ("char-foldcase", 1, Some(1)),
    // 6.7: strings
    ("string?", 1, Some(1)),
    ("make-string", 1, Some(2)),
    ("string", 0, None),
    ("string-length", 1, Some(1)),
    ("string-ref", 2, Some(2)),
    ("string-set!", 3, Some(3)),
    ("string=?", 2, None),
    ("string<?", 2, None),
    ("string>?", 2, None),
    ("string<=?", 2, None),
    ("string>=?", 2, None),
    ("string-ci=?", 2, None),
    ("string-ci<?", 2, None),
    ("string-ci>?", 2, None),
    ("string-ci<=?", 2, None),
    ("string-ci>=?", 2, None),
    ("string-upcase", 1, Some(1)),
    ("string-downcase", 1, Some(1)),
    ("string-foldcase", 1, Some(1)),
    ("substring", 3, Some(3)),
    ("string-append", 0, None),
    ("string->list", 1, Some(3)),
    ("list->string", 1, Some(1)),
    ("string-copy", 1, Some(3)),
    ("string-copy!", 3, Some(5)),
    ("string-fill!", 2, Some(4)),
    // 6.8: vectors
    ("vector?", 1, Some(1)),
    ("make-vector", 1, Some(2)),
    ("vector", 0, None),
    ("vector-length", 1, Some(1)),
    ("vector-ref", 2, Some(2)),
    ("vector-set!", 3, Some(3)),
    ("vector->list", 1, Some(3)),
    ("list->vector", 1, Some(1)),
    ("vector->string", 1, Some(3)),
    ("string->vector", 1, Some(3)),
    ("vector-copy", 1, Some(3)),
    ("vector-copy!", 3, Some(5)),
    ("vector-append", 0, None),
    ("vector-fill!", 2, Some(4)),
    // 6.9: bytevectors
    ("bytevector?", 1, Some(1)),
    ("make-bytevector", 1, Some(2)),
    ("bytevector", 0, None),
    ("bytevector-u8-ref", 2, Some(2)),
    ("bytevector-u8-set!", 3, Some(3)),
    ("bytevector-length", 1, Some(1)),
    ("bytevector-copy", 1, Some(3)),
    ("bytevector-copy!", 3, Some(5)),
    ("bytevector-append", 0, None),
    ("utf8->string", 1, Some(3)),
    ("string->utf8", 1, Some(3)),
    // 6.13: input and output
    ("call-with-port", 2, Some(2)),
    ("call-with-input-file", 2, Some(2)),
    ("call-with-output-file", 2, Some(2)),
    ("input-port?", 1, Some(1)),
    ("output-port?", 1, Some(1)),
    ("textual-port?", 1, Some(1)),
    ("binary-port?", 1, Some(1)),
    ("port?", 1, Some(1)),
    ("input-port-open?", 1, Some(1)),
    ("output-port-open?", 1, Some(1)),
    ("current-input-port", 0, Some(0)),
    ("current-output-port", 0, Some(0)),
    ("current-error-port", 0, Some(0)),
    ("with-input-from-file", 2, Some(2)),
    ("with-output-to-file", 2, Some(2)),
    ("open-input-file", 1, Some(1)),
    ("open-binary-input-file", 1, Some(1)),
    ("open-output-file", 1, Some(1)),
    ("open-binary-output-file", 1, Some(1)),
    ("close-port", 1, Some(1)),
    ("close-input-port", 1, Some(1)),
    ("close-output-port", 1, Some(1)),
    ("open-input-string", 1, Some(1)),
    ("open-output-string", 0, Some(0)),
    ("get-output-string", 1, Some(1)),
    ("open-input-bytevector", 1, Some(1)),
    ("open-output-bytevector", 0, Some(0)),
    ("get-output-bytevector", 1, Some(1)),
    ("read", 0, Some(1)),
    ("read-char", 0, Some(1)),
    ("peek-char", 0, Some(1)),
    ("read-line", 0, Some(1)),
    ("eof-object?", 1, Some(1)),
    ("eof-object", 0, Some(0)),
    ("char-ready?", 0, Some(1)),
    ("read-string", 1, Some(2)),
    ("read-u8", 0, Some(1)),
    ("peek-u8", 0, Some(1)),
    ("u8-ready?", 0, Some(1)),
    ("read-bytevector", 1, Some(2)),
    ("read-bytevector!", 1, Some(4)),
    ("write", 1, Some(2)),
    ("write-shared", 1, Some(2)),
    ("write-simple", 1, Some(2)),
    ("display", 1, Some(2)),
    ("newline", 0, Some(1)),
    ("write-char", 1, Some(2)),
    ("write-string", 1, Some(4)),
    ("write-u8", 1, Some(2)),
    ("write-bytevector", 1, Some(4)),
    ("flush-output-port", 0, Some(1)),
];

/// Each name the standard environment binds to a native, with the native.
fn standard_natives(interpreter: &Interpreter) -> BTreeMap<String, NativeHandle> {
    let heap = &interpreter.heap;
    heap.environment(interpreter.top.standard())
        .locations()
        .filter_map(|slot| {
            let Some(&Value::Native(native)) = heap.locations().get(slot) else {
                return None;
            };
            let name = heap.symbol_name(heap.locations().name(slot)).to_owned();
            Some((name, native))
        })
        .collect()
}

/// What a call of `native`, under `name`, with `count` arguments of `#f`
/// did wrong, if anything, reached as `call` builds it: a count outside
/// `fewest..=most` must raise `wrong number of arguments` about the native
/// and the count, and a count inside must raise no such error about it.
fn mismatch(
    interpreter: &mut Interpreter,
    call: &str,
    native: NativeHandle,
    count: usize,
    accepted: bool,
) -> Option<String> {
    let outcome = detached(interpreter.eval(&mut (), SOURCE_NAME, call));
    let refused = match &outcome {
        Err(Halt::Error(error)) if error.message() == "wrong number of arguments" => {
            matches!(
                *error.irritants(),
                [Value::Native(reported), Value::Fixnum(reported_count)]
                    if reported == native && usize::try_from(reported_count) == Ok(count)
            )
        }
        _ => false,
    };
    match (accepted, refused) {
        (true, true) => Some(format!("{call}: refused a count R7RS accepts")),
        (false, false) => Some(format!(
            "{call}: accepted a count R7RS refuses: {outcome:?}"
        )),
        (true, false) | (false, true) => None,
    }
}

/// The argument counts of each of `arities`, each name bound in `natives`,
/// called directly and through `apply` with every count from none to two
/// above the most, or three above the fewest when there is no most, on which
/// the native does not go by the table.
fn count_mismatches(
    interpreter: &mut Interpreter,
    natives: &BTreeMap<String, NativeHandle>,
    arities: &[(&str, usize, Option<usize>)],
) -> Vec<String> {
    let named: BTreeSet<&str> = arities.iter().map(|&(name, ..)| name).collect();
    assert_eq!(named.len(), arities.len(), "a name is listed twice");
    let bound: BTreeSet<&str> = natives.keys().map(String::as_str).collect();
    assert_eq!(named, bound);

    let mut mismatches = Vec::new();
    for &(name, fewest, most) in arities {
        let native = natives[name];
        let highest = most.map_or(fewest + 3, |most| most + 2);
        for count in 0..=highest {
            let accepted = count >= fewest && most.is_none_or(|most| count <= most);
            let answer = interpreter.heap.accepts(Value::Native(native), count);
            if answer != Some(accepted) {
                mismatches.push(format!("{name}: accepts answers {answer:?} for {count}"));
            }
            let arguments = " #f".repeat(count);
            let direct = format!("({name}{arguments})");
            let applied = format!("(apply {name} (list{arguments}))");
            for call in [direct, applied] {
                mismatches.extend(mismatch(interpreter, &call, native, count, accepted));
            }
        }
    }
    mismatches
}

#[test]
fn every_standard_procedure_takes_the_counts_of_the_report() {
    let mut interpreter = Interpreter::new();
    let natives = standard_natives(&interpreter);
    let mismatches = count_mismatches(&mut interpreter, &natives, ARITIES);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// The argument counts SRFI 111 gives each procedure of `(srfi 111)`
/// (srfi-111.html:73-89).
const SRFI_111_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("box", 1, Some(1)),
    ("box?", 1, Some(1)),
    ("unbox", 1, Some(1)),
    ("set-box!", 2, Some(2)),
];

#[test]
fn every_srfi_111_procedure_takes_the_counts_of_the_srfi() {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, "(import (srfi 111))");
    let natives: BTreeMap<String, NativeHandle> = SRFI_111_ARITIES
        .iter()
        .map(|&(name, ..)| match eval(&mut interpreter, name) {
            Value::Native(native) => (name.to_owned(), native),
            other => panic!("{name}: {other:?} is no native"),
        })
        .collect();
    let mismatches = count_mismatches(&mut interpreter, &natives, SRFI_111_ARITIES);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    let named: BTreeSet<&str> = SRFI_111_ARITIES.iter().map(|&(name, ..)| name).collect();
    assert_eq!(named, SRFI_111_NAMES.iter().copied().collect());
}

/// The argument counts SRFI 1 gives the procedures of `(srfi 1)` that call
/// nothing back (srfi-1.html, "Constructors" to "Miscellaneous").
const SRFI_1_CALLBACK_FREE_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("xcons", 2, Some(2)),
    ("cons*", 1, None),
    ("circular-list", 0, None),
    ("iota", 1, Some(3)),
    ("proper-list?", 1, Some(1)),
    ("circular-list?", 1, Some(1)),
    ("dotted-list?", 1, Some(1)),
    ("not-pair?", 1, Some(1)),
    ("null-list?", 1, Some(1)),
    ("first", 1, Some(1)),
    ("second", 1, Some(1)),
    ("third", 1, Some(1)),
    ("fourth", 1, Some(1)),
    ("fifth", 1, Some(1)),
    ("sixth", 1, Some(1)),
    ("seventh", 1, Some(1)),
    ("eighth", 1, Some(1)),
    ("ninth", 1, Some(1)),
    ("tenth", 1, Some(1)),
    ("car+cdr", 1, Some(1)),
    ("take", 2, Some(2)),
    ("drop", 2, Some(2)),
    ("take-right", 2, Some(2)),
    ("drop-right", 2, Some(2)),
    ("take!", 2, Some(2)),
    ("drop-right!", 2, Some(2)),
    ("split-at", 2, Some(2)),
    ("split-at!", 2, Some(2)),
    ("last", 1, Some(1)),
    ("last-pair", 1, Some(1)),
    ("length+", 1, Some(1)),
    ("concatenate", 1, Some(1)),
    ("concatenate!", 1, Some(1)),
    ("append!", 0, None),
    ("reverse!", 1, Some(1)),
    ("append-reverse", 2, Some(2)),
    ("append-reverse!", 2, Some(2)),
    ("zip", 1, None),
    ("unzip1", 1, Some(1)),
    ("unzip2", 1, Some(1)),
    ("unzip3", 1, Some(1)),
    ("unzip4", 1, Some(1)),
    ("unzip5", 1, Some(1)),
    ("alist-cons", 3, Some(3)),
    ("alist-copy", 1, Some(1)),
];

/// The argument counts SRFI 1 gives its folds, counts, unfolds and
/// tabulation (srfi-1.html, "Fold, unfold & map").
const SRFI_1_FOLD_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("list-tabulate", 2, Some(2)),
    ("count", 2, None),
    ("fold", 3, None),
    ("fold-right", 3, None),
    ("pair-fold", 3, None),
    ("pair-fold-right", 3, None),
    ("reduce", 3, Some(3)),
    ("reduce-right", 3, Some(3)),
    ("unfold", 4, Some(5)),
    ("unfold-right", 4, Some(5)),
];

/// The argument counts SRFI 1 gives its maps, filters and partitions
/// (srfi-1.html, "Fold, unfold & map" and "Filtering & partitioning").
const SRFI_1_MAP_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("append-map", 2, None),
    ("append-map!", 2, None),
    ("map!", 2, None),
    ("pair-for-each", 2, None),
    ("filter-map", 2, None),
    ("map-in-order", 2, None),
    ("filter", 2, Some(2)),
    ("filter!", 2, Some(2)),
    ("partition", 2, Some(2)),
    ("partition!", 2, Some(2)),
    ("remove", 2, Some(2)),
    ("remove!", 2, Some(2)),
];

/// The argument counts SRFI 1 gives its searches (srfi-1.html, "Searching").
const SRFI_1_SEARCH_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("find", 2, Some(2)),
    ("find-tail", 2, Some(2)),
    ("any", 2, None),
    ("every", 2, None),
    ("list-index", 2, None),
    ("take-while", 2, Some(2)),
    ("take-while!", 2, Some(2)),
    ("drop-while", 2, Some(2)),
    ("span", 2, Some(2)),
    ("span!", 2, Some(2)),
    ("break", 2, Some(2)),
    ("break!", 2, Some(2)),
];

/// The argument counts SRFI 1 gives its deletions and `list=` (srfi-1.html,
/// "Deletion", "Association lists" and "Miscellaneous").
const SRFI_1_DELETE_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("delete", 2, Some(3)),
    ("delete!", 2, Some(3)),
    ("delete-duplicates", 1, Some(2)),
    ("delete-duplicates!", 1, Some(2)),
    ("alist-delete", 2, Some(3)),
    ("alist-delete!", 2, Some(3)),
    ("list=", 1, None),
];

/// The argument counts SRFI 1 gives its set operations (srfi-1.html, "Set
/// operations on lists").
const SRFI_1_SET_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("lset<=", 1, None),
    ("lset=", 1, None),
    ("lset-adjoin", 2, None),
    ("lset-union", 1, None),
    ("lset-union!", 1, None),
    ("lset-intersection", 2, None),
    ("lset-intersection!", 2, None),
    ("lset-difference", 2, None),
    ("lset-difference!", 2, None),
    ("lset-xor", 1, None),
    ("lset-xor!", 1, None),
    ("lset-diff+intersection", 2, None),
    ("lset-diff+intersection!", 2, None),
];

/// The argument counts SRFI 132 gives its sorts and its checks of an order
/// (srfi-132.html, "Procedure specifications").
const SRFI_132_SORT_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("list-sorted?", 2, Some(2)),
    ("vector-sorted?", 2, Some(4)),
    ("list-sort", 2, Some(2)),
    ("list-stable-sort", 2, Some(2)),
    ("list-sort!", 2, Some(2)),
    ("list-stable-sort!", 2, Some(2)),
    ("vector-sort", 2, Some(4)),
    ("vector-stable-sort", 2, Some(4)),
    ("vector-sort!", 2, Some(4)),
    ("vector-stable-sort!", 2, Some(4)),
];

/// The argument counts SRFI 132 gives its merges and its deletions of
/// neighbor duplicates (srfi-132.html, "Procedure specifications").
const SRFI_132_MERGE_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("list-merge", 3, Some(3)),
    ("list-merge!", 3, Some(3)),
    ("vector-merge", 3, Some(7)),
    ("vector-merge!", 4, Some(9)),
    ("list-delete-neighbor-dups", 2, Some(2)),
    ("list-delete-neighbor-dups!", 2, Some(2)),
    ("vector-delete-neighbor-dups", 2, Some(4)),
    ("vector-delete-neighbor-dups!", 2, Some(4)),
];

/// The argument counts SRFI 132 gives its selections and its medians
/// (srfi-132.html, "Procedure specifications").
const SRFI_132_SELECT_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("vector-select!", 3, Some(5)),
    ("vector-separate!", 3, Some(5)),
    ("vector-find-median", 3, Some(4)),
    ("vector-find-median!", 3, Some(4)),
];

/// The argument counts SRFI 152 gives its procedures that call nothing back
/// (srfi-152.html, "Procedure specifications").
const SRFI_152_CALLBACK_FREE_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("string-null?", 1, Some(1)),
    ("reverse-list->string", 1, Some(1)),
    ("string-take", 2, Some(2)),
    ("string-take-right", 2, Some(2)),
    ("string-drop", 2, Some(2)),
    ("string-drop-right", 2, Some(2)),
    ("string-pad", 2, Some(5)),
    ("string-pad-right", 2, Some(5)),
    ("string-replace", 4, Some(6)),
    ("string-prefix-length", 2, Some(6)),
    ("string-suffix-length", 2, Some(6)),
    ("string-prefix?", 2, Some(6)),
    ("string-suffix?", 2, Some(6)),
    ("string-contains", 2, Some(6)),
    ("string-contains-right", 2, Some(6)),
    ("string-concatenate", 1, Some(1)),
    ("string-concatenate-reverse", 1, Some(3)),
    ("string-join", 1, Some(3)),
    ("string-replicate", 3, Some(5)),
    ("string-segment", 2, Some(2)),
    ("string-split", 2, Some(6)),
];

/// The argument counts SRFI 152 gives its procedures that call a procedure on
/// the characters of a string.
const SRFI_152_SCAN_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("string-every", 2, Some(4)),
    ("string-any", 2, Some(4)),
    ("string-index", 2, Some(4)),
    ("string-index-right", 2, Some(4)),
    ("string-skip", 2, Some(4)),
    ("string-skip-right", 2, Some(4)),
    ("string-take-while", 2, Some(4)),
    ("string-take-while-right", 2, Some(4)),
    ("string-drop-while", 2, Some(4)),
    ("string-drop-while-right", 2, Some(4)),
    ("string-span", 2, Some(4)),
    ("string-break", 2, Some(4)),
    ("string-trim", 1, Some(4)),
    ("string-trim-right", 1, Some(4)),
    ("string-trim-both", 1, Some(4)),
    ("string-count", 2, Some(4)),
    ("string-fold", 3, Some(5)),
    ("string-fold-right", 3, Some(5)),
    ("string-filter", 2, Some(4)),
    ("string-remove", 2, Some(4)),
];

/// The argument counts SRFI 152 gives its procedures that build a string by
/// calling a procedure.
const SRFI_152_BUILDER_ARITIES: &[(&str, usize, Option<usize>)] = &[
    ("string-tabulate", 2, Some(2)),
    ("string-unfold", 4, Some(6)),
    ("string-unfold-right", 4, Some(6)),
];

/// Asserts that each procedure of `arities`, from the library `import`
/// names, takes the counts beside it, and that `arities` names exactly
/// `names`.
fn assert_library_counts(import: &str, arities: &[(&str, usize, Option<usize>)], names: &[&str]) {
    let mut interpreter = Interpreter::new();
    eval(&mut interpreter, import);
    let natives: BTreeMap<String, NativeHandle> = arities
        .iter()
        .map(|&(name, ..)| match eval(&mut interpreter, name) {
            Value::Native(native) => (name.to_owned(), native),
            other => panic!("{name}: {other:?} is no native"),
        })
        .collect();
    let mismatches = count_mismatches(&mut interpreter, &natives, arities);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    let named: BTreeSet<&str> = arities.iter().map(|&(name, ..)| name).collect();
    assert_eq!(named, names.iter().copied().collect());
}

#[test]
fn every_fold_of_srfi_1_takes_the_counts_of_the_srfi() {
    assert_library_counts("(import (srfi 1))", SRFI_1_FOLD_ARITIES, SRFI_1_FOLD_NAMES);
}

#[test]
fn every_map_of_srfi_1_takes_the_counts_of_the_srfi() {
    assert_library_counts("(import (srfi 1))", SRFI_1_MAP_ARITIES, SRFI_1_MAP_NAMES);
}

#[test]
fn every_search_of_srfi_1_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 1))",
        SRFI_1_SEARCH_ARITIES,
        SRFI_1_SEARCH_NAMES,
    );
}

#[test]
fn every_deletion_of_srfi_1_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 1))",
        SRFI_1_DELETE_ARITIES,
        SRFI_1_DELETE_NAMES,
    );
}

#[test]
fn every_set_operation_of_srfi_1_takes_the_counts_of_the_srfi() {
    assert_library_counts("(import (srfi 1))", SRFI_1_SET_ARITIES, SRFI_1_SET_NAMES);
}

#[test]
fn every_sort_of_srfi_132_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 132))",
        SRFI_132_SORT_ARITIES,
        SRFI_132_SORT_NAMES,
    );
}

#[test]
fn every_merge_of_srfi_132_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 132))",
        SRFI_132_MERGE_ARITIES,
        SRFI_132_MERGE_NAMES,
    );
}

#[test]
fn every_selection_of_srfi_132_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 132))",
        SRFI_132_SELECT_ARITIES,
        SRFI_132_SELECT_NAMES,
    );
}

#[test]
fn every_callback_free_srfi_1_procedure_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 1))",
        SRFI_1_CALLBACK_FREE_ARITIES,
        SRFI_1_CALLBACK_FREE_NAMES,
    );
}

#[test]
fn every_callback_free_srfi_152_procedure_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 152))",
        SRFI_152_CALLBACK_FREE_ARITIES,
        SRFI_152_CALLBACK_FREE_NAMES,
    );
}

#[test]
fn every_srfi_152_scan_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 152))",
        SRFI_152_SCAN_ARITIES,
        SRFI_152_SCAN_NAMES,
    );
}

#[test]
fn every_srfi_152_builder_takes_the_counts_of_the_srfi() {
    assert_library_counts(
        "(import (srfi 152))",
        SRFI_152_BUILDER_ARITIES,
        SRFI_152_BUILDER_NAMES,
    );
}
