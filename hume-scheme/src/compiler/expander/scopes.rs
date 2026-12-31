//! The open scopes, and what each binds.

use std::iter;
use std::rc::Rc;

use rustc_hash::FxHashMap;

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
    first: usize,
    /// The parameters, then the variables the body defines.
    names: Vec<Identifier>,
    /// The variables the body defines, for a scope that shares its frame,
    /// and `None` for a clause, whose [`ClauseAst::defined`] lists them.
    pub(super) shared: Option<Vec<BindingId>>,
    /// The keywords the scope binds, each with the form that binds it.
    keywords: Vec<(Identifier, Site)>,
    /// The index among the body's variable definitions of the one whose
    /// init is being expanded, or their count once the body's expressions
    /// are. `None` while the body is scanned.
    init: Option<usize>,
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

/// The open scopes, innermost last: one per open clause, and one per open
/// scope that shares a clause's frame.
#[derive(Default)]
pub(super) struct Scopes {
    open: Vec<Scope>,
    /// For each identifier an open scope binds, the index in `open` of
    /// each such scope with its binding of the identifier, innermost last;
    /// a body's definition comes after the parameter or the keyword it
    /// shadows. An identifier no open scope binds has no entry or an empty
    /// one.
    shadows: FxHashMap<Identifier, Vec<(usize, LocalBinding)>>,
}

impl Scopes {
    /// How many scopes are open.
    pub(super) fn len(&self) -> usize {
        self.open.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    /// The lambda whose frame code in the innermost scope runs in.
    pub(super) fn lambda(&self) -> LambdaId {
        self.open
            .last()
            .map_or(LambdaId::TOP_LEVEL, |scope| scope.lambda)
    }

    /// Each lambda, innermost first, whose frame a scope inside the one at
    /// `depth` is in.
    pub(super) fn lambdas_inside(&self, depth: usize) -> impl Iterator<Item = LambdaId> + '_ {
        let mut end = self.open.len();
        iter::from_fn(move || {
            if end <= depth + 1 {
                return None;
            }
            // The scopes that share one lambda's frame are consecutive, from
            // its first.
            let scope = &self.open[end - 1];
            end = scope.first;
            Some(scope.lambda)
        })
    }

    /// What the innermost of the first `visible` scopes that binds
    /// `identifier` binds it to, with that scope's index, if one does.
    pub(super) fn get(
        &self,
        identifier: &Identifier,
        visible: usize,
    ) -> Option<&(usize, LocalBinding)> {
        let bindings = self.shadows.get(identifier)?;
        // Entries are sorted by scope, so those in sight are a prefix, and
        // every entry is in sight when the last one is.
        let in_sight = match bindings.last() {
            Some(&(scope, _)) if scope < visible => bindings.len(),
            _ => bindings.partition_point(|&(scope, _)| scope < visible),
        };
        bindings[..in_sight].last()
    }

    /// The keywords the scope at `depth` binds, each with the form that
    /// binds it, in order.
    pub(super) fn keywords(&self, depth: usize) -> &[(Identifier, Site)] {
        &self.open[depth].keywords
    }

    /// Whether a keyword the scope at `depth` binds, whose definition comes
    /// after `group_index` of the body's variable definitions, is defined
    /// after the definition whose init is being expanded.
    pub(super) fn defines_later(&self, depth: usize, group_index: usize) -> bool {
        self.open[depth].init.is_some_and(|init| group_index > init)
    }

    /// Opens the scope of a clause of `lambda`, which has `parameters`
    /// parameters.
    fn open_clause(&mut self, lambda: LambdaId, parameters: usize) {
        self.open.push(Scope {
            lambda,
            first: self.open.len(),
            names: Vec::with_capacity(parameters),
            shared: None,
            keywords: Vec::new(),
            init: None,
        });
    }

    /// Opens a scope that shares the frame of the clause it is in.
    pub(super) fn open_shared(&mut self) {
        let (lambda, first) = self.open.last().map_or((LambdaId::TOP_LEVEL, 0), |scope| {
            (scope.lambda, scope.first)
        });
        self.open.push(Scope {
            lambda,
            first,
            names: Vec::new(),
            shared: Some(Vec::new()),
            keywords: Vec::new(),
            init: None,
        });
    }

    /// Closes the innermost scope: what it binds is out of sight.
    pub(super) fn close(&mut self) -> Scope {
        let scope = self.open.pop().expect("a scope's end closes it");
        let keywords = scope.keywords.iter().map(|(keyword, _)| keyword);
        for name in scope.names.iter().chain(keywords) {
            self.shadows
                .get_mut(name)
                .expect("an identifier an open scope binds has its bindings")
                .pop();
        }
        scope
    }

    fn innermost(&mut self) -> &mut Scope {
        self.open.last_mut().expect("a scope is open")
    }

    /// Whether the innermost scope binds `name`.
    fn innermost_binds(&self, name: &Identifier) -> bool {
        let innermost = self.shadows.get(name).and_then(|bindings| bindings.last());
        innermost.is_some_and(|&(scope, _)| scope + 1 == self.open.len())
    }

    /// Binds `name` to `binding` in the innermost scope.
    fn bind_variable(&mut self, name: &Identifier, binding: BindingId) {
        self.innermost().names.push(name.clone());
        self.shadow(name.clone(), LocalBinding::Variable(binding));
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
        self.innermost()
            .keywords
            .push((keyword.clone(), site.clone()));
        self.shadow(
            keyword,
            LocalBinding::Keyword {
                transformer,
                group_index,
            },
        );
    }

    /// Adds `local`, the innermost scope's binding of `name`, to `shadows`.
    fn shadow(&mut self, name: Identifier, local: LocalBinding) {
        let depth = self.open.len() - 1;
        self.shadows.entry(name).or_default().push((depth, local));
    }

    /// Notes that the scan of the innermost scope's body is over: the init
    /// expanded next is its first definition's.
    pub(super) fn start_inits(&mut self) {
        self.innermost().init = Some(0);
    }

    /// Notes that the node of a definition of the innermost scope's body is
    /// being built, once its init is expanded: the init expanded next is the
    /// next definition's.
    pub(super) fn end_init(&mut self) {
        let scope = self.innermost();
        scope.init = scope.init.map(|init| init + 1);
    }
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
        self.scopes.open_clause(lambda, names.len());
        let parameters = self.bind_parameters(site, &names)?;
        self.lambdas[lambda.0 as usize].clause().parameters = parameters;
        self.tasks.push(Task::EndClause {
            results: self.results.len(),
        });
        Ok(())
    }

    /// Binds `names`, the formals of the form at `site`, as the parameters
    /// of the innermost scope, in order.
    pub(super) fn bind_parameters(
        &mut self,
        site: &Site,
        names: &[Identifier],
    ) -> Result<Vec<BindingId>, Error> {
        let mut parameters = Vec::with_capacity(names.len());
        for name in names {
            // §4.1.4: "It is an error for a ⟨variable⟩ to appear more than
            // once in ⟨formals⟩."
            if self.scopes.innermost_binds(name) {
                return Err(self.duplicate_variable(name, site));
            }
            parameters.push(self.bind_variable(name));
        }
        Ok(parameters)
    }

    /// Binds `name` in the innermost scope to a new variable of its clause.
    fn bind_variable(&mut self, name: &Identifier) -> BindingId {
        let binding = BindingId(index(self.bindings.len()));
        self.bindings.push(Variable {
            lambda: self.scopes.lambda(),
            name: name.plain(),
            set: false,
            references: 0,
        });
        self.scopes.bind_variable(name, binding);
        binding
    }

    /// Binds `variable`, which a body defines, as a new variable of the
    /// innermost scope. A parameter or a keyword of the same name is
    /// shadowed for the whole body. R7RS §5.3.2: "⟨variable⟩ is bound
    /// rather than assigned, and the region of the binding is the entire
    /// ⟨body⟩".
    pub(super) fn define_local(&mut self, variable: &Identifier) -> BindingId {
        let binding = self.bind_variable(variable);
        let scope = self.scopes.innermost();
        let defined = match &mut scope.shared {
            Some(defined) => defined,
            None => &mut self.lambdas[scope.lambda.0 as usize].clause().defined,
        };
        defined.push(binding);
        binding
    }
}
