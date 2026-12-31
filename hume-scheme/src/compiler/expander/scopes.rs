//! The open scopes, and what each binds.

use std::rc::Rc;

use super::site::Site;
use super::stx::Identifier;
use super::syntax_rules::Macro;
use super::{BindingId, ClauseAst, Expander, LambdaId, Task, Variable};
use crate::code::FormalsShape;
use crate::compiler::index;
use crate::error::Error;

/// The variables and the macros of one open clause, or of one scope that
/// shares the frame of the clause it is in.
pub(super) struct Scope {
    /// The lambda whose frame holds its variables.
    pub(super) lambda: LambdaId,
    /// The index among the open scopes of the first that shares its frame:
    /// the scope of its lambda's open clause, or the first at the top level.
    pub(super) first: usize,
    /// The parameters, then the variables the body defines.
    pub(super) names: Vec<Identifier>,
    /// The variables the body defines, for a scope that shares its frame,
    /// and `None` for a clause, whose [`ClauseAst::defined`] lists them.
    pub(super) shared: Option<Vec<BindingId>>,
    /// The keywords the scope binds, each with the form that binds it.
    pub(super) keywords: Vec<(Identifier, Site)>,
    /// The index among the body's variable definitions of the one whose
    /// init is being expanded, or their count once the body's expressions
    /// are. `None` while the body is scanned.
    pub(super) init: Option<usize>,
}

/// What an open scope binds an identifier to.
pub(super) enum LocalBinding {
    Variable(BindingId),
    /// A macro a syntax definition of the scope's body, or the
    /// `let-syntax` or `letrec-syntax` of the scope, binds. `group_index`
    /// is how many of the body's variable definitions come before the
    /// keyword's definition.
    Keyword {
        transformer: Rc<Macro>,
        group_index: usize,
    },
}

impl Expander<'_> {
    /// Adds a clause to `lambda`, the form at `site`, whose formals have
    /// the shape `shape` and the variables `names`, and opens its scope,
    /// which binds them.
    pub(super) fn open_clause(
        &mut self,
        site: &Site,
        lambda: LambdaId,
        shape: FormalsShape,
        names: Vec<Identifier>,
    ) -> Result<(), Error> {
        self.lambdas[lambda.0 as usize].clauses.add(ClauseAst {
            shape,
            ..ClauseAst::default()
        });
        self.scopes.push(Scope {
            lambda,
            first: self.scopes.len(),
            names: Vec::with_capacity(names.len()),
            shared: None,
            keywords: Vec::new(),
            init: None,
        });
        let parameters = self.bind_parameters(site, &names)?;
        self.lambdas[lambda.0 as usize].clause().parameters = parameters;
        self.tasks.push(Task::EndClause {
            results: self.results.len(),
        });
        Ok(())
    }

    /// Opens a scope that shares the frame of the clause it is in.
    pub(super) fn open_scope(&mut self) {
        let (lambda, first) = self
            .scopes
            .last()
            .map_or((LambdaId::TOP_LEVEL, 0), |scope| {
                (scope.lambda, scope.first)
            });
        self.scopes.push(Scope {
            lambda,
            first,
            names: Vec::new(),
            shared: Some(Vec::new()),
            keywords: Vec::new(),
            init: None,
        });
    }

    /// Binds `names`, the formals of the form at `site`, as the parameters
    /// of the innermost scope, in order.
    pub(super) fn bind_parameters(
        &mut self,
        site: &Site,
        names: &[Identifier],
    ) -> Result<Vec<BindingId>, Error> {
        let depth = self.scopes.len() - 1;
        let mut parameters = Vec::with_capacity(names.len());
        for name in names {
            // §4.1.4: "It is an error for a ⟨variable⟩ to appear more than
            // once in ⟨formals⟩."
            let innermost = self.shadows.get(name).and_then(|bindings| bindings.last());
            if innermost.is_some_and(|&(scope, _)| scope == depth) {
                return Err(self.duplicate_variable(name, site));
            }
            parameters.push(self.bind_variable(name));
        }
        Ok(parameters)
    }

    /// Binds `name` in the innermost scope to a new variable of its clause.
    fn bind_variable(&mut self, name: &Identifier) -> BindingId {
        let binding = BindingId(index(self.bindings.len()));
        let depth = self.scopes.len() - 1;
        let scope = &mut self.scopes[depth];
        self.bindings.push(Variable {
            lambda: scope.lambda,
            name: name.plain(),
            set: false,
            references: 0,
        });
        scope.names.push(name.clone());
        self.shadows
            .entry(name.clone())
            .or_default()
            .push((depth, LocalBinding::Variable(binding)));
        binding
    }

    /// Binds `keyword` to `transformer` in the innermost scope, for the
    /// form at `site`, after `group_index` of its body's variable
    /// definitions.
    pub(super) fn bind_keyword(
        &mut self,
        keyword: Identifier,
        transformer: Rc<Macro>,
        group_index: usize,
        site: &Site,
    ) {
        let depth = self.scopes.len() - 1;
        self.shadows.entry(keyword.clone()).or_default().push((
            depth,
            LocalBinding::Keyword {
                transformer,
                group_index,
            },
        ));
        self.scopes[depth].keywords.push((keyword, site.clone()));
    }

    /// Binds `variable`, which a body defines, as a new variable of the
    /// innermost scope. A parameter or a keyword of the same name is
    /// shadowed for the whole body. R7RS §5.3.2: "⟨variable⟩ is bound
    /// rather than assigned, and the region of the binding is the entire
    /// ⟨body⟩".
    pub(super) fn define_local(&mut self, variable: &Identifier) -> BindingId {
        let binding = self.bind_variable(variable);
        let scope = self.scopes.last_mut().expect("a body is in an open scope");
        let defined = match &mut scope.shared {
            Some(defined) => defined,
            None => &mut self.lambdas[scope.lambda.0 as usize].clause().defined,
        };
        defined.push(binding);
        binding
    }

    /// Notes that the node of a body's definition is being built, in its
    /// body's scope, once its init is expanded: the init expanded next is
    /// the next definition's.
    pub(super) fn defined_local(&mut self) {
        let scope = self
            .scopes
            .last_mut()
            .expect("a body's definition is built in its body's scope");
        scope.init = scope.init.map(|init| init + 1);
    }

    /// Closes the innermost scope: what it binds is out of sight.
    pub(super) fn close_scope(&mut self) -> Scope {
        let scope = self.scopes.pop().expect("a scope's end closes it");
        let keywords = scope.keywords.iter().map(|(keyword, _)| keyword);
        for name in scope.names.iter().chain(keywords) {
            self.shadows
                .get_mut(name)
                .expect("an identifier an open scope binds has its bindings")
                .pop();
        }
        scope
    }
}
