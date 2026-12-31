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
//! `cond-expand`, `include` and `include-ci` rewrite to a `begin`, and
//! `define-record-type` to a `define-values`, which a body splices in as it
//! does a macro use's expansion. A form read from an included file keeps its own span, under
//! the name the include resolver gave that file.

mod ast;
mod body;
mod build;
mod core;
mod define_forms;
mod definitions;
mod derived;
mod environment;
mod include;
mod lambda;
mod lookup;
mod loops;
mod open_path;
mod report;
mod scopes;
mod site;
mod stx;
mod syntax_rules;
mod top_level;

use std::mem;
use std::rc::Rc;

use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use self::build::{Defined, Shape};
use self::core::Core;
use self::environment::{Effects, Hold};
use self::include::SourceRead;
use self::lambda::{DirectLambda, identifier_formals};
use self::lookup::{Denotation, Sight};
use self::open_path::Entered;
use self::report::APPLICATION;
use self::scopes::{LocalBinding, Scope};
use self::site::{Expanding, Site};
use self::stx::{Element, Identifier, Stx};
use crate::error::{Error, Span};
use crate::heap::{EnvironmentHandle, Heap, HeapRef, PairHandle};
use crate::toplevel::{Reading, TopLevel};
use crate::value::Value;
pub(crate) use ast::*;
pub(crate) use core::SRFI_128_SYNTAX;
pub(crate) use environment::{Environment, Export, ImportConflict};
pub(crate) use include::{Refusal as CondExpandRefusal, select_declarations};

use super::Origin;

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
                let denotation = self.denote_here(&name);
                let target = self.variable(&name, denotation, span.as_ref())?;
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
