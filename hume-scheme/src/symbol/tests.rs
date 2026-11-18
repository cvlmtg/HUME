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
