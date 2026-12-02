//! The core forms: the forms the expander handles itself, each named by
//! its keyword. It turns most into nodes, and rewrites a derived form, such
//! as `let`, to the forms it stands for. And the auxiliary syntax, the
//! keywords that mean something only inside such a form.

use crate::symbol::{PREDEFINED_COUNT, Symbol};

/// Declares [`Core`], [`KEYWORDS`], [`PROVIDED`] and [`SRFI_128_SYNTAX`]
/// from one list of each core form with the keyword that names it, then one
/// of each internal form with the keyword of the form a rewrite inserts it
/// in, which names it in errors, then one of each form `(srfi 128)`, the
/// one provided library with syntax, exports under its keyword. No name
/// binds an internal form: only a rewrite inserts it, through
/// [`Identifier::internal`](super::stx::Identifier::internal).
macro_rules! core_forms {
    (
        $($core:ident => $keyword:ident,)* ;
        $($internal:ident => $named:ident,)* ;
        $($provided:ident => $exported:ident,)*
    ) => {
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub(super) enum Core {
            $($core,)*
            $($internal,)*
            $($provided,)*
        }

        /// Each core form, with the keyword that names it.
        const KEYWORDS: &[(Core, Symbol)] = &[$((Core::$core, Symbol::$keyword),)*];

        /// Each form a provided library exports, with its keyword.
        const PROVIDED: &[(Core, Symbol)] = &[$((Core::$provided, Symbol::$exported),)*];

        /// The keyword of each form `(srfi 128)` exports.
        pub(crate) const SRFI_128_SYNTAX: &[Symbol] = &[$(Symbol::$exported,)*];

        impl Core {
            /// The keyword that names the form, or the form an internal
            /// form is inserted in.
            pub(super) fn keyword(self) -> Symbol {
                match self {
                    $(Self::$core => Symbol::$keyword,)*
                    $(Self::$internal => Symbol::$named,)*
                    $(Self::$provided => Symbol::$exported,)*
                }
            }
        }
    };
}

core_forms! {
    Quote => QUOTE,
    If => IF,
    Define => DEFINE,
    Set => SET,
    Begin => BEGIN,
    Lambda => LAMBDA,
    CaseLambda => CASE_LAMBDA,
    Let => LET,
    LetStar => LET_STAR,
    Letrec => LETREC,
    LetrecStar => LETREC_STAR,
    And => AND,
    Or => OR,
    When => WHEN,
    Unless => UNLESS,
    Cond => COND,
    Case => CASE,
    Do => DO,
    Quasiquote => QUASIQUOTE,
    DefineSyntax => DEFINE_SYNTAX,
    SyntaxRules => SYNTAX_RULES,
    SyntaxError => SYNTAX_ERROR,
    LetSyntax => LET_SYNTAX,
    LetrecSyntax => LETREC_SYNTAX,
    CondExpand => COND_EXPAND,
    Include => INCLUDE,
    IncludeCi => INCLUDE_CI,
    DefineRecordType => DEFINE_RECORD_TYPE,
    DefineValues => DEFINE_VALUES,
    LetValues => LET_VALUES,
    LetStarValues => LET_STAR_VALUES,
    Parameterize => PARAMETERIZE,
    Guard => GUARD,
    Delay => DELAY,
    DelayForce => DELAY_FORCE,
    ;
    GuardClauses => GUARD,
    ;
    HashBound => HASH_BOUND,
    HashSalt => HASH_SALT,
    ComparatorIf => COMPARATOR_IF,
}

/// The standard name of each auxiliary keyword: R7RS §4.2.1 uses `else`
/// and `=>` in `cond` and `case`, §4.3.2 `...` and `_` in `syntax-rules`,
/// and §4.2.8 `unquote` and `unquote-splicing` in a quasiquote template.
pub(super) const AUXILIARY: [Symbol; 6] = [
    Symbol::ELSE,
    Symbol::ARROW,
    Symbol::ELLIPSIS,
    Symbol::UNDERSCORE,
    Symbol::UNQUOTE,
    Symbol::UNQUOTE_SPLICING,
];

/// The core form each predefined symbol names, by its index.
const BY_INDEX: [Option<Core>; PREDEFINED_COUNT] = {
    let mut table = [None; PREDEFINED_COUNT];
    let mut i = 0;
    while i < KEYWORDS.len() {
        let (core, keyword) = KEYWORDS[i];
        let Some(index) = keyword.predefined_index() else {
            panic!("a core form's keyword is predefined");
        };
        table[index] = Some(core);
        i += 1;
    }
    table
};

impl Core {
    /// Every core form, with the keyword that names it.
    pub(super) fn all() -> impl Iterator<Item = (Self, Symbol)> {
        KEYWORDS.iter().copied()
    }

    /// The form a provided library exports under `keyword`, `None` for any
    /// other symbol. No standard or interaction environment binds one.
    pub(super) fn provided(keyword: Symbol) -> Option<Self> {
        PROVIDED
            .iter()
            .find_map(|&(core, exported)| (exported == keyword).then_some(core))
    }

    /// The core form `keyword` names, `None` for any other symbol.
    pub(super) fn of(keyword: Symbol) -> Option<Self> {
        BY_INDEX[keyword.predefined_index()?]
    }

    /// The name of the form's keyword, as a syntax error about it names it.
    pub(super) fn name(self) -> &'static str {
        self.keyword().predefined_name()
    }
}
