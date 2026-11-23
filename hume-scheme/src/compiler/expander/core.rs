//! The core forms: the forms the expander handles itself, each named by
//! its keyword. It turns most into nodes, and rewrites a derived form, such
//! as `let`, to the forms it stands for. And the auxiliary syntax, the
//! keywords that mean something only inside such a form.

use crate::symbol::{PREDEFINED_COUNT, Symbol};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Core {
    Quote,
    If,
    Define,
    Set,
    Begin,
    Lambda,
    CaseLambda,
    Let,
    LetStar,
    Letrec,
    LetrecStar,
    And,
    Or,
    When,
    Unless,
    Cond,
    Case,
    Do,
    Quasiquote,
    DefineSyntax,
    SyntaxRules,
    SyntaxError,
    LetSyntax,
    LetrecSyntax,
    CondExpand,
    Include,
    IncludeCi,
    DefineRecordType,
    DefineValues,
    LetValues,
    LetStarValues,
    Parameterize,
    Guard,
    Delay,
    DelayForce,
}

/// Each core form, with the keyword that names it.
const KEYWORDS: [(Core, Symbol); 35] = [
    (Core::Quote, Symbol::QUOTE),
    (Core::If, Symbol::IF),
    (Core::Define, Symbol::DEFINE),
    (Core::Set, Symbol::SET),
    (Core::Begin, Symbol::BEGIN),
    (Core::Lambda, Symbol::LAMBDA),
    (Core::CaseLambda, Symbol::CASE_LAMBDA),
    (Core::Let, Symbol::LET),
    (Core::LetStar, Symbol::LET_STAR),
    (Core::Letrec, Symbol::LETREC),
    (Core::LetrecStar, Symbol::LETREC_STAR),
    (Core::And, Symbol::AND),
    (Core::Or, Symbol::OR),
    (Core::When, Symbol::WHEN),
    (Core::Unless, Symbol::UNLESS),
    (Core::Cond, Symbol::COND),
    (Core::Case, Symbol::CASE),
    (Core::Do, Symbol::DO),
    (Core::Quasiquote, Symbol::QUASIQUOTE),
    (Core::DefineSyntax, Symbol::DEFINE_SYNTAX),
    (Core::SyntaxRules, Symbol::SYNTAX_RULES),
    (Core::SyntaxError, Symbol::SYNTAX_ERROR),
    (Core::LetSyntax, Symbol::LET_SYNTAX),
    (Core::LetrecSyntax, Symbol::LETREC_SYNTAX),
    (Core::CondExpand, Symbol::COND_EXPAND),
    (Core::Include, Symbol::INCLUDE),
    (Core::IncludeCi, Symbol::INCLUDE_CI),
    (Core::DefineRecordType, Symbol::DEFINE_RECORD_TYPE),
    (Core::DefineValues, Symbol::DEFINE_VALUES),
    (Core::LetValues, Symbol::LET_VALUES),
    (Core::LetStarValues, Symbol::LET_STAR_VALUES),
    (Core::Parameterize, Symbol::PARAMETERIZE),
    (Core::Guard, Symbol::GUARD),
    (Core::Delay, Symbol::DELAY),
    (Core::DelayForce, Symbol::DELAY_FORCE),
];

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
        KEYWORDS.into_iter()
    }

    /// The core form `keyword` names, `None` for any other symbol.
    pub(super) fn of(keyword: Symbol) -> Option<Self> {
        BY_INDEX[keyword.predefined_index()?]
    }

    /// Whether the form stands for the forms it expands to, as `begin`
    /// does, so a definition among them is a definition where the form is.
    pub(super) fn splices(self) -> bool {
        matches!(
            self,
            Self::CondExpand | Self::Include | Self::IncludeCi | Self::DefineRecordType
        )
    }

    /// The name of the form's keyword, as a syntax error about it names it.
    pub(super) fn name(self) -> &'static str {
        let &(_, keyword) = KEYWORDS
            .iter()
            .find(|&&(core, _)| core == self)
            .expect("every core form has a keyword");
        keyword.predefined_name()
    }
}
