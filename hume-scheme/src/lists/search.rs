//! The searches of SRFI 1 that call a predicate on the elements of lists:
//! `find`, `find-tail`, `take-while`, `drop-while`, `span` and `break` over
//! one list, and `any`, `every` and `list-index` over one or more.
//!
//! A [`Scan`] keeps a [`Builder`] of the prefix it collects, if it collects
//! one, then the pair the predicate is called on, then a saved walk of the
//! list, above its slots. A [`Probe`] keeps its count (`list-index` only),
//! then a saved walk of each list, then, for each list, the rest the walk
//! stood at the first time every list repeated a pair, or `#f` before.

use super::Builder;
use super::Walk;
use super::forward::{
    Items, Tuple, builder, next_pair, push_builder, push_kept, push_round, push_walk, push_walks,
};
use super::operation::{ListOperation, ListPending};
use crate::builtin::Builtin;
use crate::error::Error;
use crate::maps::Twin;
use crate::operation::{Awaits, Machine, Next, Operation, Pending};
use crate::value::{Value, procedure};

/// The procedures of `(srfi 1)` that search one list.
pub(crate) const SCANS: &[Builtin] = &[
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::Find))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::FindTail))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::TakeWhile(
        Twin::Pure,
    )))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::TakeWhile(
        Twin::Linear,
    )))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::DropWhile))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::Span(Twin::Pure)))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::Span(
        Twin::Linear,
    )))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::Break(
        Twin::Pure,
    )))),
    Builtin::operation(Operation::List(ListOperation::Scan(Scan::Break(
        Twin::Linear,
    )))),
];

/// The procedures of `(srfi 1)` that search lists for a tuple.
pub(crate) const PROBES: &[Builtin] = &[
    Builtin::operation(Operation::List(ListOperation::Probe(Probe::Any))),
    Builtin::operation(Operation::List(ListOperation::Probe(Probe::Every))),
    Builtin::operation(Operation::List(ListOperation::Probe(Probe::Index))),
];

/// A search of one list for the first element a predicate is true or false
/// of, and what it answers with.
#[derive(Clone, Copy)]
pub(crate) enum Scan {
    /// `find`: the first element it is true of, or `#f`.
    Find,
    /// `find-tail`: the pair of that element, or `#f`.
    FindTail,
    /// `take-while`: the elements before the first it is false of.
    TakeWhile(Twin),
    /// `drop-while`: the pairs from the first it is false of on.
    DropWhile,
    /// `span`: `take-while` and `drop-while`, as two values.
    Span(Twin),
    /// `break`: `span` of the negated predicate.
    Break(Twin),
}

/// The slot of the list: the predicate comes before it.
const LIST: usize = 1;

impl Scan {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Find => "find",
            Self::FindTail => "find-tail",
            Self::TakeWhile(Twin::Pure) => "take-while",
            Self::TakeWhile(Twin::Linear) => "take-while!",
            Self::DropWhile => "drop-while",
            Self::Span(Twin::Pure) => "span",
            Self::Span(Twin::Linear) => "span!",
            Self::Break(Twin::Pure) => "break",
            Self::Break(Twin::Linear) => "break!",
        }
    }

    /// The answer of the predicate the search ends on.
    const fn stops_on(self) -> bool {
        matches!(self, Self::Find | Self::FindTail | Self::Break(_))
    }

    /// Whether the search collects the elements before the one it ends on.
    const fn collects(self) -> bool {
        matches!(self, Self::TakeWhile(_) | Self::Span(_) | Self::Break(_))
    }

    /// Where the search keeps the pair the predicate is called on.
    const fn current(self) -> usize {
        if self.collects() { Builder::SLOTS } else { 0 }
    }

    /// Where the search keeps its saved walk.
    const fn walk(self) -> usize {
        self.current() + 1
    }
}

pub(super) fn start_scan(machine: &mut Machine<'_>, scan: Scan) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    if scan.collects() {
        push_builder(machine);
    }
    machine.push(Value::Unspecified);
    push_walk(machine, Walk::new(machine.slot(LIST)));
    scan_round(machine, scan)
}

/// Calls the predicate on the next element, or answers when the list has
/// ended.
fn scan_round(machine: &mut Machine<'_>, scan: Scan) -> Result<Next, Error> {
    let Some(pair) = next_pair(machine, LIST, scan.walk())? else {
        return Ok(scan_ended(machine, scan));
    };
    machine.set_held(scan.current(), Value::Pair(pair));
    let element = machine.heap.car(pair);
    let predicate = machine.slot(0);
    machine.push_entry(Pending::List(ListPending::Scanning(scan)));
    Ok(machine.call(predicate, &[element]))
}

/// The prefix the search collected, which it answers with.
fn prefix(machine: &mut Machine<'_>) -> Value {
    builder(machine, 0).finish(machine.heap, Value::EmptyList)
}

fn scan_ended(machine: &mut Machine<'_>, scan: Scan) -> Next {
    match scan {
        Scan::Find | Scan::FindTail => machine.give(Value::Bool(false)),
        Scan::TakeWhile(_) => {
            let prefix = prefix(machine);
            machine.give(prefix)
        }
        Scan::DropWhile => machine.give(Value::EmptyList),
        Scan::Span(_) | Scan::Break(_) => {
            let prefix = prefix(machine);
            machine.give_values(&[prefix, Value::EmptyList])
        }
    }
}

pub(super) fn scanned(machine: &mut Machine<'_>, scan: Scan) -> Result<Next, Error> {
    let verdict = machine.pop().is_true();
    let Value::Pair(pair) = machine.held()[scan.current()] else {
        unreachable!("a search holds the pair its predicate was called on");
    };
    if verdict == scan.stops_on() {
        return Ok(match scan {
            Scan::Find => {
                let element = machine.heap.car(pair);
                machine.give(element)
            }
            Scan::FindTail | Scan::DropWhile => machine.give(Value::Pair(pair)),
            Scan::TakeWhile(_) => {
                let prefix = prefix(machine);
                machine.give(prefix)
            }
            Scan::Span(_) | Scan::Break(_) => {
                let prefix = prefix(machine);
                machine.give_values(&[prefix, Value::Pair(pair)])
            }
        });
    }
    if scan.collects() {
        let element = machine.heap.car(pair);
        push_kept(machine, 0, element);
    }
    scan_round(machine, scan)
}

/// A search of lists for a tuple of elements a predicate is true or false
/// of.
#[derive(Clone, Copy)]
pub(crate) enum Probe {
    /// `any`: the first true answer.
    Any,
    /// `every`: the last answer, or the first false one.
    Every,
    /// `list-index`: the index of the first tuple it is true of.
    Index,
}

impl Probe {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Every => "every",
            Self::Index => "list-index",
        }
    }

    /// Where the search keeps its saved walks: after the count of
    /// `list-index`.
    const fn walks(self) -> usize {
        match self {
            Self::Index => 1,
            Self::Any | Self::Every => 0,
        }
    }
}

pub(super) fn start_probe(machine: &mut Machine<'_>, probe: Probe) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    if let Probe::Index = probe {
        machine.push(Value::count(0));
    }
    push_walks(machine, LIST);
    for _ in LIST..machine.slots().len() {
        machine.push(Value::Bool(false));
    }
    probe_round(machine, probe)
}

/// Calls the predicate on the next tuple, or answers when a list has ended.
/// The call on the last tuple of `any` and `every` is a tail call.
fn probe_round(machine: &mut Machine<'_>, probe: Probe) -> Result<Next, Error> {
    let lists = machine.slots().len() - LIST;
    let walks = probe.walks();
    let (tuple, repeated) = push_round(machine, LIST, walks, Items::Elements)?;
    let Tuple::Pushed(argc) = tuple else {
        return Ok(match probe {
            Probe::Every => machine.give(Value::Bool(true)),
            Probe::Any | Probe::Index => machine.give(Value::Bool(false)),
        });
    };
    if repeated && every_tuple_tried(machine, walks, lists) {
        machine.discard(argc + 1);
        return Err(Error::circular_list(machine.slot(LIST)));
    }
    let last = (0..lists)
        .any(|list| matches!(machine.held()[walks + list * Walk::SLOTS], Value::EmptyList));
    if last && !matches!(probe, Probe::Index) {
        return Ok(Next::TailCall { argc });
    }
    machine.push_entry(Pending::List(ListPending::Probing(probe)));
    Ok(Next::Call {
        argc,
        awaits: Awaits::Count(1),
    })
}

/// Whether the tuple every list of which just repeated a pair is the one
/// the first such tuple was, so that every tuple of the lists was tried.
/// The first such tuple is recorded as the rests its walks stood at.
fn every_tuple_tried(machine: &mut Machine<'_>, walks: usize, lists: usize) -> bool {
    let anchors = walks + lists * Walk::SLOTS;
    let rest = |machine: &Machine<'_>, list: usize| machine.held()[walks + list * Walk::SLOTS];
    if matches!(machine.held()[anchors], Value::Bool(false)) {
        for list in 0..lists {
            let at = rest(machine, list);
            machine.set_held(anchors + list, at);
        }
        return false;
    }
    (0..lists).all(|list| {
        matches!(
            (rest(machine, list), machine.held()[anchors + list]),
            (Value::Pair(now), Value::Pair(then)) if now == then
        )
    })
}

pub(super) fn probed(machine: &mut Machine<'_>, probe: Probe) -> Result<Next, Error> {
    let answer = machine.pop();
    match probe {
        Probe::Any if answer.is_true() => return Ok(machine.give(answer)),
        Probe::Every if !answer.is_true() => return Ok(machine.give(Value::Bool(false))),
        Probe::Index => {
            let index = machine.held()[0].as_count();
            if answer.is_true() {
                return Ok(machine.give(Value::count(index)));
            }
            machine.set_held(0, Value::count(index + 1));
        }
        Probe::Any | Probe::Every => {}
    }
    probe_round(machine, probe)
}
