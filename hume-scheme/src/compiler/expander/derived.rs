//! The derived forms. Each rewrites, in one step, to a form that is either
//! a core form or a derived form nearer to one, and the expander expands
//! that form in its place, under the span of the form it rewrote. A
//! rewrite checks the syntax of what it reads and raises `malformed` with
//! its keyword when that syntax is broken.
//!
//! A rewrite inserts every keyword it uses as a primitive identifier, which
//! no local binding of the program shadows: the core or derived form it
//! names. The one exception is the internal keyword [`Core::GuardClauses`]
//! that `guard` inserts as the head of its clause list: a core form no
//! environment binds, which no identifier the program wrote can name. A
//! rewrite reaches a procedure in one of two ways. One the report names,
//! such as `cons`, `memv` or `list->vector`, is inserted as a primitive
//! identifier too: the standard environment's variable of that name,
//! whatever the form's environment binds the name to. One the report does
//! not name is embedded as a self-evaluating constant, so the rewrite adds
//! no name to the top-level environment. A variable a rewrite binds for
//! its own use is a fresh identifier, which no identifier the program wrote
//! can name.
//!
//! A rewrite gets its form's operands as a [`ProperRest`], and a list it
//! builds with [`Stx::derived`] over a proper rest is opened without a walk
//! of its spine, so a rewrite that reads its form one element at a time,
//! such as `and`, rewrites each remainder in constant time.

use std::{iter, mem};

use rustc_hash::{FxHashMap, FxHashSet};

use super::core::Core;
use super::include;
use super::stx::{self, Element, Identifier, InsertedKeyword, OpenObjects, ProperRest, Stx};
use super::{Expander, Site};
use crate::builtin::Builtin;
use crate::code::{ExtendedFormals, FormalsShape, NamedFormal, Relation};
use crate::comparators::{Invoker, hash};
use crate::control;
use crate::error::Error;
use crate::heap::{Heap, HeapRef, RecordOp};
use crate::operation::Operation;
use crate::records;
use crate::symbol::Symbol;
use crate::value::{EqvKey, Value};

/// Rewrites the derived form at `site` one step.
pub(super) type Rewrite = fn(&mut Expander<'_>, &Site, ProperRest) -> Result<Stx, Error>;

/// How the expander handles a core form.
#[derive(Clone, Copy)]
pub(super) enum Expansion {
    /// It builds the form's node itself.
    Node,
    /// The form is derived, and this function rewrites it one step.
    Rewrite(Rewrite),
    /// The form is derived and stands for what this function rewrites it
    /// to, as `begin` stands for its forms, so a definition among them is a
    /// definition where the form is.
    Splice(Rewrite),
}

impl Expansion {
    /// How the expander handles `core`.
    pub(super) fn of(core: Core) -> Self {
        match core {
            Core::Let => Self::Rewrite(let_),
            Core::LetStar => Self::Rewrite(let_star),
            Core::Letrec => Self::Rewrite(letrec),
            Core::LetrecStar => Self::Rewrite(letrec_star),
            Core::And => Self::Rewrite(and),
            Core::Or => Self::Rewrite(or),
            Core::When => Self::Rewrite(when),
            Core::Unless => Self::Rewrite(unless),
            Core::Cond => Self::Rewrite(cond),
            Core::Case => Self::Rewrite(case),
            Core::Do => Self::Rewrite(do_),
            Core::Quasiquote => Self::Rewrite(quasiquote),
            Core::CondExpand => Self::Splice(include::cond_expand),
            Core::Include => Self::Splice(include::include),
            Core::IncludeCi => Self::Splice(include::include_ci),
            Core::DefineRecordType => Self::Splice(define_record_type),
            Core::LetValues => Self::Rewrite(let_values),
            Core::LetStarValues => Self::Rewrite(let_star_values),
            Core::Parameterize => Self::Rewrite(parameterize),
            Core::Guard => Self::Rewrite(guard),
            Core::GuardClauses => Self::Rewrite(guard_clauses),
            Core::Delay => Self::Rewrite(delay),
            Core::DelayForce => Self::Rewrite(delay_force),
            Core::HashBound => Self::Rewrite(hash_bound),
            Core::HashSalt => Self::Rewrite(hash_salt),
            Core::ComparatorIf => Self::Rewrite(comparator_if),
            Core::Quote
            | Core::If
            | Core::Define
            | Core::DefineValues
            | Core::Set
            | Core::Begin
            | Core::Lambda
            | Core::CaseLambda
            | Core::DefineSyntax
            | Core::SyntaxRules
            | Core::SyntaxError
            | Core::LetSyntax
            | Core::LetrecSyntax => Self::Node,
        }
    }

    /// The function that rewrites the form, `None` for a form whose node
    /// the expander builds itself.
    pub(super) fn rewrite(self) -> Option<Rewrite> {
        match self {
            Self::Node => None,
            Self::Rewrite(rewrite) | Self::Splice(rewrite) => Some(rewrite),
        }
    }
}

/// R7RS §4.2.2: "(let ⟨bindings⟩ ⟨body⟩)" is
/// `((lambda (⟨variable⟩ ...) ⟨body⟩) ⟨init⟩ ...)`, so the inits are
/// evaluated left to right, as a call's operands are. §4.2.4: named let
/// "(let ⟨variable⟩ ⟨bindings⟩ ⟨body⟩)" binds ⟨variable⟩ "within ⟨body⟩ to a
/// procedure whose formal arguments are the bound variables and whose body
/// is ⟨body⟩", which is
/// `((let () (define ⟨variable⟩ (lambda (⟨variable⟩ ...) ⟨body⟩)) ⟨variable⟩) ⟨init⟩ ...)`:
/// the inits are outside its region.
fn let_(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let (tag, rest) = match operands.split_first(heap) {
        Some((Stx::Identifier(tag), rest)) => (Some(tag), rest),
        _ => (None, operands),
    };
    let (bindings, body) = bindings_and_body(expander, site, &rest)?;
    Ok(let_of(tag, bindings, body))
}

/// What `(let ⟨tag⟩ ((⟨variable⟩ ⟨init⟩) ...) . ⟨body⟩)` rewrites to, of
/// `bindings` already read, a named `let` when `tag` is some. A rewrite
/// that binds variables as `let` does builds its form here, so the
/// bindings are not read again.
fn let_of(tag: Option<Identifier>, bindings: Vec<(Identifier, Stx)>, body: ProperRest) -> Stx {
    let (variables, inits): (Vec<Identifier>, Vec<Stx>) = bindings.into_iter().unzip();
    let formals = Stx::proper(variables.into_iter().map(Stx::Identifier).collect());
    let procedure = Stx::derived(
        InsertedKeyword::Primitive(Symbol::LAMBDA),
        vec![formals],
        body,
    );
    let operator = match tag {
        None => procedure,
        Some(tag) => {
            let scope = vec![definition(tag.clone(), procedure), Stx::Identifier(tag)];
            body_scope(ProperRest::of(scope))
        }
    };
    Stx::proper(iter::once(operator).chain(inits).collect())
}

/// R7RS §4.2.2: "(let* ⟨bindings⟩ ⟨body⟩)", whose "bindings are performed
/// sequentially from left to right", and "The ⟨variable⟩s need not be
/// distinct". So `(let* () ⟨body⟩)` is `(let () ⟨body⟩)`, and
/// `(let* (⟨binding1⟩ ... ⟨bindingn⟩) ⟨body⟩)` is
/// `(let (⟨binding1⟩) ... (let (⟨bindingn⟩) ⟨body⟩))`. The last `let` takes
/// the ⟨body⟩ as its own, since a definition there shadows a variable of the
/// same name for the whole ⟨body⟩, as it would in an inner `(let () ⟨body⟩)`.
fn let_star(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let parts = head_and_body(heap, &operands).and_then(|(list, body)| {
        let bindings = list.proper_list_of(heap, |stx| binding(heap, &stx))?;
        Some((bindings, body))
    });
    let Some((bindings, body)) = parts else {
        return Err(expander.malformed(site));
    };
    Ok(nested(bindings, body, |binding, body| {
        let_of(None, vec![binding], body)
    }))
}

/// The forms `let*` and `let*-values` rewrite to, from their `bindings` and
/// their `body`: `scope` of each binding over what follows it, the ⟨body⟩
/// for the last binding and the next binding's form for each other, or the
/// rewrite of `(let () ⟨body⟩)` when there is none.
fn nested<B>(
    mut bindings: Vec<B>,
    body: ProperRest,
    mut scope: impl FnMut(B, ProperRest) -> Stx,
) -> Stx {
    let Some(last) = bindings.pop() else {
        return body_scope(body);
    };
    let innermost = scope(last, body);
    bindings
        .into_iter()
        .rev()
        .fold(innermost, |inner, binding| {
            scope(binding, ProperRest::of(vec![inner]))
        })
}

/// R7RS §4.2.2: "(letrec ⟨bindings⟩ ⟨body⟩)": "the ⟨init⟩s are evaluated
/// in the resulting environment ..., each ⟨variable⟩ is assigned to the
/// result of the corresponding ⟨init⟩", and "if it is not possible to
/// evaluate each ⟨init⟩ without assigning or referring to the value of any
/// ⟨variable⟩, it is an error". So `(letrec ((⟨variable⟩ ⟨init⟩) ...) ⟨body⟩)`
/// is `(letrec* ((t ⟨init⟩) ... (⟨variable⟩ t) ...) ⟨body⟩)` with a fresh
/// `t` per variable: every init runs, left to right, before any variable
/// is assigned, so an init that reaches a variable finds it unassigned.
fn letrec(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let (bindings, body) = bindings_and_body(expander, site, &operands)?;
    let temporaries: Vec<Identifier> = bindings
        .iter()
        .map(|(variable, _)| fresh(expander, variable.clone()))
        .collect();
    let (variables, inits): (Vec<Identifier>, Vec<Stx>) = bindings.into_iter().unzip();
    let assigned: Vec<(Identifier, Stx)> = variables
        .into_iter()
        .zip(temporaries.iter().cloned().map(Stx::Identifier))
        .collect();
    let initialized = temporaries.into_iter().zip(inits);
    Ok(letrec_star_of(initialized.chain(assigned).collect(), body))
}

/// R7RS §4.2.2: "(letrec* ⟨bindings⟩ ⟨body⟩)": "each ⟨variable⟩ is assigned
/// in left-to-right order to the result of evaluating the corresponding
/// ⟨init⟩", which is what a body's definitions do, so it is
/// `((lambda () (define ⟨variable⟩ ⟨init⟩) ... ((lambda () ⟨body⟩))))`. The
/// ⟨body⟩ is a body of its own, "a sequence of zero or more definitions
/// followed by one or more expressions", whose definitions bind in a scope
/// inside the variables'.
fn letrec_star(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let (bindings, body) = bindings_and_body(expander, site, &operands)?;
    Ok(letrec_star_of(bindings, body))
}

/// What `(letrec* ((⟨variable⟩ ⟨init⟩) ...) . ⟨body⟩)` rewrites to, of
/// `bindings` already read. `letrec` ends here too, so the bindings it
/// builds are not read again.
fn letrec_star_of(bindings: Vec<(Identifier, Stx)>, body: ProperRest) -> Stx {
    let definitions = bindings
        .into_iter()
        .map(|(variable, init)| definition(variable, init));
    let outer = definitions.chain(iter::once(body_scope(body))).collect();
    body_scope(ProperRest::of(outer))
}

/// R7RS §4.2.2: "(let-values ⟨mv binding spec⟩ ⟨body⟩)", where "It is an
/// error for a variable to appear more than once in the set of ⟨formals⟩".
/// "The ⟨init⟩s are evaluated in the current environment (in some
/// unspecified order) as if by invoking call-with-values, and the variables
/// occurring in the ⟨formals⟩ are bound to fresh locations holding the
/// values returned by the ⟨init⟩s". So it is
/// `(let () (define-values ⟨formals1′⟩ ⟨init1⟩) ... (let ((v v′) ...) ⟨body⟩))`,
/// each ⟨formals′⟩ being its ⟨formals⟩ with each variable `v` renamed to a
/// fresh `v′`: no ⟨init⟩ sees a variable, and the inits run left to right.
fn let_values(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let (bindings, body) = values_bindings(expander, site, &operands)?;
    distinct(
        expander,
        site,
        bindings.iter().flat_map(|binding| &binding.variables),
    )?;
    let mut definitions = Vec::with_capacity(bindings.len());
    let mut renames = Vec::new();
    for binding in bindings {
        let (definition, renamed) = values_definition(expander, binding);
        definitions.push(definition);
        renames.extend(renamed);
    }
    Ok(values_scope(definitions, renames, body))
}

/// R7RS §4.2.2: "(let*-values ⟨mv binding spec⟩ ⟨body⟩)", where "In each
/// ⟨formals⟩, it is an error if any variable appears more than once", and
/// "the ⟨init⟩s are evaluated and bindings created sequentially from left
/// to right, with the region of the bindings of each ⟨formals⟩ including
/// the ⟨init⟩s to its right as well as ⟨body⟩". So `(let*-values ()
/// ⟨body⟩)` is `(let () ⟨body⟩)`, and each binding wraps what follows it
/// as `let-values` would with that binding alone. The last binding's
/// inner `let` takes the ⟨body⟩ as its own, as `let*`'s last `let` does.
fn let_star_values(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let (bindings, body) = values_bindings(expander, site, &operands)?;
    for binding in &bindings {
        distinct(expander, site, &binding.variables)?;
    }
    Ok(nested(bindings, body, |binding, body| {
        let (definition, renames) = values_definition(expander, binding);
        values_scope(vec![definition], renames, body)
    }))
}

/// R7RS §4.2.6: "(parameterize ((⟨param1⟩ ⟨value1⟩) ...) ⟨body⟩)", whose
/// "⟨param⟩ and ⟨value⟩ expressions are evaluated in an unspecified order".
/// This one evaluates them left to right, as a call's operands are, so it is
/// `(P (lambda () ⟨body⟩) ⟨param1⟩ ⟨value1⟩ ...)`, P being the procedure that
/// makes the bindings and calls the thunk with them in effect. P is
/// embedded as a constant: the report names no such procedure. The thunk's
/// body is a body of its own, whose definitions are local to it.
fn parameterize(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let Some((bindings, body)) = paired_bindings_and_body(expander.heap, &operands) else {
        return Err(expander.malformed(site));
    };
    let (_, procedure) = control::PARAMETERIZE.alloc(expander.heap);
    let operands = bindings
        .into_iter()
        .flat_map(|(parameter, value)| [parameter, value]);
    Ok(Stx::proper(
        [Stx::of(Value::Native(procedure)), thunk(body)]
            .into_iter()
            .chain(operands)
            .collect(),
    ))
}

/// R7RS §4.2.7: "(guard (⟨variable⟩ ⟨cond clause1⟩ ⟨cond clause2⟩ ...)
/// ⟨body⟩)": the handler of ⟨body⟩ binds the raised object to ⟨variable⟩
/// and "within the scope of that binding, evaluates the clauses as if they
/// were the clauses of a cond expression", and "If every ⟨cond clause⟩'s
/// ⟨test⟩ evaluates to #f and there is no else clause, then
/// raise-continuable is invoked on the raised object". So it is
/// `(G (lambda (⟨variable⟩) (C ⟨cond clause⟩ ...)) (lambda () ⟨body⟩))`, G
/// being the procedure that calls the body with that selector as the
/// guard's handler, embedded as a constant: the report names no such
/// procedure. C is the internal form [`guard_clauses`] rewrites, which
/// reads the clauses where ⟨variable⟩ is bound, so a variable named `else`
/// or `=>` is no auxiliary keyword in them.
fn guard(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let parts = head_and_body(heap, &operands).and_then(|(spec, body)| {
        let variable = spec.car(heap)?.identifier()?.clone();
        let clauses = spec.cdr(heap)?.proper_rest(heap)?;
        if clauses.is_empty() {
            return None;
        }
        Some((variable, clauses, body))
    });
    let Some((variable, clauses, body)) = parts else {
        return Err(expander.malformed(site));
    };
    let selector = Stx::proper(vec![
        keyword(Symbol::LAMBDA),
        Stx::proper(vec![Stx::Identifier(variable)]),
        Stx::derived(
            InsertedKeyword::Internal(Core::GuardClauses),
            Vec::new(),
            clauses,
        ),
    ]);
    let (_, procedure) = control::GUARD.alloc(expander.heap);
    Ok(Stx::proper(vec![
        Stx::of(Value::Native(procedure)),
        selector,
        thunk(body),
    ]))
}

/// The body of a `guard`'s selector, `(C ⟨cond clause⟩ ...)` as [`guard`]
/// rewrites it: `(cond ⟨clause′⟩ ... (else #f))`. Each ⟨clause′⟩ yields a
/// thunk of its clause's result, which is never `#f`, so the guard calls the
/// thunk in its place and the clause's expressions stay in a tail context:
/// `(⟨test⟩ ⟨expression⟩ ...)` becomes
/// `(⟨test⟩ (lambda () (cond (else ⟨expression⟩ ...))))`, `(⟨test⟩)` becomes
/// `(⟨test⟩ => (lambda (t) (lambda () t)))`, and `(⟨test⟩ => ⟨receiver⟩)`
/// becomes `(⟨test⟩ => (lambda (t) (lambda () (⟨receiver⟩ t))))` with a fresh
/// `t`. An else clause yields its thunk in place of `(else #f)`.
fn guard_clauses(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let clauses = operands.list().clone();
    let mut spine = clauses.spine(heap).peekable();
    let mut selected = vec![keyword(Symbol::COND)];
    let mut otherwise = Stx::of(Value::Bool(false));
    while let Some(element) = spine.next() {
        let clause = match classify(expander, &element.stx, spine.peek().is_none()) {
            Some(Clause::Else(Consequent::Sequence(body))) => {
                otherwise = guard_result(body);
                continue;
            }
            Some(Clause::Test(test, Consequent::Sequence(body))) if body.is_empty() => {
                guard_receiver(expander, test, |value| value.clone())
            }
            Some(Clause::Test(test, Consequent::Sequence(body))) => {
                Stx::proper(vec![test, guard_result(body)])
            }
            Some(Clause::Test(test, Consequent::Receiver(receiver))) => {
                guard_receiver(expander, test, |value| {
                    Stx::proper(vec![receiver, value.clone()])
                })
            }
            Some(Clause::Else(Consequent::Receiver(_))) | None => {
                return Err(expander.malformed(site));
            }
        };
        selected.push(clause);
    }
    selected.push(Stx::proper(vec![keyword(Symbol::ELSE), otherwise]));
    Ok(Stx::proper(selected))
}

/// R7RS §4.2.5: "(delay ⟨expression⟩) returns an object called a promise
/// which at some point in the future can be asked (by the force procedure)
/// to evaluate ⟨expression⟩", and `delay-force` is the same for an
/// ⟨expression⟩ that evaluates to a promise. Each is
/// `(D (lambda () ⟨expression⟩))`, D being the procedure that makes the
/// promise of a thunk, embedded as a constant: the report names no such
/// procedure.
fn delay(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    promise_of_thunk(expander, site, operands, &control::DELAY)
}

/// SRFI 128: "(hash-bound)" is "the current bound as a positive exact
/// integer", which is the constant [`hash::BOUND`].
fn hash_bound(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    constant(expander, site, &operands, hash::BOUND)
}

/// SRFI 128: "(hash-salt)" is a non-negative exact integer below the bound,
/// which is the constant [`hash::SALT`].
fn hash_salt(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    constant(expander, site, &operands, hash::SALT)
}

/// SRFI 128: "(comparator-if<=> [⟨comparator⟩] ⟨object1⟩ ⟨object2⟩ ⟨less-than⟩
/// ⟨equal-to⟩ ⟨greater-than⟩)": "It is an error unless ⟨comparator⟩ evaluates
/// to a comparator and ⟨object1⟩ and ⟨object2⟩ evaluate to objects that the
/// comparator can handle", and "If ⟨comparator⟩ is omitted, a default
/// comparator is used." So it is `((lambda (c a b) (T c a) (T c b) (if (L c a b)
/// ⟨less-than⟩ (if (E c a b) ⟨equal-to⟩ ⟨greater-than⟩))) ⟨comparator⟩ ⟨object1⟩
/// ⟨object2⟩)`, T being `comparator-check-type`, L `<?` and E `=?`, embedded
/// as constants, so each operand is evaluated once and only one branch is.
fn comparator_if(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let Some(mut items) = operands.list().proper_list_of(expander.heap, Some) else {
        return Err(expander.malformed(site));
    };
    let comparator = match items.len() {
        5 => Stx::of(Value::Comparator(expander.heap.default_comparator())),
        6 => items.remove(0),
        _ => return Err(expander.malformed(site)),
    };
    let Ok([first, second, less, equal, greater]) = <[Stx; 5]>::try_from(items) else {
        unreachable!("five operands follow the comparator");
    };
    let mut embed = |builtin: Builtin| Stx::of(Value::Native(builtin.alloc(expander.heap).1));
    let check = embed(Builtin::operation(Operation::Invoke(Invoker::CheckType)));
    let precedes = embed(Builtin::operation(Operation::Compare(Relation::Less)));
    let equals = embed(Builtin::operation(Operation::Compare(Relation::Equal)));
    let variables = [(); 3].map(|()| fresh(expander, Identifier::Symbol(Symbol::COMPARATOR_IF)));
    let [c, a, b] = variables.clone().map(Stx::Identifier);
    let ask = |procedure: Stx| Stx::proper(vec![procedure, c.clone(), a.clone(), b.clone()]);
    let body = Stx::proper(vec![
        keyword(Symbol::IF),
        ask(precedes),
        less,
        Stx::proper(vec![keyword(Symbol::IF), ask(equals), equal, greater]),
    ]);
    let checked = |object: &Stx| Stx::proper(vec![check.clone(), c.clone(), object.clone()]);
    let procedure = Stx::proper(vec![
        keyword(Symbol::LAMBDA),
        Stx::proper(variables.map(Stx::Identifier).to_vec()),
        checked(&a),
        checked(&b),
        body,
    ]);
    Ok(Stx::proper(vec![procedure, comparator, first, second]))
}

/// The rewrite of a form with no operand to the exact integer `value`.
fn constant(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: &ProperRest,
    value: i64,
) -> Result<Stx, Error> {
    if !operands.is_empty() {
        return Err(expander.malformed(site));
    }
    Ok(Stx::of(Value::Fixnum(value)))
}

/// `delay-force`: see [`delay`].
fn delay_force(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    promise_of_thunk(expander, site, operands, &control::DELAY_FORCE)
}

/// The rewrite of a form of one expression to a call of `maker` on a thunk
/// of that expression.
fn promise_of_thunk(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
    maker: &Builtin,
) -> Result<Stx, Error> {
    if operands.len() != 1 {
        return Err(expander.malformed(site));
    }
    let (_, maker) = maker.alloc(expander.heap);
    Ok(Stx::proper(vec![
        Stx::of(Value::Native(maker)),
        thunk(operands),
    ]))
}

/// `(lambda () (cond (else ⟨expression⟩ ...)))`, the thunk of a `guard`
/// clause whose expressions are `body`. A `begin` in the lambda's body
/// would take definitions, which a clause does not.
fn guard_result(body: ProperRest) -> Stx {
    let otherwise = Stx::derived(InsertedKeyword::Primitive(Symbol::ELSE), Vec::new(), body);
    thunk(ProperRest::of(vec![Stx::proper(vec![
        keyword(Symbol::COND),
        otherwise,
    ])]))
}

/// `(⟨test⟩ => (lambda (t) (lambda () ⟨result⟩)))`, a `guard` clause whose
/// thunk evaluates the expression `result` builds from the fresh `t`.
fn guard_receiver(expander: &Expander<'_>, test: Stx, result: impl FnOnce(&Stx) -> Stx) -> Stx {
    let receiver = fresh_procedure(expander, Symbol::GUARD, |value| {
        thunk(ProperRest::of(vec![result(value)]))
    });
    Stx::proper(vec![test, keyword(Symbol::ARROW), receiver])
}

/// One binding of a `let-values` or `let*-values`.
struct ValuesBinding {
    /// How its ⟨formals⟩ take values.
    shape: FormalsShape,
    /// The variables of its ⟨formals⟩, in order.
    variables: Vec<Identifier>,
    init: Stx,
}

/// The bindings and the ⟨body⟩ of the `let-values` or `let*-values` at
/// `site`. R7RS §4.2.2: "⟨Mv binding spec⟩ has the form ((⟨formals1⟩
/// ⟨init1⟩) ...)", and ⟨body⟩ ends in "a sequence of one or more
/// expressions".
fn values_bindings(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: &ProperRest,
) -> Result<(Vec<ValuesBinding>, ProperRest), Error> {
    let Some((bindings, body)) = paired_bindings_and_body(expander.heap, operands) else {
        return Err(expander.malformed(site));
    };
    let bindings = bindings
        .into_iter()
        .map(|(formals, init)| {
            let (shape, variables) = expander.formals(site, &formals)?;
            Ok(ValuesBinding {
                shape,
                variables,
                init,
            })
        })
        .collect::<Result<_, Error>>()?;
    Ok((bindings, body))
}

/// `(define-values ⟨formals′⟩ ⟨init⟩)` for `binding`, ⟨formals′⟩ being its
/// ⟨formals⟩ with each variable `v` renamed to a fresh `v′`, and the
/// `(v v′)` that binds each variable to its fresh one.
fn values_definition(
    expander: &Expander<'_>,
    binding: ValuesBinding,
) -> (Stx, Vec<(Identifier, Stx)>) {
    let renamed: Vec<Identifier> = binding
        .variables
        .iter()
        .map(|variable| fresh(expander, variable.clone()))
        .collect();
    let mut formals: Vec<Stx> = renamed.iter().cloned().map(Stx::Identifier).collect();
    let formals = if binding.shape.rest {
        let rest = formals
            .pop()
            .expect("formals with a rest have its variable");
        Stx::list(formals, rest)
    } else {
        Stx::proper(formals)
    };
    let renames = binding
        .variables
        .into_iter()
        .zip(renamed)
        .map(|(variable, renamed)| (variable, Stx::Identifier(renamed)))
        .collect();
    let definition = Stx::proper(vec![keyword(Symbol::DEFINE_VALUES), formals, binding.init]);
    (definition, renames)
}

/// The rewrite of `(let () ⟨definition⟩ ... (let (⟨rename⟩ ...) . ⟨body⟩))`:
/// the definitions bind the fresh variables in a scope that shares its
/// frame, and the inner `let` binds each variable to its fresh one around
/// `body`, a list of forms.
fn values_scope(definitions: Vec<Stx>, renames: Vec<(Identifier, Stx)>, body: ProperRest) -> Stx {
    let inner = let_of(None, renames, body);
    let scope = definitions.into_iter().chain(iter::once(inner)).collect();
    body_scope(ProperRest::of(scope))
}

/// R7RS §4.2.1: "(and ⟨test1⟩ ...)": "If there are no expressions, then #t
/// is returned", and otherwise "if any expression evaluates to #f ..., then
/// #f is returned. Any remaining expressions are not evaluated." So
/// `(and ⟨test⟩)` is ⟨test⟩, and `(and ⟨test⟩ . ⟨rest⟩)` is
/// `(if ⟨test⟩ (and . ⟨rest⟩) #f)`.
fn and(expander: &mut Expander<'_>, _: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let Some((test, rest)) = operands.split_first(heap) else {
        return Ok(Stx::of(Value::Bool(true)));
    };
    if rest.is_empty() {
        return Ok(test);
    }
    Ok(Stx::proper(vec![
        keyword(Symbol::IF),
        test,
        Stx::derived(InsertedKeyword::Primitive(Symbol::AND), Vec::new(), rest),
        Stx::of(Value::Bool(false)),
    ]))
}

/// R7RS §4.2.1: "(or ⟨test1⟩ ...)": "the value of the first expression that
/// evaluates to a true value ... is returned. Any remaining expressions are
/// not evaluated. If all expressions evaluate to #f or if there are no
/// expressions, then #f is returned." So `(or ⟨test⟩)` is ⟨test⟩, and
/// `(or ⟨test⟩ . ⟨rest⟩)` is `((lambda (x) (if x x (or . ⟨rest⟩))) ⟨test⟩)`
/// with a fresh `x`, which evaluates ⟨test⟩ once.
fn or(expander: &mut Expander<'_>, _: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let Some((test, rest)) = operands.split_first(heap) else {
        return Ok(Stx::of(Value::Bool(false)));
    };
    if rest.is_empty() {
        return Ok(test);
    }
    Ok(bind_fresh(expander, Symbol::OR, test, |value| {
        Stx::proper(vec![
            keyword(Symbol::IF),
            value.clone(),
            value.clone(),
            Stx::derived(InsertedKeyword::Primitive(Symbol::OR), Vec::new(), rest),
        ])
    }))
}

/// R7RS §4.2.1: "(when ⟨test⟩ ⟨expression1⟩ ⟨expression2⟩ ...)": "if it
/// evaluates to a true value, the expressions are evaluated in order. The
/// result of the when expression is unspecified." So it is
/// `(if ⟨test⟩ (begin ⟨expression1⟩ ⟨expression2⟩ ...))`.
fn when(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let Some((test, body)) = head_and_body(heap, &operands) else {
        return Err(expander.malformed(site));
    };
    Ok(Stx::proper(vec![keyword(Symbol::IF), test, sequence(body)]))
}

/// R7RS §4.2.1: "(unless ⟨test⟩ ⟨expression1⟩ ⟨expression2⟩ ...)": "if it
/// evaluates to #f, the expressions are evaluated in order. The result of
/// the unless expression is unspecified." So it is
/// `(if ⟨test⟩ (if #f #f) (begin ⟨expression1⟩ ⟨expression2⟩ ...))`.
fn unless(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let Some((test, body)) = head_and_body(heap, &operands) else {
        return Err(expander.malformed(site));
    };
    Ok(Stx::proper(vec![
        keyword(Symbol::IF),
        test,
        unspecified(),
        sequence(body),
    ]))
}

/// R7RS §4.2.1: "(cond ⟨clause1⟩ ⟨clause2⟩ ...)", where a clause is
/// "(⟨test⟩ ⟨expression1⟩ ...)" or "(⟨test⟩ => ⟨expression⟩)", and "The
/// last ⟨clause⟩ can be an “else clause,” which has the form
/// (else ⟨expression1⟩ ⟨expression2⟩ ...)". The first clause whose test is
/// true is chosen. "If the selected ⟨clause⟩ contains only the ⟨test⟩ and
/// no ⟨expression⟩s, then the value of the ⟨test⟩ is returned", a `=>`
/// clause's procedure "is then called on the value of the ⟨test⟩", and "If
/// all ⟨test⟩s evaluate to #f, and there is no else clause, then the result
/// of the conditional expression is unspecified". So
/// `(cond (else ⟨expression⟩ ...))` is `(begin ⟨expression⟩ ...)`, and for
/// the first clause and the ⟨rest⟩, with ⟨next⟩ `(cond . ⟨rest⟩)`, or
/// `(if #f #f)` when no clause is left: `(cond (⟨test⟩) . ⟨rest⟩)` is
/// `(or ⟨test⟩ ⟨next⟩)`, `(cond (⟨test⟩ => ⟨receiver⟩) . ⟨rest⟩)` is
/// `((lambda (x) (if x (⟨receiver⟩ x) ⟨next⟩)) ⟨test⟩)` with a fresh `x`,
/// and `(cond (⟨test⟩ ⟨expression⟩ ...) . ⟨rest⟩)` is
/// `(if ⟨test⟩ (begin ⟨expression⟩ ...) ⟨next⟩)`. §3.5: when the
/// `cond` is in a tail context, "the (implied) call to the procedure that
/// results from the evaluation of ⟨expression2⟩ is in a tail context".
fn cond(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let Some((clause, rest)) = operands.split_first(heap) else {
        return Err(expander.malformed(site));
    };
    let (test, consequent) = match classify(expander, &clause, rest.is_empty()) {
        Some(Clause::Test(test, consequent)) => (test, consequent),
        Some(Clause::Else(Consequent::Sequence(body))) => return Ok(sequence(body)),
        Some(Clause::Else(Consequent::Receiver(_))) | None => return Err(expander.malformed(site)),
    };
    let next = if rest.is_empty() {
        unspecified()
    } else {
        Stx::derived(InsertedKeyword::Primitive(Symbol::COND), Vec::new(), rest)
    };
    Ok(match consequent {
        Consequent::Sequence(body) if body.is_empty() => {
            Stx::proper(vec![keyword(Symbol::OR), test, next])
        }
        Consequent::Sequence(body) => {
            Stx::proper(vec![keyword(Symbol::IF), test, sequence(body), next])
        }
        Consequent::Receiver(receiver) => bind_fresh(expander, Symbol::ARROW, test, |value| {
            Stx::proper(vec![
                keyword(Symbol::IF),
                value.clone(),
                Stx::proper(vec![receiver, value.clone()]),
                next,
            ])
        }),
    })
}

/// R7RS §4.2.1: "(case ⟨key⟩ ⟨clause1⟩ ⟨clause2⟩ ...)": "⟨Key⟩ is evaluated
/// and its result is compared against each ⟨datum⟩. If the result of
/// evaluating ⟨key⟩ is the same (in the sense of eqv?; see section 6.1) to
/// a ⟨datum⟩, then the expressions in the corresponding ⟨clause⟩ are
/// evaluated", a `=>` clause's procedure "is then called on the value of
/// the ⟨key⟩", and with no match and no else clause "the result of the
/// case expression is unspecified". So it is
/// `((lambda (x) ⟨dispatch⟩) ⟨key⟩)` with a fresh `x`, where a clause
/// `((⟨datum⟩ ...) ⟨expression⟩ ...)` is
/// `(if (memv x '(⟨datum⟩ ...)) (begin ⟨expression⟩ ...) ⟨next⟩)`, ⟨next⟩
/// being the dispatch of the clauses after it, a `=>` clause calls
/// `(⟨receiver⟩ x)` instead, an else clause is its consequent alone, and no
/// clause left is `(if #f #f)`. `memv` is the standard environment's
/// procedure of that name, whatever the form's environment binds `memv`
/// to. §3.5: the implied call of a `=>` clause is in a tail context when
/// the `case` is.
fn case(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let parsed = operands
        .split_first(heap)
        .and_then(|(key, clauses)| Some((key, case_clauses(expander, clauses.list())?)))
        .filter(|(_, clauses)| !clauses.is_empty());
    let Some((key, clauses)) = parsed else {
        return Err(expander.malformed(site));
    };
    let datums: Vec<Stx> = clauses
        .iter()
        .filter_map(|(datums, _)| datums.as_ref())
        .flat_map(|datums| datums.spine(heap).map(|datum| datum.stx))
        .collect();
    // "It is an error if any of the ⟨datum⟩s are the same anywhere in the
    // expression."
    let mut seen = FxHashSet::default();
    for datum in &datums {
        let value = datum.to_datum(expander.heap);
        if !seen.insert(EqvKey::of(value)) {
            return Err(expander.malformed(site));
        }
    }
    Ok(bind_fresh(expander, Symbol::CASE, key, |value| {
        clauses
            .into_iter()
            .rev()
            .fold(unspecified(), |next, (datums, consequent)| {
                let chosen = match consequent {
                    Consequent::Sequence(body) => sequence(body),
                    Consequent::Receiver(receiver) => Stx::proper(vec![receiver, value.clone()]),
                };
                match datums {
                    None => chosen,
                    Some(datums) => Stx::proper(vec![
                        keyword(Symbol::IF),
                        Stx::proper(vec![keyword(Symbol::MEMV), value.clone(), quoted(datums)]),
                        chosen,
                        next,
                    ]),
                }
            })
    }))
}

/// The list of datums and the consequent of each clause of `clauses`, the
/// clauses of a `case`, `None` unless each clause has a form R7RS §4.2.1
/// gives a `case` clause and only the last is an else clause.
fn case_clauses(expander: &Expander<'_>, clauses: &Stx) -> Option<Vec<(Option<Stx>, Consequent)>> {
    let mut spine = clauses.spine(expander.heap).peekable();
    let mut parsed = Vec::new();
    while let Some(clause) = spine.next() {
        let last = spine.peek().is_none();
        parsed.push(case_clause(expander, &clause.stx, last)?);
    }
    Some(parsed)
}

/// The list of datums and the consequent of `clause`, a `case` clause,
/// with no datums for an else clause, which only the `last` clause may be.
/// `None` unless it is "((⟨datum1⟩ ...) ⟨expression1⟩ ⟨expression2⟩ ...)",
/// "((⟨datum1⟩ ...) => ⟨expression⟩)", "(else ⟨expression1⟩
/// ⟨expression2⟩ ...)" or "(else => ⟨expression⟩)" (R7RS §4.2.1).
fn case_clause(
    expander: &Expander<'_>,
    clause: &Stx,
    last: bool,
) -> Option<(Option<Stx>, Consequent)> {
    let (head, consequent) = match classify(expander, clause, last)? {
        Clause::Else(consequent) => return Some((None, consequent)),
        Clause::Test(head, consequent) => (head, consequent),
    };
    if matches!(&consequent, Consequent::Sequence(body) if body.is_empty()) {
        return None;
    }
    head.length_if_proper(expander.heap)?;
    Some((Some(head), consequent))
}

/// A clause of a `cond`, `case` or `guard`.
enum Clause {
    /// An else clause, whose consequent is no empty sequence.
    Else(Consequent),
    /// Any other clause: its first element, the test or the datums, with
    /// its consequent.
    Test(Stx, Consequent),
}

/// `clause` as a clause, the last of its form when `last`. `None` unless
/// it is a proper list of an element and then either expressions or
/// `=> ⟨expression⟩`, and an else clause is the last and has an expression
/// or a receiver. R7RS §4.2.1: "The last ⟨clause⟩ can be an “else
/// clause,” which has the form (else ⟨expression1⟩ ⟨expression2⟩ ...)", and
/// a `case` else clause can also be "(else => ⟨expression⟩)", which the
/// forms that have none reject.
fn classify(expander: &Expander<'_>, clause: &Stx, last: bool) -> Option<Clause> {
    let (head, consequent) = clause_parts(expander, clause)?;
    if !expander.denotes(&head, Symbol::ELSE) {
        return Some(Clause::Test(head, consequent));
    }
    let complete = match &consequent {
        Consequent::Sequence(body) => !body.is_empty(),
        Consequent::Receiver(_) => true,
    };
    (last && complete).then_some(Clause::Else(consequent))
}

/// What a `cond`, `case` or `guard` clause does once it is chosen.
enum Consequent {
    /// Evaluates the expressions of this list, which may be empty, in
    /// order.
    Sequence(ProperRest),
    /// Calls the value of this expression on the clause's test or key.
    Receiver(Stx),
}

/// The first element and the consequent of `clause`, `None` unless it is a
/// proper list of an element and then either expressions or
/// `=> ⟨expression⟩`.
fn clause_parts(expander: &Expander<'_>, clause: &Stx) -> Option<(Stx, Consequent)> {
    let heap = &*expander.heap;
    let (first, after) = clause.proper_rest(heap)?.split_first(heap)?;
    let consequent = match after.split_first(heap) {
        Some((arrow, receiver)) if expander.denotes(&arrow, Symbol::ARROW) => {
            let (receiver, rest) = receiver.split_first(heap)?;
            rest.is_empty().then_some(Consequent::Receiver(receiver))?
        }
        _ => Consequent::Sequence(after),
    };
    Some((first, consequent))
}

/// R7RS §4.2.4: "(do ((⟨variable1⟩ ⟨init1⟩ ⟨step1⟩) ...) (⟨test⟩
/// ⟨expression⟩ ...) ⟨command⟩ ...)". The ⟨variable⟩s are bound "to fresh
/// locations" on entry and again on each iteration, which "begins by
/// evaluating ⟨test⟩; if the result is false ..., then the ⟨command⟩
/// expressions are evaluated in order for effect, the ⟨step⟩ expressions
/// are evaluated", and if it is true "the ⟨expression⟩s are evaluated from
/// left to right and the values of the last ⟨expression⟩ are returned. If
/// no ⟨expression⟩s are present, then the value of the do expression is
/// unspecified." So it is `(let loop ((⟨variable⟩ ⟨init⟩) ...) (if ⟨test⟩
/// (begin ⟨expression⟩ ...) (begin ⟨command⟩ ... (loop ⟨step⟩ ...))))` with
/// a fresh `loop`, and `(if #f #f)` for no ⟨expression⟩. "A ⟨step⟩ can be
/// omitted, in which case the effect is the same as if (⟨variable⟩ ⟨init⟩
/// ⟨variable⟩) had been written".
fn do_(expander: &mut Expander<'_>, site: &Site, operands: ProperRest) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let parts = operands.split_first(heap).and_then(|(specs, rest)| {
        let specs = specs.proper_list_of(heap, |spec| do_binding(heap, &spec))?;
        let (exit, commands) = rest.split_first(heap)?;
        let (test, results) = exit.proper_rest(heap)?.split_first(heap)?;
        Some((specs, test, results, commands))
    });
    let Some((specs, test, results, commands)) = parts else {
        return Err(expander.malformed(site));
    };
    let (bindings, steps): (Vec<(Identifier, Stx)>, Vec<Stx>) = specs
        .into_iter()
        .map(|(variable, init, step)| ((variable, init), step))
        .unzip();
    // "It is an error for a ⟨variable⟩ to appear more than once in the
    // list of do variables."
    distinct(
        expander,
        site,
        bindings.iter().map(|(variable, _)| variable),
    )?;
    let tag = fresh(expander, Identifier::Symbol(Symbol::DO));
    let next = Stx::proper(
        iter::once(Stx::Identifier(tag.clone()))
            .chain(steps)
            .collect(),
    );
    let heap = &*expander.heap;
    let iteration = iter::once(keyword(Symbol::BEGIN))
        .chain(commands.list().spine(heap).map(|command| command.stx))
        .chain(iter::once(next))
        .collect();
    let result = if results.is_empty() {
        unspecified()
    } else {
        sequence(results)
    };
    let iterate = Stx::proper(vec![
        keyword(Symbol::IF),
        test,
        result,
        Stx::proper(iteration),
    ]);
    Ok(let_of(Some(tag), bindings, ProperRest::of(vec![iterate])))
}

/// The variable, the init and the step of `spec`, a `do` variable, `None`
/// unless it is "(⟨variable⟩ ⟨init⟩ ⟨step⟩)" or "(⟨variable⟩ ⟨init⟩)", whose
/// step is the variable (R7RS §4.2.4).
fn do_binding(heap: &Heap, spec: &Stx) -> Option<(Identifier, Stx, Stx)> {
    let mut parts = spec.spine(heap);
    let variable = parts.next()?.stx.identifier()?.clone();
    let init = parts.next()?.stx;
    let step = parts
        .next()
        .map_or_else(|| Stx::Identifier(variable.clone()), |step| step.stx);
    let proper = parts.next().is_none() && parts.rest().is_empty_list();
    proper.then_some((variable, init, step))
}

/// R7RS §4.2.8: "(quasiquote ⟨qq template⟩)": "If no commas appear within
/// the ⟨qq template⟩, the result of evaluating `⟨qq template⟩ is equivalent
/// to the result of evaluating '⟨qq template⟩. If a comma appears within
/// the ⟨qq template⟩, however, the expression following the comma is
/// evaluated (“unquoted”) and its result is inserted into the structure",
/// and after a comma at-sign "the elements of the list are inserted in
/// place of the comma at-sign expression sequence". "Substitutions are made
/// only for unquoted components appearing at the same nesting level as the
/// outermost quasiquote. The nesting level increases by one inside each
/// successive quasiquotation, and decreases by one inside each
/// unquotation." "Portions that do not need to be rebuilt are always
/// literal." So the template is rebuilt from the standard environment's
/// `cons`, `append` and `list->vector`, whatever the form's environment
/// binds those names to, around `(quote ⟨part⟩)` for each largest part that
/// holds no substitution, where ⟨part⟩ is the template's own data.
fn quasiquote(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let heap = &*expander.heap;
    let rebuilt = operands
        .split_first(heap)
        .filter(|(_, rest)| rest.is_empty())
        .and_then(|(template, _)| rebuild(expander, template));
    rebuilt.ok_or_else(|| expander.malformed(site))
}

/// A keyword of a quasiquote template.
#[derive(Clone, Copy)]
enum Quasi {
    Quasiquote,
    Unquote,
    UnquoteSplicing,
}

/// Each keyword of a quasiquote template, with its name.
const QUASI: [(Symbol, Quasi); 3] = [
    (Symbol::QUASIQUOTE, Quasi::Quasiquote),
    (Symbol::UNQUOTE, Quasi::Unquote),
    (Symbol::UNQUOTE_SPLICING, Quasi::UnquoteSplicing),
];

/// How a part of a quasiquote template is made.
enum Part {
    /// As the template's own data.
    Literal,
    /// By evaluating this expression.
    Built(Stx),
    /// By inserting the elements of the list this expression evaluates to,
    /// for an element of a list or a vector.
    Spliced(Stx),
}

/// What is left to do to rebuild a quasiquote template.
enum Step {
    /// Rebuild `template` at nesting `level`. An `element` of a list or a
    /// vector may be a splice.
    Visit {
        template: Stx,
        level: usize,
        element: bool,
    },
    /// Rebuild `(⟨keyword⟩ ⟨argument⟩)`, whose `keyword` denotes `quasi`.
    Keyword {
        quasi: Quasi,
        keyword: Stx,
        argument: Stx,
        level: usize,
        element: bool,
    },
    /// Rebuild `(⟨keyword⟩ ⟨argument⟩)` from the last part, ⟨argument⟩'s.
    Wrap { keyword: Stx },
    /// Join the last parts, those of a sequence's elements and its tail.
    Join(Sequence),
    /// Take this list or vector off the open path.
    Leave(Option<HeapRef>),
}

/// The elements of a list or a vector template, and what follows them.
struct Sequence {
    /// In spine order, so those of a list an expansion built come before
    /// those of reader pairs.
    elements: Vec<Element>,
    /// The rest of a list, `()` for a vector.
    tail: Stx,
    vector: bool,
}

/// The expression that rebuilds `template`, `None` when it is not a
/// ⟨qq template⟩. §4.2.8: "It is an error if any of the identifiers
/// quasiquote, unquote, or unquote-splicing appear in positions within a
/// ⟨qq template⟩ otherwise than as described above", and §7.1.3's grammar
/// has a ⟨splicing unquotation⟩ only as an element of a list or a vector.
/// A circular template is none either. The walk keeps its pending work on
/// a stack, so a template of any depth is rebuilt in constant Rust stack.
fn rebuild(expander: &Expander<'_>, template: Stx) -> Option<Stx> {
    let mut rebuild = Rebuild {
        expander,
        open: OpenObjects::default(),
        steps: vec![Step::Visit {
            template: template.clone(),
            level: 0,
            element: false,
        }],
        parts: Vec::new(),
    };
    while let Some(step) = rebuild.steps.pop() {
        match step {
            Step::Visit {
                template,
                level,
                element,
            } => rebuild.visit(template, level, element)?,
            Step::Keyword {
                quasi,
                keyword,
                argument,
                level,
                element,
            } => rebuild.keyword(quasi, keyword, argument, level, element)?,
            Step::Wrap { keyword } => rebuild.wrap(keyword),
            Step::Join(sequence) => rebuild.join(&sequence),
            Step::Leave(object) => rebuild.open.leave(object),
        }
    }
    let [part] = <[Part; 1]>::try_from(rebuild.parts)
        .ok()
        .expect("a rebuild leaves the template's part");
    match part {
        Part::Literal => Some(quoted(template)),
        Part::Built(expression) => Some(expression),
        Part::Spliced(_) => unreachable!("the template is not an element"),
    }
}

/// A quasiquote template's rebuild in progress.
struct Rebuild<'e, 'a> {
    expander: &'e Expander<'a>,
    /// The lists and vectors of the templates being rebuilt that the walk
    /// has open.
    open: OpenObjects,
    steps: Vec<Step>,
    /// The parts rebuilt so far, in template order.
    parts: Vec<Part>,
}

impl Rebuild<'_, '_> {
    /// Rebuilds `template` at nesting `level`, an `element` of a list or a
    /// vector when it holds, or queues the steps that do. `None` when it is
    /// not a ⟨qq template⟩ at that place.
    fn visit(&mut self, template: Stx, level: usize, element: bool) -> Option<()> {
        let expander = self.expander;
        let heap = &*expander.heap;
        if let Some(elements) = template.elements(heap) {
            let entered = self.open.open(&template)?;
            let elements = elements
                .into_iter()
                .map(|stx| Element { stx, holder: None })
                .collect();
            let empty = Stx::of(Value::EmptyList);
            let tail = Step::Visit {
                template: empty.clone(),
                level,
                element: false,
            };
            let sequence = Sequence {
                elements,
                tail: empty,
                vector: true,
            };
            self.sequence(sequence, level, entered, tail);
            return Some(());
        }
        if template.car(heap).is_none() {
            if expander.denoted(&template, &QUASI).is_some() {
                return None;
            }
            self.parts.push(Part::Literal);
            return Some(());
        }
        let entered = self.open.open(&template)?;
        let mut elements = Vec::new();
        let mut spine = template.spine(heap);
        let mut remainder = None;
        for next in spine.by_ref() {
            if let Some(quasi) = expander.denoted(&next.stx, &QUASI) {
                remainder = Some((quasi, next));
                break;
            }
            elements.push(next);
        }
        let (tail, tail_step) = match remainder {
            // `(⟨element⟩ ... ⟨keyword⟩ ⟨argument⟩)` is
            // `(⟨element⟩ ... . (⟨keyword⟩ ⟨argument⟩))`.
            Some((quasi, keyword)) => {
                let argument = spine.next()?;
                if spine.next().is_some() || !spine.rest().is_empty_list() {
                    return None;
                }
                let tail = keyword.holder.map_or_else(
                    || {
                        Stx::list(
                            vec![keyword.stx.clone(), argument.stx.clone()],
                            Stx::of(Value::EmptyList),
                        )
                    },
                    |pair| Stx::of(Value::Pair(pair)),
                );
                let step = Step::Keyword {
                    quasi,
                    keyword: keyword.stx,
                    argument: argument.stx,
                    level,
                    element: element && elements.is_empty(),
                };
                (tail, step)
            }
            None => {
                let rest = spine.acyclic_rest()?;
                let step = Step::Visit {
                    template: rest.clone(),
                    level,
                    element: false,
                };
                (rest, step)
            }
        };
        if elements.is_empty() {
            self.steps.push(Step::Leave(entered));
            self.steps.push(tail_step);
        } else {
            let sequence = Sequence {
                elements,
                tail,
                vector: false,
            };
            self.sequence(sequence, level, entered, tail_step);
        }
        Some(())
    }

    /// Queues the rebuild of the elements of `sequence` at `level`, in
    /// order, then `tail`, which rebuilds what follows them, then their
    /// join and the leave of `entered`.
    fn sequence(&mut self, sequence: Sequence, level: usize, entered: Option<HeapRef>, tail: Step) {
        let visits: Vec<Step> = sequence
            .elements
            .iter()
            .rev()
            .map(|element| Step::Visit {
                template: element.stx.clone(),
                level,
                element: true,
            })
            .collect();
        self.steps.push(Step::Leave(entered));
        self.steps.push(Step::Join(sequence));
        self.steps.push(tail);
        self.steps.extend(visits);
    }

    /// Rebuilds `(⟨keyword⟩ ⟨argument⟩)`, whose `keyword` denotes `quasi`,
    /// at nesting `level`, or queues the steps that do. `None` for a splice
    /// that is not an `element`.
    fn keyword(
        &mut self,
        quasi: Quasi,
        keyword: Stx,
        argument: Stx,
        level: usize,
        element: bool,
    ) -> Option<()> {
        let inner = match (quasi, level) {
            (Quasi::UnquoteSplicing, _) if !element => return None,
            (Quasi::UnquoteSplicing, 0) => {
                self.parts.push(Part::Spliced(argument));
                return Some(());
            }
            (Quasi::Unquote, 0) => {
                self.parts.push(Part::Built(argument));
                return Some(());
            }
            (Quasi::Quasiquote, _) => level + 1,
            (Quasi::Unquote | Quasi::UnquoteSplicing, _) => level - 1,
        };
        self.steps.push(Step::Wrap { keyword });
        self.steps.push(Step::Visit {
            template: argument,
            level: inner,
            element: false,
        });
        Some(())
    }

    /// Replaces the last part, an argument's, with that of
    /// `(⟨keyword⟩ ⟨argument⟩)`.
    fn wrap(&mut self, keyword: Stx) {
        let argument = self.parts.pop().expect("the argument was rebuilt");
        self.parts.push(match argument {
            Part::Literal => Part::Literal,
            Part::Built(argument) => Part::Built(call(
                Symbol::CONS,
                quoted(keyword),
                call(Symbol::CONS, argument, quoted(Stx::of(Value::EmptyList))),
            )),
            Part::Spliced(_) => unreachable!("an argument is not an element"),
        });
    }

    /// Replaces the parts of the elements of `sequence` and of its tail,
    /// the last ones, with the sequence's. The elements are joined from the
    /// last, so the longest literal suffix is quoted as one datum.
    fn join(&mut self, sequence: &Sequence) {
        enum Rest {
            /// The suffix from this element on.
            Literal(usize),
            Built(Stx),
        }
        let count = sequence.elements.len();
        let tail = self.parts.pop().expect("the tail was rebuilt");
        let elements = self.parts.split_off(self.parts.len() - count);
        let mut rest = match tail {
            Part::Literal => Rest::Literal(count),
            Part::Built(tail) => Rest::Built(tail),
            Part::Spliced(_) => unreachable!("a tail is not an element"),
        };
        for (index, part) in elements.into_iter().enumerate().rev() {
            rest = match (part, rest) {
                (Part::Literal, Rest::Literal(_)) => Rest::Literal(index),
                (part, rest) => {
                    let rest = match rest {
                        Rest::Literal(from) => {
                            quoted(stx::suffix(&sequence.elements[from..], &sequence.tail))
                        }
                        Rest::Built(rest) => rest,
                    };
                    Rest::Built(match part {
                        Part::Literal => call(
                            Symbol::CONS,
                            quoted(sequence.elements[index].stx.clone()),
                            rest,
                        ),
                        Part::Built(element) => call(Symbol::CONS, element, rest),
                        Part::Spliced(elements) => call(Symbol::APPEND, elements, rest),
                    })
                }
            };
        }
        self.parts.push(match rest {
            Rest::Literal(_) => Part::Literal,
            Rest::Built(elements) if sequence.vector => {
                Part::Built(Stx::proper(vec![keyword(Symbol::LIST_TO_VECTOR), elements]))
            }
            Rest::Built(elements) => Part::Built(elements),
        });
    }
}

/// R7RS §5.5: "(define-record-type ⟨name⟩ ⟨constructor⟩ ⟨pred⟩ ⟨field⟩
/// ...)", where "⟨name⟩ and ⟨pred⟩ are identifiers. The ⟨constructor⟩ is of
/// the form (⟨constructor name⟩ ⟨field name⟩ ...) and each ⟨field⟩ is either
/// of the form (⟨field name⟩ ⟨accessor name⟩) or of the form (⟨field name⟩
/// ⟨accessor name⟩ ⟨modifier name⟩). It is an error for the same identifier
/// to occur more than once as a field name. It is also an error for the
/// same identifier to occur more than once as an accessor or mutator name."
/// "It is an error for a field name to appear in ⟨constructor⟩ but not as a
/// ⟨field name⟩." The ⟨field name⟩s of ⟨constructor⟩ are field names, so one
/// that occurs twice there is an error too.
///
/// "An instance of define-record-type is equivalent to the following
/// definitions", of ⟨name⟩, ⟨constructor name⟩, ⟨pred⟩ and each ⟨field⟩'s
/// accessor and modifier, fields in order. It is
/// `(define-values (⟨name⟩ ⟨constructor name⟩ ⟨pred⟩ ...) (apply values (D)))`,
/// D being the procedure that makes a new record type each time it runs
/// ("The define-record-type construct is generative") and returns the list
/// of the type and its procedures, embedded as a constant: the report
/// names no such procedure. So the form binds each of its names once, and
/// one it names twice is an error wherever the form is, as two definitions
/// of a name in one body are.
fn define_record_type(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: ProperRest,
) -> Result<Stx, Error> {
    let Some(RecordTypeParts {
        name,
        constructor,
        field_names,
        predicate,
        fields,
    }) = RecordTypeParts::of(expander.heap, &operands)
    else {
        return Err(expander.malformed(site));
    };
    let mut indices: FxHashMap<&Identifier, usize> = FxHashMap::default();
    for (index, field) in fields.iter().enumerate() {
        if indices.insert(&field.name, index).is_some() {
            return Err(expander.duplicate_variable(&field.name, site));
        }
    }
    let mut named = vec![false; fields.len()];
    let mut arguments = Vec::with_capacity(field_names.len());
    for field_name in &field_names {
        let Some(&index) = indices.get(field_name) else {
            return Err(expander.malformed(site));
        };
        if mem::replace(&mut named[index], true) {
            return Err(expander.duplicate_variable(field_name, site));
        }
        arguments.push(index);
    }
    let mut procedures = vec![
        (
            constructor,
            RecordOp::Construct {
                fields: fields.len(),
                arguments: arguments.into_boxed_slice(),
            },
        ),
        (predicate, RecordOp::Predicate),
    ];
    for (index, field) in fields.into_iter().enumerate() {
        procedures.push((field.accessor, RecordOp::Access(index)));
        procedures.extend(
            field
                .modifier
                .map(|modifier| (modifier, RecordOp::Modify(index))),
        );
    }
    let (identifiers, ops): (Vec<Identifier>, Vec<RecordOp>) = procedures.into_iter().unzip();
    distinct(expander, site, iter::once(&name).chain(&identifiers))?;
    let procedures = identifiers.iter().map(Identifier::plain).zip(ops).collect();
    let define = records::definer(expander.heap, name.plain(), procedures);
    let names = iter::once(name).chain(identifiers).map(Stx::Identifier);
    Ok(Stx::proper(vec![
        keyword(Symbol::DEFINE_VALUES),
        Stx::proper(names.collect()),
        Stx::proper(vec![
            keyword(Symbol::APPLY),
            keyword(Symbol::VALUES),
            Stx::proper(vec![Stx::of(define)]),
        ]),
    ]))
}

/// The identifiers of a `define-record-type` form.
struct RecordTypeParts {
    name: Identifier,
    constructor: Identifier,
    /// The ⟨field name⟩s of ⟨constructor⟩, in order.
    field_names: Vec<Identifier>,
    predicate: Identifier,
    fields: Vec<FieldSpec>,
}

/// One ⟨field⟩ of a `define-record-type` form.
struct FieldSpec {
    name: Identifier,
    accessor: Identifier,
    modifier: Option<Identifier>,
}

impl RecordTypeParts {
    /// The parts of a `define-record-type` of `operands`, `None` unless
    /// each has its syntax.
    fn of(heap: &Heap, operands: &ProperRest) -> Option<Self> {
        let identifiers = |stx: Stx| {
            stx.proper_list_of(heap, |stx| stx.identifier().cloned())
                .map(Vec::into_iter)
        };
        let field = |spec: Stx| {
            let mut parts = identifiers(spec)?;
            let (name, accessor, modifier) = (parts.next()?, parts.next()?, parts.next());
            parts.next().is_none().then_some(FieldSpec {
                name,
                accessor,
                modifier,
            })
        };
        let mut operands = operands.list().proper_list_of(heap, Some)?.into_iter();
        let name = operands.next()?.identifier()?.clone();
        let mut clause = identifiers(operands.next()?)?;
        let constructor = clause.next()?;
        let predicate = operands.next()?.identifier()?.clone();
        Some(Self {
            name,
            constructor,
            field_names: clause.collect(),
            predicate,
            fields: operands.map(field).collect::<Option<_>>()?,
        })
    }
}

/// `(define ⟨variable⟩ ⟨init⟩)`.
fn definition(variable: Identifier, init: Stx) -> Stx {
    Stx::proper(vec![
        keyword(Symbol::DEFINE),
        Stx::Identifier(variable),
        init,
    ])
}

/// `(quote ⟨datum⟩)`.
fn quoted(datum: Stx) -> Stx {
    Stx::proper(vec![keyword(Symbol::QUOTE), datum])
}

/// `(⟨procedure⟩ ⟨first⟩ ⟨second⟩)`, a call of the standard environment's
/// procedure named `procedure`.
fn call(procedure: Symbol, first: Stx, second: Stx) -> Stx {
    Stx::proper(vec![keyword(procedure), first, second])
}

/// `(begin . ⟨body⟩)`.
pub(super) fn sequence(body: ProperRest) -> Stx {
    Stx::derived(InsertedKeyword::Primitive(Symbol::BEGIN), Vec::new(), body)
}

/// `(if #f #f)`, whose value is unspecified.
fn unspecified() -> Stx {
    Stx::proper(vec![
        keyword(Symbol::IF),
        Stx::of(Value::Bool(false)),
        Stx::of(Value::Bool(false)),
    ])
}

/// `((lambda () . ⟨body⟩))`, what `(let () . ⟨body⟩)` rewrites to: `body`,
/// a list of forms, in a scope of its own.
fn body_scope(body: ProperRest) -> Stx {
    Stx::proper(vec![thunk(body)])
}

/// `(lambda () . ⟨body⟩)`, a thunk of `body`, a list of forms.
fn thunk(body: ProperRest) -> Stx {
    Stx::derived(
        InsertedKeyword::Primitive(Symbol::LAMBDA),
        vec![Stx::of(Value::EmptyList)],
        body,
    )
}

/// `(lambda (x) ⟨body⟩)`, with `x` a fresh variable named `name` that
/// `body` builds ⟨body⟩ from, so only the rewrite can name it.
fn fresh_procedure(expander: &Expander<'_>, name: Symbol, body: impl FnOnce(&Stx) -> Stx) -> Stx {
    let variable = Stx::Identifier(fresh(expander, Identifier::Symbol(name)));
    let body = body(&variable);
    Stx::proper(vec![
        keyword(Symbol::LAMBDA),
        Stx::proper(vec![variable]),
        body,
    ])
}

/// `((lambda (x) ⟨body⟩) ⟨init⟩)`, with `x` a fresh variable named `name`
/// that `body` builds ⟨body⟩ from: ⟨init⟩ is evaluated once, and its value
/// is bound where only the rewrite can name it.
fn bind_fresh(
    expander: &Expander<'_>,
    name: Symbol,
    init: Stx,
    body: impl FnOnce(&Stx) -> Stx,
) -> Stx {
    Stx::proper(vec![fresh_procedure(expander, name, body), init])
}

/// A `lambda` with extended formals, over the slots its call binds.
pub(super) struct ExtendedLambda {
    pub(super) formals: ExtendedFormals,
    /// The variable each slot binds, in slot order.
    pub(super) parameters: Vec<Identifier>,
    /// The `let*` that binds the formals' variables no slot binds, from the
    /// first with a default on, and whose body is the lambda's; `None` when
    /// each slot binds its formal's variable.
    pub(super) scope: Option<Stx>,
}

/// A formal of extended formals, other than the rest parameter.
struct Formal {
    variable: Identifier,
    default: Option<Stx>,
    kind: FormalKind,
}

impl Formal {
    fn is_named(&self) -> bool {
        matches!(self.kind, FormalKind::Named(_))
    }
}

/// What a formal is, with its index among the formals of that kind.
#[derive(Clone, Copy)]
enum FormalKind {
    Required(usize),
    Optional(usize),
    Named(usize),
}

/// SRFI 89's extended formals, `formals`, of the `lambda` at `site`, whose
/// body is `body`. They are positional formals "⟨variable⟩" or
/// "(⟨variable⟩ ⟨expression⟩)", then named formals "#:name ⟨variable⟩" or
/// "#:name (⟨variable⟩ ⟨expression⟩)", or the two sections the other way
/// round, then an optional ". ⟨variable⟩". "All the variables and keywords
/// [...] must be distinct", and each default is evaluated "in an
/// environment where all the previous formal parameters have been bound",
/// so the variables from the first with a default on are bound by the
/// `let*` around the body, each optional one to its default when the call
/// did not supply it.
pub(super) fn extended_lambda(
    expander: &mut Expander<'_>,
    site: &Site,
    formals: &Stx,
    body: &Stx,
) -> Result<ExtendedLambda, Error> {
    let Some((extended, parsed, rest)) = extended_formals(expander.heap, formals) else {
        return Err(expander.malformed(site));
    };
    distinct(
        expander,
        site,
        parsed.iter().map(|formal| &formal.variable).chain(&rest),
    )?;
    let mut slots: Vec<Option<Identifier>> = vec![None; extended.slots()];
    let mut bindings = Vec::new();
    for formal in parsed {
        let (value, supplied) = match formal.kind {
            FormalKind::Required(index) => (extended.required_slot(index), None),
            FormalKind::Optional(index) => {
                let slots = extended.optional_slots(index);
                (slots.value, Some(slots.supplied))
            }
            FormalKind::Named(index) => {
                let slots = extended.named_slots(index);
                (slots.value, Some(slots.supplied))
            }
        };
        let flag = supplied.map(|slot| {
            let flag = fresh(expander, formal.variable.clone());
            slots[slot] = Some(flag.clone());
            flag
        });
        // Before the first default no binding has been made, and the slot
        // binds the variable itself.
        if bindings.is_empty() && formal.default.is_none() {
            slots[value] = Some(formal.variable);
            continue;
        }
        let raw = fresh(expander, formal.variable.clone());
        slots[value] = Some(raw.clone());
        let init = match formal.default {
            Some(default) => {
                let flag = flag.expect("a parameter with a default has a supplied flag");
                Stx::proper(vec![
                    keyword(Symbol::IF),
                    Stx::Identifier(flag),
                    Stx::Identifier(raw),
                    default,
                ])
            }
            None => Stx::Identifier(raw),
        };
        bindings.push(Stx::proper(vec![Stx::Identifier(formal.variable), init]));
    }
    if let (Some(variable), Some(slot)) = (rest, extended.rest_slot()) {
        slots[slot] = Some(if bindings.is_empty() {
            variable
        } else {
            let raw = fresh(expander, variable.clone());
            bindings.push(Stx::proper(vec![
                Stx::Identifier(variable),
                Stx::Identifier(raw.clone()),
            ]));
            raw
        });
    }
    let parameters = slots
        .into_iter()
        .map(|slot| slot.expect("every slot binds a variable"))
        .collect();
    let scope = (!bindings.is_empty()).then(|| {
        Stx::list(
            vec![keyword(Symbol::LET_STAR), Stx::proper(bindings)],
            body.clone(),
        )
    });
    Ok(ExtendedLambda {
        formals: extended,
        parameters,
        scope,
    })
}

/// What the extended formals `formals` are: their layout, each formal but
/// the rest parameter in order, and the rest parameter. `None` when they
/// are malformed.
fn extended_formals(
    heap: &Heap,
    formals: &Stx,
) -> Option<(ExtendedFormals, Vec<Formal>, Option<Identifier>)> {
    let mut spine = formals.spine(heap);
    let mut parsed = Vec::new();
    let (mut required, mut optional) = (0, 0);
    let mut named = Vec::new();
    while let Some(element) = spine.next() {
        let (name, entry) = match element.stx {
            Stx::Datum(Value::Keyword(name)) => (Some(name), spine.next()?.stx),
            stx => (None, stx),
        };
        let (variable, default) = match entry.identifier() {
            Some(variable) => (variable.clone(), None),
            None => {
                let (variable, default) = binding(heap, &entry)?;
                (variable, Some(default))
            }
        };
        let kind = match (name, &default) {
            (Some(name), _) => {
                named.push(NamedFormal {
                    name,
                    required: default.is_none(),
                });
                FormalKind::Named(named.len() - 1)
            }
            // A required positional after an optional one is out of order.
            (None, None) if optional > 0 => return None,
            (None, None) => {
                required += 1;
                FormalKind::Required(required - 1)
            }
            (None, Some(_)) => {
                optional += 1;
                FormalKind::Optional(optional - 1)
            }
        };
        parsed.push(Formal {
            variable,
            default,
            kind,
        });
    }
    let rest = spine.acyclic_rest()?;
    let rest = if rest.is_empty_list() {
        None
    } else {
        Some(rest.identifier()?.clone())
    };
    let sections = 1 + parsed
        .windows(2)
        .filter(|pair| pair[0].is_named() != pair[1].is_named())
        .count();
    let mut names = FxHashSet::default();
    let distinct_names = named.iter().all(|formal| names.insert(formal.name));
    let extended = ExtendedFormals::new(
        required,
        optional,
        named,
        parsed.first().is_some_and(Formal::is_named),
        rest.is_some(),
    );
    (sections <= 2 && distinct_names).then_some((extended, parsed, rest))
}

/// A fresh identifier for `name`, bound where the rewrite inserts it.
fn fresh(expander: &Expander<'_>, name: Identifier) -> Identifier {
    Identifier::lexical(name, expander.here())
}

/// `name` as a rewrite inserts it: what `name` means in the standard
/// environment, whatever binds `name` where the result is expanded.
fn keyword(name: Symbol) -> Stx {
    Stx::Identifier(Identifier::primitive(name))
}

/// The first of `operands` and the ⟨body⟩ after it, `None` when the body
/// is missing.
fn head_and_body(heap: &Heap, operands: &ProperRest) -> Option<(Stx, ProperRest)> {
    operands
        .split_first(heap)
        .filter(|(_, body)| !body.is_empty())
}

/// The ⟨bindings⟩ of a form of `operands`, each as the two elements of a
/// list of two, and its ⟨body⟩, `None` when either is malformed.
fn paired_bindings_and_body(
    heap: &Heap,
    operands: &ProperRest,
) -> Option<(Vec<(Stx, Stx)>, ProperRest)> {
    let (bindings, body) = head_and_body(heap, operands)?;
    let bindings = bindings.proper_list_of(heap, |binding| {
        let (variable, init) = binding.two_elements(heap)?;
        Some((variable.stx, init.stx))
    })?;
    Some((bindings, body))
}

/// The variable and the init of `binding`, `None` unless it is
/// `(⟨variable⟩ ⟨init⟩)`.
fn binding(heap: &Heap, binding: &Stx) -> Option<(Identifier, Stx)> {
    let (variable, init) = binding.two_elements(heap)?;
    Some((variable.stx.identifier()?.clone(), init.stx))
}

/// The variable and the init of each binding of `bindings`, which the form
/// at `site` binds, or the keyword and the transformer spec of each. It has
/// the form "((⟨variable1⟩ ⟨init1⟩) ...)" (R7RS §4.2.2), and binds each
/// variable once: "It is an error for a ⟨variable⟩ to appear more than once
/// in the list of variables being bound."
pub(super) fn distinct_bindings(
    expander: &mut Expander<'_>,
    site: &Site,
    bindings: &Stx,
) -> Result<Vec<(Identifier, Stx)>, Error> {
    let heap = &*expander.heap;
    let Some(bindings) = bindings.proper_list_of(heap, |stx| binding(heap, &stx)) else {
        return Err(expander.malformed(site));
    };
    distinct(
        expander,
        site,
        bindings.iter().map(|(variable, _)| variable),
    )?;
    Ok(bindings)
}

/// The distinct bindings and the body of the `let`, `letrec` or `letrec*`
/// at `site`, of `operands`, those after the tag of a named `let`.
fn bindings_and_body(
    expander: &mut Expander<'_>,
    site: &Site,
    operands: &ProperRest,
) -> Result<(Vec<(Identifier, Stx)>, ProperRest), Error> {
    let heap = &*expander.heap;
    let Some((bindings, body)) = head_and_body(heap, operands) else {
        return Err(expander.malformed(site));
    };
    Ok((distinct_bindings(expander, site, &bindings)?, body))
}

/// Raises `duplicate variable` naming the first of `identifiers`, the names
/// the form at `site` binds, that occurs twice.
pub(super) fn distinct<'i>(
    expander: &mut Expander<'_>,
    site: &Site,
    identifiers: impl IntoIterator<Item = &'i Identifier>,
) -> Result<(), Error> {
    let mut seen = FxHashSet::default();
    match identifiers
        .into_iter()
        .find(|&identifier| !seen.insert(identifier))
    {
        Some(identifier) => Err(expander.duplicate_variable(identifier, site)),
        None => Ok(()),
    }
}
