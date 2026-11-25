//! Loops: a variable a body defines as a lambda that runs in the frame of
//! the one call that enters it, so its calls in its own body are jumps back
//! to its start and no closure of it is made.
//!
//! A variable is a loop when no `set!` assigns it, its definition's value
//! is a lambda of one clause that takes an exact count, every reference to
//! it is the operator of a call with that count, one such call, the entry,
//! runs in the frame of the definition after the definition has run, and
//! every other one is in a tail position of the lambda's own body. A tail
//! position of a loop's body that its entry reaches from a tail position of
//! an outer loop's body is one of the outer loop's too, so nested loops
//! jump to each other. A named `let` is R7RS's
//! `((letrec ((tag lambda)) tag) init ...)`, a call whose operator is a
//! scope that defines the tag and ends with it, which enters the loop as a
//! call of the tag does.
//!
//! Finding a loop can let another qualify, since the calls in its body
//! then run in the frame of its entry, so the search repeats while a loop
//! it found holds the definition or a reference of a candidate it has not.
//! A loop's bindings and the lambdas inside it then belong to the lambda
//! that runs its entry, its own captures go, and a variable only a loop
//! captured is captured no more.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Ast, BindingId, LambdaId, Loop, NodeId, NodeKind, VarRef};
use crate::code::Arity;

/// A variable that may be a loop, by the lambda its definition binds it to
/// and the count of arguments that lambda takes.
struct Candidate {
    lambda: LambdaId,
    argc: usize,
}

/// The loop lambdas whose bodies a node is in a tail position of, the
/// innermost first. Nodes share the links, so a loop adds one link for its
/// whole body, however deep loops nest.
#[derive(Clone, Default)]
struct Tails(Option<Rc<TailLink>>);

struct TailLink {
    lambda: LambdaId,
    outer: Tails,
}

impl Tails {
    /// These, in a tail position of the body of `lambda` too.
    fn within(&self, lambda: LambdaId) -> Self {
        Self(Some(Rc::new(TailLink {
            lambda,
            outer: self.clone(),
        })))
    }

    fn contains(&self, lambda: LambdaId) -> bool {
        let mut tails = self;
        while let Some(link) = &tails.0 {
            if link.lambda == lambda {
                return true;
            }
            tails = &link.outer;
        }
        false
    }
}

/// A reference to a candidate.
struct Reference {
    /// The call whose operator it is, with that call's operand count.
    call: Option<(NodeId, usize)>,
    /// The lambda whose frame runs it.
    frame: LambdaId,
    tails: Tails,
    /// Whether the candidate's definition runs before it.
    after_definition: bool,
}

/// What the walk of the whole form found: each candidate's references, and
/// the lambda whose frame runs its definition.
#[derive(Default)]
struct Found {
    references: FxHashMap<BindingId, Vec<Reference>>,
    hosts: FxHashMap<BindingId, LambdaId>,
}

/// Finds the form's loops and gives the lambda that runs each one's entry
/// its bindings and the lambdas inside it.
pub(super) fn find(ast: &mut Ast) {
    let candidates = candidates(ast);
    let mut loops: FxHashMap<BindingId, Loop> = FxHashMap::default();
    while !candidates.is_empty() {
        let found = walk(ast, &candidates, &loops);
        let new: Vec<(BindingId, Loop)> = candidates
            .iter()
            .filter(|(binding, _)| !loops.contains_key(binding))
            .filter_map(|(&binding, candidate)| {
                let host = *found.hosts.get(&binding)?;
                let references = found.references.get(&binding)?;
                let entry = entry(candidate, host, references)?;
                Some((
                    binding,
                    Loop {
                        lambda: candidate.lambda,
                        entry,
                    },
                ))
            })
            .collect();
        let entered: FxHashSet<LambdaId> = new.iter().map(|(_, found)| found.lambda).collect();
        loops.extend(new);
        // Only a candidate whose definition or references a new loop's
        // body holds sees other frames in the next walk.
        let changed = candidates
            .keys()
            .filter(|binding| !loops.contains_key(binding))
            .any(|binding| {
                found
                    .hosts
                    .get(binding)
                    .is_some_and(|host| entered.contains(host))
                    || found.references.get(binding).is_some_and(|references| {
                        references
                            .iter()
                            .any(|reference| entered.contains(&reference.frame))
                    })
            });
        if !changed {
            break;
        }
    }
    rehome(ast, &loops);
    ast.entries = loops
        .iter()
        .map(|(&binding, found)| (found.entry, binding))
        .collect();
    let is_loop: FxHashSet<LambdaId> = loops.values().map(|found| found.lambda).collect();
    let mut next = 0;
    ast.codes = (0..ast.lambdas.len())
        .map(|index| {
            (!is_loop.contains(&LambdaId(super::index(index)))).then(|| {
                next += 1;
                next - 1
            })
        })
        .collect();
    ast.loops = loops;
}

/// Each variable a body defines as a lambda of one clause that takes an
/// exact count, which no `set!` assigns.
fn candidates(ast: &Ast) -> FxHashMap<BindingId, Candidate> {
    ast.nodes
        .iter()
        .filter_map(|node| {
            let NodeKind::Define {
                target: VarRef::Local(binding),
                value,
            } = node.kind
            else {
                return None;
            };
            let NodeKind::Lambda(lambda) = ast.node(value).kind else {
                return None;
            };
            let found = ast.lambda(lambda);
            if found.case_lambda {
                return None;
            }
            let [clause] = &found.clauses[..] else {
                return None;
            };
            let Arity::Exactly(argc) = clause.arity else {
                return None;
            };
            (!ast.binding(binding).set).then_some((binding, Candidate { lambda, argc }))
        })
        .collect()
}

/// The entry of `candidate`, whose definition `host` runs, if its
/// `references` make it a loop.
fn entry(candidate: &Candidate, host: LambdaId, references: &[Reference]) -> Option<NodeId> {
    let mut entry = None;
    for reference in references {
        let (call, argc) = reference.call?;
        if argc != candidate.argc {
            return None;
        }
        if reference.tails.contains(candidate.lambda) {
            continue;
        }
        if reference.frame != host || !reference.after_definition || entry.replace(call).is_some() {
            return None;
        }
    }
    entry
}

/// One node to visit: the lambda whose frame runs it, and the loop lambdas
/// whose bodies it is in a tail position of.
struct Visit {
    node: NodeId,
    frame: LambdaId,
    tails: Tails,
}

/// Walks the whole form in evaluation order, with each of `loops`' bodies
/// at its entry, and finds each candidate's references and host.
fn walk(
    ast: &Ast,
    candidates: &FxHashMap<BindingId, Candidate>,
    loops: &FxHashMap<BindingId, Loop>,
) -> Found {
    let mut found = Found::default();
    let mut defined: FxHashSet<BindingId> = FxHashSet::default();
    let mut stack = Vec::new();
    let top = LambdaId::TOP_LEVEL;
    push_body(
        &mut stack,
        &ast.lambda(top).clauses[0].body,
        top,
        &Tails::default().within(top),
    );
    while let Some(Visit { node, frame, tails }) = stack.pop() {
        let visit = |node: NodeId| Visit {
            node,
            frame,
            tails: Tails::default(),
        };
        let mut record = |binding: BindingId, call, after_definition| {
            if candidates.contains_key(&binding) {
                found
                    .references
                    .entry(binding)
                    .or_default()
                    .push(Reference {
                        call,
                        frame,
                        tails: tails.clone(),
                        after_definition,
                    });
            }
        };
        match &ast.node(node).kind {
            NodeKind::Constant(_) | NodeKind::Variable(VarRef::Global(_)) => {}
            &NodeKind::Variable(VarRef::Local(binding)) => record(binding, None, true),
            &NodeKind::If {
                test,
                consequent,
                alternate,
            } => {
                for branch in [Some(consequent), alternate].into_iter().flatten() {
                    stack.push(Visit {
                        node: branch,
                        frame,
                        tails: tails.clone(),
                    });
                }
                stack.push(visit(test));
            }
            NodeKind::Set { value, .. } | NodeKind::DefineValues { value, .. } => {
                stack.push(visit(*value));
            }
            &NodeKind::Define { target, value } => {
                if let VarRef::Local(binding) = target {
                    if candidates.contains_key(&binding) {
                        found.hosts.insert(binding, frame);
                    }
                    defined.insert(binding);
                    if loops.contains_key(&binding) {
                        continue;
                    }
                }
                stack.push(visit(value));
            }
            &NodeKind::Lambda(child) => {
                let own = Tails::default().within(child);
                for clause in &ast.lambda(child).clauses {
                    push_body(&mut stack, &clause.body, child, &own);
                }
            }
            NodeKind::Begin(children) => push_body(&mut stack, children, frame, &tails),
            NodeKind::Scope { inits, body, .. } => {
                push_body(&mut stack, body, frame, &tails);
                stack.extend(inits.iter().rev().map(|&init| visit(init)));
            }
            NodeKind::Call { operator, operands } => {
                let called =
                    called(ast, *operator).filter(|(binding, _)| candidates.contains_key(binding));
                let Some((binding, definition)) = called else {
                    stack.extend(operands.iter().rev().map(|&operand| visit(operand)));
                    stack.push(visit(*operator));
                    continue;
                };
                let after_definition = definition.is_some() || defined.contains(&binding);
                record(binding, Some((node, operands.len())), after_definition);
                if let Some(entered) = loops.get(&binding).filter(|found| found.entry == node) {
                    let body = &ast.lambda(entered.lambda).clauses[0].body;
                    push_body(&mut stack, body, frame, &tails.within(entered.lambda));
                }
                stack.extend(operands.iter().rev().map(|&operand| visit(operand)));
                if let Some(definition) = definition {
                    stack.push(visit(definition));
                }
            }
        }
    }
    found
}

/// Queues `body`'s nodes to visit in order, the last in a tail position of
/// `tails`' bodies and the others in none.
fn push_body(stack: &mut Vec<Visit>, body: &[NodeId], frame: LambdaId, tails: &Tails) {
    let Some((&last, rest)) = body.split_last() else {
        return;
    };
    stack.push(Visit {
        node: last,
        frame,
        tails: tails.clone(),
    });
    stack.extend(rest.iter().rev().map(|&node| Visit {
        node,
        frame,
        tails: Tails::default(),
    }));
}

/// The variable a call of `operator` calls when `operator` names it, with
/// the definition of the scope that binds it when `operator` is a named
/// `let`'s: a scope with no parameters whose body defines the variable and
/// ends with it.
fn called(ast: &Ast, operator: NodeId) -> Option<(BindingId, Option<NodeId>)> {
    match &ast.node(operator).kind {
        &NodeKind::Variable(VarRef::Local(binding)) => Some((binding, None)),
        NodeKind::Scope {
            parameters,
            defined,
            inits,
            body,
        } if parameters.is_empty() && inits.is_empty() => {
            let (&[binding], &[definition, last]) = (&defined[..], &body[..]) else {
                return None;
            };
            let NodeKind::Define {
                target: VarRef::Local(target),
                ..
            } = ast.node(definition).kind
            else {
                return None;
            };
            let NodeKind::Variable(VarRef::Local(value)) = ast.node(last).kind else {
                return None;
            };
            (target == binding && value == binding).then_some((binding, Some(definition)))
        }
        _ => None,
    }
}

/// Gives each loop's bindings and the lambdas inside it to the lambda its
/// own is in, the innermost loop first, drops the loops' captures and
/// their variables from the bodies that define them.
fn rehome(ast: &mut Ast, loops: &FxHashMap<BindingId, Loop>) {
    if loops.is_empty() {
        return;
    }
    let mut lambdas: Vec<LambdaId> = loops.values().map(|found| found.lambda).collect();
    lambdas.sort_unstable_by_key(|lambda| std::cmp::Reverse(lambda.0));
    for &lambda in &lambdas {
        let parent = ast.lambdas[lambda.0 as usize]
            .parent
            .expect("a loop is inside a lambda");
        for binding in &mut ast.bindings {
            if binding.lambda == lambda {
                binding.lambda = parent;
            }
        }
        for inner in &mut ast.lambdas {
            if inner.parent == Some(lambda) {
                inner.parent = Some(parent);
            }
        }
    }
    let is_loop: FxHashSet<LambdaId> = lambdas.into_iter().collect();
    ast.captures
        .retain(|(lambda, _), _| !is_loop.contains(lambda));
    for binding in &mut ast.bindings {
        binding.captured = false;
    }
    for &(_, binding) in ast.captures.keys() {
        ast.bindings[binding.0 as usize].captured = true;
    }
    for lambda in &mut ast.lambdas {
        for clause in &mut lambda.clauses {
            clause
                .defined
                .retain(|binding| !loops.contains_key(binding));
        }
    }
    for node in &mut ast.nodes {
        if let NodeKind::Scope { defined, .. } = &mut node.kind {
            defined.retain(|binding| !loops.contains_key(binding));
        }
    }
}
