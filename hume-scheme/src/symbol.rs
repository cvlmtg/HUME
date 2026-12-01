use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::owner::Owner;

/// An interned symbol: equal names interned in one heap are equal symbols.
///
/// Minted by [`Heap::intern`](crate::Heap::intern), whose heap its name is
/// read back from, or one of the associated constants, which every heap
/// holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Symbol {
    owner: Owner,
    /// The index of its name in its table.
    id: u32,
}

impl Symbol {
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

    /// Whether the symbol table `owner` owns holds this symbol. Every table
    /// holds a predefined one.
    #[inline]
    pub(crate) fn belongs_to(self, owner: Owner) -> bool {
        self.owner == owner || self.owner == Owner::SHARED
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

/// Declares the predefined symbols in id order: each an associated
/// constant of [`Symbol`] whose id is its position, and the name every
/// table interns for it in [`PREDEFINED`].
macro_rules! predefined {
    (@constants $id:expr, $vis:vis $name:ident, $($rest:tt)*) => {
        $vis const $name: Self = Self::shared($id);
        predefined!(@constants $id + 1, $($rest)*);
    };
    (@constants $id:expr,) => {};
    ($($vis:vis $name:ident = $text:literal,)*) => {
        impl Symbol {
            predefined!(@constants 0, $($vis $name,)*);
        }

        /// The symbols every table interns when it is built, in id order.
        const PREDEFINED: &[(Symbol, &str)] = &[$((Symbol::$name, $text),)*];
    };
}

predefined! {
    pub QUOTE = "quote",
    pub QUASIQUOTE = "quasiquote",
    pub UNQUOTE = "unquote",
    pub UNQUOTE_SPLICING = "unquote-splicing",
    pub(crate) IF = "if",
    pub(crate) DEFINE = "define",
    pub(crate) SET = "set!",
    pub(crate) BEGIN = "begin",
    pub(crate) LAMBDA = "lambda",
    pub(crate) CASE_LAMBDA = "case-lambda",
    pub(crate) LET = "let",
    pub(crate) LET_STAR = "let*",
    pub(crate) LETREC = "letrec",
    pub(crate) LETREC_STAR = "letrec*",
    pub(crate) AND = "and",
    pub(crate) OR = "or",
    pub(crate) WHEN = "when",
    pub(crate) UNLESS = "unless",
    pub(crate) COND = "cond",
    pub(crate) CASE = "case",
    pub(crate) DO = "do",
    pub(crate) ELSE = "else",
    pub(crate) ARROW = "=>",
    pub(crate) MEMV = "memv",
    pub(crate) CONS = "cons",
    pub(crate) APPEND = "append",
    pub(crate) LIST_TO_VECTOR = "list->vector",
    pub(crate) APPLY = "apply",
    pub(crate) VALUES = "values",
    pub(crate) DEFINE_SYNTAX = "define-syntax",
    pub(crate) SYNTAX_RULES = "syntax-rules",
    pub(crate) SYNTAX_ERROR = "syntax-error",
    pub(crate) ELLIPSIS = "...",
    pub(crate) UNDERSCORE = "_",
    pub(crate) LET_SYNTAX = "let-syntax",
    pub(crate) LETREC_SYNTAX = "letrec-syntax",
    pub(crate) COND_EXPAND = "cond-expand",
    pub(crate) INCLUDE = "include",
    pub(crate) INCLUDE_CI = "include-ci",
    pub(crate) LIBRARY = "library",
    pub(crate) NOT = "not",
    pub(crate) DEFINE_RECORD_TYPE = "define-record-type",
    pub(crate) DEFINE_VALUES = "define-values",
    pub(crate) LET_VALUES = "let-values",
    pub(crate) LET_STAR_VALUES = "let*-values",
    pub(crate) PARAMETERIZE = "parameterize",
    pub(crate) GUARD = "guard",
    pub(crate) DELAY = "delay",
    pub(crate) DELAY_FORCE = "delay-force",
    pub(crate) IMPORT = "import",
    pub(crate) ONLY = "only",
    pub(crate) EXCEPT = "except",
    pub(crate) PREFIX = "prefix",
    pub(crate) RENAME = "rename",
    pub(crate) DEFINE_LIBRARY = "define-library",
    pub(crate) EXPORT = "export",
    pub(crate) INCLUDE_LIBRARY_DECLARATIONS = "include-library-declarations",
    pub(crate) HASH_BOUND = "hash-bound",
    pub(crate) HASH_SALT = "hash-salt",
    pub(crate) COMPARATOR_IF = "comparator-if<=>",
}

/// Every symbol a heap has interned so far. Entries are never removed, so a
/// symbol stays valid for the table's whole life. Each heap owns one, made
/// with it under its owner.
pub(crate) struct SymbolTable {
    owner: Owner,
    /// Indexed by a symbol's id.
    names: Vec<Rc<str>>,
    ids: FxHashMap<Rc<str>, Symbol>,
}

impl SymbolTable {
    /// An empty table but for the predefined symbols, whose symbols
    /// `owner` owns.
    pub(crate) fn owned_by(owner: Owner) -> Self {
        let mut table = Self {
            owner,
            names: Vec::new(),
            ids: FxHashMap::default(),
        };
        for &(symbol, name) in PREDEFINED {
            assert_eq!(
                table.add(name, Owner::SHARED),
                symbol,
                "{name} takes its fixed id"
            );
        }
        table
    }

    /// The symbol named `name`, minting it on first use.
    pub(crate) fn intern(&mut self, name: &str) -> Symbol {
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
    pub(crate) fn name(&self, symbol: Symbol) -> &str {
        assert!(
            symbol.belongs_to(self.owner),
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
