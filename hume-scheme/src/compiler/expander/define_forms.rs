//! The parts of a definition form, at the top level and in a body.

use super::build::Shape;
use super::core::Core;
use super::site::{Head, Site};
use super::stx::{Element, Identifier, Stx};
use super::syntax_rules::Macro;
use super::{Expander, Task, derived};
use crate::code::FormalsShape;
use crate::error::Error;
use crate::symbol::Symbol;
use crate::value::Value;

/// The parts of a `define-values`.
pub(super) struct ValuesDefinition {
    /// In order.
    pub(super) variables: Vec<Identifier>,
    /// How its ⟨formals⟩ take values.
    pub(super) shape: FormalsShape,
    /// Its ⟨formals⟩, as a datum.
    pub(super) formals: Value,
    /// Its ⟨expression⟩.
    pub(super) init: Element,
}

impl Expander<'_> {
    /// The variable the `define` at `site` binds and the form whose value
    /// it binds it to, with the pair that holds that form when the user
    /// wrote it. §5.3.1: "(define ⟨variable⟩ ⟨expression⟩)", and
    /// "(define (⟨variable⟩ ⟨formals⟩) ⟨body⟩)" or
    /// "(define (⟨variable⟩ . ⟨formal⟩) ⟨body⟩)", which bind ⟨variable⟩ to
    /// "(lambda (⟨formals⟩) ⟨body⟩)" or "(lambda ⟨formal⟩ ⟨body⟩)". That
    /// lambda's keyword is inserted, so it is the core form whatever binds
    /// `lambda` at the definition.
    pub(super) fn define_parts(&mut self, site: &Site) -> Result<(Identifier, Element), Error> {
        let heap = &*self.heap;
        let mut elements = site.form.spine(heap).skip(1);
        let parts = elements
            .next()
            .zip(elements.next())
            .and_then(|(target, first)| {
                if let Some(variable) = target.stx.identifier() {
                    return elements.next().is_none().then(|| (variable.clone(), first));
                }
                let variable = target.stx.car(heap)?.identifier()?.clone();
                let formals = target.stx.cdr(heap)?;
                let body = site.form.cdr(heap)?.cdr(heap)?;
                let lambda = Stx::list(
                    vec![
                        Stx::Identifier(Identifier::primitive(Symbol::LAMBDA)),
                        formals,
                    ],
                    body,
                );
                Some((
                    variable,
                    Element {
                        stx: lambda,
                        holder: None,
                    },
                ))
            });
        parts.ok_or_else(|| self.malformed(site))
    }

    /// The parts of the `define-values` at `site`. R7RS §5.3.3:
    /// "(define-values ⟨formals⟩ ⟨expression⟩)", where "It is an error if a
    /// variable appears more than once in the set of ⟨formals⟩."
    pub(super) fn define_values_parts(&mut self, site: &Site) -> Result<ValuesDefinition, Error> {
        let parts = site.operands(self.heap).two_elements(self.heap);
        let Some((Element { stx: formals, .. }, init)) = parts else {
            return Err(self.malformed(site));
        };
        let (shape, variables) = self.formals(site, &formals)?;
        derived::distinct(self, site, &variables)?;
        Ok(ValuesDefinition {
            variables,
            shape,
            formals: formals.to_datum(self.heap),
            init,
        })
    }

    /// The keyword the `define-syntax` at `site` binds and its transformer
    /// spec. R7RS §5.4: "(define-syntax ⟨keyword⟩ ⟨transformer spec⟩)".
    pub(super) fn define_syntax_parts(&mut self, site: &Site) -> Result<(Identifier, Stx), Error> {
        let parts = site.operands(self.heap).binding(self.heap);
        parts.ok_or_else(|| self.malformed(site))
    }

    /// The macro `spec`, the transformer spec of the syntax binding at
    /// `site`, specifies. R7RS §4.3.2: "A ⟨transformer spec⟩ has one of the
    /// following forms", both `syntax-rules`.
    pub(super) fn transformer(&mut self, site: &Site, spec: Stx) -> Result<Macro, Error> {
        if !matches!(spec, Stx::Datum(Value::Pair(_)) | Stx::List(_)) {
            return Err(self.malformed(site));
        }
        let (spec, keyword) = self.site(spec, site.span.clone(), None)?;
        let entered = match spec.head {
            Head::Macro(..) => Some(self.enter_use(&spec, keyword)?),
            _ => self.enter_form(&spec, keyword)?.0,
        };
        if !matches!(spec.head, Head::Core(Core::SyntaxRules)) {
            return Err(self.malformed(site));
        }
        let compiled = Macro::compile(self, &spec);
        if let Some(entered) = entered {
            self.path.leave(self.heap, &entered);
        }
        compiled
    }

    /// Queues the expansion of `init`, the init of the definition at `site`,
    /// then the build of its node, of `shape`.
    pub(super) fn schedule_define(&mut self, site: &Site, shape: Shape, init: Element) {
        self.tasks
            .extend(Self::define_tasks(site, shape, init).into_iter().rev());
    }

    /// The tasks, in the order they run, that expand `init`, the init of
    /// the definition at `site`, then build its node, of `shape`.
    pub(super) fn define_tasks(site: &Site, shape: Shape, init: Element) -> [Task; 2] {
        [
            Task::Form {
                stx: init.stx,
                span: site.span.clone(),
                definitions: false,
                holder: init.holder,
                origin: Some(site.written()),
            },
            Task::Build {
                span: site.span.clone(),
                shape,
            },
        ]
    }
}
