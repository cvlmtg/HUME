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
//! jump to each other. A named `let` rewrites to
//! `((let () (define tag lambda) tag) init ...)`, a call whose operator is
//! a scope that defines the tag and ends with it, which enters the loop as
//! a call of the tag does.
//!
//! A loop's code runs in the frame of the lambda its definition is in, so
//! a reference in it is in that lambda's frame, and in a tail position of
//! that lambda's body when the entry is. Whether a variable is a loop
//! therefore depends on the variables the lambdas inside its lambda define,
//! and on the one variable of its own body whose lambda holds its entry,
//! if any: the search decides the variables of the innermost lambdas
//! first. A loop's bindings and the lambdas inside it then belong to the
//! lambda that runs its entry, its own captures go, and a variable only a
//! loop captured is captured no more.
//!
//! The search then rewrites the form: each entry becomes a `Loop` node that
//! holds the loop's parameters, body and inits, each call in the body a
//! `Jump` to it, and the definition, its lambda and its variable leave the
//! form, whose arenas are renumbered once. Every pass after it meets a
//! loop's code where it runs.

use std::mem;

use rustc_hash::FxHashMap;

use super::{Ast, BindingId, LambdaId, NodeId, NodeKind, VarRef, Variable};
use crate::code::FormalsShape;

/// A variable that may be a loop, by the lambda its definition binds it to
/// and the count of arguments that lambda takes.
struct Candidate {
    lambda: LambdaId,
    argc: usize,
}

/// A variable the search found to be a loop.
struct Loop {
    binding: BindingId,
    lambda: LambdaId,
    /// The `define` of the variable.
    definition: NodeId,
    /// The call that enters the loop.
    entry: NodeId,
    /// The calls in tail positions of its body.
    jumps: Vec<NodeId>,
}

/// Finds the form's loops and puts each one's code where it runs: its
/// entry becomes a [`NodeKind::Loop`] and its other calls
/// [`NodeKind::Jump`]s to it.
pub(super) fn find(ast: &mut Ast<Variable>) {
    let candidates = candidates(ast);
    if candidates.is_empty() {
        return;
    }
    let loops = decide(ast, &candidates);
    rewrite(ast, loops);
}

/// A reference to a candidate, where the lambda its code is in has it.
struct Reference {
    /// The call whose operator it is, with that call's operand count.
    call: Option<(NodeId, usize)>,
    /// The innermost lambda whose code holds it.
    lambda: LambdaId,
    /// Whether it is in a tail position of that lambda's body.
    tail: bool,
    /// The lambda the candidate's definition is in holds the reference
    /// inside this child of its own, or in its own code when `None`.
    via: Option<LambdaId>,
}

/// What one walk of the form finds: each candidate's references and the
/// node of its definition.
#[derive(Default)]
struct Found {
    references: FxHashMap<BindingId, Vec<Reference>>,
    definitions: FxHashMap<BindingId, NodeId>,
}

/// One step of the walk of [`references`].
enum Step {
    Visit {
        node: NodeId,
        lambda: LambdaId,
        tail: bool,
    },
    /// The end of a lambda's code.
    Leave,
}

/// Walks the form once and finds where each of `candidates` is referenced
/// and defined.
fn references(ast: &Ast<Variable>, candidates: &FxHashMap<BindingId, Candidate>) -> Found {
    let mut found = Found::default();
    // The lambdas whose code holds the node the walk is at, outermost
    // first, and the depth of each lambda the walk has entered.
    let mut path = vec![LambdaId::TOP_LEVEL];
    let mut depth = vec![0; ast.lambdas.len()];
    let mut steps: Vec<Step> = Vec::new();
    push_code(
        &mut steps,
        &ast.lambda(LambdaId::TOP_LEVEL).clauses[0].body,
        LambdaId::TOP_LEVEL,
    );
    while let Some(step) = steps.pop() {
        let Step::Visit { node, lambda, tail } = step else {
            path.pop();
            continue;
        };
        let mut record = |binding: BindingId, call| {
            let Some(candidate) = candidates.get(&binding) else {
                return;
            };
            let host = ast
                .lambda(candidate.lambda)
                .parent
                .expect("a candidate is inside a lambda");
            let via = path.get(depth[host.0 as usize] + 1).copied();
            found
                .references
                .entry(binding)
                .or_default()
                .push(Reference {
                    call,
                    lambda,
                    tail,
                    via,
                });
        };
        let visit = |node| Step::Visit {
            node,
            lambda,
            tail: false,
        };
        match &ast.node(node).kind {
            &NodeKind::Variable(VarRef::Local(binding)) => record(binding, None),
            &NodeKind::Define {
                target: VarRef::Local(binding),
                ..
            } if candidates.contains_key(&binding) => {
                found.definitions.insert(binding, node);
            }
            &NodeKind::Lambda(child) => {
                depth[child.0 as usize] = path.len();
                path.push(child);
                steps.push(Step::Leave);
                for clause in &ast.lambda(child).clauses {
                    push_code(&mut steps, &clause.body, child);
                }
                continue;
            }
            NodeKind::Call { operator, operands } => {
                if let Some((binding, definition)) =
                    called(ast, *operator).filter(|(binding, _)| candidates.contains_key(binding))
                {
                    record(binding, Some((node, operands.len())));
                    steps.extend(operands.iter().rev().map(|&operand| visit(operand)));
                    steps.extend(definition.map(visit));
                    continue;
                }
            }
            _ => {}
        }
        // The children the node's value comes from are in a tail position
        // when the node is.
        let tail_children = match &ast.node(node).kind {
            NodeKind::If { alternate, .. } => 1 + usize::from(alternate.is_some()),
            NodeKind::Begin(children) => usize::from(!children.is_empty()),
            NodeKind::Scope { body, .. } => usize::from(!body.is_empty()),
            _ => 0,
        };
        for (from_end, child) in ast.children(node).rev().enumerate() {
            steps.push(Step::Visit {
                node: child,
                lambda,
                tail: tail && from_end < tail_children,
            });
        }
    }
    found
}

/// Queues the nodes of `body`, the code of a clause of `lambda`, the last
/// in a tail position.
fn push_code(steps: &mut Vec<Step>, body: &[NodeId], lambda: LambdaId) {
    let last = body.len().wrapping_sub(1);
    steps.extend(
        body.iter()
            .enumerate()
            .rev()
            .map(|(index, &node)| Step::Visit {
                node,
                lambda,
                tail: index == last,
            }),
    );
}

/// A forest over the form's lambdas, each tree a chain of lambdas linked
/// to the one above them.
struct Forest {
    /// The lambda above each lambda, itself for a root.
    above: Vec<LambdaId>,
    /// How many links [`Forest::find`] has followed.
    #[cfg(test)]
    hops: usize,
}

impl Forest {
    fn new(lambdas: usize) -> Self {
        Self {
            above: (0..lambdas)
                .map(|index| LambdaId(super::index(index)))
                .collect(),
            #[cfg(test)]
            hops: 0,
        }
    }

    /// The root of the tree `lambda` is in.
    fn find(&mut self, mut lambda: LambdaId) -> LambdaId {
        while self.above[lambda.0 as usize] != lambda {
            #[cfg(test)]
            {
                self.hops += 1;
            }
            let parent = self.above[lambda.0 as usize];
            self.above[lambda.0 as usize] = self.above[parent.0 as usize];
            lambda = parent;
        }
        lambda
    }

    /// Links `root`, a root, below `above`.
    fn link(&mut self, root: LambdaId, above: LambdaId) {
        self.above[root.0 as usize] = above;
    }
}

/// The candidate's state while the candidates of one lambda are decided.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    /// It waits for the candidate whose lambda holds its entry.
    Waiting,
    Loop,
    NotLoop,
}

/// What deciding the candidates finds so far.
struct Deciding {
    /// The lambda whose frame runs each lambda's code: a loop's is the one
    /// its definition is in.
    frames: Forest,
    /// The lambda each lambda's tail positions are tail positions of: a
    /// loop's whose entry is in a tail position are those of the lambda
    /// the entry is in.
    tails: Forest,
    /// Where each loop's code runs: the node of the code of the lambda its
    /// definition is in that runs it.
    at: FxHashMap<LambdaId, NodeId>,
    decisions: FxHashMap<BindingId, Decision>,
    loops: Vec<Loop>,
}

/// The form's loops, decided from the candidates of the innermost lambdas
/// out. A candidate depends only on the lambdas inside the one its
/// definition is in, and on the child of that lambda that holds its entry,
/// which is decided first; a candidate that depends on itself through such
/// children is no loop.
fn decide(ast: &Ast<Variable>, candidates: &FxHashMap<BindingId, Candidate>) -> Vec<Loop> {
    let found = references(ast, candidates);
    let mut by_lambda: FxHashMap<LambdaId, BindingId> = FxHashMap::default();
    let mut hosts: FxHashMap<LambdaId, Vec<BindingId>> = FxHashMap::default();
    for (&binding, candidate) in candidates {
        by_lambda.insert(candidate.lambda, binding);
        let host = ast
            .lambda(candidate.lambda)
            .parent
            .expect("a candidate is inside a lambda");
        hosts.entry(host).or_default().push(binding);
    }
    let mut order: Vec<(LambdaId, Vec<BindingId>)> = hosts.into_iter().collect();
    order.sort_unstable_by_key(|&(host, _)| std::cmp::Reverse(host.0));
    let mut deciding = Deciding {
        frames: Forest::new(ast.lambdas.len()),
        tails: Forest::new(ast.lambdas.len()),
        at: FxHashMap::default(),
        decisions: FxHashMap::default(),
        loops: Vec::new(),
    };
    for (_, batch) in order {
        for first in batch {
            let mut pending = vec![first];
            while let Some(&binding) = pending.last() {
                match deciding.decisions.get(&binding) {
                    Some(Decision::Loop | Decision::NotLoop) => {
                        pending.pop();
                        continue;
                    }
                    Some(Decision::Waiting) | None => {}
                }
                let waits_for = entry_holder(&found, candidates, &by_lambda, binding);
                match waits_for.map(|holder| (holder, deciding.decisions.get(&holder).copied())) {
                    Some((holder, None)) => {
                        deciding.decisions.insert(binding, Decision::Waiting);
                        pending.push(holder);
                    }
                    Some((_, Some(Decision::Waiting))) => {
                        deciding.decisions.insert(binding, Decision::NotLoop);
                        pending.pop();
                    }
                    Some((_, Some(Decision::Loop | Decision::NotLoop))) | None => {
                        let decision = deciding.decide(ast, &found, candidates, binding);
                        deciding.decisions.insert(binding, decision);
                        pending.pop();
                    }
                }
            }
        }
    }
    #[cfg(test)]
    ast.step(deciding.frames.hops + deciding.tails.hops);
    deciding.loops
}

/// The candidate whose lambda holds the one reference to `binding` outside
/// its own lambda, when there is one such reference and such a candidate
/// holds it.
fn entry_holder(
    found: &Found,
    candidates: &FxHashMap<BindingId, Candidate>,
    by_lambda: &FxHashMap<LambdaId, BindingId>,
    binding: BindingId,
) -> Option<BindingId> {
    let lambda = candidates[&binding].lambda;
    let mut outside = found
        .references
        .get(&binding)?
        .iter()
        .filter(|reference| reference.via != Some(lambda));
    let entry = outside.next()?;
    if outside.next().is_some() {
        return None;
    }
    by_lambda.get(&entry.via?).copied()
}

impl Deciding {
    /// Whether `binding` is a loop, given the decisions on every lambda
    /// inside its lambda and on the lambda that holds its entry, and
    /// records it as one when it is.
    fn decide(
        &mut self,
        ast: &Ast<Variable>,
        found: &Found,
        candidates: &FxHashMap<BindingId, Candidate>,
        binding: BindingId,
    ) -> Decision {
        let candidate = &candidates[&binding];
        let lambda = candidate.lambda;
        let host = ast
            .lambda(lambda)
            .parent
            .expect("a candidate is inside a lambda");
        let Some(references) = found.references.get(&binding) else {
            return Decision::NotLoop;
        };
        let mut entry = None;
        let mut jumps = Vec::new();
        for reference in references {
            #[cfg(test)]
            ast.step(1);
            let Some((call, argc)) = reference.call else {
                return Decision::NotLoop;
            };
            if argc != candidate.argc {
                return Decision::NotLoop;
            }
            if reference.via == Some(lambda) {
                if !(reference.tail && self.tails.find(reference.lambda) == lambda) {
                    return Decision::NotLoop;
                }
                jumps.push(call);
            } else if entry.replace((call, reference)).is_some() {
                return Decision::NotLoop;
            }
        }
        let Some((call, entry)) = entry else {
            return Decision::NotLoop;
        };
        if self.frames.find(entry.lambda) != host {
            return Decision::NotLoop;
        }
        let anchor = match entry.via {
            None => call,
            Some(holder) => self.at[&holder],
        };
        let definition = found.definitions[&binding];
        // The expander numbers a node after its subforms and after the
        // forms before it, so an anchor numbered after the definition runs
        // after it.
        if anchor.0 <= definition.0 {
            return Decision::NotLoop;
        }
        self.frames.link(lambda, host);
        if entry.tail {
            self.tails.link(lambda, entry.lambda);
        }
        self.at.insert(lambda, anchor);
        self.loops.push(Loop {
            binding,
            lambda,
            definition,
            entry: call,
            jumps,
        });
        Decision::Loop
    }
}

/// Each variable a body defines as a lambda of one clause that takes an
/// exact count, which no `set!` assigns.
fn candidates(ast: &Ast<Variable>) -> FxHashMap<BindingId, Candidate> {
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
            let FormalsShape {
                required: argc,
                rest: false,
            } = clause.shape
            else {
                return None;
            };
            (!ast.binding(binding).set).then_some((binding, Candidate { lambda, argc }))
        })
        .collect()
}

/// The variable a call of `operator` calls when `operator` names it, with
/// the definition of the scope that binds it when `operator` is a named
/// `let`'s: a scope with no parameters whose body defines the variable and
/// ends with it.
fn called(ast: &Ast<Variable>, operator: NodeId) -> Option<(BindingId, Option<NodeId>)> {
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

/// Puts each of `loops`' code where it runs, and removes what the loop
/// needs no more: its `define` and lambda, its variable, the operators of
/// its calls and, for a named `let`, the scope that binds its tag. A loop's
/// bindings and the lambdas inside it go to the lambda that runs it, the
/// nearest one around it that is no loop, and its captures go with its
/// lambda, so a variable only loops captured is captured no more.
fn rewrite(ast: &mut Ast<Variable>, loops: Vec<Loop>) {
    if loops.is_empty() {
        return;
    }
    let mut dead_nodes = vec![false; ast.nodes.len()];
    let mut is_loop = vec![false; ast.lambdas.len()];
    let mut dead_bindings = vec![false; ast.bindings.len()];
    for found in loops {
        is_loop[found.lambda.0 as usize] = true;
        dead_bindings[found.binding.0 as usize] = true;
        dead_nodes[found.definition.0 as usize] = true;
        let NodeKind::Define { value, .. } = ast.node(found.definition).kind else {
            unreachable!("a loop's definition is a `define`");
        };
        dead_nodes[value.0 as usize] = true;
        let (operator, inits) = take_call(ast, found.entry);
        dead_nodes[operator.0 as usize] = true;
        if let NodeKind::Scope { body, .. } = &ast.node(operator).kind {
            for &node in body {
                dead_nodes[node.0 as usize] = true;
            }
        }
        let clause = &mut ast.lambdas[found.lambda.0 as usize].clauses[0];
        ast.nodes[found.entry.0 as usize].kind = NodeKind::Loop {
            parameters: mem::take(&mut clause.parameters),
            defined: mem::take(&mut clause.defined),
            inits,
            body: mem::take(&mut clause.body),
        };
        for jump in found.jumps {
            let (operator, operands) = take_call(ast, jump);
            dead_nodes[operator.0 as usize] = true;
            ast.nodes[jump.0 as usize].kind = NodeKind::Jump {
                target: found.entry,
                operands,
            };
        }
    }
    #[cfg(test)]
    ast.step(ast.nodes.len() + ast.lambdas.len() + ast.bindings.len());
    let nodes = Renumbering::of(&dead_nodes);
    let bindings = Renumbering::of(&dead_bindings);
    // A lambda comes after the lambda it is in, so a loop's parent has its
    // home when the loop is reached.
    let mut homes: Vec<LambdaId> = Vec::with_capacity(ast.lambdas.len());
    let mut next = 0;
    for (index, lambda) in ast.lambdas.iter().enumerate() {
        homes.push(match lambda.parent {
            Some(parent) if is_loop[index] => homes[parent.0 as usize],
            _ => {
                next += 1;
                LambdaId(next - 1)
            }
        });
    }
    let maps = Maps {
        nodes,
        bindings,
        lambdas: homes,
    };
    let mut dead_nodes = dead_nodes.into_iter();
    ast.nodes.retain_mut(|node| {
        let stays = !dead_nodes.next().expect("one flag per node");
        if stays {
            maps.renumber(&mut node.kind);
        }
        stays
    });
    let mut is_loop = is_loop.into_iter();
    ast.lambdas.retain_mut(|lambda| {
        if is_loop.next().expect("one flag per lambda") {
            return false;
        }
        lambda.parent = lambda.parent.map(|parent| maps.lambda(parent));
        for clause in &mut lambda.clauses {
            maps.bindings(&mut clause.parameters);
            maps.bindings(&mut clause.defined);
            maps.nodes(&mut clause.body);
        }
        lambda.captures = mem::take(&mut lambda.captures)
            .into_iter()
            .map(|(binding, capture)| {
                let binding = maps
                    .bindings
                    .get(binding.0)
                    .expect("only a loop captures a loop's variable");
                (BindingId(binding), capture)
            })
            .collect();
        true
    });
    let mut dead_bindings = dead_bindings.into_iter();
    ast.bindings.retain_mut(|variable| {
        let stays = !dead_bindings.next().expect("one flag per binding");
        variable.lambda = maps.lambda(variable.lambda);
        stays
    });
}

/// The operator and the operands of the call `call`, which it leaves an
/// empty `begin`.
fn take_call(ast: &mut Ast<Variable>, call: NodeId) -> (NodeId, Vec<NodeId>) {
    let kind = mem::replace(
        &mut ast.nodes[call.0 as usize].kind,
        NodeKind::Begin(Vec::new()),
    );
    let NodeKind::Call { operator, operands } = kind else {
        unreachable!("a loop's entry and jumps are calls");
    };
    (operator, operands)
}

/// The new index of each entry of an arena some of whose entries go, `None`
/// for one that goes.
struct Renumbering(Vec<Option<u32>>);

impl Renumbering {
    fn of(dead: &[bool]) -> Self {
        let mut next = 0;
        Self(
            dead.iter()
                .map(|&dead| {
                    (!dead).then(|| {
                        next += 1;
                        next - 1
                    })
                })
                .collect(),
        )
    }

    /// The new index of the entry `index`, `None` when it goes.
    fn get(&self, index: u32) -> Option<u32> {
        self.0[index as usize]
    }
}

/// The new ids of the nodes and bindings that stay, and the new id of the
/// lambda each lambda's code goes to.
struct Maps {
    nodes: Renumbering,
    bindings: Renumbering,
    lambdas: Vec<LambdaId>,
}

impl Maps {
    fn node(&self, node: NodeId) -> NodeId {
        NodeId(
            self.nodes
                .get(node.0)
                .expect("a node that stays names nodes that stay"),
        )
    }

    fn binding(&self, binding: BindingId) -> BindingId {
        BindingId(
            self.bindings
                .get(binding.0)
                .expect("a node that stays names variables that stay"),
        )
    }

    fn lambda(&self, lambda: LambdaId) -> LambdaId {
        self.lambdas[lambda.0 as usize]
    }

    /// Renumbers `nodes`, a list of a body's nodes, dropping those that go.
    fn nodes(&self, nodes: &mut Vec<NodeId>) {
        nodes.retain_mut(|node| match self.nodes.get(node.0) {
            Some(index) => {
                *node = NodeId(index);
                true
            }
            None => false,
        });
    }

    /// Renumbers `bindings`, the variables a scope binds or defines,
    /// dropping those that go.
    fn bindings(&self, bindings: &mut Vec<BindingId>) {
        bindings.retain_mut(|binding| match self.bindings.get(binding.0) {
            Some(index) => {
                *binding = BindingId(index);
                true
            }
            None => false,
        });
    }

    fn var(&self, var: &mut VarRef) {
        if let VarRef::Local(binding) = var {
            *binding = self.binding(*binding);
        }
    }

    /// Renumbers every id `kind` holds.
    fn renumber(&self, kind: &mut NodeKind) {
        match kind {
            NodeKind::Constant(_) | NodeKind::Variable(VarRef::Global(_)) => {}
            NodeKind::Variable(var) => self.var(var),
            NodeKind::If {
                test,
                consequent,
                alternate,
            } => {
                *test = self.node(*test);
                *consequent = self.node(*consequent);
                if let Some(alternate) = alternate {
                    *alternate = self.node(*alternate);
                }
            }
            NodeKind::Set { target, value } | NodeKind::Define { target, value } => {
                self.var(target);
                *value = self.node(*value);
            }
            NodeKind::DefineValues { targets, value, .. } => {
                for target in targets {
                    self.var(target);
                }
                *value = self.node(*value);
            }
            NodeKind::Lambda(lambda) => *lambda = self.lambda(*lambda),
            NodeKind::Begin(children) => self.nodes(children),
            NodeKind::Call { operator, operands } => {
                *operator = self.node(*operator);
                for operand in operands {
                    *operand = self.node(*operand);
                }
            }
            NodeKind::Scope {
                parameters,
                defined,
                inits,
                body,
            }
            | NodeKind::Loop {
                parameters,
                defined,
                inits,
                body,
            } => {
                self.bindings(parameters);
                self.bindings(defined);
                for init in inits {
                    *init = self.node(*init);
                }
                self.nodes(body);
            }
            NodeKind::Jump { target, operands } => {
                *target = self.node(*target);
                for operand in operands {
                    *operand = self.node(*operand);
                }
            }
        }
    }
}
