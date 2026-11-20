//! Analysis: turns one top-level form, as the reader read it, into an
//! [`Ast`] whose variables are resolved: a global reference to its slot, a
//! local one to its [`Binding`].
//!
//! The walk keeps its pending work on a task stack and the nodes it has
//! built on a result stack, so a form nested to any depth is analysed in
//! constant Rust stack. A list form's children are analysed before its own
//! node is built, from the nodes they leave on the result stack.
//!
//! One lookup, [`Analyser::denotation`], decides what a symbol denotes,
//! whether it heads a list or stands as an expression: the parameter of the
//! innermost open clause that binds it, else the core form whose keyword it
//! is, else a global. R7RS §4.3: "local variable bindings can shadow
//! syntactic bindings". A list headed by a core form's keyword is that core
//! form, and every other list is an application. Each form's syntax is the
//! report's, quoted where it is checked; a form that breaks it is
//! `malformed` with the form as irritant.
//!
//! A keyword is not a variable (§3.1), so a reference to one or a `set!` of
//! one is an error. A top-level `define` of a keyword binds it to a new
//! location, as §5.3.1 has it: the rest of the form sees a variable once
//! the definition is analysed, and later forms see one once it has run and
//! bound the global. §5.4 makes it an error for a definition to define an
//! identifier its own meaning depends on, such as `(define define 3)`.
//!
//! Each lambda lists the outer bindings its body reaches,
//! directly or through a lambda inside it: a binding of lambda `O` that
//! lambda `L` reaches is a capture of `L` and of every lambda between `L`
//! and `O`. So the frame that makes a closure holds each of the closure's
//! captures in a slot or a capture of its own. A binding that is captured
//! and assigned is boxed, so every closure and the frame share it; both
//! facts are final only once the whole form is analysed.
//!
//! R7RS §2.4: "It is an error for a ⟨program⟩ or ⟨library⟩ to include
//! circular references except in literals." The analyser keeps the open
//! path: the pairs on the car and cdr links from the top-level form to the
//! datum under analysis. A list form whose spine meets a pair on the path,
//! or repeats a pair of its own, is circular and malformed. For each list
//! form being analysed, the path holds its first pair and every spine pair
//! whose car has been or is being analysed. The pair it skips holds what is
//! not an expression: the variable of `set!` or `define`, a `define`'s
//! `(⟨variable⟩ . ⟨formals⟩)`, or a `lambda`'s formals. A spine that meets
//! that pair reaches the next pair on the path through its cdr. A formals
//! list that repeats a pair of its own is malformed. A form shared without a
//! cycle is analysed once per occurrence.

use std::collections::hash_map::Entry;
use std::iter;
use std::ops::Range;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::code::Arity;
use crate::error::{Error, Location, Syntax};
use crate::globals::{GlobalSlot, Globals};
use crate::heap::{Heap, HeapRef, PairHandle};
use crate::reader::SpanTable;
use crate::symbol::Symbol;
use crate::value::Value;

use super::index;

/// A node of an [`Ast`], by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodeId(u32);

/// A lambda of an [`Ast`], by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LambdaId(u32);

impl LambdaId {
    /// The top-level form's.
    pub(crate) const TOP_LEVEL: Self = Self(0);

    /// The index of the lambda's code in its unit.
    pub(crate) fn code(self) -> u32 {
        self.0
    }
}

/// A binding of an [`Ast`], by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BindingId(u32);

/// One analysed top-level form.
pub(crate) struct Ast {
    /// Every node, each after its children.
    nodes: Vec<Node>,
    /// The first is the top-level form itself, and each lambda comes after
    /// the lambda it is in.
    lambdas: Vec<Lambda>,
    bindings: Vec<Binding>,
    /// The index of each binding among the captures of each lambda that
    /// captures it.
    captures: FxHashMap<(LambdaId, BindingId), u32>,
}

impl Ast {
    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    pub(crate) fn lambda(&self, id: LambdaId) -> &Lambda {
        &self.lambdas[id.0 as usize]
    }

    pub(crate) fn binding(&self, id: BindingId) -> &Binding {
        &self.bindings[id.0 as usize]
    }

    /// Every lambda, in order.
    pub(crate) fn lambdas(&self) -> impl Iterator<Item = (LambdaId, &Lambda)> {
        (0..).map(LambdaId).zip(&self.lambdas)
    }

    /// The index of `binding` among the captures of `lambda`, if it is one.
    pub(crate) fn capture(&self, lambda: LambdaId, binding: BindingId) -> Option<u32> {
        self.captures.get(&(lambda, binding)).copied()
    }
}

/// A `lambda` or a `case-lambda`, or the top-level form: one clause that
/// takes no arguments.
#[derive(Default)]
pub(crate) struct Lambda {
    /// The lambda this one is in, `None` for the top-level form.
    pub(crate) parent: Option<LambdaId>,
    /// One, unless `case_lambda`.
    pub(crate) clauses: Vec<ClauseAst>,
    /// The bindings of outer lambdas the body reaches, in capture order.
    pub(crate) captures: Vec<BindingId>,
    /// The variable a `define` binds the lambda to.
    pub(crate) name: Option<Symbol>,
    pub(crate) case_lambda: bool,
}

pub(crate) struct ClauseAst {
    pub(crate) arity: Arity,
    /// In slot order.
    pub(crate) parameters: Vec<BindingId>,
    pub(crate) body: Vec<NodeId>,
}

/// One parameter of one clause.
pub(crate) struct Binding {
    pub(crate) lambda: LambdaId,
    /// Its slot in the clause's frame.
    pub(crate) slot: u32,
    /// Whether a lambda inside its own reaches it.
    captured: bool,
    /// Whether a `set!` assigns it.
    assigned: bool,
}

impl Binding {
    /// Whether the variable lives in a box that its frame and the closures
    /// that capture it share.
    pub(crate) fn boxed(&self) -> bool {
        self.captured && self.assigned
    }
}

pub(crate) struct Node {
    pub(crate) kind: NodeKind,
    /// The span of the node's own form, or of the innermost form enclosing
    /// it when it has none.
    pub(crate) span: Option<Range<usize>>,
}

pub(crate) enum NodeKind {
    Constant(Value),
    Variable(VarRef),
    If {
        test: NodeId,
        consequent: NodeId,
        alternate: Option<NodeId>,
    },
    Set {
        target: VarRef,
        value: NodeId,
    },
    Define {
        slot: GlobalSlot,
        value: NodeId,
    },
    Lambda(LambdaId),
    /// Empty only at the top level.
    Begin(Vec<NodeId>),
    Call {
        operator: NodeId,
        operands: Vec<NodeId>,
    },
}

/// The variable a reference or an assignment names.
#[derive(Clone, Copy)]
pub(crate) enum VarRef {
    Local(BindingId),
    Global(GlobalSlot),
}

/// Analyses `datum`, a top-level form read from the source named `source`
/// with the spans in `spans`.
pub(crate) fn analyse(
    heap: &Heap,
    datum: Value,
    spans: &SpanTable,
    source: &Rc<str>,
    globals: &mut Globals,
) -> Result<Ast, Error> {
    let mut analyser = Analyser {
        heap,
        spans,
        source,
        globals,
        nodes: Vec::new(),
        tasks: vec![Task::Form {
            datum,
            span: None,
            definitions: true,
            holder: None,
        }],
        results: Vec::new(),
        path: FxHashSet::default(),
        lambdas: vec![Lambda::default()],
        bindings: Vec::new(),
        scopes: Vec::new(),
        shadows: FxHashMap::default(),
        captures: FxHashMap::default(),
        open_keywords: Vec::new(),
        defining: None,
        rebound: FxHashSet::default(),
    };
    while let Some(task) = analyser.tasks.pop() {
        match task {
            Task::Form {
                datum,
                span,
                definitions,
                holder,
            } => {
                if let Some(holder) = holder {
                    analyser.path.insert(holder.into());
                }
                analyser.form(datum, span, definitions)?;
            }
            Task::Build { span, shape } => analyser.build(span, shape),
            Task::Clause {
                site,
                lambda,
                holder,
            } => analyser.case_clause(site, lambda, holder)?,
            Task::EndClause { results } => analyser.end_clause(results),
            Task::Leave { form, keyword } => analyser.leave(form, keyword),
        }
    }
    let body = analyser.pop();
    debug_assert!(analyser.results.is_empty(), "the form leaves one node");
    analyser.lambdas[LambdaId::TOP_LEVEL.0 as usize]
        .clauses
        .push(ClauseAst {
            arity: Arity::Exactly(0),
            parameters: Vec::new(),
            body: vec![body],
        });
    Ok(Ast {
        nodes: analyser.nodes,
        lambdas: analyser.lambdas,
        bindings: analyser.bindings,
        captures: analyser.captures,
    })
}

enum Task {
    /// Analyse `datum`, which may also be a definition when `definitions`
    /// holds. `span` is the innermost enclosing form's. `holder` is the
    /// spine pair whose car `datum` is, which joins the open path first if
    /// it is not on it, and `None` for the top-level form.
    Form {
        datum: Value,
        span: Option<Range<usize>>,
        definitions: bool,
        holder: Option<PairHandle>,
    },
    /// Build a list form's node from its children's, the last nodes on the
    /// result stack.
    Build {
        span: Option<Range<usize>>,
        shape: Shape,
    },
    /// Analyse the clause of the `case-lambda` at `site` that `holder`, a
    /// pair of its spine, holds, as a clause of `lambda`.
    Clause {
        site: Site,
        lambda: LambdaId,
        holder: PairHandle,
    },
    /// Close the innermost scope, whose body left its nodes on the result
    /// stack above its first `results`.
    EndClause { results: usize },
    /// Take the spine of a list that [`Analyser::enter`] accepted off the
    /// open path, and close its core form, if `keyword` names one.
    Leave {
        form: PairHandle,
        keyword: Option<Symbol>,
    },
}

/// What a symbol denotes where it occurs.
enum Denotation {
    /// The parameter `binding` of the open clause at `depth` in the scopes.
    Local {
        depth: usize,
        binding: BindingId,
    },
    Core(Syntax),
    Global,
}

/// A core form under analysis, as a syntax error names it.
#[derive(Clone)]
struct Site {
    syntax: Syntax,
    form: PairHandle,
    span: Option<Range<usize>>,
}

/// The parameters of one open clause.
struct Scope {
    lambda: LambdaId,
    /// In slot order.
    names: Vec<Symbol>,
}

/// A list form's node, less its children.
enum Shape {
    If {
        alternate: bool,
    },
    Set(VarRef),
    Define(GlobalSlot),
    Lambda(LambdaId),
    Begin(usize),
    /// The operand count.
    Call(usize),
}

struct Analyser<'a> {
    heap: &'a Heap,
    spans: &'a SpanTable,
    source: &'a Rc<str>,
    globals: &'a mut Globals,
    nodes: Vec<Node>,
    tasks: Vec<Task>,
    results: Vec<NodeId>,
    /// The open path.
    path: FxHashSet<HeapRef>,
    lambdas: Vec<Lambda>,
    bindings: Vec<Binding>,
    /// The open clauses, innermost last; one per open lambda.
    scopes: Vec<Scope>,
    /// For each name an open clause binds, the index in `scopes` of each
    /// such clause with its binding of the name, innermost last. A name no
    /// open clause binds has no entry or an empty one.
    shadows: FxHashMap<Symbol, Vec<(usize, BindingId)>>,
    captures: FxHashMap<(LambdaId, BindingId), u32>,
    /// The keywords of the open core forms, innermost last.
    open_keywords: Vec<Symbol>,
    /// The keyword the open definition rebinds, with that definition.
    defining: Option<(Symbol, Site)>,
    /// The keywords a definition earlier in the form rebinds.
    rebound: FxHashSet<Symbol>,
}

impl Analyser<'_> {
    fn form(
        &mut self,
        datum: Value,
        span: Option<Range<usize>>,
        definitions: bool,
    ) -> Result<(), Error> {
        let kind = match datum {
            Value::Pair(form) => return self.list(form, span, definitions),
            // §4.1.1: "An expression consisting of a variable (section 3.1)
            // is a variable reference."
            Value::Symbol(name) => NodeKind::Variable(self.resolve(name, span.clone())?),
            // §4.1.3: "In Scheme, it is an error" to evaluate `()`.
            Value::EmptyList => {
                return Err(Error::malformed(Syntax::Application, datum, self.at(span)));
            }
            // §4.1.2: "Numerical constants, string constants, character
            // constants, vector constants, bytevector constants, and boolean
            // constants evaluate to themselves". The reader reads no
            // unspecified, end-of-file or procedure datum, and each of them
            // evaluates to itself too.
            Value::Fixnum(_)
            | Value::Flonum(_)
            | Value::Char(_)
            | Value::Bool(_)
            | Value::String(_)
            | Value::Bytevector(_)
            | Value::Vector(_)
            | Value::Native(_)
            | Value::Closure(_)
            | Value::Unspecified
            | Value::Eof => NodeKind::Constant(datum),
        };
        self.push(kind, span);
        Ok(())
    }

    /// Analyses the list `form`, the one place a form's span is looked up.
    fn list(
        &mut self,
        form: PairHandle,
        enclosing: Option<Range<usize>>,
        definitions: bool,
    ) -> Result<(), Error> {
        let span = self.spans.get(Value::Pair(form)).or(enclosing);
        let core = match self.heap.car(form) {
            Value::Symbol(head) => match self.denotation(head) {
                Denotation::Core(syntax) => Some((head, syntax)),
                Denotation::Local { .. } | Denotation::Global => None,
            },
            _ => None,
        };
        if let (Some((head, _)), Some((keyword, definition))) = (core, &self.defining)
            && head == *keyword
        {
            return Err(self.keyword_defined_in_use(*keyword, definition));
        }
        let syntax = core.map_or(Syntax::Application, |(_, syntax)| syntax);
        let site = Site { syntax, form, span };
        let Some(length) = self.enter(form, core.map(|(head, _)| head)) else {
            return Err(self.malformed(&site));
        };
        let operands = length - 1;
        let first = spine(self.heap, form)
            .nth(1)
            .map(|pair| self.heap.car(pair));
        match (syntax, operands, first) {
            // §4.1.2: "(quote ⟨datum⟩) evaluates to ⟨datum⟩."
            (Syntax::Quote, 1, Some(quoted)) => {
                self.push(NodeKind::Constant(quoted), site.span);
            }
            // §4.1.5: "(if ⟨test⟩ ⟨consequent⟩ ⟨alternate⟩)" and
            // "(if ⟨test⟩ ⟨consequent⟩)".
            (Syntax::If, 2 | 3, _) => {
                let alternate = operands == 3;
                self.schedule(&site, Shape::If { alternate }, 1, false);
            }
            // §4.1.6: "(set! ⟨variable⟩ ⟨expression⟩)".
            (Syntax::Set, 2, Some(Value::Symbol(name))) => {
                let target = self.resolve(name, site.span.clone())?;
                if let VarRef::Local(binding) = target {
                    self.bindings[binding.0 as usize].assigned = true;
                }
                self.schedule(&site, Shape::Set(target), 2, false);
            }
            // §5.3.1: "(define ⟨variable⟩ ⟨expression⟩)" at "the outermost
            // level of a program".
            (Syntax::Define, ..) if !definitions => {
                return Err(Error::definition_not_allowed(
                    Value::Pair(form),
                    self.at(site.span),
                ));
            }
            (Syntax::Define, 2, Some(Value::Symbol(name))) => {
                let slot = self.define_target(name, &site)?;
                self.schedule(&site, Shape::Define(slot), 2, false);
            }
            // §5.3.1: "(define (⟨variable⟩ ⟨formals⟩) ⟨body⟩)" and
            // "(define (⟨variable⟩ . ⟨formal⟩) ⟨body⟩)", which bind
            // ⟨variable⟩ to "(lambda (⟨formals⟩) ⟨body⟩)" and
            // "(lambda ⟨formal⟩ ⟨body⟩)".
            (Syntax::Define, 2.., Some(Value::Pair(target))) => {
                let Value::Symbol(name) = self.heap.car(target) else {
                    return Err(self.malformed(&site));
                };
                let slot = self.define_target(name, &site)?;
                self.tasks.push(Task::Build {
                    span: site.span.clone(),
                    shape: Shape::Define(slot),
                });
                let lambda = self.lambda(&site, false);
                self.clause(&site, lambda, self.heap.cdr(target), self.body(form, 2))?;
            }
            // §4.1.4: "(lambda ⟨formals⟩ ⟨body⟩)".
            (Syntax::Lambda, 2.., Some(formals)) => {
                let lambda = self.lambda(&site, false);
                self.clause(&site, lambda, formals, self.body(form, 2))?;
            }
            // §4.2.9: "(case-lambda ⟨clause⟩ ...)", where "Each ⟨clause⟩
            // is of the form (⟨formals⟩ ⟨body⟩)".
            (Syntax::CaseLambda, ..) => {
                let lambda = self.lambda(&site, true);
                let start = self.tasks.len();
                self.tasks
                    .extend(spine(self.heap, form).skip(1).map(|holder| Task::Clause {
                        site: site.clone(),
                        lambda,
                        holder,
                    }));
                self.tasks[start..].reverse();
            }
            // §4.2.3: "(begin ⟨expression or definition⟩...)" where a
            // definition may appear, "(begin ⟨expression1⟩ ⟨expression2⟩...)"
            // as an ordinary expression.
            (Syntax::Begin, ..) if definitions || operands > 0 => {
                self.schedule(&site, Shape::Begin(operands), 1, definitions);
            }
            // §4.1.3: "(⟨operator⟩ ⟨operand1⟩...)".
            (Syntax::Application, ..) => {
                self.schedule(&site, Shape::Call(operands), 0, false);
            }
            _ => return Err(self.malformed(&site)),
        }
        Ok(())
    }

    /// Queues the analysis of the elements of the list form at `site` from
    /// the `first`th on, in order, then the build of its node.
    fn schedule(&mut self, site: &Site, shape: Shape, first: usize, definitions: bool) {
        self.tasks.push(Task::Build {
            span: site.span.clone(),
            shape,
        });
        let first = spine(self.heap, site.form).nth(first);
        self.queue(first, &site.span, definitions);
    }

    /// Queues the analysis of the car of each pair of the spine that starts
    /// at `first`, in order.
    fn queue(&mut self, first: Option<PairHandle>, span: &Option<Range<usize>>, definitions: bool) {
        let heap = self.heap;
        let start = self.tasks.len();
        self.tasks.extend(
            first
                .into_iter()
                .flat_map(|first| spine(heap, first))
                .map(|holder| Task::Form {
                    datum: heap.car(holder),
                    span: span.clone(),
                    definitions,
                    holder: Some(holder),
                }),
        );
        self.tasks[start..].reverse();
    }

    /// The `first`th spine pair of `form`, which the caller knows exists.
    fn body(&self, form: PairHandle, first: usize) -> PairHandle {
        spine(self.heap, form)
            .nth(first)
            .expect("the form has a body")
    }

    /// Adds a lambda with no clause yet and queues the build of its node,
    /// for the form at `site`.
    fn lambda(&mut self, site: &Site, case_lambda: bool) -> LambdaId {
        let id = LambdaId(index(self.lambdas.len()));
        let parent = self
            .scopes
            .last()
            .map_or(LambdaId::TOP_LEVEL, |scope| scope.lambda);
        self.lambdas.push(Lambda {
            parent: Some(parent),
            case_lambda,
            ..Lambda::default()
        });
        self.tasks.push(Task::Build {
            span: site.span.clone(),
            shape: Shape::Lambda(id),
        });
        id
    }

    /// Analyses the clause `holder` holds of the `case-lambda` at `site`.
    fn case_clause(
        &mut self,
        site: Site,
        lambda: LambdaId,
        holder: PairHandle,
    ) -> Result<(), Error> {
        self.path.insert(holder.into());
        let clause = match self.heap.car(holder) {
            Value::Pair(clause) => self
                .enter(clause, None)
                .filter(|&length| length >= 2)
                .map(|_| clause),
            _ => None,
        };
        let Some(clause) = clause else {
            return Err(self.malformed(&site));
        };
        let formals = self.heap.car(clause);
        self.clause(&site, lambda, formals, self.body(clause, 1))
    }

    /// Adds a clause with `formals` to `lambda`, the form at `site`, and
    /// queues the analysis of its body, the cars of the spine from `body`
    /// on, in a scope that binds its parameters.
    fn clause(
        &mut self,
        site: &Site,
        lambda: LambdaId,
        formals: Value,
        body: PairHandle,
    ) -> Result<(), Error> {
        let (arity, names) = self.formals(site, formals)?;
        let depth = self.scopes.len();
        let mut parameters = Vec::with_capacity(names.len());
        for (slot, &name) in (0..).zip(&names) {
            let binding = BindingId(index(self.bindings.len()));
            let bindings = self.shadows.entry(name).or_default();
            // §4.1.4: "It is an error for a ⟨variable⟩ to appear more than
            // once in ⟨formals⟩."
            if bindings.last().is_some_and(|&(scope, _)| scope == depth) {
                return Err(Error::duplicate_variable(
                    name,
                    Value::Pair(site.form),
                    self.at(site.span.clone()),
                ));
            }
            bindings.push((depth, binding));
            self.bindings.push(Binding {
                lambda,
                slot,
                captured: false,
                assigned: false,
            });
            parameters.push(binding);
        }
        self.lambdas[lambda.0 as usize].clauses.push(ClauseAst {
            arity,
            parameters,
            body: Vec::new(),
        });
        self.scopes.push(Scope { lambda, names });
        self.tasks.push(Task::EndClause {
            results: self.results.len(),
        });
        self.queue(Some(body), &site.span, false);
        Ok(())
    }

    /// The arity and the variables, in slot order, of `formals`, the
    /// formals of the form at `site`. §4.1.4: "(⟨variable1⟩ ...)",
    /// "⟨variable⟩" or "(⟨variable1⟩ ... ⟨variablen⟩ . ⟨variablen+1⟩)",
    /// where the last variable "is bound to a newly allocated list of the
    /// remaining arguments".
    fn formals(&self, site: &Site, formals: Value) -> Result<(Arity, Vec<Symbol>), Error> {
        let mut names = Vec::new();
        let tail = match formals {
            Value::Pair(first) => {
                let mut last = first;
                for pair in bounded_spine(self.heap, first) {
                    let Value::Symbol(name) = self.heap.car(pair) else {
                        return Err(self.malformed(site));
                    };
                    names.push(name);
                    last = pair;
                }
                self.heap.cdr(last)
            }
            formals => formals,
        };
        match tail {
            Value::EmptyList => Ok((Arity::Exactly(names.len()), names)),
            Value::Symbol(rest) => {
                let arity = Arity::AtLeast(names.len());
                names.push(rest);
                Ok((arity, names))
            }
            _ => Err(self.malformed(site)),
        }
    }

    /// Closes the innermost scope, whose body is the nodes above the first
    /// `results` of the result stack.
    fn end_clause(&mut self, results: usize) {
        let scope = self.scopes.pop().expect("a clause's end closes its scope");
        for name in &scope.names {
            self.shadows
                .get_mut(name)
                .expect("a name an open clause binds has its bindings")
                .pop();
        }
        let body = self.results.split_off(results);
        self.lambdas[scope.lambda.0 as usize]
            .clauses
            .last_mut()
            .expect("a clause's end follows its start")
            .body = body;
    }

    /// What `name` denotes here.
    fn denotation(&self, name: Symbol) -> Denotation {
        if let Some(&(depth, binding)) =
            self.shadows.get(&name).and_then(|bindings| bindings.last())
        {
            return Denotation::Local { depth, binding };
        }
        match Syntax::of(name) {
            Some(syntax) if !self.rebound.contains(&name) && !self.globals.is_bound(name) => {
                Denotation::Core(syntax)
            }
            _ => Denotation::Global,
        }
    }

    /// The variable `name` names here, in the form at `span`: the parameter
    /// of the innermost open clause that binds it, which becomes a capture
    /// of every lambda between that clause and the reference, or else the
    /// global. A keyword names no variable.
    fn resolve(&mut self, name: Symbol, span: Option<Range<usize>>) -> Result<VarRef, Error> {
        let (depth, binding) = match self.denotation(name) {
            Denotation::Local { depth, binding } => (depth, binding),
            Denotation::Global => return Ok(VarRef::Global(self.globals.slot(name))),
            Denotation::Core(_) => return Err(Error::keyword_as_variable(name, self.at(span))),
        };
        let inner = &self.scopes[depth + 1..];
        if !inner.is_empty() {
            self.bindings[binding.0 as usize].captured = true;
        }
        for scope in inner.iter().rev() {
            // A lambda that already captures the binding has every lambda
            // between it and the binding's own capturing it too.
            let Entry::Vacant(entry) = self.captures.entry((scope.lambda, binding)) else {
                break;
            };
            let captures = &mut self.lambdas[scope.lambda.0 as usize].captures;
            entry.insert(index(captures.len()));
            captures.push(binding);
        }
        Ok(VarRef::Local(binding))
    }

    /// The slot the definition at `site` binds `name` to. A keyword it
    /// rebinds must not head the definition or a form around it, and stays
    /// a core form until the definition's own value is analysed.
    fn define_target(&mut self, name: Symbol, site: &Site) -> Result<GlobalSlot, Error> {
        if let Denotation::Core(_) = self.denotation(name) {
            if self.open_keywords.contains(&name) {
                return Err(self.keyword_defined_in_use(name, site));
            }
            self.defining = Some((name, site.clone()));
        }
        Ok(self.globals.slot(name))
    }

    fn build(&mut self, span: Option<Range<usize>>, shape: Shape) {
        let kind = match shape {
            Shape::If { alternate } => {
                let alternate = alternate.then(|| self.pop());
                let consequent = self.pop();
                NodeKind::If {
                    test: self.pop(),
                    consequent,
                    alternate,
                }
            }
            Shape::Set(target) => NodeKind::Set {
                target,
                value: self.pop(),
            },
            Shape::Define(slot) => {
                if let Some((keyword, _)) = self.defining.take() {
                    debug_assert_eq!(keyword, self.globals.name(slot), "definitions do not nest");
                    self.rebound.insert(keyword);
                }
                let value = self.pop();
                // A procedure is named by the variable it is defined as.
                if let NodeKind::Lambda(lambda) = self.nodes[value.0 as usize].kind {
                    self.lambdas[lambda.0 as usize].name = Some(self.globals.name(slot));
                }
                NodeKind::Define { slot, value }
            }
            Shape::Lambda(lambda) => NodeKind::Lambda(lambda),
            Shape::Begin(count) => NodeKind::Begin(self.pop_many(count)),
            Shape::Call(count) => {
                let operands = self.pop_many(count);
                NodeKind::Call {
                    operator: self.pop(),
                    operands,
                }
            }
        };
        self.push(kind, span);
    }

    /// The length of the list `form`, whose first pair then joins the open
    /// path until the tasks queued after this call have run, as its core
    /// form does when `keyword` names one. `None` when the list is improper
    /// or circular.
    fn enter(&mut self, form: PairHandle, keyword: Option<Symbol>) -> Option<usize> {
        let mut length = 0;
        let mut last = form;
        for pair in bounded_spine(self.heap, form) {
            if self.path.contains(&pair.into()) {
                return None;
            }
            length += 1;
            last = pair;
        }
        if !matches!(self.heap.cdr(last), Value::EmptyList) {
            return None;
        }
        self.path.insert(form.into());
        self.open_keywords.extend(keyword);
        self.tasks.push(Task::Leave { form, keyword });
        Some(length)
    }

    fn leave(&mut self, form: PairHandle, keyword: Option<Symbol>) {
        for pair in spine(self.heap, form) {
            self.path.remove(&pair.into());
        }
        if keyword.is_some() {
            debug_assert_eq!(
                self.open_keywords.last().copied(),
                keyword,
                "forms close in order"
            );
            self.open_keywords.pop();
        }
    }

    fn push(&mut self, kind: NodeKind, span: Option<Range<usize>>) {
        let id = NodeId(index(self.nodes.len()));
        self.nodes.push(Node { kind, span });
        self.results.push(id);
    }

    fn pop(&mut self) -> NodeId {
        self.results
            .pop()
            .expect("a built node's children are on the result stack")
    }

    /// The last `count` nodes of the result stack, in order.
    fn pop_many(&mut self, count: usize) -> Vec<NodeId> {
        self.results.split_off(self.results.len() - count)
    }

    fn at(&self, span: Option<Range<usize>>) -> Location {
        Location {
            source: Rc::clone(self.source),
            span,
        }
    }

    /// The error that the definition at `site` rebinds `keyword` while its
    /// own meaning depends on it.
    fn keyword_defined_in_use(&self, keyword: Symbol, site: &Site) -> Error {
        Error::keyword_defined_in_use(keyword, Value::Pair(site.form), self.at(site.span.clone()))
    }

    /// The error that the form at `site` is malformed.
    fn malformed(&self, site: &Site) -> Error {
        Error::malformed(
            site.syntax,
            Value::Pair(site.form),
            self.at(site.span.clone()),
        )
    }
}

/// The pairs of the spine that starts at `form`, in order. Endless when the
/// spine is circular.
fn spine(heap: &Heap, form: PairHandle) -> impl Iterator<Item = PairHandle> + '_ {
    iter::successors(Some(form), |&pair| match heap.cdr(pair) {
        Value::Pair(next) => Some(next),
        _ => None,
    })
}

/// The pairs of the spine that starts at `form`, in order, up to where the
/// walk finds a cycle. The cdr of the last pair is a pair only when the
/// spine is circular.
fn bounded_spine(heap: &Heap, form: PairHandle) -> impl Iterator<Item = PairHandle> + '_ {
    // Trails the walk at half its speed, so the two meet on a circular spine.
    let mut tortoise = spine(heap, form);
    spine(heap, form)
        .enumerate()
        .map_while(move |(index, pair)| {
            if index % 2 == 0 {
                let slow = tortoise.next();
                if index > 0 && slow == Some(pair) {
                    return None;
                }
            }
            Some(pair)
        })
}
