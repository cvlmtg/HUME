//! The procedures of SRFI 146 that call a procedure on each entry of a
//! mapping or a hashmap: `mapping-find`, `mapping-count`, `mapping-any?`,
//! `mapping-every?`, `mapping-for-each`, `mapping-map->list`,
//! `mapping-fold`, `mapping-filter`, `mapping-remove`, `mapping-partition`
//! and `mapping-map`, the last three with their linear twins, and, for
//! mappings only, `mapping-fold/reverse` and `mapping-map/monotone`. The
//! same procedures of a set, but `set-map->list`, call on its element
//! alone. Those of a bag call on each occurrence of an element, except
//! `bag-filter`, `bag-remove` and `bag-partition`, which decide once for an
//! element and all its occurrences; `bag-for-each-unique` and
//! `bag-fold-unique` call once for an element, with its count.
//!
//! One walk serves them all, and the [`Visit`] says what to do with the
//! value of each call. The walk takes the collection as it was when the
//! call started, whatever the procedure does to it, and reads entry `at` of
//! the visit order by its place in the order the collection reads in. What a
//! visit accumulates lies above the slots, so a collection during a call
//! finds it: the fold's accumulator, the values of `mapping-map->list`, the
//! places of the entries a filter keeps, or what a [`Sink`] keeps of the
//! pairs `mapping-map` and `mapping-map/monotone` make.

use super::sink::Sink;
use super::{Collection, Kind, Twin, slot_collection, take};
use crate::builtin::Builtin;
use crate::comparators::{self, procedure};
use crate::error::Error;
use crate::heap::ComparatorHandle;
use crate::lists;
use crate::operation::{Answer, Awaits, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The procedures that call a procedure on each entry of a collection of
/// `$kind`, as a table, with the walks `$extra` names that only some kinds
/// have.
macro_rules! shared {
    ($table:ident, $kind:expr, [$($extra:expr),*]) => {
        pub(crate) const $table: &[Builtin] = &[
            visiting($kind, Visit::Find),
            visiting($kind, Visit::Count),
            visiting($kind, Visit::Any),
            visiting($kind, Visit::Every),
            visiting($kind, Visit::ForEach),
            visiting($kind, Visit::Fold),
            visiting($kind, Visit::Filter(Twin::Pure)),
            visiting($kind, Visit::Filter(Twin::Linear)),
            visiting($kind, Visit::Remove(Twin::Pure)),
            visiting($kind, Visit::Remove(Twin::Linear)),
            visiting($kind, Visit::Partition(Twin::Pure)),
            visiting($kind, Visit::Partition(Twin::Linear)),
            visiting($kind, Visit::Pairs(Pairs::Map)),
            $(visiting($kind, $extra)),*
        ];
    };
}

shared!(MAPPING_PROCEDURES, Kind::Ordered, [Visit::ToList]);
shared!(HASHMAP_PROCEDURES, Kind::Hashmap, [Visit::ToList]);
shared!(SET_PROCEDURES, Kind::Set, []);
shared!(BAG_PROCEDURES, Kind::Bag, []);

/// The procedures that walk a bag by its elements, each with its count.
pub(crate) const BAG_UNIQUE: &[Builtin] = &[
    visiting(Kind::Bag, Visit::ForEachUnique),
    visiting(Kind::Bag, Visit::FoldUnique),
];

/// The procedures that walk a mapping by the order of its keys only.
pub(crate) const PROCEDURES: &[Builtin] = &[
    visiting(Kind::Ordered, Visit::FoldReverse),
    visiting(Kind::Ordered, Visit::Pairs(Pairs::Monotone(Twin::Pure))),
    visiting(Kind::Ordered, Visit::Pairs(Pairs::Monotone(Twin::Linear))),
];

const fn visiting(kind: Kind, visit: Visit) -> Builtin {
    Builtin::operation(Operation::Iterate(kind, visit))
}

/// A procedure that walks a collection, with what it does with the value of
/// each call.
#[derive(Clone, Copy)]
pub(crate) enum Visit {
    /// `mapping-find predicate mapping failure`: the first entry that
    /// satisfies, as two values, or what `failure` returns.
    Find,
    /// `mapping-count predicate mapping`.
    Count,
    /// `mapping-any? predicate mapping`.
    Any,
    /// `mapping-every? predicate mapping`.
    Every,
    /// `mapping-for-each proc mapping`: the values of a call are dropped,
    /// however many.
    ForEach,
    /// `mapping-map->list proc mapping`.
    ToList,
    /// `mapping-fold proc nil mapping`.
    Fold,
    /// `mapping-fold/reverse proc nil mapping`: from the greatest key down.
    FoldReverse,
    /// `bag-for-each-unique proc bag`: an element and its count.
    ForEachUnique,
    /// `bag-fold-unique proc nil bag`: an element, its count and the
    /// accumulator.
    FoldUnique,
    /// `mapping-filter predicate mapping`, or its linear twin.
    Filter(Twin),
    /// `mapping-remove predicate mapping`, or its linear twin.
    Remove(Twin),
    /// `mapping-partition predicate mapping`, or its linear twin.
    Partition(Twin),
    /// A procedure that makes a collection of the pairs its calls return.
    Pairs(Pairs),
}

/// A procedure that stores the key and value each of its calls returns.
#[derive(Clone, Copy)]
pub(crate) enum Pairs {
    /// `mapping-map proc comparator mapping`: the pairs are stored under
    /// `comparator`.
    Map,
    /// `mapping-map/monotone proc comparator mapping`, or its linear twin:
    /// the keys `proc` returns must ascend under `comparator`.
    Monotone(Twin),
}

impl Pairs {
    const fn name(self, kind: Kind) -> &'static str {
        match self {
            Self::Map => super::named!(kind, "-map"),
            Self::Monotone(Twin::Pure) => "mapping-map/monotone",
            Self::Monotone(Twin::Linear) => "mapping-map/monotone!",
        }
    }

    const fn twin(self) -> Twin {
        match self {
            Self::Map => Twin::Pure,
            Self::Monotone(twin) => twin,
        }
    }

    /// Where the pairs go, in a collection of `kind`.
    const fn sink(self, kind: Kind) -> Sink {
        match self {
            Self::Map => Sink::Located(kind),
            Self::Monotone(_) => Sink::Ordered,
        }
    }
}

impl Visit {
    pub(crate) const fn name(self, kind: Kind) -> &'static str {
        match self {
            Self::Find => super::named!(kind, "-find"),
            Self::Count => super::named!(kind, "-count"),
            Self::Any => super::named!(kind, "-any?"),
            Self::Every => super::named!(kind, "-every?"),
            Self::ForEach => super::named!(kind, "-for-each"),
            Self::ToList => super::named!(kind, "-map->list"),
            Self::Fold => super::named!(kind, "-fold"),
            Self::FoldReverse => "mapping-fold/reverse",
            Self::ForEachUnique => "bag-for-each-unique",
            Self::FoldUnique => "bag-fold-unique",
            Self::Filter(Twin::Pure) => super::named!(kind, "-filter"),
            Self::Filter(Twin::Linear) => super::named!(kind, "-filter!"),
            Self::Remove(Twin::Pure) => super::named!(kind, "-remove"),
            Self::Remove(Twin::Linear) => super::named!(kind, "-remove!"),
            Self::Partition(Twin::Pure) => super::named!(kind, "-partition"),
            Self::Partition(Twin::Linear) => super::named!(kind, "-partition!"),
            Self::Pairs(pairs) => pairs.name(kind),
        }
    }

    /// SRFI 146: `(mapping-find predicate mapping failure)`,
    /// `(mapping-count predicate mapping)`, `(mapping-fold proc nil
    /// mapping)`, `(mapping-map proc comparator mapping)`. SRFI 113:
    /// `(bag-fold-unique proc nil bag)`.
    pub(crate) fn accepts(self, argc: usize) -> bool {
        argc == match self {
            Self::Count
            | Self::Any
            | Self::Every
            | Self::ForEach
            | Self::ForEachUnique
            | Self::ToList
            | Self::Filter(_)
            | Self::Remove(_)
            | Self::Partition(_) => 2,
            Self::Find | Self::Fold | Self::FoldReverse | Self::FoldUnique | Self::Pairs(_) => 3,
        }
    }

    /// The slot of the collection.
    const fn collection_slot(self) -> usize {
        match self {
            Self::Find
            | Self::Count
            | Self::Any
            | Self::Every
            | Self::ForEach
            | Self::ForEachUnique
            | Self::ToList
            | Self::Filter(_)
            | Self::Remove(_)
            | Self::Partition(_) => 1,
            Self::Fold | Self::FoldReverse | Self::FoldUnique | Self::Pairs(_) => 2,
        }
    }

    /// Which twin the procedure is: the linear one spends its collection.
    const fn twin(self) -> Twin {
        match self {
            Self::Filter(twin) | Self::Remove(twin) | Self::Partition(twin) => twin,
            Self::Pairs(pairs) => pairs.twin(),
            _ => Twin::Pure,
        }
    }

    /// Whether the call is on an element with its count, which a bag has
    /// once in its entries.
    const fn counted(self) -> bool {
        matches!(self, Self::ForEachUnique | Self::FoldUnique)
    }

    /// Whether the walk calls once for an entry of a bag whatever its count:
    /// it decides for an element, or it is given the count.
    const fn once_per_entry(self) -> bool {
        matches!(self, Self::Filter(_) | Self::Remove(_) | Self::Partition(_)) || self.counted()
    }

    /// How many values a call of the procedure delivers on a collection of
    /// `kind`: the pair `mapping-map` stores is a key and a value, and a
    /// set's element alone.
    fn awaits(self, kind: Kind) -> Awaits {
        match self {
            Self::ForEach | Self::ForEachUnique => Awaits::Any,
            Self::Pairs(_) => Awaits::Count(kind.width()),
            _ => Awaits::Count(1),
        }
    }
}

/// What a [`Visiting`] entry awaits.
#[derive(Clone, Copy)]
enum Stage {
    /// The values of the call on the entry.
    Called,
    /// The store of the pair the call returned.
    Stored(Sink),
}

/// The pending entry of a walk: it is at entry `at` of the visit order, which
/// is the order the collection reads in or, for [`Visit::FoldReverse`], its
/// reverse, and has called on `seen` of its occurrences already.
#[derive(Clone, Copy)]
pub(crate) struct Visiting {
    visit: Visit,
    at: usize,
    seen: usize,
    /// How many entries have satisfied, for [`Visit::Count`].
    tally: usize,
    stage: Stage,
}

impl Visiting {
    /// The collection in the walk's slot.
    fn collection(self, machine: &Machine<'_>) -> Collection {
        slot_collection(machine, self.visit.collection_slot())
    }

    /// How many entries the collection in the walk's slot holds.
    fn entries(self, machine: &Machine<'_>) -> usize {
        self.collection(machine).len(machine.heap)
    }

    /// The place into the reading order of the entry the walk is at.
    fn place(self, machine: &Machine<'_>) -> usize {
        match self.visit {
            Visit::FoldReverse => self.entries(machine) - 1 - self.at,
            _ => self.at,
        }
    }

    /// The key and the value of the entry the walk is at.
    fn entry(self, machine: &Machine<'_>) -> (Value, Value) {
        self.collection(machine)
            .entry_at(machine.heap, self.place(machine))
            .expect("a walk stays within the collection")
    }

    /// The values of the entry the walk is at, which a call or an answer
    /// takes: a key and a value, an element alone, or an element and its
    /// count.
    fn entry_values(self, machine: &Machine<'_>) -> ([Value; 2], usize) {
        let (key, value) = self.entry(machine);
        let width = if self.visit.counted() {
            2
        } else {
            self.collection(machine).kind().width()
        };
        ([key, value], width)
    }

    /// The walk's position after the call it is at: the next occurrence of
    /// the entry, or the next entry.
    fn next(self, machine: &Machine<'_>, tally: usize) -> Self {
        let kind = self.collection(machine).kind();
        let again = kind == Kind::Bag
            && !self.visit.once_per_entry()
            && self.seen + 1 < kind.occurrences(self.entry(machine).1);
        if again {
            Self {
                seen: self.seen + 1,
                tally,
                stage: Stage::Called,
                ..self
            }
        } else {
            Self {
                at: self.at + 1,
                seen: 0,
                tally,
                stage: Stage::Called,
                ..self
            }
        }
    }
}

/// The comparator in slot 1 of a visit that makes a mapping.
fn comparator(machine: &Machine<'_>) -> ComparatorHandle {
    comparators::comparator(machine.slot(1)).expect("the visit checked its comparator")
}

/// Starts `visit` of a collection of `kind`, whose slots are its arguments.
/// Every argument is checked before a linear twin spends its collection and
/// before any call.
pub(crate) fn start(machine: &mut Machine<'_>, kind: Kind, visit: Visit) -> Result<Next, Error> {
    procedure(machine.slot(0))?;
    if let Visit::Find = visit {
        procedure(machine.slot(2))?;
    }
    if let Visit::Pairs(_) = visit {
        kind.comparator(machine.heap, machine.slot(1))?;
    }
    let collection = take(
        machine.heap,
        machine.slot(visit.collection_slot()),
        kind,
        visit.twin(),
    )?;
    match visit {
        Visit::Fold | Visit::FoldReverse | Visit::FoldUnique => machine.push(machine.slot(1)),
        Visit::Pairs(pairs) => {
            let comparator = comparator(machine);
            pairs.sink(kind).open(machine, comparator);
        }
        _ => {}
    }
    let first = Visiting {
        visit,
        at: 0,
        seen: 0,
        tally: 0,
        stage: Stage::Called,
    };
    if collection.len(machine.heap) == 0 {
        return Ok(finish(machine, visit, 0));
    }
    Ok(call(machine, first))
}

/// Calls the procedure on the entry `visiting` is at, and awaits its values.
fn call(machine: &mut Machine<'_>, visiting: Visiting) -> Next {
    let (entry, width) = visiting.entry_values(machine);
    let procedure = machine.slot(0);
    machine.push_entry(Pending::Visit(visiting));
    match visiting.visit {
        Visit::Fold | Visit::FoldReverse | Visit::FoldUnique => {
            let mut arguments = [entry[0], entry[1], entry[1]];
            arguments[width] = machine.held()[0];
            machine.call(procedure, &arguments[..=width])
        }
        visit => {
            let kind = visiting.collection(machine).kind();
            machine.call_awaiting(procedure, &entry[..width], visit.awaits(kind))
        }
    }
}

/// Resumes a walk with `answer`: the count of the values the call delivered,
/// or what the store of its pair gave.
pub(crate) fn visited(
    machine: &mut Machine<'_>,
    visiting: Visiting,
    answer: Answer,
) -> Result<Next, Error> {
    let Answer::Values(count) = answer else {
        unreachable!("a walk's call and its store answer with values");
    };
    let Visiting {
        visit,
        mut tally,
        stage,
        ..
    } = visiting;
    match stage {
        Stage::Stored(sink) => sink.stored(machine),
        Stage::Called => match visit {
            Visit::Find => {
                if machine.pop().is_true() {
                    let (entry, width) = visiting.entry_values(machine);
                    return Ok(machine.give_values(&entry[..width]));
                }
            }
            Visit::Count => tally += usize::from(machine.pop().is_true()),
            Visit::Any => {
                if machine.pop().is_true() {
                    return Ok(machine.give(Value::Bool(true)));
                }
            }
            Visit::Every => {
                if !machine.pop().is_true() {
                    return Ok(machine.give(Value::Bool(false)));
                }
            }
            Visit::ForEach | Visit::ForEachUnique => machine.discard(count),
            Visit::ToList => {}
            Visit::Fold | Visit::FoldReverse | Visit::FoldUnique => {
                let accumulator = machine.pop();
                machine.set_held(0, accumulator);
            }
            Visit::Filter(_) | Visit::Remove(_) | Visit::Partition(_) => {
                if machine.pop().is_true() {
                    machine.push(Value::count(visiting.place(machine)));
                }
            }
            Visit::Pairs(pairs) => {
                let sink = pairs.sink(visiting.collection(machine).kind());
                machine.push_entry(Pending::Visit(Visiting {
                    stage: Stage::Stored(sink),
                    ..visiting
                }));
                let comparator = comparator(machine);
                return sink.store(machine, comparator);
            }
        },
    }
    let next = visiting.next(machine, tally);
    if next.at == next.entries(machine) {
        Ok(finish(machine, visit, tally))
    } else {
        Ok(call(machine, next))
    }
}

/// Answers once every entry has been visited.
fn finish(machine: &mut Machine<'_>, visit: Visit, tally: usize) -> Next {
    match visit {
        Visit::Find => {
            let failure = machine.slot(2);
            machine.tail_call(failure, &[])
        }
        Visit::Count => machine.give(Value::count(tally)),
        Visit::Any => machine.give(Value::Bool(false)),
        Visit::Every => machine.give(Value::Bool(true)),
        Visit::ForEach | Visit::ForEachUnique => machine.give(Value::Unspecified),
        Visit::ToList => {
            let results = machine.held().to_vec();
            let list = lists::from_slice(machine.heap, &results);
            machine.give(list)
        }
        Visit::Fold | Visit::FoldReverse | Visit::FoldUnique => {
            let accumulator = machine.held()[0];
            machine.give(accumulator)
        }
        Visit::Filter(_) | Visit::Remove(_) | Visit::Partition(_) => select(machine, visit),
        Visit::Pairs(pairs) => {
            let comparator = comparator(machine);
            let kind = slot_collection(machine, visit.collection_slot()).kind();
            pairs.sink(kind).finish(machine, comparator)
        }
    }
}

/// Answers with the collection or collections of the entries a filter, a
/// removal or a partition keeps. The places of the entries that satisfied
/// lie above the slots, ascending.
fn select(machine: &mut Machine<'_>, visit: Visit) -> Next {
    let collection = slot_collection(machine, 1);
    let satisfying: Vec<usize> = machine.held().iter().map(|at| at.as_count()).collect();
    match visit {
        Visit::Filter(_) => {
            let kept = collection.picked(machine.heap, &satisfying, true);
            machine.give(kept)
        }
        Visit::Remove(_) => {
            let kept = collection.picked(machine.heap, &satisfying, false);
            machine.give(kept)
        }
        _ => {
            let satisfied = collection.picked(machine.heap, &satisfying, true);
            let rest = collection.picked(machine.heap, &satisfying, false);
            machine.give_values(&[satisfied, rest])
        }
    }
}

#[cfg(test)]
mod tests;
