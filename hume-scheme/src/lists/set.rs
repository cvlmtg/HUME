//! The set operations of SRFI 1, `lset<=` to `lset-diff+intersection`, and
//! their linear twins, which are the same code under their own names.
//!
//! Every operation compares a probe with the items of a target list: the
//! probe is taken from a source list one pass at a time, and the pass
//! decides what the probe's membership in the targets does to the answer.
//! The state lives in the values above the slots, one fixed layout for every
//! operation, then the builders of the lists it makes. The comparison loop
//! is a trampoline, so a scan that calls nothing does not recurse once per
//! probe.

use super::forward::{builder, keep, next_of, push_builder, push_kept, set_walk};
use super::operation::{ListOperation, ListPending};
use super::{Builder, Walk, proper_length};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::maps::Twin;
use crate::operation::{Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that treat lists as sets.
pub(crate) const PROCEDURES: &[Builtin] = &[
    lset(Lset::Subset, Twin::Pure),
    lset(Lset::Equal, Twin::Pure),
    lset(Lset::Adjoin, Twin::Pure),
    lset(Lset::Union, Twin::Pure),
    lset(Lset::Union, Twin::Linear),
    lset(Lset::Intersection, Twin::Pure),
    lset(Lset::Intersection, Twin::Linear),
    lset(Lset::Difference, Twin::Pure),
    lset(Lset::Difference, Twin::Linear),
    lset(Lset::Xor, Twin::Pure),
    lset(Lset::Xor, Twin::Linear),
    lset(Lset::DiffIntersection, Twin::Pure),
    lset(Lset::DiffIntersection, Twin::Linear),
];

const fn lset(lset: Lset, twin: Twin) -> Builtin {
    Builtin::operation(Operation::List(ListOperation::Lset(lset, twin)))
}

/// A set operation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lset {
    /// `lset<=`.
    Subset,
    /// `lset=`.
    Equal,
    /// `lset-adjoin`.
    Adjoin,
    /// `lset-union`.
    Union,
    /// `lset-intersection`.
    Intersection,
    /// `lset-difference`.
    Difference,
    /// `lset-diff+intersection`.
    DiffIntersection,
    /// `lset-xor`.
    Xor,
}

/// What a probe's membership does to the answer.
enum Route {
    /// Nothing: the next probe.
    Continue,
    /// The answer is `#f`.
    Fail,
    /// The probe goes on the front of the result so far.
    Adjoin,
    /// The probe goes on the end of the builder with this index.
    Keep(usize),
}

impl Lset {
    pub(crate) const fn name(self, twin: Twin) -> &'static str {
        match (self, twin) {
            (Self::Subset, _) => "lset<=",
            (Self::Equal, _) => "lset=",
            (Self::Adjoin, _) => "lset-adjoin",
            (Self::Union, Twin::Pure) => "lset-union",
            (Self::Union, Twin::Linear) => "lset-union!",
            (Self::Intersection, Twin::Pure) => "lset-intersection",
            (Self::Intersection, Twin::Linear) => "lset-intersection!",
            (Self::Difference, Twin::Pure) => "lset-difference",
            (Self::Difference, Twin::Linear) => "lset-difference!",
            (Self::DiffIntersection, Twin::Pure) => "lset-diff+intersection",
            (Self::DiffIntersection, Twin::Linear) => "lset-diff+intersection!",
            (Self::Xor, Twin::Pure) => "lset-xor",
            (Self::Xor, Twin::Linear) => "lset-xor!",
        }
    }

    /// Whether the operation takes `argc` arguments: the equality, then the
    /// lists, of which some take at least one and the others two.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        match self {
            Self::Subset | Self::Equal | Self::Union | Self::Xor => argc >= 1,
            Self::Adjoin | Self::Intersection | Self::Difference | Self::DiffIntersection => {
                argc >= 2
            }
        }
    }

    /// How many lists the operation builds.
    const fn builders(self) -> usize {
        match self {
            Self::Intersection | Self::Difference | Self::Xor => 1,
            Self::DiffIntersection => 2,
            Self::Subset | Self::Equal | Self::Adjoin | Self::Union => 0,
        }
    }

    /// How many passes the operation makes over `lists` lists.
    const fn passes(self, lists: usize) -> usize {
        match self {
            Self::Subset | Self::Union => lists - 1,
            Self::Equal | Self::Xor => 2 * (lists - 1),
            Self::Adjoin | Self::Intersection | Self::Difference | Self::DiffIntersection => 1,
        }
    }

    /// Whether a probe is a member only when found in every target.
    const fn all_targets(self) -> bool {
        matches!(self, Self::Intersection)
    }

    /// Whether the equality is called on the item of the target before the
    /// probe.
    const fn target_first(self, pass: usize) -> bool {
        match self {
            Self::Adjoin | Self::Union => true,
            Self::Equal => pass % 2 == 1,
            _ => false,
        }
    }

    const fn route(self, member: bool) -> Route {
        match (self, member) {
            (Self::Subset | Self::Equal, true) => Route::Continue,
            (Self::Subset | Self::Equal, false) => Route::Fail,
            (Self::Adjoin | Self::Union, true) => Route::Continue,
            (Self::Adjoin | Self::Union, false) => Route::Adjoin,
            (Self::Intersection, true) => Route::Keep(0),
            (Self::Intersection, false) => Route::Continue,
            (Self::Difference | Self::Xor, true) => Route::Continue,
            (Self::Difference | Self::Xor, false) => Route::Keep(0),
            (Self::DiffIntersection, true) => Route::Keep(1),
            (Self::DiffIntersection, false) => Route::Keep(0),
        }
    }
}

/// The probe being compared.
const PROBE: usize = 0;

/// The list the pass takes its probes from, or for `lset-adjoin` the count
/// of the slot of its next element.
const SOURCE: usize = 1;

/// The saved walk of the source.
const SOURCE_WALK: usize = 2;

/// The list the probe is looked for in.
const TARGET: usize = SOURCE_WALK + Walk::SLOTS;

/// The saved walk of the target.
const TARGET_WALK: usize = TARGET + 1;

/// The count of the pass being made.
const PASS: usize = TARGET_WALK + Walk::SLOTS;

/// The count of targets of the probe that have been scanned.
const TARGETS: usize = PASS + 1;

/// The result so far, for the operations that build it by consing or by
/// walking an earlier result.
const ACC: usize = TARGETS + 1;

/// Where the builders lie.
const BUILDERS: usize = ACC + 1;

/// The slot of the first list: the equality comes before it.
const FIRST: usize = 1;

/// The next step of the comparison loop.
enum Go {
    /// Begin the pass with this count.
    Pass(usize),
    /// Take the next probe of the source.
    Probe,
    /// Begin the scan of the targets of the probe.
    Scan,
    /// Compare the probe with the next item of the target.
    Look,
    /// The target has been scanned: whether the probe was found in it.
    Scanned(bool),
    /// Whether the probe is a member of the targets.
    Decided(bool),
    /// The operation goes on from this.
    Done(Next),
}

pub(super) fn start(machine: &mut Machine<'_>, lset: Lset) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    let lists = machine.slots().len() - FIRST;
    match (lset, lists) {
        (Lset::Subset | Lset::Equal, 0) => return Ok(machine.give(Value::Bool(true))),
        (Lset::Union | Lset::Xor, 0) => return Ok(machine.give(Value::EmptyList)),
        (Lset::Subset | Lset::Equal, 1) => {
            proper_length(machine.heap, machine.slot(FIRST))?;
            return Ok(machine.give(Value::Bool(true)));
        }
        _ => {}
    }
    for _ in 0..ACC {
        machine.push(Value::Unspecified);
    }
    machine.push(machine.slot(FIRST));
    for _ in 0..lset.builders() {
        push_builder(machine);
    }
    drive(machine, lset, Go::Pass(0))
}

/// Resumes the operation with the answer of the equality it called.
pub(super) fn looked(machine: &mut Machine<'_>, lset: Lset) -> Result<Next, Error> {
    let found = machine.pop().is_true();
    drive(
        machine,
        lset,
        if found { Go::Scanned(true) } else { Go::Look },
    )
}

fn drive(machine: &mut Machine<'_>, lset: Lset, mut go: Go) -> Result<Next, Error> {
    loop {
        go = match go {
            Go::Pass(pass) => begin_pass(machine, lset, pass),
            Go::Probe => probe(machine, lset)?,
            Go::Scan => scan(machine, lset),
            Go::Look => look(machine, lset)?,
            Go::Scanned(found) => scanned(machine, lset, found),
            Go::Decided(member) => decided(machine, lset, member),
            Go::Done(next) => return Ok(next),
        };
    }
}

/// The list in position `index` among the lists.
fn list(machine: &Machine<'_>, index: usize) -> Value {
    machine.slot(FIRST + index)
}

fn pass_of(machine: &Machine<'_>) -> usize {
    machine.held()[PASS].as_count()
}

/// The list pass `pass` takes its probes from.
fn source(machine: &Machine<'_>, lset: Lset, pass: usize) -> Value {
    match lset {
        Lset::Subset => list(machine, pass),
        Lset::Equal => list(machine, pass / 2 + pass % 2),
        Lset::Adjoin => Value::count(FIRST + 1),
        Lset::Union => list(machine, pass + 1),
        Lset::Intersection | Lset::Difference | Lset::DiffIntersection => list(machine, 0),
        Lset::Xor if pass.is_multiple_of(2) => machine.held()[ACC],
        Lset::Xor => list(machine, pass / 2 + 1),
    }
}

/// The `nth` list a probe of pass `pass` is looked for in, if there is one.
fn target(machine: &Machine<'_>, lset: Lset, pass: usize, nth: usize) -> Option<Value> {
    match lset {
        Lset::Intersection | Lset::Difference | Lset::DiffIntersection => {
            machine.slots().get(FIRST + 1 + nth).copied()
        }
        _ if nth > 0 => None,
        Lset::Subset => Some(list(machine, pass + 1)),
        Lset::Equal => Some(list(machine, pass / 2 + 1 - pass % 2)),
        Lset::Adjoin | Lset::Union => Some(machine.held()[ACC]),
        Lset::Xor if pass.is_multiple_of(2) => Some(list(machine, pass / 2 + 1)),
        Lset::Xor => Some(machine.held()[ACC]),
    }
}

fn begin_pass(machine: &mut Machine<'_>, lset: Lset, pass: usize) -> Go {
    if pass >= lset.passes(machine.slots().len() - FIRST) {
        return Go::Done(finish(machine, lset));
    }
    let source = source(machine, lset, pass);
    if lset == Lset::Union && matches!(machine.held()[ACC], Value::EmptyList) {
        machine.set_held(ACC, source);
        return Go::Pass(pass + 1);
    }
    machine.set_held(PASS, Value::count(pass));
    machine.set_held(SOURCE, source);
    if lset != Lset::Adjoin {
        set_walk(machine, SOURCE_WALK, source);
    }
    Go::Probe
}

fn finish(machine: &mut Machine<'_>, lset: Lset) -> Next {
    match lset {
        Lset::Subset | Lset::Equal => machine.give(Value::Bool(true)),
        Lset::Adjoin | Lset::Union | Lset::Xor => machine.give(machine.held()[ACC]),
        Lset::Intersection | Lset::Difference => {
            let kept = builder(machine, BUILDERS).finish(machine.heap, Value::EmptyList);
            machine.give(kept)
        }
        Lset::DiffIntersection => {
            let difference = builder(machine, BUILDERS).finish(machine.heap, Value::EmptyList);
            let intersection =
                builder(machine, BUILDERS + Builder::SLOTS).finish(machine.heap, Value::EmptyList);
            machine.give_values(&[difference, intersection])
        }
    }
}

/// Takes the next probe of the source, or ends the pass.
fn probe(machine: &mut Machine<'_>, lset: Lset) -> Result<Go, Error> {
    let source = machine.held()[SOURCE];
    let next = if lset == Lset::Adjoin {
        let at = source.as_count();
        (at < machine.slots().len()).then(|| {
            machine.set_held(SOURCE, Value::count(at + 1));
            machine.slot(at)
        })
    } else {
        next_of(machine, source, SOURCE_WALK)?.map(|pair| machine.heap.car(pair))
    };
    let pass = pass_of(machine);
    Ok(match next {
        Some(probe) => {
            machine.set_held(PROBE, probe);
            Go::Scan
        }
        None => {
            if lset == Lset::Xor && pass % 2 == 1 {
                let result = builder(machine, BUILDERS).finish(machine.heap, Value::EmptyList);
                machine.set_held(ACC, result);
                keep(machine, BUILDERS, &Builder::default());
            }
            Go::Pass(pass + 1)
        }
    })
}

/// Starts the scan of the first target for the probe.
fn scan(machine: &mut Machine<'_>, lset: Lset) -> Go {
    if enter_target(machine, lset, 0) {
        Go::Look
    } else {
        Go::Decided(lset.all_targets())
    }
}

/// Makes the `nth` target the list being scanned, or answers that there is
/// none.
fn enter_target(machine: &mut Machine<'_>, lset: Lset, nth: usize) -> bool {
    let Some(target) = target(machine, lset, pass_of(machine), nth) else {
        return false;
    };
    machine.set_held(TARGETS, Value::count(nth));
    machine.set_held(TARGET, target);
    set_walk(machine, TARGET_WALK, target);
    true
}

/// Calls the equality on the probe and the next item of the target, or ends
/// the scan of the target.
fn look(machine: &mut Machine<'_>, lset: Lset) -> Result<Go, Error> {
    let target = machine.held()[TARGET];
    let Some(pair) = next_of(machine, target, TARGET_WALK)? else {
        return Ok(Go::Scanned(false));
    };
    let (item, probe) = (machine.heap.car(pair), machine.held()[PROBE]);
    let arguments = if lset.target_first(pass_of(machine)) {
        [item, probe]
    } else {
        [probe, item]
    };
    let equality = machine.slot(0);
    machine.push_entry(Pending::List(ListPending::Looking(lset)));
    Ok(Go::Done(machine.call(equality, &arguments)))
}

fn scanned(machine: &mut Machine<'_>, lset: Lset, found: bool) -> Go {
    if found != lset.all_targets() {
        return Go::Decided(found);
    }
    let next = machine.held()[TARGETS].as_count() + 1;
    if enter_target(machine, lset, next) {
        Go::Look
    } else {
        Go::Decided(found)
    }
}

fn decided(machine: &mut Machine<'_>, lset: Lset, member: bool) -> Go {
    let probe = machine.held()[PROBE];
    match lset.route(member) {
        Route::Continue => {}
        Route::Fail => return Go::Done(machine.give(Value::Bool(false))),
        Route::Adjoin => {
            let result = machine.heap.cons(probe, machine.held()[ACC]);
            machine.set_held(ACC, Value::Pair(result));
        }
        Route::Keep(index) => {
            let at = BUILDERS + index * Builder::SLOTS;
            push_kept(machine, at, probe);
        }
    }
    Go::Probe
}
