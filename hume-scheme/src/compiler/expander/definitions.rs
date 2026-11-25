//! Body definitions that no code can reach before they have run, which need
//! no check and, unless a `set!` assigns them, no cell.
//!
//! A body's definitions run in order. An init is inert when it is a lambda,
//! a constant or a reference to a variable that is no definition of the
//! body at or after it: evaluating it runs no code. Variable `v` of the
//! definition at position `i` is unchecked when every init up to `i` is
//! inert, or when `v` occurs, read or assigned, in no init before `i` and
//! in its own only inside its own lambda. Only the code of those inits can
//! run before the definition does, since code elsewhere cannot name `v`
//! and no continuation re-enters an init. A loop's definition counts as an
//! inert init whose lambda its entry runs later.
//!
//! An unchecked variable no `set!` assigns lives in a register. A closure
//! made before its definition that holds it is the value of an earlier
//! definition's lambda, or of its own: that capture starts pending and the
//! definition fills it, which needs the closure's variable to be one such
//! register. When it is not, the variable stays checked. An unchecked
//! variable a `set!` assigns is an assigned variable read without a check.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Ast, BindingId, LambdaId, NodeId, NodeKind, VarRef};

/// A definition of a body, at a position of its order.
struct Position {
    /// The `define` or `define-values`.
    node: NodeId,
    /// The variables it defines, none for a loop's.
    targets: Vec<BindingId>,
    init: NodeId,
    /// The lambda of an init that is one.
    lambda: Option<LambdaId>,
}

/// Classifies the variable of every body definition of the form.
pub(super) fn classify(ast: &mut Ast) {
    let bodies = bodies(ast);
    if bodies.is_empty() {
        return;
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
        classify_body(ast, body, positions, &at, &early);
    }
}

/// The definitions of each body that defines a variable, in order.
fn bodies(ast: &Ast) -> Vec<Vec<Position>> {
    let clauses = ast
        .lambdas
        .iter()
        .flat_map(|lambda| &lambda.clauses)
        .map(|clause| (&clause.defined, &clause.body));
    let scopes = ast.nodes.iter().filter_map(|node| match &node.kind {
        NodeKind::Scope { defined, body, .. } => Some((defined, body)),
        _ => None,
    });
    clauses
        .chain(scopes)
        .filter(|(defined, _)| !defined.is_empty())
        .map(|(defined, body)| {
            body.iter()
                .filter_map(|&node| position(ast, defined, node))
                .collect()
        })
        .collect()
}

/// The definition `node` of a body that defines `defined`, if it is one.
fn position(ast: &Ast, defined: &[BindingId], node: NodeId) -> Option<Position> {
    let (targets, init) = match &ast.node(node).kind {
        &NodeKind::Define {
            target: VarRef::Local(binding),
            value,
        } => {
            if defined.contains(&binding) {
                (vec![binding], value)
            } else if ast.loop_lambda(binding).is_some() {
                (Vec::new(), value)
            } else {
                return None;
            }
        }
        NodeKind::DefineValues { targets, value, .. } => {
            let targets = targets
                .iter()
                .filter_map(|target| match *target {
                    VarRef::Local(binding) if defined.contains(&binding) => Some(binding),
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
    ast: &Ast,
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
    ast: &Ast,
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
    let mut steps: Vec<Step> = ast.lambdas[0].clauses[0]
        .body
        .iter()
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
        let mut occurs = |binding: BindingId| {
            if let Some(&(body, defined_at)) = at.get(&binding)
                && let Some((position, own)) = current[body]
                && (position < defined_at || position == defined_at && !own)
            {
                early.insert(binding);
            }
        };
        let mut children: Vec<NodeId> = Vec::new();
        match &ast.node(node).kind {
            NodeKind::Constant(_) | NodeKind::Variable(VarRef::Global(_)) => {}
            &NodeKind::Variable(VarRef::Local(binding)) => occurs(binding),
            NodeKind::Set { target, value } => {
                if let &VarRef::Local(binding) = target {
                    occurs(binding);
                }
                children.push(*value);
            }
            &NodeKind::If {
                test,
                consequent,
                alternate,
            } => children.extend([test, consequent].into_iter().chain(alternate)),
            NodeKind::Define { value, .. } | NodeKind::DefineValues { value, .. } => {
                children.push(*value);
            }
            &NodeKind::Lambda(lambda) => {
                for clause in &ast.lambda(lambda).clauses {
                    children.extend(&clause.body);
                }
            }
            NodeKind::Begin(nodes) => children.extend(nodes),
            NodeKind::Scope { inits, body, .. } => children.extend(inits.iter().chain(body)),
            NodeKind::Call { operator, operands } => {
                children.push(*operator);
                children.extend(operands);
            }
        }
        steps.extend(children.into_iter().rev().map(Step::Visit));
    }
    early
}

/// Classifies the variables of one body's definitions, `positions`, in
/// order: a variable an earlier one's closure holds depends on how that one
/// was classified.
fn classify_body(
    ast: &mut Ast,
    body: usize,
    positions: &[Position],
    at: &FxHashMap<BindingId, (usize, usize)>,
    early: &FxHashSet<BindingId>,
) {
    let mut all_inert = true;
    for (position, found) in positions.iter().enumerate() {
        all_inert &= inert(ast, found, (body, position), at);
        for &variable in &found.targets {
            if !all_inert && early.contains(&variable) {
                continue;
            }
            if ast.binding(variable).set {
                ast.bindings[variable.0 as usize].checked = false;
                continue;
            }
            let holders: Vec<(BindingId, LambdaId)> = positions[..=position]
                .iter()
                .filter_map(|holder| {
                    let lambda = holder.lambda?;
                    let is_loop = holder.targets.is_empty();
                    (!is_loop && ast.capture(lambda, variable).is_some())
                        .then(|| (holder.targets[0], lambda))
                })
                .collect();
            let patchable = holders.iter().all(|&(holder, _)| {
                holder == variable || {
                    let holder = ast.binding(holder);
                    !holder.checked && !holder.set
                }
            });
            if !patchable {
                continue;
            }
            ast.bindings[variable.0 as usize].checked = false;
            for &(holder, lambda) in &holders {
                ast.pending.insert((lambda, variable));
                ast.patches
                    .entry(found.node)
                    .or_default()
                    .push((holder, lambda));
            }
        }
    }
}
