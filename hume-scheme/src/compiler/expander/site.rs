//! The site of a list form: what heads it, where it is, and the form the user
//! wrote it from.

use std::rc::Rc;

use super::core::Core;
use super::derived::{Expansion, Rewrite};
use super::lookup::Denotation;
use super::stx::{Identifier, Stx};
use super::syntax_rules::Macro;
use super::{Expander, environment};
use crate::error::{Error, Span};
use crate::heap::Heap;
use crate::symbol::Symbol;

/// A list form under expansion.
#[derive(Clone)]
pub(super) struct Site {
    pub(super) head: Head,
    pub(super) form: Stx,
    pub(super) span: Option<Span>,
    /// The form the user wrote that a rewrite built this one from, `None`
    /// for a form the user wrote. A syntax error about this form names
    /// that one.
    pub(super) origin: Option<Rc<Site>>,
}

impl Site {
    /// What follows the form's keyword.
    pub(super) fn operands(&self, heap: &Heap) -> Stx {
        self.form.cdr(heap).expect("a list form has a keyword")
    }

    /// The form the user wrote that this one stands for.
    pub(super) fn written(&self) -> Rc<Site> {
        self.origin.clone().unwrap_or_else(|| Rc::new(self.clone()))
    }

    /// The form a syntax error about this one names.
    pub(super) fn reported(&self) -> &Site {
        self.origin.as_deref().unwrap_or(self)
    }

    /// The origin of what this form expands to in one step: the form the
    /// user wrote for a derived form's rewrite, and none for a macro use's
    /// expansion.
    pub(super) fn expansion_origin(&self) -> Option<Rc<Site>> {
        self.head.core().map(|_| self.written())
    }
}

/// What heads a list form.
#[derive(Clone)]
pub(super) enum Head {
    Core(Core),
    /// A use of the macro, by the name its keyword is written with.
    Macro(Rc<Macro>, Symbol),
    Application,
}

impl Head {
    pub(super) fn core(&self) -> Option<Core> {
        match self {
            &Self::Core(core) => Some(core),
            Self::Macro(..) | Self::Application => None,
        }
    }

    /// What makes the form expand, `None` for a core form whose node the
    /// expander builds and for an application.
    pub(super) fn expanding(&self) -> Option<Expanding> {
        match self {
            Self::Macro(transformer, _) => Some(Expanding::Macro(Rc::clone(transformer))),
            &Self::Core(core) => Expansion::of(core).rewrite().map(Expanding::Rewrite),
            Self::Application => None,
        }
    }

    /// Whether the form stands for the forms it expands to, so a definition
    /// among them is a definition where the form is: a macro use, or a core
    /// form that splices.
    pub(super) fn splices(&self) -> bool {
        match self {
            Self::Macro(..) => true,
            &Self::Core(core) => matches!(Expansion::of(core), Expansion::Splice(_)),
            Self::Application => false,
        }
    }
}

/// What makes a form that expands expand: the macro it uses, which takes
/// the form as written, or the rewrite of the derived form it is, which
/// takes its operands.
#[derive(Clone)]
pub(super) enum Expanding {
    Macro(Rc<Macro>),
    Rewrite(Rewrite),
}

impl Expander<'_> {
    /// The site the list form `form` is expanded at, inside a form whose
    /// span is `enclosing`: its span and what its head denotes, with the
    /// keyword that heads it when one does.
    pub(super) fn site(
        &mut self,
        form: Stx,
        enclosing: Option<Span>,
        origin: Option<Rc<Site>>,
    ) -> Result<(Site, Option<Identifier>), Error> {
        let head = form.car(self.heap).expect("a list form has a head");
        let keyword = self.keyword(&head)?;
        self.site_headed(form, keyword, enclosing, origin)
    }

    /// The keyword `head`, the head of a list form, is, with what the form
    /// it heads is, `None` when it is no keyword.
    pub(super) fn keyword(&mut self, head: &Stx) -> Result<Option<(Identifier, Head)>, Error> {
        let Some(identifier) = head.identifier() else {
            return Ok(None);
        };
        let denotation = self.denote_here(identifier);
        Ok(self
            .head(identifier, denotation)?
            .map(|kind| (identifier.clone(), kind)))
    }

    /// As [`Expander::site`], for a form whose head is `keyword`.
    pub(super) fn site_headed(
        &mut self,
        form: Stx,
        keyword: Option<(Identifier, Head)>,
        enclosing: Option<Span>,
        origin: Option<Rc<Site>>,
    ) -> Result<(Site, Option<Identifier>), Error> {
        let span = self.spans.get(&form, enclosing);
        if let Some((head, _)) = &keyword
            && let Some((defined, definition)) =
                self.defining.iter().find(|(defined, _)| defined == head)
        {
            let (defined, definition) = (defined.clone(), definition.clone());
            return Err(self.keyword_defined_in_use(&defined, &definition));
        }
        let (keyword, head) = keyword.unzip();
        // A list the user wrote is its own origin.
        let origin = origin.filter(|_| matches!(form, Stx::List(_)));
        let site = Site {
            head: head.unwrap_or(Head::Application),
            form,
            span,
            origin,
        };
        Ok((site, keyword))
    }

    /// What a list form headed by `identifier`, which denotes `denotation`,
    /// is: a core form, a use of a macro, or `None` for an application.
    /// R7RS §5.4: "Any use of a syntax keyword before its corresponding
    /// definition is an error", and "it is an error for a definition to
    /// define an identifier whose binding has to be known in order to
    /// determine the meaning of the definition itself, or of any preceding
    /// definition that belongs to the same group of internal definitions".
    /// So the init of a body's definition may not use a macro the body
    /// defines after it.
    fn head(
        &mut self,
        identifier: &Identifier,
        denotation: Denotation,
    ) -> Result<Option<Head>, Error> {
        Ok(match denotation {
            Denotation::Top {
                binding: environment::Binding::Core(core),
                ..
            } => Some(Head::Core(core)),
            Denotation::Top {
                binding: environment::Binding::Macro(transformer),
                ..
            } => Some(Head::Macro(transformer, identifier.plain())),
            Denotation::Keyword {
                ref transformer,
                depth,
                group_index,
            } => {
                if self.scopes[depth]
                    .init
                    .is_some_and(|init| group_index > init)
                {
                    return Err(self.defined_after_use(&denotation, depth));
                }
                Some(Head::Macro(Rc::clone(transformer), identifier.plain()))
            }
            Denotation::Top {
                binding: environment::Binding::Variable(_) | environment::Binding::Auxiliary(_),
                ..
            }
            | Denotation::Unbound { .. }
            | Denotation::Local { .. } => None,
        })
    }
}
