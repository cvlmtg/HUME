//! Grammar attachment and trigger-char registration.

use hume_core::{GrammarSource, HostToken};

use super::Captures;
use crate::run_state::OutsidePermit;
use crate::types::GrammarReg;

/// Which languages have a grammar.
pub trait LanguageReads {
    /// Whether `language` has a grammar, loaded or yet to load. A grammar
    /// whose load failed does not count.
    fn has_grammar(&self, language: &str) -> bool;
}

/// The loading of grammars: a registration's, or a check that loads one
/// and registers nothing.
pub trait LanguageWrites {
    /// Register a grammar and load it now, for command-mode
    /// `register-grammar!`, so a grammar that cannot load fails the call.
    /// Init mode takes the other route: the identical payload, queued as
    /// `Effect::LanguageReg(PendingLanguageReg::Grammar(..))`, registers the
    /// grammar without loading it. Both reach the language registry's one
    /// registration path. `false`, opening nothing, when a higher origin's
    /// grammar holds the name.
    fn attach_grammar(&mut self, reg: &GrammarReg) -> Result<bool, String>;

    /// Load `source` as `name`'s grammar would load, registering nothing,
    /// so a grammar that cannot load fails the call in init and at runtime
    /// alike, whatever origin holds `name`. A write: loading opens the
    /// grammar's library, which runs the library's code. `permit` is the
    /// proof that the run may.
    fn check_grammar(
        &mut self,
        permit: &OutsidePermit,
        name: &str,
        source: &GrammarSource,
    ) -> Result<(), String>;
}

/// Queries over the text a text formatter's call is lent. Live: only
/// such a call has one.
pub trait ParsedTextReads {
    /// The matches of `query`, compiled against `language`'s grammar, over
    /// every layer of that grammar in the text `parsed` names, as
    /// [`super::SyntaxHost::syntax_captures`] gives them, with char offsets
    /// into that text. `parsed` names a text only while the call it was lent
    /// to runs; `Err` otherwise, when `language` has no grammar, or when
    /// `query` does not compile.
    fn parsed_text_captures(
        &mut self,
        parsed: HostToken,
        language: &str,
        query: &str,
    ) -> Result<Captures, String>;
}

/// Grammar attachment and trigger-char registration, accessed through
/// [`EditorHost::language`](super::EditorHost::language).
pub trait LanguageHost: LanguageReads + LanguageWrites + ParsedTextReads {}

impl<T: LanguageReads + LanguageWrites + ParsedTextReads + ?Sized> LanguageHost for T {}
