//! What a top-level definition binds in the environment of its form.
//!
//! A keyword is not a variable (§3.1), so a reference to one or a `set!` of
//! one is an error. A top-level `define` or `define-values` of a keyword
//! binds it to a new location, as §5.3.1 has it: the rest of the form sees
//! a variable once the definition is expanded, and later forms see one once
//! it has run and filled the location. §5.4 makes it an error for a
//! definition to define an identifier its own meaning depends on, such as
//! `(define define 3)`.

use std::rc::Rc;

use super::environment::{Bound, Hold, Refusal, Target};
use super::lookup::{Denotation, links};
use super::site::Site;
use super::stx::{Identifier, Stx};
use super::{Expander, NodeId, NodeKind, VarRef, environment};
use crate::error::Error;
use crate::globals::GlobalSlot;
use crate::symbol::Symbol;

impl Expander<'_> {
    /// The location the top-level definition at `site` binds `variable`
    /// to. A keyword it rebinds must not head a form in its own value, where
    /// the keyword still means what it did.
    pub(super) fn define_target(
        &mut self,
        variable: &Identifier,
        site: &Site,
    ) -> Result<Target, Error> {
        if self.rebinds_keyword(variable, site)? {
            self.defining.push((variable.clone(), site.clone()));
        }
        let target = match variable {
            &Identifier::Symbol(name) => {
                let effects = &mut self.effects;
                self.heap
                    .environment_mut(self.environment, |environment, locations| {
                        effects.define_target(environment, name, locations)
                    })
                    .map_err(|refusal| self.refused(refusal, name, site))?
            }
            Identifier::Alias(_) => Target {
                slot: self
                    .hidden_target(variable)
                    .map_err(|refusal| self.refused(refusal, variable.plain(), site))?,
                read: false,
            },
        };
        Ok(Target {
            slot: self.global(target.slot),
            ..target
        })
    }

    /// Whether `target`, which the top-level definition at `site` binds,
    /// is a keyword. R7RS §5.4: "it is an error for a definition to define
    /// an identifier whose binding has to be known in order to determine
    /// the meaning of the definition itself". So a keyword it rebinds must
    /// not head the definition or a form around it.
    fn rebinds_keyword(&mut self, target: &Identifier, site: &Site) -> Result<bool, Error> {
        let denotation = self.denote_here(target);
        if !matches!(
            denotation,
            Denotation::Top {
                binding: environment::Binding::Core(_) | environment::Binding::Macro(_),
                ..
            } | Denotation::Keyword { .. }
        ) {
            return Ok(false);
        }
        if self.open_keywords.contains(target) {
            return Err(self.keyword_defined_in_use(target, site));
        }
        Ok(true)
    }

    /// The error for the definition at `site` of `name`, which the
    /// environment refused for `refusal`.
    fn refused(&self, refusal: Refusal, name: Symbol, site: &Site) -> Error {
        match refusal {
            Refusal::Imported => Error::immutable_binding(name, self.location(site)),
            Refusal::Read => Error::import_defined_after_use(name, self.location(site)),
            Refusal::Sealed => Error::immutable_environment(name, self.location(site)),
        }
    }

    /// The slot a top-level `define` of the inserted identifier `target`
    /// binds. R7RS §4.3: "If a macro transformer inserts a binding for an
    /// identifier (variable or keyword), the identifier will in effect be
    /// renamed throughout its scope to avoid conflicts with other
    /// identifiers. Note that a global variable definition may or may not
    /// introduce a binding; see section 5.3." §5.3.1: the definition "has
    /// essentially the same effect as the assignment expression (set!
    /// ⟨variable⟩ ⟨expression⟩) if ⟨variable⟩ is bound to a non-syntax
    /// value. However, if ⟨variable⟩ is not bound, or is a syntactic
    /// keyword, then the definition will bind ⟨variable⟩ to a new location".
    /// So it assigns the variable the identifier means where its macro was
    /// specified when that is a variable of the form's environment's own,
    /// not an import, and otherwise binds the identifier to a slot of its
    /// own in the form's environment, which the references to it earlier in
    /// the form then read. [`Expander::denote`] gives a variable only once
    /// it is bound: a name's when its location holds a value or an earlier
    /// part of the form defines it, a hidden one when a definition made it.
    fn hidden_target(&mut self, target: &Identifier) -> Result<GlobalSlot, Refusal> {
        let here = self.environment;
        if let Some(Bound {
            binding: environment::Binding::Variable(slot),
            ..
        }) = self.hidden_in(here, target)
        {
            return Ok(slot);
        }
        let outside = match links(target, self.here()).nth(1) {
            Some(past) => self.denote(past.identifier, past.sight),
            None => self.standard(target.plain()),
        };
        if let Denotation::Top {
            binding: environment::Binding::Variable(slot),
            hold: Hold::Own,
            environment,
        } = outside
            && environment == here
        {
            return Ok(slot);
        }
        let effects = &mut self.effects;
        let slot = self.heap.environment_mut(here, |environment, locations| {
            effects.define_hidden_variable(environment, target.clone(), locations)
        })?;
        for (node, written) in self.forward.remove(target).unwrap_or_default() {
            // An identifier nearer the reference on its chain may already
            // be bound, and [`Expander::denote`] reaches that one first.
            let Some(slot) = self.hidden_variable(&written) else {
                continue;
            };
            match &mut self.nodes[node.0 as usize].kind {
                NodeKind::Variable(variable)
                | NodeKind::Set {
                    target: variable, ..
                } => {
                    *variable = VarRef::Global(slot);
                }
                _ => unreachable!("only a reference or an assignment is retargeted"),
            }
        }
        Ok(slot)
    }

    /// Records `node` as reading or assigning `identifier` as `target`,
    /// when `identifier` is inserted and `target` is a top-level variable:
    /// under each inserted identifier [`Expander::denote`] passed through to
    /// reach it, up to the first one a top-level definition bound, since a
    /// hidden binding of any of them is what the node then means. Only one
    /// looked up in the form's environment is recorded, as only a binding
    /// there can be made later in the form.
    pub(super) fn note_forward(&mut self, identifier: &Identifier, target: VarRef, node: NodeId) {
        if matches!(target, VarRef::Local(_)) || matches!(identifier, Identifier::Symbol(_)) {
            return;
        }
        let here = self.environment;
        let links: Vec<Identifier> = self
            .hidden_chain(identifier)
            .filter(|link| link.sight.environment == here)
            .map(|link| link.identifier.clone())
            .collect();
        for link in links {
            self.forward
                .entry(link)
                .or_default()
                .push((node, identifier.clone()));
        }
    }

    /// Binds `keyword` at the top level to the macro the transformer spec
    /// of the `define-syntax` at `site` specifies: its name, or, when an
    /// expansion inserted it, the keyword itself, where only that
    /// expansion's identifiers reach it. R7RS §5.4: "Like variable
    /// definitions, syntax definitions can appear at the outermost level or
    /// nested within a body", and at the outermost level "the global
    /// syntactic environment is extended by binding the ⟨keyword⟩ to the
    /// specified transformer".
    pub(super) fn define_syntax(
        &mut self,
        site: &Site,
        keyword: Identifier,
        spec: Stx,
    ) -> Result<(), Error> {
        self.rebinds_keyword(&keyword, site)?;
        let transformer = Rc::new(self.transformer(site, spec)?);
        let name = keyword.plain();
        let bindings = self.heap.environment(self.environment);
        let defined = match keyword {
            Identifier::Symbol(name) => self.effects.define_keyword(bindings, name, transformer),
            Identifier::Alias(_) => {
                self.effects
                    .define_hidden_keyword(bindings, keyword, transformer)
            }
        };
        defined.map_err(|refusal| self.refused(refusal, name, site))?;
        self.push(NodeKind::Begin(Vec::new()), site.span.clone());
        Ok(())
    }

    /// Notes that the node of a top-level definition of `defined`, globals
    /// with the names they are defined by, is being built, where no scope is
    /// open, once its init is expanded: the keywords it rebinds may head
    /// forms again, and each name it defines is the variable at its
    /// location for the rest of the form.
    pub(super) fn defined_global(&mut self, defined: &[(Target, Identifier)]) {
        for (target, variable) in defined {
            if let &Identifier::Symbol(name) = variable {
                self.effects.rebind(name, target.slot);
            }
        }
        debug_assert!(
            self.defining
                .iter()
                .all(|(keyword, _)| defined.iter().any(|(_, variable)| variable == keyword)),
            "definitions do not nest"
        );
        self.defining.clear();
    }
}
