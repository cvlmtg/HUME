//! SRFI 146 mappings: a key-to-value association that is persistent and
//! ordered by a comparator, held as a [`tree`] of heap nodes under a
//! header that names the comparator.
//!
//! The procedures here narrow their mapping argument through [`mapping`],
//! the one way a procedure reads an argument the SRFI names `mapping`. A
//! procedure that asks a comparator is an [`Operation`], and every question
//! goes through [`ask`]. The procedures that take a caller's key are in
//! [`update`], those that also call a procedure back in [`modify`], the
//! ranges and neighbours of a key in [`range`], and the joining of two
//! mappings in [`catenate`]. The walks that call a procedure on each entry
//! are in [`iterate`], the unfolds in [`unfold`], the searches in [`search`],
//! and the way the first two store the pairs they make in [`sink`]. The
//! procedures that find the entries of one mapping in another are in
//! [`relate`], and the comparators of mappings in [`comparator`].

pub(crate) mod catenate;
pub(crate) mod comparator;
pub(crate) mod iterate;
pub(crate) mod modify;
mod range;
pub(crate) mod relate;
pub(crate) mod search;
pub(crate) mod sink;
pub(crate) mod tree;
pub(crate) mod unfold;
pub(crate) mod update;

use crate::builtin::Builtin;
use crate::comparators::{self, Question, ask, holds};
use crate::error::Error;
use crate::heap::{ComparatorHandle, Heap, MappingHandle, MappingSlot};
use crate::lists;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::value::Value;

/// The ordered constructors and the whole-mapping reads of `(srfi 146)`.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("mapping?", |_, a| {
        Ok(Value::Bool(matches!(a, Value::Mapping(_))))
    }),
    Builtin::operation(Operation::Ordered(Source::Arguments)),
    Builtin::operation(Operation::Ordered(Source::Alist)),
    Builtin::unary("mapping-size", |heap, a| {
        Ok(Value::count(tree::len(heap, root(heap, a)?)))
    }),
    Builtin::unary("mapping-empty?", |heap, a| {
        Ok(Value::Bool(tree::len(heap, root(heap, a)?) == 0))
    }),
    Builtin::unary("mapping-key-comparator", key_comparator),
    Builtin::unary("mapping-keys", |heap, a| {
        let keys: Vec<Value> = entries(heap, a)?.into_iter().map(|(key, _)| key).collect();
        Ok(lists::from_slice(heap, &keys))
    }),
    Builtin::unary("mapping-values", |heap, a| {
        let values: Vec<Value> = entries(heap, a)?
            .into_iter()
            .map(|(_, value)| value)
            .collect();
        Ok(lists::from_slice(heap, &values))
    }),
    Builtin::operation(Operation::Entries),
    Builtin::unary("mapping->alist", to_alist),
    Builtin::unary("mapping-copy", copy),
    Builtin::unary("mapping-min-key", |heap, a| {
        Ok(extreme_entry(heap, a, End::Min)?.0)
    }),
    Builtin::unary("mapping-max-key", |heap, a| {
        Ok(extreme_entry(heap, a, End::Max)?.0)
    }),
    Builtin::unary("mapping-min-value", |heap, a| {
        Ok(extreme_entry(heap, a, End::Min)?.1)
    }),
    Builtin::unary("mapping-max-value", |heap, a| {
        Ok(extreme_entry(heap, a, End::Max)?.1)
    }),
    Builtin::operation(Operation::Extreme(End::Min)),
    Builtin::operation(Operation::Extreme(End::Max)),
];

/// What `mapping/ordered` and `alist->mapping/ordered` take their entries
/// from.
#[derive(Clone, Copy)]
pub(crate) enum Source {
    /// The arguments after the comparator, alternating keys and values.
    Arguments,
    /// The association list that is the second argument.
    Alist,
}

/// Which end of the key order an entry read takes.
#[derive(Clone, Copy)]
pub(crate) enum End {
    Min,
    Max,
}

/// What an ordered construction awaits an answer about, for the key at
/// `index`.
#[derive(Clone, Copy)]
enum Append {
    /// Whether the key passes the comparator's type test.
    Admit(usize),
    /// Whether the key before it precedes it.
    Follow(usize),
}

/// What an ordered construction does once the last key above the slots is
/// checked.
#[derive(Clone, Copy)]
enum Ending {
    /// It builds the mapping of every entry above the slots.
    Build,
    /// It answers with no value, for the stage that is appending one
    /// entry at a time to go on.
    Resume,
}

/// The pending entry of an ordered construction: what it awaits an answer
/// about, under which comparator, and how it ends.
#[derive(Clone, Copy)]
pub(crate) struct Appending {
    append: Append,
    comparator: ComparatorHandle,
    ending: Ending,
}

/// Whether a procedure of SRFI 146 is the pure one or its linear twin, which
/// spends the mappings it takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Twin {
    Pure,
    Linear,
}

/// `value` as a mapping, for an argument whose template is mapping: it
/// raises on a value that is none, and on a mapping a linear update spent.
fn mapping(heap: &Heap, value: Value) -> Result<MappingHandle, Error> {
    match value {
        Value::Mapping(mapping) if heap.mapping(mapping).spent => Err(Error::mapping_spent(value)),
        Value::Mapping(mapping) => Ok(mapping),
        _ => Err(Error::not_a_mapping(value)),
    }
}

/// `value` as a mapping the procedure of kind `twin` takes: a linear twin
/// spends it, which is done once its argument is known to be a mapping.
fn take(heap: &mut Heap, value: Value, twin: Twin) -> Result<MappingHandle, Error> {
    let taken = mapping(heap, value)?;
    if twin == Twin::Linear {
        heap.spend_mapping(taken);
    }
    Ok(taken)
}

/// `values` as mappings, each narrowed as [`mapping`] does.
fn mappings(heap: &Heap, values: &[Value]) -> Result<Vec<MappingHandle>, Error> {
    values.iter().map(|&value| mapping(heap, value)).collect()
}

/// The comparator that all of `mappings`, which are at least one, share, or
/// the error of mappings that have two.
fn common_comparator(heap: &Heap, mappings: &[MappingHandle]) -> Result<ComparatorHandle, Error> {
    let (&first, rest) = mappings
        .split_first()
        .expect("a procedure that compares mappings takes one");
    for &other in rest {
        shared_comparator(heap, first, other)?;
    }
    Ok(heap.mapping(first).comparator)
}

/// `values` as mappings of one comparator, which a procedure of kind `twin`
/// takes: a linear twin spends them all, once every one is known to be a
/// mapping of that comparator.
fn take_all(heap: &mut Heap, values: &[Value], twin: Twin) -> Result<Vec<MappingHandle>, Error> {
    let taken = mappings(heap, values)?;
    common_comparator(heap, &taken)?;
    if twin == Twin::Linear {
        for &mapping in &taken {
            heap.spend_mapping(mapping);
        }
    }
    Ok(taken)
}

/// Answers a walk's yes-or-no question with `truth`, after the values it
/// kept above the slots from index `base` on come off the stack.
fn answer_truth(machine: &mut Machine<'_>, base: usize, truth: bool) -> Next {
    machine.discard(machine.held().len() - base);
    Next::Answer(Answer::Truth(truth))
}

/// The mapping in slot `index` of an operation that narrowed it.
fn slot_mapping(machine: &Machine<'_>, index: usize) -> MappingHandle {
    match machine.slot(index) {
        Value::Mapping(mapping) => mapping,
        _ => unreachable!("the operation narrowed its mapping"),
    }
}

/// A new mapping header over `root`, with the keys ordered by `comparator`.
fn header(heap: &mut Heap, comparator: ComparatorHandle, root: tree::Root) -> Value {
    Value::Mapping(heap.alloc_mapping(MappingSlot {
        comparator,
        root,
        spent: false,
    }))
}

/// A new mapping header over the tree of `mapping`, under its comparator.
fn share(heap: &mut Heap, mapping: MappingHandle) -> Value {
    let MappingSlot {
        comparator, root, ..
    } = *heap.mapping(mapping);
    header(heap, comparator, root)
}

/// `value` as a comparator that orders, which the constructions of ordered
/// mappings and the procedures that take a comparator for one need.
fn ordered_comparator(heap: &Heap, value: Value) -> Result<ComparatorHandle, Error> {
    let comparator = comparators::comparator(value)?;
    if heap.comparator(comparator).ordered {
        Ok(comparator)
    } else {
        Err(Error::comparator_unordered(value))
    }
}

/// The comparator that `first` and `second` share, or the error of
/// mappings that have two: SRFI 146 requires it of any call that takes more
/// than one mapping, and takes comparators as the same when they are one
/// object.
fn shared_comparator(
    heap: &Heap,
    first: MappingHandle,
    second: MappingHandle,
) -> Result<ComparatorHandle, Error> {
    let (first, second) = (
        heap.mapping(first).comparator,
        heap.mapping(second).comparator,
    );
    if first == second {
        Ok(first)
    } else {
        Err(Error::mapping_comparators_distinct(
            Value::Comparator(first),
            Value::Comparator(second),
        ))
    }
}

/// The root of the tree of the mapping `value`.
fn root(heap: &Heap, value: Value) -> Result<tree::Root, Error> {
    Ok(heap.mapping(mapping(heap, value)?).root)
}

/// The entries of the mapping `value`, in key order.
fn entries(heap: &Heap, value: Value) -> Result<Vec<(Value, Value)>, Error> {
    Ok(tree::entries(heap, root(heap, value)?).collect())
}

/// The entry of the mapping `value` at `end` of its key order, or the
/// error of a mapping with none.
fn extreme_entry(heap: &Heap, value: Value, end: End) -> Result<(Value, Value), Error> {
    let root = root(heap, value)?;
    let rank = match end {
        End::Min => Some(0),
        End::Max => tree::len(heap, root).checked_sub(1),
    };
    rank.and_then(|rank| tree::entry_at(heap, root, rank))
        .ok_or_else(|| Error::mapping_empty(value))
}

fn key_comparator(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(Value::Comparator(
        heap.mapping(mapping(heap, a)?).comparator,
    ))
}

fn to_alist(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let pairs: Vec<Value> = entries(heap, a)?
        .into_iter()
        .map(|(key, value)| Value::Pair(heap.cons(key, value)))
        .collect();
    Ok(lists::from_slice(heap, &pairs))
}

/// SRFI 146's `mapping-copy`: a new mapping of the same entries, which
/// shares their tree.
fn copy(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let source = mapping(heap, a)?;
    Ok(share(heap, source))
}

/// `mapping-entries`, whose slot is a mapping: the list of its keys and the
/// list of its values, in key order.
pub(crate) fn entries_of(machine: &mut Machine<'_>) -> Result<Next, Error> {
    let (keys, values): (Vec<Value>, Vec<Value>) =
        entries(machine.heap, machine.slot(0))?.into_iter().unzip();
    let keys = lists::from_slice(machine.heap, &keys);
    let values = lists::from_slice(machine.heap, &values);
    Ok(machine.give_values(&[keys, values]))
}

/// `mapping-min-entry` and `mapping-max-entry`, whose slot is a mapping:
/// the key and the value at `end`.
pub(crate) fn extreme(machine: &mut Machine<'_>, end: End) -> Result<Next, Error> {
    let (key, value) = extreme_entry(machine.heap, machine.slot(0), end)?;
    Ok(machine.give_values(&[key, value]))
}

/// Starts `mapping/ordered` or `alist->mapping/ordered`, whose slots are a
/// comparator and what `source` says. SRFI 146: they are "the same as
/// `mapping`" and "`alist->mapping`, except that it is an error if the keys
/// are not in order". In order is strictly ascending, so an equal adjacent
/// key raises.
///
/// The entries move to the stack above the slots, key then value, where a
/// collection finds them while a comparator's procedure runs. Each key is
/// asked its type test, then whether the key before it precedes it, one ask
/// each, before the tree is built.
pub(crate) fn ordered(machine: &mut Machine<'_>, source: Source) -> Result<Next, Error> {
    let comparator = ordered_comparator(machine.heap, machine.slot(0))?;
    let flat = match source {
        Source::Arguments => {
            let arguments = &machine.slots()[1..];
            if let [.., key] = arguments
                && arguments.len() % 2 == 1
            {
                return Err(Error::key_without_value(*key));
            }
            arguments.to_vec()
        }
        Source::Alist => alist_entries(machine.heap, machine.slot(1))?,
    };
    for value in flat {
        machine.push(value);
    }
    admit(machine, comparator, Ending::Build, 0)
}

/// The keys and values of the association list `alist`, alternating.
fn alist_entries(heap: &Heap, alist: Value) -> Result<Vec<Value>, Error> {
    let mut flat = Vec::new();
    let mut pairs = lists::pairs(alist);
    while let Some(pair) = pairs.next(heap) {
        let (key, value) = heap.pair(lists::entry(heap, alist, pair?)?);
        flat.extend([key, value]);
    }
    Ok(flat)
}

/// The key of entry `index` among those above the slots.
fn key(machine: &Machine<'_>, index: usize) -> Value {
    machine.held()[2 * index]
}

/// Asks whether the key at `index` passes the comparator's type test, or
/// ends when no key is left.
fn admit(
    machine: &mut Machine<'_>,
    comparator: ComparatorHandle,
    ending: Ending,
    index: usize,
) -> Result<Next, Error> {
    if 2 * index == machine.held().len() {
        return Ok(match ending {
            Ending::Build => build(machine, comparator),
            Ending::Resume => Next::Answer(Answer::Values(0)),
        });
    }
    machine.push_entry(Pending::Ordered(Appending {
        append: Append::Admit(index),
        comparator,
        ending,
    }));
    let key = key(machine, index);
    ask(machine, comparator, Question::TypeTest(key))
}

/// Resumes an ordered construction with `answer` to what `appending`
/// awaits.
pub(crate) fn appended(
    machine: &mut Machine<'_>,
    appending: Appending,
    answer: Answer,
) -> Result<Next, Error> {
    let Appending {
        append,
        comparator,
        ending,
    } = appending;
    match append {
        Append::Admit(index) => {
            let admitted = key(machine, index);
            if !holds(answer) {
                return Err(Error::comparator_type_check_failed(admitted));
            }
            comparators::reject_nan(machine.heap, comparator, admitted)?;
            if index == 0 {
                return admit(machine, comparator, ending, 1);
            }
            machine.push_entry(Pending::Ordered(Appending {
                append: Append::Follow(index),
                comparator,
                ending,
            }));
            let previous = key(machine, index - 1);
            ask(machine, comparator, Question::Ordering(previous, admitted))
        }
        Append::Follow(index) => {
            if !holds(answer) {
                let (previous, followed) = (key(machine, index - 1), key(machine, index));
                return Err(Error::keys_out_of_order(previous, followed));
            }
            admit(machine, comparator, ending, index + 1)
        }
    }
}

/// Answers with the mapping of the entries above the slots, whose keys have
/// all been checked.
fn build(machine: &mut Machine<'_>, comparator: ComparatorHandle) -> Next {
    let entries: Vec<(Value, Value)> = machine
        .held()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[key, value]| (key, value))
        .collect();
    let root = tree::build(machine.heap, &entries);
    let mapping = header(machine.heap, comparator, root);
    machine.give(mapping)
}

#[cfg(test)]
mod tests;
