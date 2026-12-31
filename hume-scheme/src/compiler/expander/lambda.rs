//! Lambdas, and the scopes that share the frame of the lambda they are in.
//!
//! A lambda applied where it stands, to as many operands as its proper
//! formals take, is no procedure: its formals and its body's definitions
//! are bound in a scope that shares the frame it runs in. So are the
//! keywords of a `let-syntax` or `letrec-syntax`, whose body is a body of
//! its own.
//!
//! Each lambda lists the outer bindings its body reaches,
//! directly or through a lambda inside it: a binding of lambda `O` that
//! lambda `L` reaches is a capture of `L` and of every lambda between `L`
//! and `O`. So the frame that makes a closure holds each of the closure's
//! captures in a variable or a capture of its own. A captured binding that
//! a `set!` assigns, or that code can read before its definition runs, is
//! boxed, so every closure and the frame share it; both facts are final
//! only once the whole form is expanded.

use std::rc::Rc;

use super::build::Shape;
use super::core::Core;
use super::lookup::Denotation;
use super::site::{Head, Site};
use super::stx::{Element, Identifier, Stx};
use super::{
    BindingId, ClauseAst, Expander, Lambda, LambdaClauses, LambdaId, NodeKind, Task, derived,
    environment,
};
use crate::code::FormalsShape;
use crate::compiler::index;
use crate::error::{Error, Span};
use crate::heap::Heap;

/// The `lambda` an application applies to as many operands as its proper
/// formals take, read when the application is.
pub(super) struct DirectLambda {
    pub(super) operator: Element,
    /// The operator's head, which denotes `lambda`.
    pub(super) keyword: Identifier,
    pub(super) formals: Vec<Identifier>,
    pub(super) body: Stx,
}

/// The shape and the variables, in order, of `formals`, `None` unless they
/// are made of identifiers alone. §4.1.4: "(⟨variable1⟩ ...)", "⟨variable⟩"
/// or "(⟨variable1⟩ ... ⟨variablen⟩ . ⟨variablen+1⟩)", where the last
/// variable "is bound to a newly allocated list of the remaining
/// arguments".
pub(super) fn identifier_formals(
    heap: &Heap,
    formals: &Stx,
) -> Option<(FormalsShape, Vec<Identifier>)> {
    let mut spine = formals.spine(heap);
    let mut names: Vec<Identifier> = spine
        .by_ref()
        .map(|element| element.stx.identifier().cloned())
        .collect::<Option<_>>()?;
    let rest = spine.acyclic_rest()?;
    let required = names.len();
    let rest = if rest.is_empty_list() {
        false
    } else {
        names.push(rest.identifier()?.clone());
        true
    };
    Some((FormalsShape { required, rest }, names))
}

impl Expander<'_> {
    /// Adds a lambda whose clauses start as `clauses`, which expanding its
    /// clauses fills, and queues the build of its node, for the form at
    /// `site`.
    pub(super) fn lambda(&mut self, site: &Site, clauses: LambdaClauses) -> LambdaId {
        let id = LambdaId(index(self.lambdas.len()));
        let parent = self
            .scopes
            .last()
            .map_or(LambdaId::TOP_LEVEL, |scope| scope.lambda);
        self.lambdas.push(Lambda {
            parent: Some(parent),
            clauses,
            ..Lambda::default()
        });
        self.tasks.push(Task::Build {
            span: site.span.clone(),
            shape: Shape::Lambda(id),
        });
        id
    }

    /// Expands `clause`, an element of the `case-lambda` at `site`.
    pub(super) fn case_clause(
        &mut self,
        site: Site,
        lambda: LambdaId,
        clause: Element,
    ) -> Result<(), Error> {
        if let Some(holder) = clause.holder {
            self.path.insert(holder.into());
        }
        match self.enter(&clause.stx, None) {
            Some((Some(length), entered)) if length >= 2 => self.tasks.push(Task::Leave(entered)),
            _ => return Err(self.malformed(&site)),
        }
        let formals = clause.stx.car(self.heap).expect("a clause has formals");
        let (shape, names) = self.formals(&site, &formals)?;
        let body = clause.stx.cdr(self.heap).expect("a clause has a body");
        self.parsed_clause(&site, lambda, shape, names, &body)
    }

    /// Adds the lambda at `site`, whose formals `formals` are extended and
    /// whose body is `body`, and scans its body in a scope that binds the
    /// slots of its formals.
    pub(super) fn extended_lambda(
        &mut self,
        site: &Site,
        formals: &Stx,
        body: &Stx,
    ) -> Result<(), Error> {
        let extended = derived::extended_lambda(self, site, formals, body)?;
        let shape = extended.formals.shape();
        let clauses = LambdaClauses::Extended {
            clause: ClauseAst::default(),
            formals: extended.formals,
        };
        let lambda = self.lambda(site, clauses);
        self.open_clause(site, lambda, shape, extended.parameters)?;
        match extended.scope {
            // The `let*` stands for the form the user wrote.
            Some(scope) => {
                let site = Site {
                    origin: Some(site.written()),
                    ..site.clone()
                };
                self.body(&site, &Stx::proper(vec![scope]))
            }
            None => self.body(site, body),
        }
    }

    /// Adds a clause to `lambda`, the form at `site`, whose formals have
    /// the shape `shape` and the variables `names` and whose body is
    /// `body`, and scans the body in a scope that binds its parameters.
    pub(super) fn parsed_clause(
        &mut self,
        site: &Site,
        lambda: LambdaId,
        shape: FormalsShape,
        names: Vec<Identifier>,
        body: &Stx,
    ) -> Result<(), Error> {
        self.open_clause(site, lambda, shape, names)?;
        self.body(site, body)
    }

    /// The shape and the variables, in order, of `formals`, the formals of
    /// the form at `site`, as [`identifier_formals`] reads them. Raises
    /// `malformed` when they are not.
    pub(super) fn formals(
        &mut self,
        site: &Site,
        formals: &Stx,
    ) -> Result<(FormalsShape, Vec<Identifier>), Error> {
        identifier_formals(self.heap, formals).ok_or_else(|| self.malformed(site))
    }

    /// The operator of the application at `site`, which passes `operands`
    /// arguments, when it is a `lambda` whose proper formals take that many.
    pub(super) fn direct_lambda(&self, site: &Site, operands: usize) -> Option<DirectLambda> {
        let heap = &*self.heap;
        let operator = site.form.spine(heap).next()?;
        let keyword = operator.stx.car(heap)?.identifier()?.clone();
        let lambda = self.denote_here(&keyword);
        if !matches!(
            lambda,
            Denotation::Top {
                binding: environment::Binding::Core(Core::Lambda),
                ..
            }
        ) {
            return None;
        }
        let clause = operator.stx.cdr(heap)?;
        let body = clause.cdr(heap)?;
        body.car(heap)?;
        let (shape, formals) = identifier_formals(heap, &clause.car(heap)?)?;
        let takes_operands = FormalsShape {
            required: operands,
            rest: false,
        };
        (shape == takes_operands).then_some(DirectLambda {
            operator,
            keyword,
            formals,
            body,
        })
    }

    /// Expands the body of `direct`, the `lambda` the application at `site`
    /// applies to its `operands`, in a scope that shares the frame it is in
    /// and binds its formals to their values.
    pub(super) fn scope(
        &mut self,
        site: &Site,
        direct: DirectLambda,
        operands: usize,
    ) -> Result<(), Error> {
        let DirectLambda {
            operator,
            keyword,
            formals,
            body,
        } = direct;
        if let Some(holder) = operator.holder {
            self.path.insert(holder.into());
        }
        let headed = Some((keyword, Head::Core(Core::Lambda)));
        let (lambda, keyword) =
            self.site_headed(operator.stx, headed, site.span.clone(), site.origin.clone())?;
        let (entered, _) = self.enter_form(&lambda, keyword)?;
        self.tasks.extend(entered.map(Task::Leave));
        self.open_scope();
        let parameters = self.bind_parameters(&lambda, &formals)?;
        self.tasks.push(Task::EndScope {
            span: site.span.clone(),
            results: self.results.len(),
            operands,
            parameters,
        });
        self.body(&lambda, &body)
    }

    /// Expands the `let-syntax` or `letrec-syntax` at `site`, whose
    /// bindings are `bindings`, in a scope that shares the frame it is in
    /// and binds the keywords, so its body is a body of its own in the
    /// form's tail position. R7RS §4.3.1: "⟨Bindings⟩ has
    /// the form ((⟨keyword⟩ ⟨transformer spec⟩) ...)", and "It is an error
    /// for a ⟨keyword⟩ to appear more than once in the list of keywords
    /// being bound". In `let-syntax` "Each binding of a ⟨keyword⟩ has
    /// ⟨body⟩ as its region", so the specs are where the form is, and in
    /// `letrec-syntax` "Each binding of a ⟨keyword⟩ has the ⟨transformer
    /// spec⟩s as well as the ⟨body⟩ within its region", so they are in the
    /// form's own scope. §5.3.2 counts the body of both among the bodies
    /// whose definitions are local to it.
    pub(super) fn let_syntax(
        &mut self,
        site: &Site,
        bindings: &Stx,
        body: &Stx,
    ) -> Result<(), Error> {
        let bindings = derived::distinct_bindings(self, site, bindings)?;
        let recursive = matches!(site.head, Head::Core(Core::LetrecSyntax));
        if recursive {
            self.open_scope();
        }
        let mut transformers = Vec::with_capacity(bindings.len());
        for (keyword, spec) in bindings {
            transformers.push((keyword, Rc::new(self.transformer(site, spec)?)));
        }
        if !recursive {
            self.open_scope();
        }
        for (keyword, transformer) in transformers {
            self.bind_keyword(keyword, transformer, 0, site);
        }
        self.tasks.push(Task::EndScope {
            span: site.span.clone(),
            results: self.results.len(),
            operands: 0,
            parameters: Vec::new(),
        });
        self.body(site, body)
    }

    /// Closes the innermost scope, whose body is the nodes above the first
    /// `results` of the result stack.
    pub(super) fn end_clause(&mut self, results: usize) {
        let scope = self.close_scope();
        let body = self.results.split_off(results);
        self.lambdas[scope.lambda.0 as usize].clause().body = body;
    }

    /// Closes the innermost scope, one that shares its frame, and builds
    /// its node at `span`: its body is the nodes above the first `results`
    /// of the result stack, and the `operands` nodes below them are the
    /// values of `parameters`.
    pub(super) fn end_scope(
        &mut self,
        span: Option<Span>,
        results: usize,
        operands: usize,
        parameters: Vec<BindingId>,
    ) {
        let scope = self.close_scope();
        let body = self.results.split_off(results);
        let inits = self.pop_many(operands);
        let defined = scope
            .shared
            .expect("a scope's end closes a scope that shares its frame");
        self.push(
            NodeKind::Scope {
                parameters,
                defined,
                inits,
                body,
            },
            span,
        );
    }
}
