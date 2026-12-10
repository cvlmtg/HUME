use std::collections::BTreeSet;

use super::*;
use crate::testing::{
    SRFI_1_CALLBACK_FREE_NAMES, SRFI_1_DELETE_NAMES, SRFI_1_FOLD_NAMES, SRFI_1_MAP_NAMES,
    SRFI_1_NAMES, SRFI_1_SEARCH_NAMES, SRFI_1_SET_NAMES, SRFI_111_NAMES, SRFI_128_NAMES,
    SRFI_132_MERGE_NAMES, SRFI_132_NAMES, SRFI_132_SELECT_NAMES, SRFI_132_SORT_NAMES,
    SRFI_146_NAMES, SRFI_152_BUILDER_NAMES, SRFI_152_CALLBACK_FREE_NAMES, SRFI_152_NAMES,
    SRFI_152_SCAN_NAMES, SRFI_152_SHARED_NAMES, library, read_sole, srfi_113_names,
    srfi_146_hash_names, top_level,
};

impl Library {
    /// Each name the library exports, for a test that lists some.
    pub(crate) fn names(&self) -> impl Iterator<Item = Symbol> + '_ {
        self.exports.keys().copied()
    }
}

impl Libraries {
    /// The library `parts` names, if it is loaded, for a test that reads its
    /// counters.
    pub(crate) fn loaded(&self, parts: &[LibraryNamePart]) -> Option<&Library> {
        self.loaded.get(parts)
    }
}

/// The exports of `(scheme base)`, as R7RS Appendix A lists them, with the
/// `_` the text of the report drops.
const BASE: &[&str] = &[
    "*",
    "+",
    "-",
    "...",
    "/",
    "<",
    "<=",
    "=",
    "=>",
    ">",
    ">=",
    "abs",
    "and",
    "append",
    "apply",
    "assoc",
    "assq",
    "assv",
    "begin",
    "binary-port?",
    "boolean=?",
    "boolean?",
    "bytevector",
    "bytevector-append",
    "bytevector-copy",
    "bytevector-copy!",
    "bytevector-length",
    "bytevector-u8-ref",
    "bytevector-u8-set!",
    "bytevector?",
    "caar",
    "cadr",
    "call-with-current-continuation",
    "call-with-port",
    "call-with-values",
    "call/cc",
    "car",
    "case",
    "cdar",
    "cddr",
    "cdr",
    "ceiling",
    "char->integer",
    "char-ready?",
    "char<=?",
    "char<?",
    "char=?",
    "char>=?",
    "char>?",
    "char?",
    "close-input-port",
    "close-output-port",
    "close-port",
    "complex?",
    "cond",
    "cond-expand",
    "cons",
    "current-error-port",
    "current-input-port",
    "current-output-port",
    "define",
    "define-record-type",
    "define-syntax",
    "define-values",
    "denominator",
    "do",
    "dynamic-wind",
    "else",
    "eof-object",
    "eof-object?",
    "eq?",
    "equal?",
    "eqv?",
    "error",
    "error-object-irritants",
    "error-object-message",
    "error-object?",
    "even?",
    "exact",
    "exact-integer-sqrt",
    "exact-integer?",
    "exact?",
    "expt",
    "features",
    "file-error?",
    "floor",
    "floor-quotient",
    "floor-remainder",
    "floor/",
    "flush-output-port",
    "for-each",
    "gcd",
    "get-output-bytevector",
    "get-output-string",
    "guard",
    "if",
    "include",
    "include-ci",
    "inexact",
    "inexact?",
    "input-port-open?",
    "input-port?",
    "integer->char",
    "integer?",
    "lambda",
    "lcm",
    "length",
    "let",
    "let*",
    "let*-values",
    "let-syntax",
    "let-values",
    "letrec",
    "letrec*",
    "letrec-syntax",
    "list",
    "list->string",
    "list->vector",
    "list-copy",
    "list-ref",
    "list-set!",
    "list-tail",
    "list?",
    "make-bytevector",
    "make-list",
    "make-parameter",
    "make-string",
    "make-vector",
    "map",
    "max",
    "member",
    "memq",
    "memv",
    "min",
    "modulo",
    "negative?",
    "newline",
    "not",
    "null?",
    "number->string",
    "number?",
    "numerator",
    "odd?",
    "open-input-bytevector",
    "open-input-string",
    "open-output-bytevector",
    "open-output-string",
    "or",
    "output-port-open?",
    "output-port?",
    "pair?",
    "parameterize",
    "peek-char",
    "peek-u8",
    "port?",
    "positive?",
    "procedure?",
    "quasiquote",
    "quote",
    "quotient",
    "raise",
    "raise-continuable",
    "rational?",
    "rationalize",
    "read-bytevector",
    "read-bytevector!",
    "read-char",
    "read-error?",
    "read-line",
    "read-string",
    "read-u8",
    "real?",
    "remainder",
    "reverse",
    "round",
    "set!",
    "set-car!",
    "set-cdr!",
    "square",
    "string",
    "string->list",
    "string->number",
    "string->symbol",
    "string->utf8",
    "string->vector",
    "string-append",
    "string-copy",
    "string-copy!",
    "string-fill!",
    "string-for-each",
    "string-length",
    "string-map",
    "string-ref",
    "string-set!",
    "string<=?",
    "string<?",
    "string=?",
    "string>=?",
    "string>?",
    "string?",
    "substring",
    "symbol->string",
    "symbol=?",
    "symbol?",
    "syntax-error",
    "syntax-rules",
    "textual-port?",
    "truncate",
    "truncate-quotient",
    "truncate-remainder",
    "truncate/",
    "u8-ready?",
    "unless",
    "unquote",
    "unquote-splicing",
    "utf8->string",
    "values",
    "vector",
    "vector->list",
    "vector->string",
    "vector-append",
    "vector-copy",
    "vector-copy!",
    "vector-fill!",
    "vector-for-each",
    "vector-length",
    "vector-map",
    "vector-ref",
    "vector-set!",
    "vector?",
    "when",
    "with-exception-handler",
    "write-bytevector",
    "write-char",
    "write-string",
    "write-u8",
    "zero?",
    "_",
];
/// The exports of `(scheme case-lambda)`, as R7RS Appendix A lists them.
const CASE_LAMBDA: &[&str] = &["case-lambda"];
/// The exports of `(scheme char)`, as R7RS Appendix A lists them.
const CHAR: &[&str] = &[
    "char-alphabetic?",
    "char-ci<=?",
    "char-ci<?",
    "char-ci=?",
    "char-ci>=?",
    "char-ci>?",
    "char-downcase",
    "char-foldcase",
    "char-lower-case?",
    "char-numeric?",
    "char-upcase",
    "char-upper-case?",
    "char-whitespace?",
    "digit-value",
    "string-ci<=?",
    "string-ci<?",
    "string-ci=?",
    "string-ci>=?",
    "string-ci>?",
    "string-downcase",
    "string-foldcase",
    "string-upcase",
];
/// The exports of `(scheme cxr)`, as R7RS Appendix A lists them.
const CXR: &[&str] = &[
    "caaaar", "caaadr", "caaar", "caadar", "caaddr", "caadr", "cadaar", "cadadr", "cadar",
    "caddar", "cadddr", "caddr", "cdaaar", "cdaadr", "cdaar", "cdadar", "cdaddr", "cdadr",
    "cddaar", "cddadr", "cddar", "cdddar", "cddddr", "cdddr",
];
/// The exports of `(scheme inexact)`, as R7RS Appendix A lists them.
const INEXACT: &[&str] = &[
    "acos",
    "asin",
    "atan",
    "cos",
    "exp",
    "finite?",
    "infinite?",
    "log",
    "nan?",
    "sin",
    "sqrt",
    "tan",
];
/// The exports of `(scheme lazy)`, as R7RS Appendix A lists them.
const LAZY: &[&str] = &["delay", "delay-force", "force", "make-promise", "promise?"];
/// The exports of `(scheme eval)`, as R7RS Appendix A lists them.
const EVAL: &[&str] = &["environment", "eval"];
/// The exports of `(scheme repl)`, as R7RS Appendix A lists them.
const REPL: &[&str] = &["interaction-environment"];
/// The exports of `(scheme load)`, as R7RS Appendix A lists them.
const LOAD: &[&str] = &["load"];
/// The exports of `(scheme file)`, as R7RS Appendix A lists them.
const FILE: &[&str] = &[
    "call-with-input-file",
    "call-with-output-file",
    "delete-file",
    "file-exists?",
    "open-binary-input-file",
    "open-binary-output-file",
    "open-input-file",
    "open-output-file",
    "with-input-from-file",
    "with-output-to-file",
];
/// The exports of `(scheme process-context)`, as R7RS Appendix A lists
/// them.
const PROCESS_CONTEXT: &[&str] = &[
    "command-line",
    "emergency-exit",
    "exit",
    "get-environment-variable",
    "get-environment-variables",
];
/// The exports of `(scheme read)`, as R7RS Appendix A lists them.
const READ: &[&str] = &["read"];
/// The exports of `(scheme time)`, as R7RS Appendix A lists them.
const TIME: &[&str] = &["current-jiffy", "current-second", "jiffies-per-second"];
/// The exports of `(scheme write)`, as R7RS Appendix A lists them.
const WRITE: &[&str] = &["display", "write", "write-shared", "write-simple"];
/// The identifiers of `(scheme r5rs)`, as R7RS Appendix A lists them.
const R5RS: &[&str] = &[
    "*",
    "+",
    "-",
    "/",
    "<",
    "<=",
    "=",
    ">",
    ">=",
    "abs",
    "acos",
    "and",
    "angle",
    "append",
    "apply",
    "asin",
    "assoc",
    "assq",
    "assv",
    "atan",
    "begin",
    "boolean?",
    "caaaar",
    "caaadr",
    "caaar",
    "caadar",
    "caaddr",
    "caadr",
    "caar",
    "cadaar",
    "cadadr",
    "cadar",
    "caddar",
    "cadddr",
    "caddr",
    "cadr",
    "call-with-current-continuation",
    "call-with-input-file",
    "call-with-output-file",
    "call-with-values",
    "car",
    "case",
    "cdaaar",
    "cdaadr",
    "cdaar",
    "cdadar",
    "cdaddr",
    "cdadr",
    "cdar",
    "cddaar",
    "cddadr",
    "cddar",
    "cdddar",
    "cddddr",
    "cdddr",
    "cddr",
    "cdr",
    "ceiling",
    "char->integer",
    "char-alphabetic?",
    "char-ci<=?",
    "char-ci<?",
    "char-ci=?",
    "char-ci>=?",
    "char-ci>?",
    "char-downcase",
    "char-lower-case?",
    "char-numeric?",
    "char-ready?",
    "char-upcase",
    "char-upper-case?",
    "char-whitespace?",
    "char<=?",
    "char<?",
    "char=?",
    "char>=?",
    "char>?",
    "char?",
    "close-input-port",
    "close-output-port",
    "complex?",
    "cond",
    "cons",
    "cos",
    "current-input-port",
    "current-output-port",
    "define",
    "define-syntax",
    "delay",
    "denominator",
    "display",
    "do",
    "dynamic-wind",
    "eof-object?",
    "eq?",
    "equal?",
    "eqv?",
    "eval",
    "even?",
    "exact->inexact",
    "exact?",
    "exp",
    "expt",
    "floor",
    "for-each",
    "force",
    "gcd",
    "if",
    "imag-part",
    "inexact->exact",
    "inexact?",
    "input-port?",
    "integer->char",
    "integer?",
    "interaction-environment",
    "lambda",
    "lcm",
    "length",
    "let",
    "let*",
    "let-syntax",
    "letrec",
    "letrec-syntax",
    "list",
    "list->string",
    "list->vector",
    "list-ref",
    "list-tail",
    "list?",
    "load",
    "log",
    "magnitude",
    "make-polar",
    "make-rectangular",
    "make-string",
    "make-vector",
    "map",
    "max",
    "member",
    "memq",
    "memv",
    "min",
    "modulo",
    "negative?",
    "newline",
    "not",
    "null-environment",
    "null?",
    "number->string",
    "number?",
    "numerator",
    "odd?",
    "open-input-file",
    "open-output-file",
    "or",
    "output-port?",
    "pair?",
    "peek-char",
    "positive?",
    "procedure?",
    "quasiquote",
    "quote",
    "quotient",
    "rational?",
    "rationalize",
    "read",
    "read-char",
    "real-part",
    "real?",
    "remainder",
    "reverse",
    "round",
    "scheme-report-environment",
    "set!",
    "set-car!",
    "set-cdr!",
    "sin",
    "sqrt",
    "string",
    "string->list",
    "string->number",
    "string->symbol",
    "string-append",
    "string-ci<=?",
    "string-ci<?",
    "string-ci=?",
    "string-ci>=?",
    "string-ci>?",
    "string-copy",
    "string-fill!",
    "string-length",
    "string-ref",
    "string-set!",
    "string<=?",
    "string<?",
    "string=?",
    "string>=?",
    "string>?",
    "string?",
    "substring",
    "symbol->string",
    "symbol?",
    "tan",
    "truncate",
    "values",
    "vector",
    "vector->list",
    "vector-fill!",
    "vector-length",
    "vector-ref",
    "vector-set!",
    "vector?",
    "with-input-from-file",
    "with-output-to-file",
    "write",
    "write-char",
    "zero?",
];
/// The names of `(scheme r5rs)` that belong to `(scheme complex)`, which
/// this crate does not provide.
const R5RS_COMPLEX: &[&str] = &[
    "angle",
    "imag-part",
    "magnitude",
    "make-polar",
    "make-rectangular",
    "real-part",
];
/// The R5RS syntactic keywords the Appendix A list of `(scheme r5rs)`
/// omits.
const R5RS_KEYWORDS: &[&str] = &[
    "else",
    "=>",
    "...",
    "unquote",
    "unquote-splicing",
    "syntax-rules",
];

/// The names `library` exports.
fn exported(heap: &Heap, library: &Library) -> BTreeSet<String> {
    library
        .exports
        .keys()
        .map(|&name| heap.symbol_name(name).to_owned())
        .collect()
}

#[test]
fn standard_libraries_export_the_report_lists() {
    assert_eq!(BASE.len(), 238);
    assert_eq!(R5RS.len(), 217);
    let (mut heap, mut top) = top_level();
    let nothing: &[&str] = &[];
    for (name, listed, left_out, added) in [
        ("base", BASE, &[][..], nothing),
        ("case-lambda", CASE_LAMBDA, &[][..], nothing),
        ("char", CHAR, &[][..], nothing),
        ("cxr", CXR, &[][..], nothing),
        ("eval", EVAL, &[][..], nothing),
        ("file", FILE, &[][..], nothing),
        ("inexact", INEXACT, &[][..], nothing),
        ("lazy", LAZY, &[][..], nothing),
        ("load", LOAD, &[][..], nothing),
        ("process-context", PROCESS_CONTEXT, &[][..], nothing),
        ("read", READ, &[][..], nothing),
        ("repl", REPL, &[][..], nothing),
        ("time", TIME, &[][..], nothing),
        ("write", WRITE, &[][..], nothing),
        ("r5rs", R5RS, &[R5RS_COMPLEX][..], R5RS_KEYWORDS),
    ] {
        let expected: BTreeSet<String> = listed
            .iter()
            .filter(|name| !left_out.iter().any(|names| names.contains(name)))
            .chain(added)
            .map(|&name| name.to_owned())
            .collect();
        let library = library(&mut heap, &mut top, &format!("(scheme {name})"));
        assert_eq!(exported(&heap, library), expected, "(scheme {name})");
    }
    let names: BTreeSet<&str> = standard::LIBRARIES
        .iter()
        .map(|library| library.name)
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "base",
            "case-lambda",
            "char",
            "cxr",
            "eval",
            "file",
            "inexact",
            "lazy",
            "load",
            "process-context",
            "r5rs",
            "read",
            "repl",
            "time",
            "write"
        ])
    );
}

#[test]
fn an_only_does_not_walk_the_library() {
    let (mut heap, mut top) = top_level();
    let source = "(only (scheme base) car)";
    let (datum, _) = read_sole(source, &mut heap);
    let set = ImportSet::parse(&heap, datum).expect("an import set");
    let library = library(&mut heap, &mut top, "(scheme base)");
    let yielded = set.yielded(library, &mut heap).expect("car is exported");
    let names: Vec<&str> = yielded
        .iter()
        .map(|&(name, _)| heap.symbol_name(name))
        .collect();
    assert_eq!(names, ["car"]);
    let listed = 1;
    assert!(
        library.stats.reads.get() <= 2 * listed,
        "{}",
        library.stats.reads.get()
    );

    let (datum, _) = read_sole("(scheme base)", &mut heap);
    let set = ImportSet::parse(&heap, datum).expect("an import set");
    let before = library.stats.reads.get();
    let yielded = set.yielded(library, &mut heap).expect("a library name");
    assert_eq!(yielded.len(), library.exports.len());
    assert_eq!(library.stats.reads.get() - before, library.exports.len());
}

#[test]
fn a_rename_onto_a_kept_name_yields_both_bindings() {
    let (mut heap, mut top) = top_level();
    for (source, pairs, cdddrs, caddrs) in [
        ("(only (rename (scheme cxr) (caddr cdddr)) cdddr)", 2, 2, 0),
        ("(rename (scheme cxr) (caddr cdddr))", 24, 2, 0),
        (
            "(except (rename (scheme cxr) (caddr cdddr)) cdddr)",
            22,
            0,
            0,
        ),
        (
            "(rename (scheme cxr) (caddr cdddr) (cdddr caddr))",
            24,
            1,
            1,
        ),
    ] {
        let (datum, _) = read_sole(source, &mut heap);
        let set = ImportSet::parse(&heap, datum).expect("an import set");
        let library = library(&mut heap, &mut top, "(scheme cxr)");
        let yielded = set.yielded(library, &mut heap).expect("the set applies");
        let names: Vec<&str> = yielded
            .iter()
            .map(|&(name, _)| heap.symbol_name(name))
            .collect();
        let count = |wanted: &str| names.iter().filter(|&&name| name == wanted).count();
        assert_eq!(names.len(), pairs, "{source}: {names:?}");
        assert_eq!(count("cdddr"), cdddrs, "{source}");
        assert_eq!(count("caddr"), caddrs, "{source}");
        let distinct: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(distinct.len(), pairs - cdddrs.saturating_sub(1), "{source}");
    }
}

#[test]
fn the_standard_libraries_export_the_standard_environment() {
    let (heap, _) = top_level();
    let exported: BTreeSet<&str> = standard::LIBRARIES
        .iter()
        .flat_map(|library| library.exports.iter().copied())
        .collect();
    let bound: BTreeSet<&str> = heap
        .environment(heap.standard())
        .names()
        .map(|name| heap.symbol_name(name))
        .collect();
    let unexported: Vec<&str> = bound.difference(&exported).copied().collect();
    let unbound: Vec<&str> = exported.difference(&bound).copied().collect();
    assert_eq!(unexported, Vec::<&str>::new());
    assert_eq!(unbound, Vec::<&str>::new());
}

#[test]
fn the_standard_environment_binds_every_procedure_a_rewrite_inserts() {
    let (heap, _) = top_level();
    let standard = heap.environment(heap.standard());
    for name in [
        Symbol::MEMV,
        Symbol::CONS,
        Symbol::APPEND,
        Symbol::LIST_TO_VECTOR,
        Symbol::APPLY,
        Symbol::VALUES,
    ] {
        let export = standard.export(name, heap.locations());
        assert!(
            export.is_some_and(|export| export.is_variable()),
            "{}",
            heap.symbol_name(name)
        );
    }
}

#[test]
fn srfi_111_exports_exactly_the_names_of_the_srfi() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(111),
    ])
    .expect("(srfi 111) is provided");
    let exported: Vec<&str> = library.provided().collect();
    let distinct: BTreeSet<&str> = exported.iter().copied().collect();
    assert_eq!(exported.len(), distinct.len(), "a name is listed twice");
    let listed: BTreeSet<&str> = SRFI_111_NAMES.iter().copied().collect();
    assert_eq!(distinct, listed);
}

#[test]
fn srfi_132_exports_exactly_the_names_of_the_srfi() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(132),
    ])
    .expect("(srfi 132) is provided");
    let exported: Vec<&str> = library.provided().collect();
    let distinct: BTreeSet<&str> = exported.iter().copied().collect();
    assert_eq!(exported.len(), distinct.len(), "a name is listed twice");
    assert_eq!(exported.len(), 22);
    let listed: BTreeSet<&str> = SRFI_132_NAMES.iter().copied().collect();
    assert_eq!(distinct, listed);
    let parts: BTreeSet<&str> = SRFI_132_SORT_NAMES
        .iter()
        .chain(SRFI_132_MERGE_NAMES)
        .chain(SRFI_132_SELECT_NAMES)
        .copied()
        .collect();
    assert_eq!(distinct, parts);
}

#[test]
fn srfi_1_binds_its_shared_names_in_the_standard_environment_and_the_rest_in_its_own() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(1),
    ])
    .expect("(srfi 1) is provided");
    let (heap, _) = top_level();
    let bound: BTreeSet<&str> = heap
        .environment(heap.standard())
        .names()
        .map(|name| heap.symbol_name(name))
        .collect();
    let shared: Vec<&str> = library.standard().collect();
    let distinct: BTreeSet<&str> = shared.iter().copied().collect();
    assert_eq!(shared.len(), 50);
    assert_eq!(distinct.len(), shared.len(), "a name is listed twice");
    let unbound: Vec<&str> = distinct.difference(&bound).copied().collect();
    assert_eq!(unbound, Vec::<&str>::new());

    let own: Vec<&str> = library.provided().collect();
    let own_distinct: BTreeSet<&str> = own.iter().copied().collect();
    assert_eq!(own.len(), own_distinct.len(), "a name is listed twice");
    let listed: BTreeSet<&str> = SRFI_1_CALLBACK_FREE_NAMES
        .iter()
        .chain(SRFI_1_FOLD_NAMES)
        .chain(SRFI_1_MAP_NAMES)
        .chain(SRFI_1_SEARCH_NAMES)
        .chain(SRFI_1_DELETE_NAMES)
        .chain(SRFI_1_SET_NAMES)
        .copied()
        .collect();
    assert_eq!(own_distinct, listed);

    let all: BTreeSet<&str> = own_distinct.union(&distinct).copied().collect();
    assert_eq!(all.len(), own_distinct.len() + distinct.len());
    let index: BTreeSet<&str> = SRFI_1_NAMES.iter().copied().collect();
    assert_eq!(index.len(), SRFI_1_NAMES.len(), "a name is listed twice");
    assert_eq!(all, index);
    for name in ["first", "car+cdr", "cdadar", "lset<="] {
        assert!(all.contains(name), "{name}");
    }
    for name in ["list-tail", "list?"] {
        assert!(!all.contains(name), "{name}");
    }
}

#[test]
fn srfi_152_binds_its_shared_names_in_the_standard_environment_and_the_rest_in_its_own() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(152),
    ])
    .expect("(srfi 152) is provided");
    let (heap, _) = top_level();
    let bound: BTreeSet<&str> = heap
        .environment(heap.standard())
        .names()
        .map(|name| heap.symbol_name(name))
        .collect();
    let shared: Vec<&str> = library.standard().collect();
    let distinct: BTreeSet<&str> = shared.iter().copied().collect();
    assert_eq!(shared.len(), 29);
    assert_eq!(distinct.len(), shared.len(), "a name is listed twice");
    assert_eq!(distinct, SRFI_152_SHARED_NAMES.iter().copied().collect());
    let unbound: Vec<&str> = distinct.difference(&bound).copied().collect();
    assert_eq!(unbound, Vec::<&str>::new());

    let own: Vec<&str> = library.provided().collect();
    let own_distinct: BTreeSet<&str> = own.iter().copied().collect();
    assert_eq!(own.len(), own_distinct.len(), "a name is listed twice");
    assert_eq!(own.len(), 44);
    let listed: BTreeSet<&str> = SRFI_152_CALLBACK_FREE_NAMES
        .iter()
        .chain(SRFI_152_SCAN_NAMES)
        .chain(SRFI_152_BUILDER_NAMES)
        .copied()
        .collect();
    assert_eq!(own_distinct, listed);
    assert!(own_distinct.is_disjoint(&bound));

    let all: BTreeSet<&str> = own_distinct.union(&distinct).copied().collect();
    assert_eq!(all.len(), own_distinct.len() + distinct.len());
    let index: BTreeSet<&str> = SRFI_152_NAMES.iter().copied().collect();
    assert_eq!(index.len(), SRFI_152_NAMES.len(), "a name is listed twice");
    assert_eq!(index.len(), 73);
    assert_eq!(all, index);
}

#[test]
fn srfi_128_exports_exactly_the_names_of_the_srfi() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(128),
    ])
    .expect("(srfi 128) is provided");
    let exported: Vec<&str> = library.provided().collect();
    let distinct: BTreeSet<&str> = exported.iter().copied().collect();
    assert_eq!(exported.len(), distinct.len(), "a name is listed twice");
    let listed: BTreeSet<&str> = SRFI_128_NAMES.iter().copied().collect();
    assert_eq!(distinct, listed);
}

#[test]
fn srfi_146_exports_exactly_the_names_of_the_srfi() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(146),
    ])
    .expect("(srfi 146) is provided");
    let exported: Vec<&str> = library.provided().collect();
    let distinct: BTreeSet<&str> = exported.iter().copied().collect();
    assert_eq!(exported.len(), distinct.len(), "a name is listed twice");
    let listed: BTreeSet<&str> = SRFI_146_NAMES.iter().copied().collect();
    assert_eq!(distinct, listed);
}

#[test]
fn srfi_146_hash_exports_exactly_the_names_of_the_srfi_with_the_hashmap_prefix() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(146),
        LibraryNamePart::Identifier("hash".into()),
    ])
    .expect("(srfi 146 hash) is provided");
    let exported: Vec<&str> = library.provided().collect();
    let distinct: BTreeSet<&str> = exported.iter().copied().collect();
    assert_eq!(exported.len(), distinct.len(), "a name is listed twice");
    let names = srfi_146_hash_names();
    let listed: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(distinct, listed);
    assert!(listed.contains("hashmap-map->list"));
    for absent in ["hashmap->list", "hashmap-split", "hashmap-min-key"] {
        assert!(!listed.contains(absent), "{absent}");
    }
}

#[test]
fn srfi_113_exports_exactly_the_set_names_a_bag_twin_of_each_and_the_bag_extras() {
    let library = provided::find(&[
        LibraryNamePart::Identifier("srfi".into()),
        LibraryNamePart::Integer(113),
    ])
    .expect("(srfi 113) is provided");
    let exported: Vec<&str> = library.provided().collect();
    let distinct: BTreeSet<&str> = exported.iter().copied().collect();
    assert_eq!(exported.len(), distinct.len(), "a name is listed twice");
    let names = srfi_113_names();
    let listed: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(distinct, listed);
    for name in [
        "bag-comparator",
        "bag->list",
        "list->bag!",
        "bag-search!",
        "bag-unfold",
    ] {
        assert!(listed.contains(name), "{name}");
    }
}
