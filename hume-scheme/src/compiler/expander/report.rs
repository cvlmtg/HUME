//! The syntax errors the expander raises, each about the form the user wrote.

use super::Expander;
use super::lookup::{Denotation, Sight};
use super::site::{Head, Site};
use super::stx::{Identifier, Stx};
use crate::error::{Error, Location, Span};
use crate::heap::StringHandle;
use crate::value::Value;

/// The name a syntax error gives an application.
pub(super) const APPLICATION: &str = "application";

impl Expander<'_> {
    pub(super) fn at(&self, span: Option<&Span>) -> Location {
        Location::within(self.spans.origin.name(self.top), span)
    }

    /// Where a syntax error about the form at `site` is.
    pub(super) fn location(&self, site: &Site) -> Location {
        self.at(site.reported().span.as_ref())
    }

    /// The form a syntax error about the form at `site` names, as data, and
    /// where it is.
    pub(super) fn report(&mut self, site: &Site) -> (Value, Location) {
        let form = site.reported().form.to_datum(self.heap);
        (form, self.location(site))
    }

    /// The error that the form at `site` is malformed.
    pub(super) fn malformed(&mut self, site: &Site) -> Error {
        let (form, location) = self.report(site);
        let keyword = match &site.reported().head {
            &Head::Core(core) => core.name(),
            &Head::Macro(_, keyword) => self.heap.symbol_name(keyword),
            Head::Application => APPLICATION,
        };
        Error::malformed(keyword, form, location)
    }

    /// The error the `syntax-error` at `site`, whose message is `message`,
    /// raises: its arguments are its irritants, as data.
    pub(super) fn syntax_error(&mut self, site: &Site, message: StringHandle) -> Error {
        let message = self.heap.string(message).to_str().into_owned();
        let arguments: Vec<Stx> = site
            .form
            .spine(self.heap)
            .skip(2)
            .map(|element| element.stx)
            .collect();
        let irritants = arguments
            .iter()
            .map(|argument| argument.to_datum(self.heap))
            .collect();
        Error::syntax_error(&message, irritants, self.location(site))
    }

    /// The error that the definition at `site` rebinds `keyword` while its
    /// own meaning depends on it.
    pub(super) fn keyword_defined_in_use(&mut self, keyword: &Identifier, site: &Site) -> Error {
        let (form, location) = self.report(site);
        Error::keyword_defined_in_use(keyword.plain(), form, location)
    }

    /// The error that the keyword `denotation` names, which the body of the
    /// scope at `depth` defines, is used before its definition: the
    /// keyword, with that definition.
    pub(super) fn defined_after_use(&mut self, denotation: &Denotation, depth: usize) -> Error {
        let (keyword, definition) = self
            .scopes
            .keywords(depth)
            .iter()
            .rev()
            .find(|(keyword, _)| {
                let sight = Sight {
                    visible: depth + 1,
                    environment: self.environment,
                };
                self.denote(keyword, sight) == *denotation
            })
            .cloned()
            .expect("a scope's keyword is among its keywords");
        self.keyword_defined_in_use(&keyword, &definition)
    }

    /// The error that the form at `site` binds `variable` twice.
    pub(super) fn duplicate_variable(&mut self, variable: &Identifier, site: &Site) -> Error {
        let (form, location) = self.report(site);
        Error::duplicate_variable(variable.plain(), form, location)
    }

    /// The error that the definition at `site` stands where no definition
    /// may.
    pub(super) fn definition_not_allowed(&mut self, site: &Site) -> Error {
        let (form, location) = self.report(site);
        Error::definition_not_allowed(form, location)
    }
}
