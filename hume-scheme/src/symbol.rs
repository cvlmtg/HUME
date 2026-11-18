use std::rc::Rc;

use rustc_hash::FxHashMap;

/// An interned symbol: equal names intern to equal symbols.
///
/// Minted only by [`SymbolTable::intern`]; its name is read back from the
/// table that minted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Symbol(u32);

/// Every symbol interned so far. Entries are never removed, so a symbol stays
/// valid for the table's whole life.
#[derive(Default)]
pub struct SymbolTable {
    /// Indexed by a symbol's id.
    names: Vec<Rc<str>>,
    ids: FxHashMap<Rc<str>, Symbol>,
}

impl SymbolTable {
    /// The symbol named `name`, minting it on first use.
    pub fn intern(&mut self, name: &str) -> Symbol {
        if let Some(&symbol) = self.ids.get(name) {
            return symbol;
        }
        let symbol = Symbol(
            u32::try_from(self.names.len()).expect("a symbol table holds at most u32::MAX names"),
        );
        let name: Rc<str> = Rc::from(name);
        self.names.push(Rc::clone(&name));
        self.ids.insert(name, symbol);
        symbol
    }

    /// The name `symbol` was interned with. A symbol from another table reads
    /// the name this table gave the same id, or panics past this table's end.
    pub fn name(&self, symbol: Symbol) -> &str {
        &self.names[symbol.0 as usize]
    }
}

#[cfg(test)]
mod tests;
