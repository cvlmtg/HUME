//! The expander: turns one top-level form, as the reader read it, into an
//! [`Ast`] whose variables are resolved: a global reference to its slot, a
//! local one to its [`Binding`].
//!
//! A form under expansion is an [`Stx`]: the reader's data as it is, or a
//! list an expansion built around it, so a subform the user wrote keeps its
//! span and its sharing. The walk keeps its pending work on a task stack and
//! the nodes it has built on a result stack, so a form nested to any depth
//! is expanded in constant Rust stack. A list form's children are expanded
//! before its own node is built, from the nodes they leave on the result
//! stack. The node of a list the reader read takes that list's span, and
//! every other node the span of the innermost enclosing list the reader
//! read.
//!
//! One lookup, [`Expander::denote`], decides what an identifier denotes,
//! whether it heads a list or stands as an expression: the variable or the
//! macro of the innermost open scope that binds it, else its binding in the
//! environment the form is expanded in: a variable, a macro, a core form or
//! auxiliary syntax, or none. A list headed by a core form's keyword is
//! that core form, one headed by a macro's keyword is a use of that macro,
//! and every other list is an application, so a core form is recognized
//! only where its name is bound to it. A derived form, such as `let` or
//! `and`, rewrites to the form it stands for, and a macro use to its
//! expansion, which is expanded in its place with the keyword still open.
//! Each form's syntax is the report's, quoted where it is checked; a form
//! that breaks it is `malformed` with the form as irritant. A syntax error
//! about a form a rewrite built names the form the user wrote it from.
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
//!
//! A keyword is not a variable (§3.1), so a reference to one or a `set!` of
//! one is an error. A top-level `define` or `define-values` of a keyword
//! binds it to a new location, as §5.3.1 has it: the rest of the form sees
//! a variable once the definition is expanded, and later forms see one once
//! it has run and filled the location. §5.4 makes it an error for a
//! definition to define an identifier its own meaning depends on, such as
//! `(define define 3)`.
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
//!
//! `cond-expand`, `include` and `include-ci` rewrite to a `begin`, and
//! `define-record-type` to a `define-values`, which a body splices in as it
//! does a macro use's expansion. A form read from an included file keeps its own span, under
//! the name the include resolver gave that file.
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
//!
//! R7RS §2.4: "It is an error for a ⟨program⟩ or ⟨library⟩ to include
//! circular references except in literals." The expander keeps the open
//! path: reader pairs on the car and cdr links from the top-level form to
//! the form under expansion. A list form whose spine meets a pair on the
//! path, or repeats a pair of its own, is circular and malformed. For each
//! core form or application being expanded, the path holds its first pair
//! and every spine pair whose car has been or is being expanded. The pair
//! it skips holds what is not an expression: the variable of `set!` or
//! `define`, a `define`'s `(⟨variable⟩ . ⟨formals⟩)`, the formals of a
//! `lambda` or a `define-values`, the bindings of a `let-syntax` or
//! `letrec-syntax`, or the keyword and the transformer spec of a
//! `define-syntax`. A spine that meets that pair reaches through its cdr
//! the next pair on the path, if there is one. A transformer spec joins
//! the path by its own first pair while it compiles, and the macro compiler
//! rejects a spec with a cycle in it. A formals list that repeats a pair of
//! its own is malformed. For a derived form or a macro use the path holds
//! its first pair only, and a subform its rewrite or expansion moves into
//! the result joins by its own first pair. A form a body's scan consumes is
//! on the path while the scan reads the forms that stand for it, and again,
//! with the pair that holds it, while each init and expression among them
//! expands.
//! A list an expansion built holds no pair and is never circular, though
//! its tail may be reader pairs, which join the path as any spine's do. One
//! a rewrite builds with `Stx::derived`, whatever its keyword, is not
//! entered: its tail is the rest of a spine already found proper and
//! acyclic. A form shared
//! without a cycle is expanded once per occurrence.

mod core;
mod definitions;
mod derived;
mod environment;
mod include;
mod loops;
mod stx;
mod syntax_rules;

use std::collections::VecDeque;
use std::collections::hash_map::Entry;
use std::rc::Rc;
use std::{iter, mem, slice};

use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use self::core::{AUXILIARY, Core};
use self::derived::{Expansion, Rewrite};
use self::environment::{Bound, Effects, Hold, Meaning, Reads, Refusal, Target};
use self::include::SourceRead;
use crate::code::{ExtendedFormals, FormalsShape};
use crate::error::{Error, Location, Span};
use crate::globals::GlobalSlot;
use crate::heap::{EnvironmentHandle, Heap, HeapRef, PairHandle, StringHandle};
use crate::symbol::Symbol;
use crate::toplevel::{Reading, TopLevel};
use crate::value::Value;
pub(crate) use core::SRFI_128_SYNTAX;
pub(crate) use environment::{Environment, Export, ImportConflict};
pub(crate) use include::{Refusal as CondExpandRefusal, select_declarations};
use stx::Identifier;
use stx::{AliasScope, Element, ProperRest, Stx};
use syntax_rules::Macro;

use super::{Origin, index};

/// A node of an [`Ast`], by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct NodeId(u32);

/// A lambda of an [`Ast`], by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LambdaId(u32);

impl LambdaId {
    /// The top-level form's.
    pub(crate) const TOP_LEVEL: Self = Self(0);

    /// The index of the lambda's code in its unit: every lambda has one,
    /// in order.
    pub(crate) fn code(self) -> u32 {
        self.0
    }
}

/// A binding of an [`Ast`], by its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BindingId(u32);

/// One expanded top-level form, whose variables are `B`s: [`Variable`]s
/// while the analyses after expansion run, then [`Binding`]s.
pub(crate) struct Ast<B = Binding> {
    /// Every node of the form.
    nodes: Vec<Node>,
    /// The first is the top-level form itself, and each lambda comes after
    /// the lambda it is in.
    lambdas: Vec<Lambda>,
    bindings: Vec<B>,
    #[cfg(test)]
    pub(crate) stats: AstStats,
}

/// The work the analyses after expansion and emission did on a form,
/// which tests bound.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct AstStats {
    /// How many steps they took.
    pub(crate) steps: std::cell::Cell<usize>,
}

impl<B> Ast<B> {
    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    pub(crate) fn lambda(&self, id: LambdaId) -> &Lambda {
        &self.lambdas[id.0 as usize]
    }

    pub(crate) fn binding(&self, id: BindingId) -> &B {
        &self.bindings[id.0 as usize]
    }

    /// Every lambda, in order.
    pub(crate) fn lambdas(&self) -> impl Iterator<Item = (LambdaId, &Lambda)> {
        (0..).map(LambdaId).zip(&self.lambdas)
    }

    /// The index of `binding` among the captures of `lambda`, if it is one.
    pub(crate) fn capture(&self, lambda: LambdaId, binding: BindingId) -> Option<u32> {
        self.lambda(lambda)
            .captures
            .get(&binding)
            .map(|capture| capture.index)
    }

    /// The nodes whose code the code of `node` contains, in the order it
    /// runs them. A lambda's are its clauses' bodies, which run when it is
    /// called.
    pub(crate) fn children(&self, node: NodeId) -> Children<'_> {
        #[cfg(test)]
        self.step(1);
        match &self.node(node).kind {
            NodeKind::Constant(_) | NodeKind::Variable(_) => Children::fixed(&[], &[], &[]),
            &NodeKind::If {
                test,
                consequent,
                alternate: Some(alternate),
            } => Children::fixed(&[test, consequent, alternate], &[], &[]),
            &NodeKind::If {
                test,
                consequent,
                alternate: None,
            } => Children::fixed(&[test, consequent], &[], &[]),
            NodeKind::Set { value, .. }
            | NodeKind::Define { value, .. }
            | NodeKind::DefineValues { value, .. } => Children::fixed(&[*value], &[], &[]),
            &NodeKind::Lambda(lambda) => Children::Clauses(
                self.lambda(lambda)
                    .clauses
                    .as_slice()
                    .iter()
                    .flat_map(clause_body as fn(&ClauseAst) -> &[NodeId])
                    .copied(),
            ),
            NodeKind::Begin(children) => Children::fixed(&[], children, &[]),
            NodeKind::Call { operator, operands } => Children::fixed(&[*operator], operands, &[]),
            NodeKind::Scope { inits, body, .. } | NodeKind::Loop { inits, body, .. } => {
                Children::fixed(&[], inits, body)
            }
            NodeKind::Jump { operands, .. } => Children::fixed(&[], operands, &[]),
        }
    }

    /// Counts `count` steps of an analysis.
    #[cfg(test)]
    pub(crate) fn step(&self, count: usize) {
        self.stats.steps.set(self.stats.steps.get() + count);
    }

    /// The local variable `node` reads or assigns, when it is a reference
    /// or a `set!` of one.
    pub(crate) fn names(&self, node: NodeId) -> Option<BindingId> {
        match self.node(node).kind {
            NodeKind::Variable(VarRef::Local(binding))
            | NodeKind::Set {
                target: VarRef::Local(binding),
                ..
            } => Some(binding),
            NodeKind::Constant(_)
            | NodeKind::Variable(VarRef::Global(_))
            | NodeKind::If { .. }
            | NodeKind::Set {
                target: VarRef::Global(_),
                ..
            }
            | NodeKind::Define { .. }
            | NodeKind::DefineValues { .. }
            | NodeKind::Lambda(_)
            | NodeKind::Begin(_)
            | NodeKind::Call { .. }
            | NodeKind::Scope { .. }
            | NodeKind::Loop { .. }
            | NodeKind::Jump { .. } => None,
        }
    }
}

impl Ast<Variable> {
    /// The form, with the storage of each variable the definitions it is
    /// checked in, `checked` by binding, choose.
    fn with_storage(self, checked: &[bool]) -> Ast {
        let mut captured = vec![false; self.bindings.len()];
        for lambda in &self.lambdas {
            for &binding in lambda.captures.keys() {
                captured[binding.0 as usize] = true;
            }
        }
        let bindings = self
            .bindings
            .into_iter()
            .zip(checked.iter().zip(captured))
            .map(|(variable, (&checked, captured))| Binding {
                lambda: variable.lambda,
                name: variable.name,
                storage: match (checked, captured) {
                    (false, true) if variable.set => Storage::Box { checked: false },
                    (false, _) => Storage::Register {
                        assigned: variable.set,
                    },
                    (true, false) => Storage::Cell,
                    (true, true) => Storage::Box { checked: true },
                },
            })
            .collect();
        Ast {
            nodes: self.nodes,
            lambdas: self.lambdas,
            bindings,
            #[cfg(test)]
            stats: self.stats,
        }
    }
}

/// The body of `clause`.
fn clause_body(clause: &ClauseAst) -> &[NodeId] {
    &clause.body
}

/// The bodies of a lambda's clauses, in order.
type ClauseBodies<'a> = iter::Copied<
    iter::FlatMap<slice::Iter<'a, ClauseAst>, &'a [NodeId], fn(&ClauseAst) -> &[NodeId]>,
>;

/// The children of a node, as [`Ast::children`] gives them.
pub(crate) enum Children<'a> {
    Fixed(FixedChildren<'a>),
    Clauses(ClauseBodies<'a>),
}

/// Up to three nodes, then the nodes of two lists.
pub(crate) struct FixedChildren<'a> {
    singles: [NodeId; 3],
    /// The range of `singles` still to give.
    front: usize,
    back: usize,
    first: &'a [NodeId],
    second: &'a [NodeId],
}

impl<'a> Children<'a> {
    /// The nodes of `singles`, at most three, then those of `first` and
    /// `second`.
    fn fixed(singles: &[NodeId], first: &'a [NodeId], second: &'a [NodeId]) -> Self {
        let mut held = [NodeId(0); 3];
        held[..singles.len()].copy_from_slice(singles);
        Self::Fixed(FixedChildren {
            singles: held,
            front: 0,
            back: singles.len(),
            first,
            second,
        })
    }
}

impl Iterator for FixedChildren<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        if self.front < self.back {
            self.front += 1;
            return Some(self.singles[self.front - 1]);
        }
        for list in [&mut self.first, &mut self.second] {
            if let Some((&node, rest)) = list.split_first() {
                *list = rest;
                return Some(node);
            }
        }
        None
    }
}

impl DoubleEndedIterator for FixedChildren<'_> {
    fn next_back(&mut self) -> Option<NodeId> {
        for list in [&mut self.second, &mut self.first] {
            if let Some((&node, rest)) = list.split_last() {
                *list = rest;
                return Some(node);
            }
        }
        if self.back > self.front {
            self.back -= 1;
            return Some(self.singles[self.back]);
        }
        None
    }
}

impl Iterator for Children<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        match self {
            Self::Fixed(children) => children.next(),
            Self::Clauses(children) => children.next(),
        }
    }
}

impl DoubleEndedIterator for Children<'_> {
    fn next_back(&mut self) -> Option<NodeId> {
        match self {
            Self::Fixed(children) => children.next_back(),
            Self::Clauses(children) => children.next_back(),
        }
    }
}

/// A `lambda` or a `case-lambda`, or the top-level form: one clause that
/// takes no arguments.
#[derive(Default)]
pub(crate) struct Lambda {
    /// The lambda this one is in, `None` for the top-level form.
    pub(crate) parent: Option<LambdaId>,
    pub(crate) clauses: LambdaClauses,
    /// The bindings of outer lambdas the body reaches, each with its place
    /// among the closure's captures.
    pub(crate) captures: FxHashMap<BindingId, Capture>,
    /// The variable a `define` binds the lambda to.
    pub(crate) name: Option<Symbol>,
}

impl Lambda {
    /// The clause being expanded: a `lambda`'s one, or the last a
    /// `case-lambda` added.
    fn clause(&mut self) -> &mut ClauseAst {
        match &mut self.clauses {
            LambdaClauses::One(clause) | LambdaClauses::Extended { clause, .. } => clause,
            LambdaClauses::Case(clauses) => clauses
                .last_mut()
                .expect("a case-lambda being expanded has a clause"),
        }
    }
}

/// The clauses of a lambda, as the form gives them.
pub(crate) enum LambdaClauses {
    /// A `lambda`'s clause, or the top-level form's.
    One(ClauseAst),
    /// A `case-lambda`'s clauses, in order.
    Case(Vec<ClauseAst>),
    /// The clause of a `lambda` with extended formals, whose parameters are
    /// the formals' slots.
    Extended {
        clause: ClauseAst,
        formals: ExtendedFormals,
    },
}

impl LambdaClauses {
    pub(crate) fn as_slice(&self) -> &[ClauseAst] {
        match self {
            Self::One(clause) | Self::Extended { clause, .. } => slice::from_ref(clause),
            Self::Case(clauses) => clauses,
        }
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [ClauseAst] {
        match self {
            Self::One(clause) | Self::Extended { clause, .. } => slice::from_mut(clause),
            Self::Case(clauses) => clauses,
        }
    }

    /// Adds `clause`: a `lambda`'s one, or a `case-lambda`'s next.
    fn add(&mut self, clause: ClauseAst) {
        match self {
            Self::One(one) | Self::Extended { clause: one, .. } => *one = clause,
            Self::Case(clauses) => clauses.push(clause),
        }
    }
}

/// A clause that takes no arguments and has no body yet.
impl Default for LambdaClauses {
    fn default() -> Self {
        Self::One(ClauseAst::default())
    }
}

pub(crate) struct ClauseAst {
    pub(crate) shape: FormalsShape,
    /// In the order the call's arguments take them.
    pub(crate) parameters: Vec<BindingId>,
    /// The variables the body defines.
    pub(crate) defined: Vec<BindingId>,
    pub(crate) body: Vec<NodeId>,
}

/// A clause that takes no arguments and has no body yet.
impl Default for ClauseAst {
    fn default() -> Self {
        Self {
            shape: FormalsShape::NONE,
            parameters: Vec::new(),
            defined: Vec::new(),
            body: Vec::new(),
        }
    }
}

/// A binding of an outer lambda that a lambda's closure holds.
#[derive(Clone, Copy)]
pub(crate) struct Capture {
    /// Its index among the closure's captures.
    pub(crate) index: u32,
    /// Whether the closure is made before the variable has a value: it is
    /// the value of an earlier definition of the variable's body, or of its
    /// own, and the variable's definition fills the capture once it has
    /// run.
    pub(crate) pending: bool,
}

/// One variable of one clause's frame, a parameter or a body's definition,
/// of the clause or of a scope that shares its frame, as expansion finds
/// it.
pub(crate) struct Variable {
    pub(crate) lambda: LambdaId,
    pub(crate) name: Symbol,
    /// Whether a `set!` assigns it.
    set: bool,
}

/// A variable of a compiled form: where its frame keeps it.
pub(crate) struct Binding {
    pub(crate) lambda: LambdaId,
    pub(crate) name: Symbol,
    pub(crate) storage: Storage,
}

/// Where a frame keeps a variable, and how its code reads and assigns it.
/// A checked variable is a body's definition that code can reach before
/// the definition has run, which its reads and assignments check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Storage {
    /// A register, which a `set!` assigns when `assigned`.
    Register { assigned: bool },
    /// A cell of a checked variable no closure captures.
    Cell,
    /// A box in a cell, which the frame shares with the closures that
    /// capture the variable: one that code assigns once it may have been
    /// read.
    Box { checked: bool },
}

pub(crate) struct Node {
    pub(crate) kind: NodeKind,
    /// The span of the node's own form when that form is a list the reader
    /// read, else of the innermost enclosing list the reader read.
    pub(crate) span: Option<Span>,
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
    /// A definition of `target` as the value of `value`. `unbind` is the
    /// global `target`, when procedures compiled before the definition read
    /// its location as an import: it is unbound before `value` is evaluated.
    Define {
        target: VarRef,
        value: NodeId,
        unbind: Option<GlobalSlot>,
    },
    /// A `define-values`: its ⟨formals⟩, `formals` as a datum, take the
    /// values of `value` as `shape` has it, and `targets` are bound to them,
    /// one per formal in order. `unbind` holds the globals among them that
    /// are unbound before `value` is evaluated, as [`NodeKind::Define`]'s
    /// is.
    DefineValues {
        targets: Vec<VarRef>,
        unbind: Vec<GlobalSlot>,
        shape: FormalsShape,
        formals: Value,
        value: NodeId,
    },
    Lambda(LambdaId),
    /// Empty only for a `(begin)` at the top level and a syntax definition.
    Begin(Vec<NodeId>),
    Call {
        operator: NodeId,
        operands: Vec<NodeId>,
    },
    /// A direct application of a lambda, or a `let-syntax` or
    /// `letrec-syntax`, which binds its variables in the frame it runs in:
    /// `parameters` take the values of `inits`, in order, and the
    /// variables `body` defines start unassigned.
    Scope {
        parameters: Vec<BindingId>,
        defined: Vec<BindingId>,
        inits: Vec<NodeId>,
        body: Vec<NodeId>,
    },
    /// A loop, which runs in the frame it is in: `parameters` take the
    /// values of `inits`, in order, then `body` runs, and each [`Jump`] to
    /// the node gives them new values and runs `body` again. The variables
    /// `body` defines start unassigned each time it runs.
    ///
    /// [`Jump`]: NodeKind::Jump
    Loop {
        parameters: Vec<BindingId>,
        defined: Vec<BindingId>,
        inits: Vec<NodeId>,
        body: Vec<NodeId>,
    },
    /// In a tail position of the body of the loop `target`: gives its
    /// parameters the values of `operands`, in order, and runs its body
    /// again.
    Jump {
        target: NodeId,
        operands: Vec<NodeId>,
    },
}

/// The variable a reference or an assignment names.
#[derive(Clone, Copy)]
pub(crate) enum VarRef {
    Local(BindingId),
    Global(GlobalSlot),
}

/// The name a syntax error gives an application.
const APPLICATION: &str = "application";

/// Where an identifier is looked up: among the first `visible` open
/// scopes, then in `environment`.
#[derive(Clone, Copy)]
pub(super) struct Sight {
    pub(super) visible: usize,
    pub(super) environment: EnvironmentHandle,
}

/// One identifier on the walk from an identifier to the name it was
/// inserted for, with where its lookup is.
#[derive(Clone, Copy)]
struct Link<'i> {
    identifier: &'i Identifier,
    sight: Sight,
}

/// The walk from `identifier`, looked up in `sight`, through each
/// identifier an insertion was named by, each looked up where its
/// insertion was specified. It ends at a symbol or at an identifier a
/// rewrite inserted, whose name means what it does in the standard
/// environment, or which is an internal form. Each link strips one
/// insertion, so the walk ends.
fn links(identifier: &Identifier, sight: Sight) -> impl Iterator<Item = Link<'_>> {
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

/// Expands `datum`, a top-level form of `origin` whose values and symbols
/// `heap` holds, resolving its top-level names in `environment` and finding
/// the files of an `include` in `top`.
pub(crate) fn expand(
    heap: &mut Heap,
    datum: Value,
    origin: Origin,
    top: &mut TopLevel,
    environment: EnvironmentHandle,
) -> Result<Ast, Error> {
    Expander::new(heap, origin, top, environment).run(Stx::of(datum))
}

enum Task {
    /// Expand `stx`, which may also be a definition when `definitions`
    /// holds. `span` is the innermost enclosing form's. `holder` is the
    /// spine pair whose car `stx` is, which joins the open path first if it
    /// is not on it, and `None` for the top-level form and a built list's
    /// item. `origin` is the [`Site::origin`] of a list `stx` an expansion
    /// built.
    Form {
        stx: Stx,
        span: Option<Span>,
        definitions: bool,
        holder: Option<PairHandle>,
        origin: Option<Rc<Site>>,
    },
    /// Build a list form's node from its children's, the last nodes on the
    /// result stack.
    Build {
        span: Option<Span>,
        shape: Shape,
    },
    /// Expand `clause`, an element of the `case-lambda` at `site`, as a
    /// clause of `lambda`.
    Clause {
        site: Site,
        lambda: LambdaId,
        clause: Element,
    },
    /// Close the innermost scope, whose body left its nodes on the result
    /// stack above its first `results`.
    EndClause {
        results: usize,
    },
    /// Expand the body of `lambda`, which the application at `site`
    /// applies to its `operands`, whose nodes are the last on the result
    /// stack, in a scope that shares the frame it is in.
    Scope {
        site: Site,
        lambda: DirectLambda,
        operands: usize,
    },
    /// Close the innermost scope, one that shares its frame, and build its
    /// node, at `span`, from the nodes its body left on the result stack
    /// above its first `results` and the `operands` nodes below them, the
    /// values of its `parameters`.
    EndScope {
        span: Option<Span>,
        results: usize,
        operands: usize,
        parameters: Vec<BindingId>,
    },
    /// Put a form a body's scan consumed, and `holder`, the spine pair that
    /// holds it, back on the open path, as the scan had them.
    Enter {
        entered: Entered,
        holder: Option<PairHandle>,
    },
    Leave(Entered),
}

/// A list form [`Expander::enter`] put on the open path, which
/// [`Expander::leave`] takes off it: its spine, and its keyword when that
/// names a core form or a macro.
#[derive(Clone)]
struct Entered {
    form: Stx,
    keyword: Option<Identifier>,
}

/// What makes a form that expands expand: the macro it uses, which takes
/// the form as written, or the rewrite of the derived form it is, which
/// takes its operands.
#[derive(Clone)]
enum Expanding {
    Macro(Rc<Macro>),
    Rewrite(Rewrite),
}

/// What a body's scan reads next: a form, or the end of the forms that
/// stand for a form it consumed.
enum Pending {
    Form(BodyForm),
    Close(Entered),
}

/// What an identifier denotes where it occurs. Two identifiers with equal
/// denotations match as §4.3.2 matches a literal identifier: they have the
/// same binding, or the same name and neither has one.
enum Denotation {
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

/// What an open scope binds an identifier to.
enum LocalBinding {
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

/// What heads a list form.
#[derive(Clone)]
enum Head {
    Core(Core),
    /// A use of the macro, by the name its keyword is written with.
    Macro(Rc<Macro>, Symbol),
    Application,
}

impl Head {
    fn core(&self) -> Option<Core> {
        match self {
            &Self::Core(core) => Some(core),
            Self::Macro(..) | Self::Application => None,
        }
    }

    /// What makes the form expand, `None` for a core form whose node the
    /// expander builds and for an application.
    fn expanding(&self) -> Option<Expanding> {
        match self {
            Self::Macro(transformer, _) => Some(Expanding::Macro(Rc::clone(transformer))),
            &Self::Core(core) => Expansion::of(core).rewrite().map(Expanding::Rewrite),
            Self::Application => None,
        }
    }

    /// Whether the form stands for the forms it expands to, so a definition
    /// among them is a definition where the form is: a macro use, or a core
    /// form that splices.
    fn splices(&self) -> bool {
        match self {
            Self::Macro(..) => true,
            &Self::Core(core) => matches!(Expansion::of(core), Expansion::Splice(_)),
            Self::Application => false,
        }
    }
}

/// The `lambda` an application applies to as many operands as its proper
/// formals take, read when the application is.
struct DirectLambda {
    operator: Element,
    /// The operator's head, which denotes `lambda`.
    keyword: Identifier,
    formals: Vec<Identifier>,
    body: Stx,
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

/// The shape and the variables, in order, of `formals`, `None` unless they
/// are made of identifiers alone. §4.1.4: "(⟨variable1⟩ ...)", "⟨variable⟩"
/// or "(⟨variable1⟩ ... ⟨variablen⟩ . ⟨variablen+1⟩)", where the last
/// variable "is bound to a newly allocated list of the remaining
/// arguments".
fn identifier_formals(heap: &Heap, formals: &Stx) -> Option<(FormalsShape, Vec<Identifier>)> {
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

/// A list form under expansion.
#[derive(Clone)]
struct Site {
    head: Head,
    form: Stx,
    span: Option<Span>,
    /// The form the user wrote that a rewrite built this one from, `None`
    /// for a form the user wrote. A syntax error about this form names
    /// that one.
    origin: Option<Rc<Site>>,
}

impl Site {
    /// What follows the form's keyword.
    pub(super) fn operands(&self, heap: &Heap) -> Stx {
        self.form.cdr(heap).expect("a list form has a keyword")
    }

    /// The form the user wrote that this one stands for.
    fn written(&self) -> Rc<Site> {
        self.origin.clone().unwrap_or_else(|| Rc::new(self.clone()))
    }

    /// The form a syntax error about this one names.
    fn reported(&self) -> &Site {
        self.origin.as_deref().unwrap_or(self)
    }

    /// The origin of what this form expands to in one step: the form the
    /// user wrote for a derived form's rewrite, and none for a macro use's
    /// expansion.
    fn expansion_origin(&self) -> Option<Rc<Site>> {
        self.head.core().map(|_| self.written())
    }
}

/// The variables and the macros of one open clause, or of one scope that
/// shares the frame of the clause it is in.
struct Scope {
    /// The lambda whose frame holds its variables.
    lambda: LambdaId,
    /// The index among the open scopes of the first that shares its frame:
    /// the scope of its lambda's open clause, or the first at the top level.
    first: usize,
    /// The parameters, then the variables the body defines.
    names: Vec<Identifier>,
    /// The variables the body defines, for a scope that shares its frame,
    /// and `None` for a clause, whose [`ClauseAst::defined`] lists them.
    shared: Option<Vec<BindingId>>,
    /// The keywords the scope binds, each with the form that binds it.
    keywords: Vec<(Identifier, Site)>,
    /// The index among the body's variable definitions of the one whose
    /// init is being expanded, or their count once the body's expressions
    /// are. `None` while the body is scanned.
    init: Option<usize>,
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

/// A list form's node, less its children.
enum Shape {
    If {
        alternate: bool,
    },
    /// The assignment of `target`, which `variable` names.
    Set {
        target: VarRef,
        variable: Identifier,
    },
    /// The definition of a variable of the body it is in.
    DefineLocal(BindingId),
    /// The top-level definition of the global `target`, which `variable`
    /// names.
    DefineGlobal {
        target: Target,
        variable: Identifier,
    },
    /// A `define-values` of `defined`, whose ⟨formals⟩ take values as
    /// `shape` has it and read as `formals`.
    DefineValues {
        defined: Defined,
        shape: FormalsShape,
        formals: Value,
    },
    Lambda(LambdaId),
    Begin(usize),
    /// The operand count.
    Call(usize),
}

/// The variables a `define-values` defines, in order.
enum Defined {
    /// Variables of the body it is in.
    Local(Vec<BindingId>),
    /// Globals, at the top level, each with the name it is defined by.
    Global(Vec<(Target, Identifier)>),
}

/// The parts of a `define-values`.
struct ValuesDefinition {
    /// In order.
    variables: Vec<Identifier>,
    /// How its ⟨formals⟩ take values.
    shape: FormalsShape,
    /// Its ⟨formals⟩, as a datum.
    formals: Value,
    /// Its ⟨expression⟩.
    init: Element,
}

/// The spans of the forms the reader read.
struct Spans<'a> {
    /// Where the form came from, with the reader's spans of it.
    origin: Origin<'a>,
    /// The spans of the forms the reader read from the files an `include`
    /// brought in.
    included: FxHashMap<HeapRef, Span>,
    /// The file each source an `include` read is, with those an include
    /// read it from.
    reads: FxHashMap<SourceRead, Reading>,
}

impl Spans<'_> {
    /// The span of the list form `form`: its own when the reader read it,
    /// from the source or from an included file, else `enclosing`, the
    /// innermost enclosing form's. The one place a form's span is looked
    /// up.
    fn get(&self, form: &Stx, enclosing: Option<Span>) -> Option<Span> {
        let Stx::Datum(datum) = form else {
            return enclosing;
        };
        let own = match self.origin {
            Origin::Text { spans, source } => spans.get(*datum).map(|range| Span {
                source: Rc::clone(source),
                range,
            }),
            Origin::Data => None,
        };
        own.or_else(|| self.included.get(&HeapRef::of(*datum)?).cloned())
            .or(enclosing)
    }
}

struct Expander<'a> {
    heap: &'a mut Heap,
    spans: Spans<'a>,
    top: &'a mut TopLevel,
    /// The environment of the form under expansion.
    environment: EnvironmentHandle,
    nodes: Vec<Node>,
    tasks: Vec<Task>,
    results: Vec<NodeId>,
    /// The open path.
    path: FxHashSet<HeapRef>,
    lambdas: Vec<Lambda>,
    bindings: Vec<Variable>,
    /// The open scopes, innermost last: one per open clause, and one per
    /// open scope that shares a clause's frame.
    scopes: Vec<Scope>,
    /// For each identifier an open scope binds, the index in `scopes` of
    /// each such scope with its binding of the identifier, innermost last;
    /// a body's definition comes after the parameter or the keyword it
    /// shadows. An identifier no open scope binds has no entry or an empty
    /// one.
    shadows: FxHashMap<Identifier, Vec<(usize, LocalBinding)>>,
    /// The keywords of the open core forms, innermost last.
    open_keywords: Vec<Identifier>,
    /// Each keyword the open top-level definition rebinds, with that
    /// definition.
    defining: Vec<(Identifier, Site)>,
    /// What the form binds in its environment, which the environment takes
    /// once the form has expanded.
    effects: Effects,
    /// The nodes that read or assign an inserted identifier as a top-level
    /// variable, each with that identifier, by each inserted identifier on
    /// the way to that variable, so a later definition in the form that
    /// binds one of those identifiers itself retargets them.
    forward: FxHashMap<Identifier, Vec<(NodeId, Identifier)>>,
}

/// How many nodes, tasks and open lists an expansion has room for from
/// its start: a small form's, so its stacks take their storage once.
const FORM_NODES: usize = 64;

impl<'a> Expander<'a> {
    fn new(
        heap: &'a mut Heap,
        origin: Origin<'a>,
        top: &'a mut TopLevel,
        environment: EnvironmentHandle,
    ) -> Self {
        Self {
            heap,
            spans: Spans {
                origin,
                included: FxHashMap::default(),
                reads: FxHashMap::default(),
            },
            top,
            environment,
            nodes: Vec::with_capacity(FORM_NODES),
            tasks: Vec::with_capacity(FORM_NODES),
            results: Vec::with_capacity(FORM_NODES),
            path: FxHashSet::with_capacity_and_hasher(FORM_NODES, FxBuildHasher),
            lambdas: vec![Lambda::default()],
            bindings: Vec::new(),
            scopes: Vec::new(),
            shadows: FxHashMap::default(),
            open_keywords: Vec::new(),
            defining: Vec::new(),
            effects: Effects::default(),
            forward: FxHashMap::default(),
        }
    }

    /// Expands `form`, a top-level form.
    fn run(mut self, form: Stx) -> Result<Ast, Error> {
        self.tasks.push(Task::Form {
            stx: form,
            span: None,
            definitions: true,
            holder: None,
            origin: None,
        });
        while let Some(task) = self.tasks.pop() {
            match task {
                Task::Form {
                    stx,
                    span,
                    definitions,
                    holder,
                    origin,
                } => {
                    if let Some(holder) = holder {
                        self.path.insert(holder.into());
                    }
                    self.form(stx, span, definitions, origin)?;
                }
                Task::Build { span, shape } => self.build(span, shape),
                Task::Clause {
                    site,
                    lambda,
                    clause,
                } => self.case_clause(site, lambda, clause)?,
                Task::EndClause { results } => self.end_clause(results),
                Task::Scope {
                    site,
                    lambda,
                    operands,
                } => self.scope(&site, lambda, operands)?,
                Task::EndScope {
                    span,
                    results,
                    operands,
                    parameters,
                } => self.end_scope(span, results, operands, parameters),
                Task::Enter { entered, holder } => self.rejoin(&entered, holder),
                Task::Leave(entered) => self.leave(&entered),
            }
        }
        let effects = mem::take(&mut self.effects);
        self.heap
            .environment_mut(self.environment, |environment, _| {
                environment.commit(effects)
            });
        let body = self.pop();
        debug_assert!(self.results.is_empty(), "the form leaves one node");
        self.lambdas[LambdaId::TOP_LEVEL.0 as usize].clause().body = vec![body];
        let mut ast = Ast {
            nodes: self.nodes,
            lambdas: self.lambdas,
            bindings: self.bindings,
            #[cfg(test)]
            stats: AstStats::default(),
        };
        loops::find(&mut ast);
        let checked = definitions::classify(&mut ast);
        Ok(ast.with_storage(&checked))
    }
}

impl Expander<'_> {
    fn form(
        &mut self,
        stx: Stx,
        span: Option<Span>,
        definitions: bool,
        origin: Option<Rc<Site>>,
    ) -> Result<(), Error> {
        let kind = match stx {
            Stx::Datum(Value::Pair(_)) | Stx::List(_) => {
                return self.list(stx, span, definitions, origin);
            }
            // §4.1.1: "An expression consisting of a variable (section 3.1)
            // is a variable reference."
            Stx::Identifier(name) => {
                let target = self.resolve(&name, span.as_ref())?;
                let node = self.push(NodeKind::Variable(target), span);
                self.note_forward(&name, target, node);
                return Ok(());
            }
            Stx::Vector(_) => NodeKind::Constant(stx.to_datum(self.heap)),
            // §4.1.3: "In Scheme, it is an error" to evaluate `()`.
            Stx::Datum(Value::EmptyList) => {
                return Err(Error::malformed(
                    APPLICATION,
                    Value::EmptyList,
                    self.at(span.as_ref()),
                ));
            }
            // §4.1.2: "Numerical constants, string constants, character
            // constants, vector constants, bytevector constants, and boolean
            // constants evaluate to themselves". A keyword object does
            // too. The reader reads no unspecified, end-of-file,
            // procedure, record, record-type, error-object, promise,
            // comparator, mapping, hashmap, environment or port datum, and
            // each of them evaluates to itself too.
            Stx::Datum(
                datum @ (Value::Fixnum(_)
                | Value::Flonum(_)
                | Value::Char(_)
                | Value::Bool(_)
                | Value::Keyword(_)
                | Value::String(_)
                | Value::Bytevector(_)
                | Value::Vector(_)
                | Value::Native(_)
                | Value::Closure(_)
                | Value::Record(_)
                | Value::RecordType(_)
                | Value::Opaque(_)
                | Value::ErrorObject(_)
                | Value::Promise(_)
                | Value::Comparator(_)
                | Value::Mapping(_)
                | Value::Hashmap(_)
                | Value::Set(_)
                | Value::Bag(_)
                | Value::Environment(_)
                | Value::Port(_)
                | Value::Box(_)
                | Value::Unspecified
                | Value::Eof),
            ) => NodeKind::Constant(datum),
            Stx::Datum(Value::Symbol(_)) => unreachable!("a form holds a symbol as an identifier"),
        };
        self.push(kind, span);
        Ok(())
    }

    /// Expands the list form `form`.
    fn list(
        &mut self,
        form: Stx,
        enclosing: Option<Span>,
        definitions: bool,
        origin: Option<Rc<Site>>,
    ) -> Result<(), Error> {
        let (site, keyword) = self.site(form, enclosing, origin)?;
        if let Some(expanding) = site.head.expanding() {
            let (entered, expanded) = self.expand(expanding, &site, keyword)?;
            self.tasks.extend(entered.map(Task::Leave));
            // What the form expands to is expanded under the form's span, in
            // its place, and before the form leaves the open path, so an
            // entered form's keyword stays open until then. A macro use or a
            // form that splices may expand to definitions where it is one.
            self.tasks.push(Task::Form {
                stx: expanded,
                span: site.span.clone(),
                definitions: definitions && site.head.splices(),
                holder: None,
                origin: site.expansion_origin(),
            });
            return Ok(());
        }
        let (entered, operands) = self.enter_form(&site, keyword)?;
        self.tasks.extend(entered.map(Task::Leave));
        let split = operands.split_first(self.heap);
        let operands = operands.len();
        match (site.head.core(), operands, split) {
            // §4.1.2: "(quote ⟨datum⟩) evaluates to ⟨datum⟩."
            (Some(Core::Quote), 1, Some((quoted, _))) => {
                let datum = quoted.to_datum(self.heap);
                self.push(NodeKind::Constant(datum), site.span);
            }
            // §4.1.5: "(if ⟨test⟩ ⟨consequent⟩ ⟨alternate⟩)" and
            // "(if ⟨test⟩ ⟨consequent⟩)".
            (Some(Core::If), 2 | 3, _) => {
                let alternate = operands == 3;
                self.schedule(&site, Shape::If { alternate }, 1, false);
            }
            // §4.1.6: "(set! ⟨variable⟩ ⟨expression⟩)".
            (Some(Core::Set), 2, Some((Stx::Identifier(name), _))) => {
                let denotation = self.denote_here(&name);
                // An import binds a variable of the library it came from,
                // which no importer assigns, and nothing assigns a variable
                // of the standard environment.
                if let Denotation::Top {
                    binding: environment::Binding::Variable(_),
                    hold: Hold::Fixed | Hold::Imported(_),
                    ..
                } = denotation
                {
                    return Err(Error::immutable_binding(name.plain(), self.location(&site)));
                }
                let target = self.variable(&name, denotation, site.span.as_ref())?;
                if let VarRef::Local(binding) = target {
                    self.bindings[binding.0 as usize].set = true;
                }
                let shape = Shape::Set {
                    target,
                    variable: name,
                };
                self.schedule(&site, shape, 2, false);
            }
            // §5.3.1: "(define ⟨variable⟩ ⟨expression⟩)" at "the outermost
            // level of a program", and §5.4: "syntax definitions can appear
            // at the outermost level or nested within a body".
            (Some(Core::Define | Core::DefineValues | Core::DefineSyntax), ..) if !definitions => {
                return Err(self.definition_not_allowed(&site));
            }
            (Some(Core::Define), ..) => {
                let (variable, init) = self.define_parts(&site)?;
                let target = self.define_target(&variable, &site)?;
                let shape = Shape::DefineGlobal { target, variable };
                self.schedule_define(&site, shape, init);
            }
            // §5.3.3: define-values "is allowed wherever define is
            // allowed".
            (Some(Core::DefineValues), ..) => {
                let parts = self.define_values_parts(&site)?;
                let defined = parts
                    .variables
                    .into_iter()
                    .map(|variable| Ok((self.define_target(&variable, &site)?, variable)))
                    .collect::<Result<_, Error>>()?;
                let shape = Shape::DefineValues {
                    defined: Defined::Global(defined),
                    shape: parts.shape,
                    formals: parts.formals,
                };
                self.schedule_define(&site, shape, parts.init);
            }
            // §4.1.4: "(lambda ⟨formals⟩ ⟨body⟩)", whose ⟨formals⟩ may
            // also be SRFI 89's extended formals.
            (Some(Core::Lambda), 2.., Some((formals, body))) => {
                if let Some((shape, names)) = identifier_formals(self.heap, &formals) {
                    let lambda = self.lambda(&site, LambdaClauses::default());
                    self.parsed_clause(&site, lambda, shape, names, body.list())?;
                } else {
                    self.extended_lambda(&site, &formals, body.list())?;
                }
            }
            // §4.2.9: "(case-lambda ⟨clause⟩ ...)", where "Each ⟨clause⟩
            // is of the form (⟨formals⟩ ⟨body⟩)".
            (Some(Core::CaseLambda), ..) => {
                let lambda = self.lambda(&site, LambdaClauses::Case(Vec::new()));
                let start = self.tasks.len();
                let heap = &*self.heap;
                self.tasks
                    .extend(site.form.spine(heap).skip(1).map(|clause| Task::Clause {
                        site: site.clone(),
                        lambda,
                        clause,
                    }));
                self.tasks[start..].reverse();
            }
            // §4.2.3: "(begin ⟨expression or definition⟩...)" where a
            // definition may appear, "(begin ⟨expression1⟩ ⟨expression2⟩...)"
            // as an ordinary expression.
            (Some(Core::Begin), ..) if definitions || operands > 0 => {
                self.schedule(&site, Shape::Begin(operands), 1, definitions);
            }
            // §5.4: "(define-syntax ⟨keyword⟩ ⟨transformer spec⟩)".
            (Some(Core::DefineSyntax), ..) => {
                let (keyword, spec) = self.define_syntax_parts(&site)?;
                self.define_syntax(&site, keyword, spec)?;
            }
            // §4.3.1: "(let-syntax ⟨bindings⟩ ⟨body⟩)" and
            // "(letrec-syntax ⟨bindings⟩ ⟨body⟩)".
            (Some(Core::LetSyntax | Core::LetrecSyntax), 2.., Some((bindings, body))) => {
                self.let_syntax(&site, &bindings, body.list())?;
            }
            // §4.3.3: "(syntax-error ⟨message⟩ ⟨args⟩ ...)", where
            // "⟨message⟩ is a string literal". It "should signal an error as
            // soon as syntax-error is expanded".
            (Some(Core::SyntaxError), 1.., Some((Stx::Datum(Value::String(message)), _))) => {
                return Err(self.syntax_error(&site, message));
            }
            // §4.1.3: "(⟨operator⟩ ⟨operand1⟩...)". §4.1.4: a lambda's
            // procedure, when called, binds its formals "to fresh locations"
            // and evaluates its body there, which a scope sharing the frame
            // does without making the procedure.
            (None, ..) => match self.direct_lambda(&site, operands) {
                Some(lambda) => {
                    self.tasks.push(Task::Scope {
                        site: site.clone(),
                        lambda,
                        operands,
                    });
                    self.queue(&site, 1, false);
                }
                None => self.schedule(&site, Shape::Call(operands), 0, false),
            },
            _ => return Err(self.malformed(&site)),
        }
        Ok(())
    }

    /// The site the list form `form` is expanded at, inside a form whose
    /// span is `enclosing`: its span and what its head denotes, with the
    /// keyword that heads it when one does.
    fn site(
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
    fn keyword(&mut self, head: &Stx) -> Result<Option<(Identifier, Head)>, Error> {
        let Some(identifier) = head.identifier() else {
            return Ok(None);
        };
        let denotation = self.denote_here(identifier);
        Ok(self
            .head(identifier, denotation)?
            .map(|kind| (identifier.clone(), kind)))
    }

    /// As [`Expander::site`], for a form whose head is `keyword`.
    fn site_headed(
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

    /// Enters the macro use at `site`, which may be an improper list, on the
    /// open path as [`Expander::enter`] has it.
    fn enter_use(&mut self, site: &Site, keyword: Option<Identifier>) -> Result<Entered, Error> {
        match self.enter(&site.form, keyword) {
            Some((_, entered)) => Ok(entered),
            None => Err(self.malformed(site)),
        }
    }

    /// Enters the form at `site`, any list form but a macro use, on the open
    /// path as [`Expander::enter`] has it, unless a rewrite built it over a
    /// proper rest, and gives its operands, which are proper.
    fn enter_form(
        &mut self,
        site: &Site,
        keyword: Option<Identifier>,
    ) -> Result<(Option<Entered>, ProperRest), Error> {
        // A list a rewrite built from a proper rest is proper and acyclic,
        // and its keyword is never a definition's variable, so it is opened
        // without being entered.
        if let Some(length) = site.form.known_length() {
            let operands = ProperRest::operands(&site.form, self.heap, length);
            return Ok((None, operands));
        }
        match self.enter(&site.form, keyword) {
            Some((Some(length), entered)) => {
                let operands = ProperRest::operands(&site.form, self.heap, length);
                Ok((Some(entered), operands))
            }
            Some((None, _)) | None => Err(self.malformed(site)),
        }
    }

    /// Opens the form at `site` and expands it one step by `expanding`:
    /// its entry on the open path, and what it expands to.
    fn expand(
        &mut self,
        expanding: Expanding,
        site: &Site,
        keyword: Option<Identifier>,
    ) -> Result<(Option<Entered>, Stx), Error> {
        match expanding {
            Expanding::Macro(transformer) => {
                let entered = self.enter_use(site, keyword)?;
                Ok((Some(entered), transformer.expand(self, site)?))
            }
            Expanding::Rewrite(rewrite) => {
                let (entered, operands) = self.enter_form(site, keyword)?;
                Ok((entered, rewrite(self, site, operands)?))
            }
        }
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

    /// Queues the expansion of the elements of the list form at `site`
    /// from the `first`th on, in order, then the build of its node.
    fn schedule(&mut self, site: &Site, shape: Shape, first: usize, definitions: bool) {
        self.tasks.push(Task::Build {
            span: site.span.clone(),
            shape,
        });
        self.queue(site, first, definitions);
    }

    /// Queues the expansion of the elements of the list form at `site` from
    /// the `first`th on, in order.
    fn queue(&mut self, site: &Site, first: usize, definitions: bool) {
        let heap = &*self.heap;
        let start = self.tasks.len();
        self.tasks
            .extend(site.form.spine(heap).skip(first).map(|element| Task::Form {
                stx: element.stx,
                span: site.span.clone(),
                definitions,
                holder: element.holder,
                origin: site.origin.clone(),
            }));
        self.tasks[start..].reverse();
    }

    /// Queues the expansion of `init`, the init of the definition at `site`,
    /// then the build of its node, of `shape`.
    fn schedule_define(&mut self, site: &Site, shape: Shape, init: Element) {
        self.tasks
            .extend(Self::define_tasks(site, shape, init).into_iter().rev());
    }

    /// The tasks, in the order they run, that expand `init`, the init of
    /// the definition at `site`, then build its node, of `shape`.
    fn define_tasks(site: &Site, shape: Shape, init: Element) -> [Task; 2] {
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

    /// Adds a lambda whose clauses start as `clauses`, which expanding its
    /// clauses fills, and queues the build of its node, for the form at
    /// `site`.
    fn lambda(&mut self, site: &Site, clauses: LambdaClauses) -> LambdaId {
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
    fn case_clause(&mut self, site: Site, lambda: LambdaId, clause: Element) -> Result<(), Error> {
        if let Some(holder) = clause.holder {
            self.path.insert(holder.into());
        }
        match self.enter(&clause.stx, None) {
            Some((Some(length), entered)) if length >= 2 => self.tasks.push(Task::Leave(entered)),
            _ => return Err(self.malformed(&site)),
        }
        self.clause(&site, lambda, &clause.stx)
    }

    /// Adds the lambda at `site`, whose formals `formals` are extended and
    /// whose body is `body`, and scans its body in a scope that binds the
    /// slots of its formals.
    fn extended_lambda(&mut self, site: &Site, formals: &Stx, body: &Stx) -> Result<(), Error> {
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

    /// Adds a clause to `lambda`, the form at `site`, from `clause`, a list
    /// of formals and then a body, and scans the body in a scope that binds
    /// its parameters.
    fn clause(&mut self, site: &Site, lambda: LambdaId, clause: &Stx) -> Result<(), Error> {
        let formals = clause.car(self.heap).expect("a clause has formals");
        let (shape, names) = self.formals(site, &formals)?;
        let body = clause.cdr(self.heap).expect("a clause has a body");
        self.parsed_clause(site, lambda, shape, names, &body)
    }

    /// Adds a clause to `lambda`, the form at `site`, whose formals have
    /// the shape `shape` and the variables `names` and whose body is
    /// `body`, and scans the body in a scope that binds its parameters.
    fn parsed_clause(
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

    /// Adds a clause to `lambda`, the form at `site`, whose formals have
    /// the shape `shape` and the variables `names`, and opens its scope,
    /// which binds them.
    fn open_clause(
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
    fn open_scope(&mut self) {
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
    fn bind_parameters(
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

    /// The operator of the application at `site`, which passes `operands`
    /// arguments, when it is a `lambda` whose proper formals take that many.
    fn direct_lambda(&self, site: &Site, operands: usize) -> Option<DirectLambda> {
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
    fn scope(&mut self, site: &Site, direct: DirectLambda, operands: usize) -> Result<(), Error> {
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
    fn let_syntax(&mut self, site: &Site, bindings: &Stx, body: &Stx) -> Result<(), Error> {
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

    /// Binds `keyword` to `transformer` in the innermost scope, for the
    /// form at `site`, after `group_index` of its body's variable
    /// definitions.
    fn bind_keyword(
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

    /// Scans `body`, the body of the lambda, `let-syntax` or
    /// `letrec-syntax` at `site`, whose scope is the innermost: its leading
    /// definitions bind variables and macros of that scope, and the
    /// expansion of the variables' inits, then of the expressions after
    /// them, is queued. R7RS §4.1.4: a body that "contains definitions,
    /// represents a letrec* form". §5.3.2: "Note that such a body might not
    /// be apparent until after expansion of other syntax", and "the region
    /// of the binding is the entire ⟨body⟩", so every definition is bound
    /// before any init or expression is expanded.
    fn body(&mut self, site: &Site, body: &Stx) -> Result<(), Error> {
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
                    self.leave(&entered);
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
                self.path.insert(holder.into());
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
                    self.bind_keyword(keyword, transformer, variable_definitions, &definition);
                }
            }
        }
        self.scopes
            .last_mut()
            .expect("a body is in an open scope")
            .init = Some(0);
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

    /// Binds `variable`, which a body defines, as a new variable of the
    /// innermost scope. A parameter or a keyword of the same name is
    /// shadowed for the whole body. R7RS §5.3.2: "⟨variable⟩ is bound
    /// rather than assigned, and the region of the binding is the entire
    /// ⟨body⟩".
    fn define_local(&mut self, variable: &Identifier) -> BindingId {
        let binding = self.bind_variable(variable);
        let scope = self.scopes.last_mut().expect("a body is in an open scope");
        let defined = match &mut scope.shared {
            Some(defined) => defined,
            None => &mut self.lambdas[scope.lambda.0 as usize].clause().defined,
        };
        defined.push(binding);
        binding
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
        });
        scope.names.push(name.clone());
        self.shadows
            .entry(name.clone())
            .or_default()
            .push((depth, LocalBinding::Variable(binding)));
        binding
    }

    /// The shape and the variables, in order, of `formals`, the formals of
    /// the form at `site`, as [`identifier_formals`] reads them. Raises
    /// `malformed` when they are not.
    fn formals(
        &mut self,
        site: &Site,
        formals: &Stx,
    ) -> Result<(FormalsShape, Vec<Identifier>), Error> {
        identifier_formals(self.heap, formals).ok_or_else(|| self.malformed(site))
    }

    /// Closes the innermost scope, whose body is the nodes above the first
    /// `results` of the result stack.
    fn end_clause(&mut self, results: usize) {
        let scope = self.close_scope();
        let body = self.results.split_off(results);
        self.lambdas[scope.lambda.0 as usize].clause().body = body;
    }

    /// Closes the innermost scope, one that shares its frame, and builds
    /// its node at `span`: its body is the nodes above the first `results`
    /// of the result stack, and the `operands` nodes below them are the
    /// values of `parameters`.
    fn end_scope(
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

    /// Closes the innermost scope: what it binds is out of sight.
    fn close_scope(&mut self) -> Scope {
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
    fn denote(&self, identifier: &Identifier, sight: Sight) -> Denotation {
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
    fn here(&self) -> Sight {
        Sight {
            visible: self.scopes.len(),
            environment: self.environment,
        }
    }

    /// What `identifier`, an identifier of the form under expansion,
    /// denotes where [`Expander::here`] looks it up.
    fn denote_here(&self, identifier: &Identifier) -> Denotation {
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
    fn hidden_in(&self, environment: EnvironmentHandle, identifier: &Identifier) -> Option<Bound> {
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
    fn standard(&self, name: Symbol) -> Denotation {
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
    fn denotes(&self, stx: &Stx, name: Symbol) -> bool {
        self.denotes_as(stx, &self.standard(name))
    }

    /// What `table` pairs with the name `stx` denotes here, as
    /// [`Expander::denotes`] matches a name, `None` when it denotes none.
    fn denoted<T: Copy>(&self, stx: &Stx, table: &[(Symbol, T)]) -> Option<T> {
        let denotation = self.denote_here(stx.identifier()?);
        table
            .iter()
            .find(|&&(name, _)| denotation == self.standard(name))
            .map(|&(_, value)| value)
    }

    /// Whether `stx` is an identifier that denotes `denotation` here.
    fn denotes_as(&self, stx: &Stx, denotation: &Denotation) -> bool {
        stx.identifier()
            .is_some_and(|identifier| self.denote_here(identifier) == *denotation)
    }

    /// The variable `identifier` names here, in the form at `span`: the
    /// variable of the innermost open scope that binds it, which becomes a
    /// capture of every lambda between that scope's lambda and the
    /// reference, or else the top-level variable, whose location an unbound
    /// name gets here. A keyword names no variable.
    fn resolve(&mut self, identifier: &Identifier, span: Option<&Span>) -> Result<VarRef, Error> {
        let denotation = self.denote_here(identifier);
        self.variable(identifier, denotation, span)
    }

    /// The variable `identifier` names here, as [`Expander::resolve`] finds
    /// it, given `denotation`, what it denotes here.
    fn variable(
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
            let next = index(captures.len());
            let Entry::Vacant(entry) = captures.entry(binding) else {
                break;
            };
            entry.insert(Capture {
                index: next,
                pending: false,
            });
            end = first;
        }
        Ok(VarRef::Local(binding))
    }

    /// The variable the `define` at `site` binds and the form whose value
    /// it binds it to, with the pair that holds that form when the user
    /// wrote it. §5.3.1: "(define ⟨variable⟩ ⟨expression⟩)", and
    /// "(define (⟨variable⟩ ⟨formals⟩) ⟨body⟩)" or
    /// "(define (⟨variable⟩ . ⟨formal⟩) ⟨body⟩)", which bind ⟨variable⟩ to
    /// "(lambda (⟨formals⟩) ⟨body⟩)" or "(lambda ⟨formal⟩ ⟨body⟩)". That
    /// lambda's keyword is inserted, so it is the core form whatever binds
    /// `lambda` at the definition.
    fn define_parts(&mut self, site: &Site) -> Result<(Identifier, Element), Error> {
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
    fn define_values_parts(&mut self, site: &Site) -> Result<ValuesDefinition, Error> {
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

    /// The location the top-level definition at `site` binds `variable`
    /// to. A keyword it rebinds must not head a form in its own value, where
    /// the keyword still means what it did.
    fn define_target(&mut self, variable: &Identifier, site: &Site) -> Result<Target, Error> {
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
    fn global(&mut self, slot: GlobalSlot) -> GlobalSlot {
        #[cfg(test)]
        {
            self.top.stats.resolutions += 1;
        }
        slot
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

    /// The hidden variable the inserted identifier `identifier` names
    /// through its chain of names: the one the first identifier on it that
    /// a top-level definition bound is bound to, `None` when that is a
    /// keyword or no such definition was made.
    fn hidden_variable(&self, identifier: &Identifier) -> Option<GlobalSlot> {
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
    fn hidden_chain<'i>(&'i self, identifier: &'i Identifier) -> impl Iterator<Item = Link<'i>> {
        let mut open = true;
        links(identifier, self.here()).take_while(move |link| {
            let reached = open && matches!(link.identifier, Identifier::Alias(_));
            open = self
                .hidden_in(link.sight.environment, link.identifier)
                .is_none();
            reached
        })
    }

    /// Records `node` as reading or assigning `identifier` as `target`,
    /// when `identifier` is inserted and `target` is a top-level variable:
    /// under each inserted identifier [`Expander::denote`] passed through to
    /// reach it, up to the first one a top-level definition bound, since a
    /// hidden binding of any of them is what the node then means. Only one
    /// looked up in the form's environment is recorded, as only a binding
    /// there can be made later in the form.
    fn note_forward(&mut self, identifier: &Identifier, target: VarRef, node: NodeId) {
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
    fn define_syntax(&mut self, site: &Site, keyword: Identifier, spec: Stx) -> Result<(), Error> {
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

    /// The keyword the `define-syntax` at `site` binds and its transformer
    /// spec. R7RS §5.4: "(define-syntax ⟨keyword⟩ ⟨transformer spec⟩)".
    fn define_syntax_parts(&mut self, site: &Site) -> Result<(Identifier, Stx), Error> {
        let parts = site
            .operands(self.heap)
            .two_elements(self.heap)
            .and_then(|(keyword, spec)| Some((keyword.stx.identifier()?.clone(), spec.stx)));
        parts.ok_or_else(|| self.malformed(site))
    }

    /// The macro `spec`, the transformer spec of the syntax binding at
    /// `site`, specifies. R7RS §4.3.2: "A ⟨transformer spec⟩ has one of the
    /// following forms", both `syntax-rules`.
    fn transformer(&mut self, site: &Site, spec: Stx) -> Result<Macro, Error> {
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
            self.leave(&entered);
        }
        compiled
    }

    /// The error the `syntax-error` at `site`, whose message is `message`,
    /// raises: its arguments are its irritants, as data.
    fn syntax_error(&mut self, site: &Site, message: StringHandle) -> Error {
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

    fn build(&mut self, span: Option<Span>, shape: Shape) {
        let mut assigned = None;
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
            Shape::Set { target, variable } => {
                assigned = Some((variable, target));
                NodeKind::Set {
                    target,
                    value: self.pop(),
                }
            }
            Shape::DefineLocal(binding) => {
                self.defined_local();
                let name = self.bindings[binding.0 as usize].name;
                NodeKind::Define {
                    target: VarRef::Local(binding),
                    value: self.defined_value(name),
                    unbind: None,
                }
            }
            Shape::DefineGlobal { target, variable } => {
                self.defined_global(&[(target, variable)]);
                let name = self.heap.locations().name(target.slot);
                NodeKind::Define {
                    target: VarRef::Global(target.slot),
                    value: self.defined_value(name),
                    unbind: target.read.then_some(target.slot),
                }
            }
            Shape::DefineValues {
                defined,
                shape,
                formals,
            } => {
                let (targets, unbind) = match defined {
                    Defined::Local(bindings) => {
                        self.defined_local();
                        let targets = bindings.into_iter().map(VarRef::Local).collect();
                        (targets, Vec::new())
                    }
                    Defined::Global(globals) => {
                        self.defined_global(&globals);
                        let read = globals.iter().filter(|(target, _)| target.read);
                        let unbind = read.map(|(target, _)| target.slot).collect();
                        let targets = globals
                            .iter()
                            .map(|(target, _)| VarRef::Global(target.slot));
                        (targets.collect(), unbind)
                    }
                };
                NodeKind::DefineValues {
                    targets,
                    unbind,
                    shape,
                    formals,
                    value: self.pop(),
                }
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
        let node = self.push(kind, span);
        if let Some((variable, target)) = assigned {
            self.note_forward(&variable, target, node);
        }
    }

    /// The node of the init of a definition of a variable named `name`,
    /// the last on the result stack.
    fn defined_value(&mut self, name: Symbol) -> NodeId {
        let value = self.pop();
        // A procedure is named by the variable it is defined as.
        if let NodeKind::Lambda(lambda) = self.nodes[value.0 as usize].kind {
            self.lambdas[lambda.0 as usize].name = Some(name);
        }
        value
    }

    /// Notes that the node of a body's definition is being built, in its
    /// body's scope, once its init is expanded: the init expanded next is
    /// the next definition's.
    fn defined_local(&mut self) {
        let scope = self
            .scopes
            .last_mut()
            .expect("a body's definition is built in its body's scope");
        scope.init = scope.init.map(|init| init + 1);
    }

    /// Notes that the node of a top-level definition of `defined`, globals
    /// with the names they are defined by, is being built, where no scope is
    /// open, once its init is expanded: the keywords it rebinds may head
    /// forms again, and each name it defines is the variable at its
    /// location for the rest of the form.
    fn defined_global(&mut self, defined: &[(Target, Identifier)]) {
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

    /// The length of the list `form`, `None` when it is improper, with the
    /// form as it joined the open path: its first pair, when the reader read
    /// it, and its keyword, when `keyword` names one, stay on the path until
    /// [`Expander::leave`] takes them off. `None` when the list is circular
    /// or its spine meets the open path.
    fn enter(
        &mut self,
        form: &Stx,
        keyword: Option<Identifier>,
    ) -> Option<(Option<usize>, Entered)> {
        let heap = &*self.heap;
        let mut spine = form.spine(heap);
        let mut count = 0;
        let mut first = None;
        for element in spine.by_ref() {
            if let Some(pair) = element.holder {
                if self.path.contains(&pair.into()) {
                    return None;
                }
                if count == 0 {
                    first = Some(pair);
                }
            }
            count += 1;
        }
        let length = spine.acyclic_rest()?.is_empty_list().then_some(count);
        if let Some(first) = first {
            self.path.insert(first.into());
        }
        self.open_keywords.extend(keyword.clone());
        let entered = Entered {
            form: form.clone(),
            keyword,
        };
        Some((length, entered))
    }

    /// Puts `entered` back on the open path as [`Expander::enter`] put it
    /// there, after `holder`, the spine pair that holds it.
    fn rejoin(&mut self, entered: &Entered, holder: Option<PairHandle>) {
        let first = entered
            .form
            .spine(self.heap)
            .next()
            .and_then(|element| element.holder);
        self.path
            .extend(holder.into_iter().chain(first).map(HeapRef::from));
        self.open_keywords.extend(entered.keyword.clone());
    }

    fn leave(&mut self, entered: &Entered) {
        for element in entered.form.spine(self.heap) {
            if let Some(pair) = element.holder {
                self.path.remove(&pair.into());
            }
        }
        if entered.keyword.is_some() {
            debug_assert!(
                self.open_keywords.last() == entered.keyword.as_ref(),
                "forms close in order"
            );
            self.open_keywords.pop();
        }
    }

    fn push(&mut self, kind: NodeKind, span: Option<Span>) -> NodeId {
        let id = NodeId(index(self.nodes.len()));
        self.nodes.push(Node { kind, span });
        self.results.push(id);
        id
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

    fn at(&self, span: Option<&Span>) -> Location {
        Location::within(self.spans.origin.name(self.top), span)
    }

    /// Where a syntax error about the form at `site` is.
    fn location(&self, site: &Site) -> Location {
        self.at(site.reported().span.as_ref())
    }

    /// The form a syntax error about the form at `site` names, as data, and
    /// where it is.
    fn report(&mut self, site: &Site) -> (Value, Location) {
        let form = site.reported().form.to_datum(self.heap);
        (form, self.location(site))
    }

    /// The error that the definition at `site` rebinds `keyword` while its
    /// own meaning depends on it.
    fn keyword_defined_in_use(&mut self, keyword: &Identifier, site: &Site) -> Error {
        let (form, location) = self.report(site);
        Error::keyword_defined_in_use(keyword.plain(), form, location)
    }

    /// The error that the keyword `denotation` names, which the body of the
    /// scope at `depth` defines, is used before its definition: the
    /// keyword, with that definition.
    fn defined_after_use(&mut self, denotation: &Denotation, depth: usize) -> Error {
        let (keyword, definition) = self.scopes[depth]
            .keywords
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
    fn duplicate_variable(&mut self, variable: &Identifier, site: &Site) -> Error {
        let (form, location) = self.report(site);
        Error::duplicate_variable(variable.plain(), form, location)
    }

    /// The error that the definition at `site` stands where no definition
    /// may.
    fn definition_not_allowed(&mut self, site: &Site) -> Error {
        let (form, location) = self.report(site);
        Error::definition_not_allowed(form, location)
    }

    /// The error that the form at `site` is malformed.
    fn malformed(&mut self, site: &Site) -> Error {
        let (form, location) = self.report(site);
        let keyword = match &site.reported().head {
            &Head::Core(core) => core.name(),
            &Head::Macro(_, keyword) => self.heap.symbol_name(keyword),
            Head::Application => APPLICATION,
        };
        Error::malformed(keyword, form, location)
    }
}

#[cfg(test)]
impl Expander<'_> {
    /// What the derived form or macro use `form` rewrites to in one step.
    fn expand_once(&mut self, form: Stx) -> Result<Stx, Error> {
        let (site, keyword) = self.site(form, None, None)?;
        let expanding = site
            .head
            .expanding()
            .expect("the form is a derived form or a macro use");
        let (entered, expanded) = self.expand(expanding, &site, keyword)?;
        if let Some(entered) = entered {
            self.leave(&entered);
        }
        Ok(expanded)
    }
}

#[cfg(test)]
mod tests;
