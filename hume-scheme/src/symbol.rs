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
    pub(crate) const LET: Self = Self::shared(10);
    pub(crate) const LET_STAR: Self = Self::shared(11);
    pub(crate) const LETREC: Self = Self::shared(12);
    pub(crate) const LETREC_STAR: Self = Self::shared(13);
    pub(crate) const AND: Self = Self::shared(14);
    pub(crate) const OR: Self = Self::shared(15);
    pub(crate) const WHEN: Self = Self::shared(16);
    pub(crate) const UNLESS: Self = Self::shared(17);
    pub(crate) const COND: Self = Self::shared(18);
    pub(crate) const CASE: Self = Self::shared(19);
    pub(crate) const DO: Self = Self::shared(20);
    pub(crate) const ELSE: Self = Self::shared(21);
    pub(crate) const ARROW: Self = Self::shared(22);
    pub(crate) const MEMV: Self = Self::shared(23);
    pub(crate) const CONS: Self = Self::shared(24);
    pub(crate) const APPEND: Self = Self::shared(25);
    pub(crate) const LIST_TO_VECTOR: Self = Self::shared(26);
    pub(crate) const DEFINE_SYNTAX: Self = Self::shared(27);
    pub(crate) const SYNTAX_RULES: Self = Self::shared(28);
    pub(crate) const SYNTAX_ERROR: Self = Self::shared(29);
    pub(crate) const ELLIPSIS: Self = Self::shared(30);
    pub(crate) const UNDERSCORE: Self = Self::shared(31);
    pub(crate) const LET_SYNTAX: Self = Self::shared(32);
    pub(crate) const LETREC_SYNTAX: Self = Self::shared(33);
    pub(crate) const COND_EXPAND: Self = Self::shared(34);
    pub(crate) const INCLUDE: Self = Self::shared(35);
    pub(crate) const INCLUDE_CI: Self = Self::shared(36);
    pub(crate) const LIBRARY: Self = Self::shared(37);
    pub(crate) const NOT: Self = Self::shared(38);
    pub(crate) const DEFINE_RECORD_TYPE: Self = Self::shared(39);
    pub(crate) const DEFINE_VALUES: Self = Self::shared(40);
    pub(crate) const LET_VALUES: Self = Self::shared(41);
    pub(crate) const LET_STAR_VALUES: Self = Self::shared(42);
    pub(crate) const PARAMETERIZE: Self = Self::shared(43);
    pub(crate) const GUARD: Self = Self::shared(44);
    pub(crate) const DELAY: Self = Self::shared(45);
    pub(crate) const DELAY_FORCE: Self = Self::shared(46);
    pub(crate) const IMPORT: Self = Self::shared(47);
    pub(crate) const ONLY: Self = Self::shared(48);
    pub(crate) const EXCEPT: Self = Self::shared(49);
    pub(crate) const PREFIX: Self = Self::shared(50);
    pub(crate) const RENAME: Self = Self::shared(51);
    pub(crate) const DEFINE_LIBRARY: Self = Self::shared(52);
    pub(crate) const EXPORT: Self = Self::shared(53);
    pub(crate) const INCLUDE_LIBRARY_DECLARATIONS: Self = Self::shared(54);

    const fn shared(id: u32) -> Self {
        Self {
            owner: Owner::SHARED,
            id,
        }
    }

    /// The index of a predefined symbol, below [`PREDEFINED_COUNT`], `None`
    /// for any other symbol.
    pub(crate) const fn predefined_index(self) -> Option<usize> {
        match self.owner {
            Owner::SHARED => Some(self.id as usize),
            _ => None,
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

/// How many symbols are predefined: the associated constants.
pub(crate) const PREDEFINED_COUNT: usize = PREDEFINED.len();

/// The symbols every table interns when it is built, in id order.
const PREDEFINED: [(Symbol, &str); 55] = [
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

    /// The symbol named `name`, if the table holds one.
    pub(crate) fn find(&self, name: &str) -> Option<Symbol> {
        self.ids.get(name).copied()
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

    /// How many symbols the table holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.names.len()
    }
}

#[cfg(test)]
mod tests;
