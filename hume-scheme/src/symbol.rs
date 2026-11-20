use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::owner::Owner;

/// An interned symbol: equal names interned in one table are equal symbols.
///
/// Minted by [`SymbolTable::intern`], whose table its name is read back
/// from, or one of the associated constants, which every table holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Symbol {
    owner: Owner,
    /// The index of its name in its table.
    id: u32,
}

impl Symbol {
    pub const QUOTE: Self = Self::shared(0);
    pub const QUASIQUOTE: Self = Self::shared(1);
    pub const UNQUOTE: Self = Self::shared(2);
    pub const UNQUOTE_SPLICING: Self = Self::shared(3);
    pub(crate) const IF: Self = Self::shared(4);
    pub(crate) const DEFINE: Self = Self::shared(5);
    pub(crate) const SET: Self = Self::shared(6);
    pub(crate) const BEGIN: Self = Self::shared(7);
    pub(crate) const LAMBDA: Self = Self::shared(8);
    pub(crate) const CASE_LAMBDA: Self = Self::shared(9);

    const fn shared(id: u32) -> Self {
        Self {
            owner: Owner::SHARED,
            id,
        }
    }

    /// The name every table gives this symbol, one of the associated
    /// constants. Panics for any other symbol.
    pub(crate) fn predefined_name(self) -> &'static str {
        assert!(
            self.owner == Owner::SHARED,
            "{self:?} is not a predefined symbol"
        );
        PREDEFINED[self.id as usize].1
    }
}

/// The symbols every table interns when it is built, in id order.
const PREDEFINED: [(Symbol, &str); 10] = [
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
];

/// Every symbol interned so far. Entries are never removed, so a symbol stays
/// valid for the table's whole life.
pub struct SymbolTable {
    owner: Owner,
    /// Indexed by a symbol's id.
    names: Vec<Rc<str>>,
    ids: FxHashMap<Rc<str>, Symbol>,
}

impl Default for SymbolTable {
    fn default() -> Self {
        let mut table = Self {
            owner: Owner::fresh(),
            names: Vec::new(),
            ids: FxHashMap::default(),
        };
        for (symbol, name) in PREDEFINED {
            assert_eq!(
                table.add(name, Owner::SHARED),
                symbol,
                "{name} takes its fixed id"
            );
        }
        table
    }
}

impl SymbolTable {
    /// The symbol named `name`, minting it on first use.
    pub fn intern(&mut self, name: &str) -> Symbol {
        if let Some(&symbol) = self.ids.get(name) {
            return symbol;
        }
        self.add(name, self.owner)
    }

    /// Adds `name`, which this table does not hold, as a symbol of `owner`.
    fn add(&mut self, name: &str, owner: Owner) -> Symbol {
        let id =
            u32::try_from(self.names.len()).expect("a symbol table holds at most u32::MAX names");
        let symbol = Symbol { owner, id };
        let name: Rc<str> = Rc::from(name);
        self.names.push(Rc::clone(&name));
        self.ids.insert(name, symbol);
        symbol
    }

    /// The name `symbol` was interned with. Panics if another table interned
    /// `symbol`.
    pub fn name(&self, symbol: Symbol) -> &str {
        assert!(
            symbol.owner == self.owner || symbol.owner == Owner::SHARED,
            "symbol read on another symbol table than the one that interned it"
        );
        &self.names[symbol.id as usize]
    }
}

#[cfg(test)]
mod tests;
