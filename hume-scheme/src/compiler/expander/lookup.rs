//! What an identifier means where it occurs.
//!
//! An identifier an expansion inserted means what its name meant where the
//! macro was specified: among the scopes open there, then in the
//! environment of the form that specified it. One a derived form's rewrite
//! inserts means what its name means in the standard environment, whatever
//! the form's own environment binds it to. One that a top-level definition
//! binds is bound where only that expansion's identifiers reach it, unless
//! it names a variable of the form's environment that is bound or that an
//! earlier part of the form defines, which the definition then assigns. Two
//! identifiers match, as §4.3.2 matches a literal and as the expander
//! matches auxiliary syntax, when they have the same binding, or the same
//! name and neither has one.

use std::collections::hash_map::Entry;
use std::iter;
use std::rc::Rc;

use super::core::{AUXILIARY, Core};
use super::environment::{Bound, Hold, Meaning, Reads};
use super::scopes::{LocalBinding, Scope};
use super::stx::{AliasScope, Identifier, Stx};
use super::syntax_rules::Macro;
use super::{BindingId, Capture, Expander, VarRef, environment};
use crate::code::CaptureIndex;
use crate::compiler::index;
use crate::error::{Error, Span};
use crate::globals::GlobalSlot;
use crate::heap::EnvironmentHandle;
use crate::symbol::Symbol;

/// Where an identifier is looked up: among the first `visible` open
/// scopes, then in `environment`.
#[derive(Clone, Copy)]
pub(in crate::compiler) struct Sight {
    pub(in crate::compiler) visible: usize,
    pub(in crate::compiler) environment: EnvironmentHandle,
}

/// One identifier on the walk from an identifier to the name it was
/// inserted for, with where its lookup is.
#[derive(Clone, Copy)]
pub(super) struct Link<'i> {
    pub(super) identifier: &'i Identifier,
    pub(super) sight: Sight,
}

/// The walk from `identifier`, looked up in `sight`, through each
/// identifier an insertion was named by, each looked up where its
/// insertion was specified. It ends at a symbol or at an identifier a
/// rewrite inserted, whose name means what it does in the standard
/// environment, or which is an internal form. Each link strips one
/// insertion, so the walk ends.
pub(super) fn links(identifier: &Identifier, sight: Sight) -> impl Iterator<Item = Link<'_>> {
    let first = Link { identifier, sight };
    iter::successors(Some(first), |link| match link.identifier {
        Identifier::Alias(alias) => match alias.scope {
            AliasScope::Lexical(sight) => Some(Link {
                identifier: alias.name(),
                sight,
            }),
            AliasScope::Primitive | AliasScope::Internal(_) => None,
        },
        Identifier::Symbol(_) => None,
    })
}

/// What an identifier denotes where it occurs. Two identifiers with equal
/// denotations match as §4.3.2 matches a literal identifier: they have the
/// same binding, or the same name and neither has one.
pub(super) enum Denotation {
    /// The variable `binding` of the open scope at `depth` in the scopes.
    Local { depth: usize, binding: BindingId },
    /// A macro an open scope binds: the scope's depth, and the keyword's
    /// group index there.
    Keyword {
        transformer: Rc<Macro>,
        depth: usize,
        group_index: usize,
    },
    /// A top-level binding, found in `environment`, which holds it as
    /// `hold` has it.
    Top {
        binding: environment::Binding,
        hold: Hold,
        environment: EnvironmentHandle,
    },
    /// No binding: the name `name` is unbound in `environment`, where code
    /// that references it reads `location`, if it has one yet.
    Unbound {
        name: Symbol,
        environment: EnvironmentHandle,
        location: Option<GlobalSlot>,
    },
}

impl PartialEq for Denotation {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Local { depth, binding },
                Self::Local {
                    depth: other_depth,
                    binding: other_binding,
                },
            ) => depth == other_depth && binding == other_binding,
            (
                Self::Keyword { transformer, .. },
                Self::Keyword {
                    transformer: other, ..
                },
            ) => Rc::ptr_eq(transformer, other),
            (Self::Top { binding, .. }, Self::Top { binding: other, .. }) => binding == other,
            (Self::Unbound { name, .. }, Self::Unbound { name: other, .. }) => name == other,
            _ => false,
        }
    }
}

impl Expander<'_> {
    /// What `identifier` denotes looked up in `sight`: the variable or the
    /// macro of the innermost scope in sight that binds it, else its
    /// top-level binding, or none. R7RS §4.3: "local variable bindings can
    /// shadow syntactic bindings". At
    /// the top level, a name means what the latest definition of it to
    /// take effect made it: a syntax definition when it is expanded, a
    /// variable definition when it has run or an earlier part of the form
    /// defines it. §5.3.1:
    /// "if ⟨variable⟩ is not bound, or is a syntactic keyword, then the
    /// definition will bind ⟨variable⟩ to a new location before performing
    /// the assignment", and §5.4: "the global syntactic environment is
    /// extended by binding the ⟨keyword⟩ to the specified transformer, but
    /// previous expansions of any global binding for ⟨keyword⟩ remain
    /// unchanged". An inserted identifier that no scope in sight binds means
    /// what a top-level definition of a form of the environment it is
    /// looked up in bound it to, else what its name means where the
    /// expansion that inserted it was specified.
    pub(super) fn denote(&self, identifier: &Identifier, sight: Sight) -> Denotation {
        for link in links(identifier, sight) {
            let environment = link.sight.environment;
            if let Some(local) = self.local(link.identifier, link.sight.visible) {
                return local;
            }
            match link.identifier {
                &Identifier::Symbol(name) => return self.top_level(name, environment),
                Identifier::Alias(alias) => {
                    let hidden = self.hidden_in(environment, link.identifier);
                    if let Some(Bound { binding, hold }) = hidden {
                        return Denotation::Top {
                            binding,
                            hold,
                            environment,
                        };
                    }
                    match alias.scope {
                        AliasScope::Primitive => return self.standard(alias.name().plain()),
                        AliasScope::Internal(core) => {
                            return Denotation::Top {
                                binding: environment::Binding::Core(core),
                                hold: Hold::Fixed,
                                environment: self.heap.standard(),
                            };
                        }
                        AliasScope::Lexical(_) => {}
                    }
                }
            }
        }
        unreachable!("a walk ends at a symbol or at an identifier a rewrite inserted")
    }

    /// Where an identifier of the form under expansion is looked up: among
    /// every open scope, then in the form's environment.
    pub(super) fn here(&self) -> Sight {
        Sight {
            visible: self.scopes.len(),
            environment: self.environment,
        }
    }

    /// What `identifier`, an identifier of the form under expansion,
    /// denotes where [`Expander::here`] looks it up.
    pub(super) fn denote_here(&self, identifier: &Identifier) -> Denotation {
        self.denote(identifier, self.here())
    }

    /// What the open scope that binds `identifier`, the innermost of the
    /// first `visible`, binds it to, if one does.
    fn local(&self, identifier: &Identifier, visible: usize) -> Option<Denotation> {
        let bindings = self.shadows.get(identifier)?;
        // Entries are sorted by scope, so those in sight are a prefix, and
        // every entry is in sight when the last one is.
        let in_sight = match bindings.last() {
            Some(&(scope, _)) if scope < visible => bindings.len(),
            _ => bindings.partition_point(|&(scope, _)| scope < visible),
        };
        Some(match bindings[..in_sight].last()? {
            &(depth, LocalBinding::Variable(binding)) => Denotation::Local { depth, binding },
            (
                depth,
                LocalBinding::Keyword {
                    transformer,
                    group_index,
                },
            ) => Denotation::Keyword {
                transformer: Rc::clone(transformer),
                depth: *depth,
                group_index: *group_index,
            },
        })
    }

    /// What the name `name` means in `environment` now.
    fn top_level(&self, name: Symbol, environment: EnvironmentHandle) -> Denotation {
        let bindings = self.heap.environment(environment);
        let locations = self.heap.locations();
        let meaning = if environment == self.environment {
            self.effects.get(bindings, name, locations)
        } else {
            bindings.get(name, locations)
        };
        match meaning {
            Meaning::Bound(Bound { binding, hold }) => Denotation::Top {
                binding,
                hold,
                environment,
            },
            Meaning::Unbound(location) => Denotation::Unbound {
                name,
                environment,
                location,
            },
        }
    }

    /// What the inserted identifier `identifier` means in `environment`, if
    /// a top-level definition of a form of that environment bound it, this
    /// form's own definitions included.
    pub(super) fn hidden_in(
        &self,
        environment: EnvironmentHandle,
        identifier: &Identifier,
    ) -> Option<Bound> {
        let bindings = self.heap.environment(environment);
        if environment == self.environment {
            self.effects.hidden(bindings, identifier)
        } else {
            bindings.hidden(identifier)
        }
    }

    /// What `name` means in the standard environment, as an identifier a
    /// rewrite inserts means. A core form's keyword or an auxiliary keyword
    /// is read from the table the standard environment is built from, so
    /// the match of every `else`, `=>` or `...` costs no map probe.
    pub(super) fn standard(&self, name: Symbol) -> Denotation {
        let standard = self.heap.standard();
        let binding = match Core::of(name) {
            Some(core) => environment::Binding::Core(core),
            None if AUXILIARY.contains(&name) => environment::Binding::Auxiliary(name),
            None => return self.top_level(name, standard),
        };
        Denotation::Top {
            binding,
            hold: Hold::Fixed,
            environment: standard,
        }
    }

    /// Whether `stx` is an identifier that denotes here what `name` denotes
    /// as a rewrite inserts it, such as the auxiliary syntax `else`. R7RS
    /// §4.3.2: "An element in the input
    /// matches a literal identifier if and only if it is an identifier and
    /// either both its occurrence in the macro expression and its
    /// occurrence in the macro definition have the same lexical binding, or
    /// the two identifiers are the same and both have no lexical binding."
    pub(super) fn denotes(&self, stx: &Stx, name: Symbol) -> bool {
        self.denotes_as(stx, &self.standard(name))
    }

    /// What `table` pairs with the name `stx` denotes here, as
    /// [`Expander::denotes`] matches a name, `None` when it denotes none.
    pub(super) fn denoted<T: Copy>(&self, stx: &Stx, table: &[(Symbol, T)]) -> Option<T> {
        let denotation = self.denote_here(stx.identifier()?);
        table
            .iter()
            .find(|&&(name, _)| denotation == self.standard(name))
            .map(|&(_, value)| value)
    }

    /// Whether `stx` is an identifier that denotes `denotation` here.
    pub(super) fn denotes_as(&self, stx: &Stx, denotation: &Denotation) -> bool {
        stx.identifier()
            .is_some_and(|identifier| self.denote_here(identifier) == *denotation)
    }

    /// The variable `identifier` names here, in the form at `span`, given
    /// `denotation`, what it denotes here: the variable of the innermost
    /// open scope that binds it, which becomes a capture of every lambda
    /// between that scope's lambda and the reference, or else the top-level
    /// variable, whose location an unbound name gets here. A keyword names
    /// no variable.
    pub(super) fn variable(
        &mut self,
        identifier: &Identifier,
        denotation: Denotation,
        span: Option<&Span>,
    ) -> Result<VarRef, Error> {
        let (depth, binding) = match denotation {
            Denotation::Local { depth, binding } => (depth, binding),
            Denotation::Top {
                binding: environment::Binding::Variable(slot),
                hold,
                environment,
            } => {
                let slot = match hold {
                    Hold::Imported(Reads::Own(own)) => own,
                    Hold::Imported(Reads::Undecided) if !self.scopes.is_empty() => {
                        self.read_import(identifier.plain(), slot, environment)
                    }
                    Hold::Own | Hold::Fixed | Hold::Imported(Reads::Direct | Reads::Undecided) => {
                        slot
                    }
                };
                return Ok(VarRef::Global(self.global(slot)));
            }
            Denotation::Unbound {
                location: Some(slot),
                ..
            } => return Ok(VarRef::Global(self.global(slot))),
            Denotation::Unbound {
                name,
                environment,
                location: None,
            } => {
                let own = environment == self.environment;
                let effects = &mut self.effects;
                let slot = self
                    .heap
                    .environment_mut(environment, |environment, locations| {
                        if own {
                            effects.reference(environment, name, locations)
                        } else {
                            environment.reference(name, locations)
                        }
                    });
                return Ok(VarRef::Global(self.global(slot)));
            }
            Denotation::Top {
                binding:
                    environment::Binding::Macro(_)
                    | environment::Binding::Core(_)
                    | environment::Binding::Auxiliary(_),
                ..
            }
            | Denotation::Keyword { .. } => {
                return Err(Error::keyword_as_variable(
                    identifier.plain(),
                    self.at(span),
                ));
            }
        };
        let own = self.bindings[binding.0 as usize].lambda;
        // Scopes nest lambdas outward, so the ones in other lambdas are the
        // innermost, and the scopes that share one lambda's frame are
        // consecutive, from its first.
        let mut end = self.scopes.len();
        while end > depth + 1 {
            let Scope { lambda, first, .. } = self.scopes[end - 1];
            if lambda == own {
                break;
            }
            // A lambda that already captures the binding has every lambda
            // between it and the binding's own capturing it too.
            let captures = &mut self.lambdas[lambda.0 as usize].captures;
            let next = CaptureIndex::new(index(captures.len()));
            let Entry::Vacant(entry) = captures.entry(binding) else {
                break;
            };
            entry.insert(Capture {
                index: next,
                pending: false,
            });
            end = first;
        }
        self.bindings[binding.0 as usize].references += 1;
        Ok(VarRef::Local(binding))
    }

    /// The location the procedures of `environment` read the variable at
    /// `import` at, which `name` imports there and this reference is the
    /// first of them to read. Only the form's own environment has such an
    /// import: a name of another is a library macro's, and no library is an
    /// interaction environment.
    fn read_import(
        &mut self,
        name: Symbol,
        import: GlobalSlot,
        environment: EnvironmentHandle,
    ) -> GlobalSlot {
        assert!(
            environment == self.environment,
            "an import no procedure read is the form's environment's"
        );
        let effects = &mut self.effects;
        self.heap.environment_mut(environment, |_, locations| {
            effects.read(name, import, locations)
        })
    }

    /// The global at `slot`, which a reference or a definition resolved to.
    pub(super) fn global(&mut self, slot: GlobalSlot) -> GlobalSlot {
        #[cfg(test)]
        {
            self.top.stats.resolutions += 1;
        }
        slot
    }

    /// The hidden variable the inserted identifier `identifier` names
    /// through its chain of names: the one the first identifier on it that
    /// a top-level definition bound is bound to, `None` when that is a
    /// keyword or no such definition was made.
    pub(super) fn hidden_variable(&self, identifier: &Identifier) -> Option<GlobalSlot> {
        let last = self.hidden_chain(identifier).last()?;
        match self
            .hidden_in(last.sight.environment, last.identifier)?
            .binding
        {
            environment::Binding::Variable(slot) => Some(slot),
            environment::Binding::Macro(_)
            | environment::Binding::Core(_)
            | environment::Binding::Auxiliary(_) => None,
        }
    }

    /// The inserted identifiers [`Expander::denote`] passes through from
    /// `identifier` to reach a top-level meaning, in order, up to the first
    /// one a top-level definition bound, each with the environment it is
    /// looked up in.
    pub(super) fn hidden_chain<'i>(
        &'i self,
        identifier: &'i Identifier,
    ) -> impl Iterator<Item = Link<'i>> {
        let mut open = true;
        links(identifier, self.here()).take_while(move |link| {
            let reached = open && matches!(link.identifier, Identifier::Alias(_));
            open = self
                .hidden_in(link.sight.environment, link.identifier)
                .is_none();
            reached
        })
    }
}
