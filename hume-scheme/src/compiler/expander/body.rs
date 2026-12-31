//! Bodies: the scan that finds a body's definitions and queues its inits and
//! expressions.
//!
//! A body's leading definitions are variables of its scope, after the
//! scope's parameters, bound before any of its inits or expressions is
//! expanded. Code reads and assigns such a variable through checked
//! instructions when code can reach it before its definition has run, which
//! the definitions pass decides once the form is expanded. A body
//! definition binds in the body's own scope, so a keyword only an enclosing
//! form depends on may be defined there, but not one the body's own scan
//! read to find its definitions. A body's syntax definition binds a macro
//! in that scope for the forms after it, and the init of a definition
//! before it may not use it. A `define-values` is one definition of all its
//! variables, with one init.

use std::collections::VecDeque;
use std::rc::Rc;

use rustc_hash::FxHashSet;

use super::build::{Defined, Shape};
use super::core::Core;
use super::open_path::Entered;
use super::site::{Expanding, Head, Site};
use super::stx::{Element, Identifier, Stx};
use super::{Expander, Task};
use crate::error::{Error, Span};

/// What a body's scan reads next: a form, or the end of the forms that
/// stand for a form it consumed.
enum Pending {
    Form(BodyForm),
    Close(Entered),
}

/// What the scan of a body does with a form that it consumes: read it as
/// a definition, or put the form it stands for, `S`, in its place. Before
/// the form is opened `S` is how it expands, after it is what it expanded
/// to.
enum BodyRole<S> {
    Definition(Definition),
    /// A macro use or a derived form that splices.
    Splice(S),
}

/// A form the scan of a body reads as a definition.
#[derive(Clone, Copy)]
enum Definition {
    Define,
    DefineValues,
    DefineSyntax,
    /// A `begin`, whose forms take its place.
    Begin,
}

/// What the body scan does with a form headed by a keyword that is
/// `head`, when it is a form the scan consumes: a definition, a `begin`, a
/// macro use, or a derived form that splices.
fn body_role(head: &Head) -> Option<BodyRole<Expanding>> {
    let definition = match head {
        Head::Core(Core::Define) => Definition::Define,
        Head::Core(Core::DefineValues) => Definition::DefineValues,
        Head::Core(Core::DefineSyntax) => Definition::DefineSyntax,
        Head::Core(Core::Begin) => Definition::Begin,
        head if head.splices() => return head.expanding().map(BodyRole::Splice),
        Head::Core(_) | Head::Macro(..) | Head::Application => return None,
    };
    Some(BodyRole::Definition(definition))
}

/// A form of a body, under the span and the origin of the innermost form
/// around it: the clause's own, or those of the `begin` that splices it.
struct BodyForm {
    element: Element,
    span: Option<Span>,
    origin: Option<Rc<Site>>,
}

/// What a body's scan found so far that its definitions are checked
/// against.
#[derive(Default)]
struct Group {
    /// The keyword of every form the scan consumed. R7RS §5.4: "it is an
    /// error for an internal definition to define an identifier whose
    /// binding has to be known in order to determine the boundary between
    /// the internal definitions and the expressions of the body it belongs
    /// to."
    used: FxHashSet<Identifier>,
    /// Every identifier the body defines.
    defined: FxHashSet<Identifier>,
}

impl Expander<'_> {
    /// Scans `body`, the body of the lambda, `let-syntax` or
    /// `letrec-syntax` at `site`, whose scope is the innermost: its leading
    /// definitions bind variables and macros of that scope, and the
    /// expansion of the variables' inits, then of the expressions after
    /// them, is queued. R7RS §4.1.4: a body that "contains definitions,
    /// represents a letrec* form". §5.3.2: "Note that such a body might not
    /// be apparent until after expansion of other syntax", and "the region
    /// of the binding is the entire ⟨body⟩", so every definition is bound
    /// before any init or expression is expanded.
    pub(super) fn body(&mut self, site: &Site, body: &Stx) -> Result<(), Error> {
        let mut pending: VecDeque<Pending> = body
            .spine(self.heap)
            .map(|element| {
                Pending::Form(BodyForm {
                    element,
                    span: site.span.clone(),
                    origin: site.origin.clone(),
                })
            })
            .collect();
        // The tasks of the inits, then those of the expressions, each in the
        // order they run. A form the scan consumed is on the open path while
        // each init and expression that stands for it expands.
        let (mut inits, mut expressions) = (Vec::new(), Vec::new());
        let mut group = Group::default();
        let mut variable_definitions = 0;
        let mut scanning = true;
        while let Some(next) = pending.pop_front() {
            let form = match next {
                Pending::Form(form) => form,
                Pending::Close(entered) => {
                    self.path.leave(self.heap, &entered);
                    inits.push(Task::Leave(entered.clone()));
                    expressions.push(Task::Leave(entered));
                    continue;
                }
            };
            let consumed = match form.element.stx.car(self.heap) {
                Some(head) if scanning => self
                    .keyword(&head)?
                    .and_then(|(keyword, head)| Some((body_role(&head)?, keyword, head))),
                _ => None,
            };
            let Some((role, keyword, head)) = consumed else {
                scanning = false;
                expressions.push(Task::Form {
                    stx: form.element.stx,
                    span: form.span,
                    definitions: false,
                    holder: form.element.holder,
                    origin: form.origin,
                });
                continue;
            };
            let holder = form.element.holder;
            if let Some(holder) = holder {
                self.path.hold(holder);
            }
            let headed = Some((keyword.clone(), head));
            let (definition, opened) =
                self.site_headed(form.element.stx, headed, form.span, form.origin)?;
            let (entered, role) = match role {
                BodyRole::Splice(expanding) => {
                    let (entered, expanded) = self.expand(expanding, &definition, opened)?;
                    (entered, BodyRole::Splice(expanded))
                }
                BodyRole::Definition(kind) => {
                    let (entered, _) = self.enter_form(&definition, opened)?;
                    (entered, BodyRole::Definition(kind))
                }
            };
            // The form leaves the open path once the scan has read the forms
            // that stand for it, which the arms below put before its close.
            if let Some(entered) = entered {
                for tasks in [&mut inits, &mut expressions] {
                    tasks.push(Task::Enter {
                        entered: entered.clone(),
                        holder,
                    });
                }
                pending.push_front(Pending::Close(entered));
            }
            group.used.insert(keyword);
            match role {
                // What a macro use, `include`, `include-ci`, `cond-expand` or
                // `define-record-type` expands to, which may be definitions,
                // takes its place in the body.
                BodyRole::Splice(expanded) => {
                    pending.push_front(Pending::Form(BodyForm {
                        element: Element {
                            stx: expanded,
                            holder: None,
                        },
                        span: definition.span.clone(),
                        origin: definition.expansion_origin(),
                    }));
                }
                // §5.3.2: "(begin ⟨definition1⟩ ...) is equivalent to the
                // sequence of definitions that form the body of the begin".
                BodyRole::Definition(Definition::Begin) => {
                    let spliced: Vec<Element> = definition.form.spine(self.heap).skip(1).collect();
                    for element in spliced.into_iter().rev() {
                        pending.push_front(Pending::Form(BodyForm {
                            element,
                            span: definition.span.clone(),
                            origin: definition.origin.clone(),
                        }));
                    }
                }
                BodyRole::Definition(Definition::Define) => {
                    let (variable, init) = self.define_parts(&definition)?;
                    self.admit(&mut group, &variable, &definition)?;
                    let shape = Shape::DefineLocal(self.define_local(&variable));
                    inits.extend(Self::define_tasks(&definition, shape, init));
                    variable_definitions += 1;
                }
                // §5.3.3: define-values "creates multiple definitions from a
                // single expression", so its variables are bound as one
                // definition with one init.
                BodyRole::Definition(Definition::DefineValues) => {
                    let parts = self.define_values_parts(&definition)?;
                    let mut defined = Vec::with_capacity(parts.variables.len());
                    for variable in &parts.variables {
                        self.admit(&mut group, variable, &definition)?;
                        defined.push(self.define_local(variable));
                    }
                    let shape = Shape::DefineValues {
                        defined: Defined::Local(defined),
                        shape: parts.shape,
                        formals: parts.formals,
                    };
                    inits.extend(Self::define_tasks(&definition, shape, parts.init));
                    variable_definitions += 1;
                }
                // §5.4: syntax definitions "can appear at the outermost
                // level or nested within a body". A keyword applies to the
                // forms after its definition.
                BodyRole::Definition(Definition::DefineSyntax) => {
                    let (keyword, spec) = self.define_syntax_parts(&definition)?;
                    self.admit(&mut group, &keyword, &definition)?;
                    let transformer = Rc::new(self.transformer(&definition, spec)?);
                    self.scopes.bind_keyword(
                        keyword,
                        transformer,
                        variable_definitions,
                        &definition,
                    );
                }
            }
        }
        self.scopes.start_inits();
        // §7.1.3: "⟨body⟩ −→ ⟨definition⟩* ⟨sequence⟩", and a sequence
        // holds at least one expression.
        if scanning {
            return Err(self.malformed(site));
        }
        self.tasks.extend(expressions.into_iter().rev());
        self.tasks.extend(inits.into_iter().rev());
        Ok(())
    }

    /// Raises unless the body definition at `site`, of a body whose scan
    /// found `group` so far, may define `identifier`, then counts it among
    /// the body's definitions. R7RS §5.3.2: "It is an error to define the
    /// same identifier more than once in the same ⟨body⟩."
    fn admit(
        &mut self,
        group: &mut Group,
        identifier: &Identifier,
        site: &Site,
    ) -> Result<(), Error> {
        if group.used.contains(identifier) {
            return Err(self.keyword_defined_in_use(identifier, site));
        }
        if !group.defined.insert(identifier.clone()) {
            return Err(self.duplicate_variable(identifier, site));
        }
        Ok(())
    }
}
