use super::*;

#[test]
fn interning_returns_one_symbol_per_name() {
    let mut symbols = SymbolTable::default();
    let lambda = symbols.intern("lambda");
    let unicode = symbols.intern("λ→ü");

    assert_eq!(symbols.intern("lambda"), lambda);
    assert_eq!(symbols.intern("λ→ü"), unicode);
    assert_ne!(lambda, unicode);
    assert_eq!(symbols.name(lambda), "lambda");
    assert_eq!(symbols.name(unicode), "λ→ü");
}

#[test]
fn every_table_holds_the_abbreviation_symbols() {
    let mut symbols = SymbolTable::default();
    let predefined = [
        (Symbol::QUOTE, "quote"),
        (Symbol::QUASIQUOTE, "quasiquote"),
        (Symbol::UNQUOTE, "unquote"),
        (Symbol::UNQUOTE_SPLICING, "unquote-splicing"),
    ];
    for (symbol, name) in predefined {
        assert_eq!(symbols.name(symbol), name);
        assert_eq!(symbols.intern(name), symbol, "{name}");
    }
}

#[test]
fn every_table_reads_the_predefined_symbols() {
    let first = SymbolTable::default();
    let second = SymbolTable::default();
    for table in [&first, &second] {
        assert_eq!(table.name(Symbol::QUOTE), "quote");
    }
}

#[test]
#[should_panic(expected = "another symbol table")]
fn reading_a_symbol_from_another_table_panics() {
    let mut first = SymbolTable::default();
    let mut second = SymbolTable::default();
    let symbol = first.intern("lambda");
    second.intern("define");
    let _ = second.name(symbol);
}
