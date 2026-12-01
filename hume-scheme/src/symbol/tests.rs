use super::*;

#[test]
fn interning_returns_one_symbol_per_name() {
    let mut symbols = SymbolTable::owned_by(Owner::fresh());
    let car = symbols.intern("car");
    let unicode = symbols.intern("λ→ü");

    assert_eq!(symbols.intern("car"), car);
    assert_eq!(symbols.intern("λ→ü"), unicode);
    assert_ne!(car, unicode);
    assert_eq!(symbols.name(car), "car");
    assert_eq!(symbols.name(unicode), "λ→ü");
}

#[test]
fn every_table_holds_the_predefined_symbols() {
    let mut symbols = SymbolTable::owned_by(Owner::fresh());
    let predefined = [
        (Symbol::QUOTE, "quote"),
        (Symbol::QUASIQUOTE, "quasiquote"),
        (Symbol::UNQUOTE, "unquote"),
        (Symbol::UNQUOTE_SPLICING, "unquote-splicing"),
        (Symbol::IF, "if"),
        (Symbol::DEFINE, "define"),
        (Symbol::SET, "set!"),
        (Symbol::BEGIN, "begin"),
        (Symbol::LAMBDA, "lambda"),
        (Symbol::CASE_LAMBDA, "case-lambda"),
        (Symbol::LET, "let"),
        (Symbol::LET_STAR, "let*"),
        (Symbol::LETREC, "letrec"),
        (Symbol::LETREC_STAR, "letrec*"),
        (Symbol::AND, "and"),
        (Symbol::OR, "or"),
        (Symbol::WHEN, "when"),
        (Symbol::UNLESS, "unless"),
        (Symbol::COND, "cond"),
        (Symbol::CASE, "case"),
        (Symbol::DO, "do"),
        (Symbol::ELSE, "else"),
        (Symbol::ARROW, "=>"),
        (Symbol::MEMV, "memv"),
        (Symbol::CONS, "cons"),
        (Symbol::APPEND, "append"),
        (Symbol::LIST_TO_VECTOR, "list->vector"),
        (Symbol::APPLY, "apply"),
        (Symbol::VALUES, "values"),
        (Symbol::DEFINE_SYNTAX, "define-syntax"),
        (Symbol::SYNTAX_RULES, "syntax-rules"),
        (Symbol::SYNTAX_ERROR, "syntax-error"),
        (Symbol::ELLIPSIS, "..."),
        (Symbol::UNDERSCORE, "_"),
        (Symbol::LET_SYNTAX, "let-syntax"),
        (Symbol::LETREC_SYNTAX, "letrec-syntax"),
        (Symbol::COND_EXPAND, "cond-expand"),
        (Symbol::INCLUDE, "include"),
        (Symbol::INCLUDE_CI, "include-ci"),
        (Symbol::LIBRARY, "library"),
        (Symbol::NOT, "not"),
        (Symbol::DEFINE_RECORD_TYPE, "define-record-type"),
        (Symbol::DEFINE_VALUES, "define-values"),
        (Symbol::LET_VALUES, "let-values"),
        (Symbol::LET_STAR_VALUES, "let*-values"),
        (Symbol::PARAMETERIZE, "parameterize"),
        (Symbol::GUARD, "guard"),
        (Symbol::DELAY, "delay"),
        (Symbol::DELAY_FORCE, "delay-force"),
        (Symbol::IMPORT, "import"),
        (Symbol::ONLY, "only"),
        (Symbol::EXCEPT, "except"),
        (Symbol::PREFIX, "prefix"),
        (Symbol::RENAME, "rename"),
        (Symbol::DEFINE_LIBRARY, "define-library"),
        (Symbol::EXPORT, "export"),
        (
            Symbol::INCLUDE_LIBRARY_DECLARATIONS,
            "include-library-declarations",
        ),
        (Symbol::HASH_BOUND, "hash-bound"),
        (Symbol::HASH_SALT, "hash-salt"),
        (Symbol::COMPARATOR_IF, "comparator-if<=>"),
    ];
    assert_eq!(PREDEFINED, predefined);
    for (id, (symbol, name)) in (0..).zip(predefined) {
        assert_eq!(symbol.id, id, "{name}");
        assert_eq!(symbols.name(symbol), name);
        assert_eq!(symbols.intern(name), symbol, "{name}");
    }
}

#[test]
fn every_table_reads_the_predefined_symbols() {
    let first = SymbolTable::owned_by(Owner::fresh());
    let second = SymbolTable::owned_by(Owner::fresh());
    for table in [&first, &second] {
        assert_eq!(table.name(Symbol::QUOTE), "quote");
    }
}

#[test]
#[should_panic(expected = "another symbol table")]
fn reading_a_symbol_from_another_table_panics() {
    let mut first = SymbolTable::owned_by(Owner::fresh());
    let mut second = SymbolTable::owned_by(Owner::fresh());
    let symbol = first.intern("car");
    second.intern("define-record-type");
    let _ = second.name(symbol);
}
