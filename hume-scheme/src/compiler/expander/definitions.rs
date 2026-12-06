//! Body definitions that no code can reach before they have run, which need
//! no check and, unless a closure captures one a `set!` assigns, no cell.
//!
//! A body's definitions run in order. An init is inert when it is a lambda,
//! a constant or a reference to a variable that is no definition of the
//! body at or after it: evaluating it runs no code. Variable `v` of the
//! definition at position `i` is unchecked when every init up to `i` is
//! inert, or when `v` occurs, read or assigned, in no init before `i` and
//! in its own only inside its own lambda. Only the code of those inits can
//! run before the definition does, since code elsewhere cannot name `v`
//! and no continuation re-enters an init. A loop's code is code of the
//! init or the expression that holds the loop, and runs nowhere else.
//!
//! An unchecked variable lives in a register, unless a closure captures it
//! and a `set!` assigns it, which boxes it. A closure
//! made before its definition that holds it is the value of an earlier
//! definition's lambda, or of its own: that capture starts pending and the
//! definition fills it, which needs the closure's variable to be one such
//! register. When it is not, the variable stays checked. An unchecked
//! variable a `set!` assigns is an assigned variable read without a check.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Ast, BindingId, LambdaId, NodeId, NodeKind, VarRef, Variable};

/// A definition of a body, at a position of its order.
struct Position {
    /// The `define` or `define-values`.
    node: NodeId,
    /// The variables it defines.
    targets: Vec<BindingId>,
    init: NodeId,
    /// The lambda of an init that is one.
    lambda: Option<LambdaId>,
}

/// Classifies the variable of every body definition of the form, and
/// returns, by binding, whether code reads and assigns it with a check.
pub(super) fn classify(ast: &mut Ast<Variable>) -> Vec<bool> {
    // Whether each binding is a body's definition.
    let mut defined = vec![false; ast.bindings.len()];
    for (variables, _) in body_lists(ast) {
        for &variable in variables {
            defined[variable.0 as usize] = true;
        }
    }
    let bodies = bodies(ast, &defined);
    let mut checked = defined;
    if bodies.is_empty() {
        return checked;
    }
    let mut at: FxHashMap<BindingId, (usize, usize)> = FxHashMap::default();
    for (body, positions) in bodies.iter().enumerate() {
        for (position, found) in positions.iter().enumerate() {
            for &target in &found.targets {
                at.insert(target, (body, position));
            }
        }
    }
    let early = early(ast, &bodies, &at);
    for (body, positions) in bodies.iter().enumerate() {
        classify_body(ast, &mut checked, body, positions, &at, &early);
    }
    checked
}

/// The variables each body of the form defines, with the body.
fn body_lists(ast: &Ast<Variable>) -> impl Iterator<Item = (&[BindingId], &[NodeId])> {
    let clauses = ast
        .lambdas
        .iter()
        .flat_map(|lambda| lambda.clauses.as_slice())
        .map(|clause| (&clause.defined[..], &clause.body[..]));
    let scopes = ast.nodes.iter().filter_map(|node| match &node.kind {
        NodeKind::Scope { defined, body, .. } | NodeKind::Loop { defined, body, .. } => {
            Some((&defined[..], &body[..]))
        }
        _ => None,
    });
    clauses.chain(scopes)
}

/// The definitions of each body that defines a variable, in order, where
/// `defined` says by binding whether a body defines it.
fn bodies(ast: &Ast<Variable>, defined: &[bool]) -> Vec<Vec<Position>> {
    body_lists(ast)
        .filter(|(variables, _)| !variables.is_empty())
        .map(|(_, body)| {
            body.iter()
                .filter_map(|&node| position(ast, defined, node))
                .collect()
        })
        .collect()
}

/// The definition `node` of a body, if it is one, where `defined` says by
/// binding whether a body defines it. A body's definitions define only
/// variables of that body.
fn position(ast: &Ast<Variable>, defined: &[bool], node: NodeId) -> Option<Position> {
    #[cfg(test)]
    ast.step(1);
    let (targets, init) = match &ast.node(node).kind {
        &NodeKind::Define {
            target: VarRef::Local(binding),
            value,
            ..
        } => {
            if !defined[binding.0 as usize] {
                return None;
            }
            (vec![binding], value)
        }
        NodeKind::DefineValues { targets, value, .. } => {
            let targets = targets
                .iter()
                .filter_map(|target| match *target {
                    VarRef::Local(binding) if defined[binding.0 as usize] => Some(binding),
                    _ => None,
                })
                .collect();
            (targets, *value)
        }
        _ => return None,
    };
    let lambda = match (&ast.node(node).kind, &ast.node(init).kind) {
        (NodeKind::Define { .. }, &NodeKind::Lambda(lambda)) => Some(lambda),
        _ => None,
    };
    Some(Position {
        node,
        targets,
        init,
        lambda,
    })
}

/// Whether evaluating the init of the definition at `position` of body
/// `body` runs no code.
fn inert(
    ast: &Ast<Variable>,
    found: &Position,
    (body, position): (usize, usize),
    at: &FxHashMap<BindingId, (usize, usize)>,
) -> bool {
    if found.lambda.is_some() {
        return true;
    }
    if let NodeKind::DefineValues { .. } = ast.node(found.node).kind {
        return false;
    }
    match ast.node(found.init).kind {
        NodeKind::Constant(_) | NodeKind::Variable(VarRef::Global(_)) => true,
        NodeKind::Variable(VarRef::Local(binding)) => at
            .get(&binding)
            .is_none_or(|&(defined_in, defined_at)| defined_in != body || defined_at < position),
        _ => false,
    }
}

/// One step of the walk of [`early`].
enum Step {
    Visit(NodeId),
    /// Leaves an init of `body`, whose position then goes back to `outer`.
    Leave {
        body: usize,
        outer: Option<(usize, bool)>,
    },
}

/// Each body definition's variable that occurs in an init of its body
/// before its own, or in its own outside its own lambda. One walk of the
/// whole form finds them for every body, however deep bodies nest.
fn early(
    ast: &Ast<Variable>,
    bodies: &[Vec<Position>],
    at: &FxHashMap<BindingId, (usize, usize)>,
) -> FxHashSet<BindingId> {
    let mut inits: FxHashMap<NodeId, (usize, usize, bool)> = FxHashMap::default();
    for (body, positions) in bodies.iter().enumerate() {
        for (position, found) in positions.iter().enumerate() {
            inits.insert(found.init, (body, position, found.lambda.is_some()));
        }
    }
    // The position of each body whose init the walk is in, and whether in
    // that init's own lambda.
    let mut current: Vec<Option<(usize, bool)>> = vec![None; bodies.len()];
    let mut early = FxHashSet::default();
    let mut steps: Vec<Step> = ast.lambdas[0]
        .clauses
        .as_slice()
        .iter()
        .flat_map(|clause| &clause.body)
        .rev()
        .map(|&node| Step::Visit(node))
        .collect();
    while let Some(step) = steps.pop() {
        let node = match step {
            Step::Visit(node) => node,
            Step::Leave { body, outer } => {
                current[body] = outer;
                continue;
            }
        };
        if let Some(&(body, position, own)) = inits.get(&node) {
            let outer = current[body].replace((position, own));
            steps.push(Step::Leave { body, outer });
        }
        if let Some(binding) = ast.names(node)
            && let Some(&(body, defined_at)) = at.get(&binding)
            && let Some((position, own)) = current[body]
            && (position < defined_at || position == defined_at && !own)
        {
            early.insert(binding);
        }
        steps.extend(ast.children(node).rev().map(Step::Visit));
    }
    early
}

/// Classifies the variables of one body's definitions, `positions`, in
/// order: a variable an earlier one's closure holds depends on how that one
/// was classified.
fn classify_body(
    ast: &mut Ast<Variable>,
    checked: &mut [bool],
    body: usize,
    positions: &[Position],
    at: &FxHashMap<BindingId, (usize, usize)>,
    early: &FxHashSet<BindingId>,
) {
    // Each variable a lambda of the body's definitions captures, with
    // each such definition's position and variable and the lambda, in
    // order.
    let mut holders_of: FxHashMap<BindingId, Vec<(usize, BindingId, LambdaId)>> =
        FxHashMap::default();
    for (position, found) in positions.iter().enumerate() {
        let (Some(lambda), &[holder]) = (found.lambda, &found.targets[..]) else {
            continue;
        };
        for &variable in ast.lambda(lambda).captures.keys() {
            #[cfg(test)]
            ast.step(1);
            let holders = holders_of.entry(variable).or_default();
            holders.push((position, holder, lambda));
        }
    }
    let mut all_inert = true;
    for (position, found) in positions.iter().enumerate() {
        all_inert &= inert(ast, found, (body, position), at);
        for &variable in &found.targets {
            if !all_inert && early.contains(&variable) {
                continue;
            }
            if ast.binding(variable).set {
                checked[variable.0 as usize] = false;
                continue;
            }
            let holders: Vec<(BindingId, LambdaId)> = holders_of
                .get(&variable)
                .into_iter()
                .flatten()
                .take_while(|&&(at, ..)| at <= position)
                .map(|&(_, holder, lambda)| (holder, lambda))
                .collect();
            let patchable = holders.iter().all(|&(holder, _)| {
                holder == variable || { !checked[holder.0 as usize] && !ast.binding(holder).set }
            });
            if !patchable {
                continue;
            }
            checked[variable.0 as usize] = false;
            for &(_, lambda) in &holders {
                let captures = &mut ast.lambdas[lambda.0 as usize].captures;
                captures
                    .get_mut(&variable)
                    .expect("a holder's lambda captures the variable")
                    .pending = true;
            }
        }
    }
}
