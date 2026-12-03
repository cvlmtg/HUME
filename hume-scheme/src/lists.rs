//! Pairs and lists: the pair and list procedures of `(scheme base)`, the
//! compositions of `car` and `cdr` that `(scheme base)` and `(scheme cxr)`
//! name, and the walk along a list that every procedure following cdrs to
//! an end it does not know takes.

use std::ops::Range;

use crate::builtin::{Builtin, index};
use crate::code::{BinaryOp, InlineOp, UnaryOp};
use crate::equivalence::Prepared;
use crate::error::Error;
use crate::heap::{Heap, OutOfMemory, PairHandle, Refused, Writable};
use crate::value::{EqvKey, Value};

/// A walk along the cdrs of a list that notices when the list is circular,
/// by a [`Trail`] of the pairs it returns. The walk never reads the
/// tortoise, so each step reads one pair, and a change to the heap between
/// two steps cannot mislead the check: it finds a cycle only when the walk
/// comes back to a pair.
#[derive(Clone, Copy)]
pub(crate) struct Walk {
    /// What is left of the list.
    rest: Value,
    trail: Trail<PairHandle>,
}

/// Brent's check of a sequence in which each item determines the next
/// ("An improved Monte Carlo factorization algorithm", 1980): a tortoise
/// waits at an item the sequence passed and is compared with each later
/// one, and it jumps to the current item each time the count of items
/// reaches a power of two. A sequence with a tail of μ items and a cycle of
/// λ meets its tortoise within 2·max(μ+1, λ) + λ items, after every item of
/// it passed.
#[derive(Clone, Copy)]
pub(crate) enum Trail<T> {
    /// No item passed yet.
    Start,
    /// `steps` items passed. `tortoise` is the one that passed at the last
    /// of them that was a power of two.
    Tortoise { tortoise: T, steps: usize },
    /// The sequence met its tortoise: it is a cycle from there on.
    Circular,
}

impl<T: Copy + PartialEq> Trail<T> {
    /// Passes `item`: `true` when the sequence has met its tortoise, at
    /// `item` or before.
    #[inline]
    pub(crate) fn meets(&mut self, item: T) -> bool {
        match self {
            Self::Start => {
                *self = Self::Tortoise {
                    tortoise: item,
                    steps: 1,
                };
                false
            }
            Self::Tortoise { tortoise, steps } => {
                if item == *tortoise {
                    *self = Self::Circular;
                    return true;
                }
                *steps += 1;
                if steps.is_power_of_two() {
                    *tortoise = item;
                }
                false
            }
            Self::Circular => true,
        }
    }
}

/// One step of a [`Walk`].
pub(crate) enum Step {
    /// The next pair. The walk moves to its cdr.
    Pair(PairHandle),
    /// As [`Step::Pair`], on a list the walk knows is circular. Every pair of
    /// the list was returned before the first `Again`, and every later step
    /// is `Again`.
    Again(PairHandle),
    /// What is left is no pair: `()` for a proper list, the last cdr of an
    /// improper one, the walked value itself when it was no pair.
    End(Value),
}

impl Walk {
    pub(crate) fn new(list: Value) -> Self {
        Self {
            rest: list,
            trail: Trail::Start,
        }
    }

    pub(crate) fn next(&mut self, heap: &Heap) -> Step {
        let Value::Pair(pair) = self.rest else {
            return Step::End(self.rest);
        };
        #[cfg(test)]
        heap.stats.walk_steps.set(heap.stats.walk_steps.get() + 1);
        self.rest = heap.cdr(pair);
        if self.trail.meets(pair) {
            Step::Again(pair)
        } else {
            Step::Pair(pair)
        }
    }

    /// How many values [`Walk::save`] gives.
    pub(crate) const SLOTS: usize = 3;

    /// The walk as values, which root every pair it refers to where they
    /// are kept: what is left of the list, then the tortoise, or whether
    /// the list is known circular when there is none, then the step count.
    pub(crate) fn save(self) -> [Value; Self::SLOTS] {
        let (tortoise, steps) = match self.trail {
            Trail::Start => (Value::Bool(false), 0),
            Trail::Tortoise { tortoise, steps } => (Value::Pair(tortoise), steps),
            Trail::Circular => (Value::Bool(true), 0),
        };
        [self.rest, tortoise, Value::count(steps)]
    }

    /// The walk that [`Walk::save`] gave these values for.
    pub(crate) fn restore([rest, tortoise, steps]: [Value; Self::SLOTS]) -> Self {
        let trail = match (tortoise, steps) {
            (Value::Bool(false), _) => Trail::Start,
            (Value::Pair(tortoise), steps) => Trail::Tortoise {
                tortoise,
                steps: steps.as_count(),
            },
            (Value::Bool(true), _) => Trail::Circular,
            _ => unreachable!("a saved walk's values come from Walk::save"),
        };
        Self { rest, trail }
    }
}

/// The pairs of the argument `list` of a procedure that needs its end.
pub(crate) struct Pairs {
    list: Value,
    walk: Walk,
}

pub(crate) fn pairs(list: Value) -> Pairs {
    Pairs {
        list,
        walk: Walk::new(list),
    }
}

impl Pairs {
    /// The next pair, `None` after the last pair of a proper list, or why
    /// the list has no end.
    pub(crate) fn next(&mut self, heap: &Heap) -> Option<Result<PairHandle, Error>> {
        match self.walk.next(heap) {
            Step::Pair(pair) => Some(Ok(pair)),
            Step::End(tail) => match ended(self.list, tail) {
                Ok(()) => None,
                Err(error) => Some(Err(error)),
            },
            Step::Again(_) => Some(Err(Error::circular_list(self.list))),
        }
    }
}

/// The elements of `list`, or why it is no proper list.
pub(crate) fn elements(heap: &Heap, list: Value) -> Result<Vec<Value>, Error> {
    let mut pairs = pairs(list);
    let mut elements = Vec::new();
    while let Some(pair) = pairs.next(heap) {
        elements.push(heap.car(pair?));
    }
    Ok(elements)
}

/// `()` ends `list`; any other `tail`, which is no pair, makes `list` no
/// list.
pub(crate) fn ended(list: Value, tail: Value) -> Result<(), Error> {
    match tail {
        Value::EmptyList => Ok(()),
        _ => Err(Error::not_a_list(list)),
    }
}

/// The entry of `alist` that its pair `pair` holds.
pub(crate) fn entry(heap: &Heap, alist: Value, pair: PairHandle) -> Result<PairHandle, Error> {
    match heap.car(pair) {
        Value::Pair(entry) => Ok(entry),
        car => Err(Error::not_an_alist(alist, car)),
    }
}

/// What is left of `list` after `k` cdrs. A circular `list` has every
/// tail, and the steps to one are bounded by the list's pairs, whatever `k`
/// is.
fn tail(heap: &Heap, list: Value, k: Value) -> Result<Value, Error> {
    let mut left = index(k)?;
    let mut walk = Walk::new(list);
    let mut rest = list;
    // The first pair the walk returned once it knew the list circular, and
    // the steps it took since.
    let mut lap: Option<(PairHandle, usize)> = None;
    while left > 0 {
        let pair = match walk.next(heap) {
            Step::Pair(pair) => pair,
            Step::Again(pair) => {
                match &mut lap {
                    None => lap = Some((pair, 0)),
                    Some((first, steps)) => {
                        *steps += 1;
                        // The walk is back where it was one cycle ago, so
                        // whole cycles of the steps left end where they
                        // start.
                        if *first == pair {
                            left %= *steps;
                            if left == 0 {
                                break;
                            }
                        }
                    }
                }
                pair
            }
            Step::End(_) => return Err(Error::index_out_of_range(k, list)),
        };
        rest = heap.cdr(pair);
        left -= 1;
    }
    Ok(rest)
}

/// The pair whose car is element `k` of `list`.
fn element(heap: &Heap, list: Value, k: Value) -> Result<PairHandle, Error> {
    match tail(heap, list, k)? {
        Value::Pair(pair) => Ok(pair),
        _ => Err(Error::index_out_of_range(k, list)),
    }
}

/// The first pair of `list` whose car passes `matches`, as a value, or
/// `#f`.
fn find_member(heap: &Heap, list: Value, matches: impl Fn(Value) -> bool) -> Result<Value, Error> {
    let mut pairs = pairs(list);
    while let Some(pair) = pairs.next(heap) {
        let pair = pair?;
        if matches(heap.car(pair)) {
            return Ok(Value::Pair(pair));
        }
    }
    Ok(Value::Bool(false))
}

/// The first entry of `alist` whose car passes `matches`, or `#f`.
fn find_assoc(heap: &Heap, alist: Value, matches: impl Fn(Value) -> bool) -> Result<Value, Error> {
    let mut pairs = pairs(alist);
    while let Some(pair) = pairs.next(heap) {
        let entry = entry(heap, alist, pair?)?;
        if matches(heap.car(entry)) {
            return Ok(Value::Pair(entry));
        }
    }
    Ok(Value::Bool(false))
}

/// A list built front to back: its first and last pair, once it has one.
#[derive(Default)]
pub(crate) struct Builder(Option<(Writable<PairHandle>, Writable<PairHandle>)>);

impl Builder {
    /// The first pair, through which a collection reaches every pair built.
    pub(crate) fn first(&self) -> Option<PairHandle> {
        self.0.map(|(first, _)| first.handle())
    }

    pub(crate) fn push(&mut self, heap: &mut Heap, item: Value) {
        let pair = heap.fresh_pair(item, Value::EmptyList);
        self.0 = Some(match self.0 {
            Some((first, last)) => {
                heap.store_cdr(last, Value::Pair(pair.handle()));
                (first, pair)
            }
            None => (pair, pair),
        });
    }

    /// The list built, ended by `tail`.
    pub(crate) fn finish(self, heap: &mut Heap, tail: Value) -> Value {
        match self.0 {
            Some((first, last)) => {
                heap.store_cdr(last, tail);
                Value::Pair(first.handle())
            }
            None => tail,
        }
    }
}

/// `value` as a pair, for an argument whose template is pair.
#[inline]
pub(crate) fn pair(value: &Value) -> Result<PairHandle, Error> {
    match value {
        &Value::Pair(pair) => Ok(pair),
        _ => Err(Error::not_a_pair(*value)),
    }
}

/// The car of the pair `value`.
#[inline]
pub(crate) fn car(heap: &Heap, value: Value) -> Result<Value, Error> {
    Ok(heap.car(pair(&value)?))
}

/// The cdr of the pair `value`.
#[inline]
pub(crate) fn cdr(heap: &Heap, value: Value) -> Result<Value, Error> {
    Ok(heap.cdr(pair(&value)?))
}

/// The steps of a composition of `car` and `cdr` that a name such as `cadr`
/// spells: one `car` for each `a` and one `cdr` for each `d` between the
/// name's `c` and `r`, the last letter first, so `(cadr x)` is
/// `(car (cdr x))` (§6.4).
#[derive(Clone, Copy)]
pub(crate) struct Path {
    steps: u8,
    /// Bit `i` is set when step `i` is a `car`.
    cars: u8,
}

impl Path {
    /// The path `name` spells. Panics on a name that spells none.
    pub(crate) const fn spelled(name: &str) -> Self {
        let bytes = name.as_bytes();
        assert!(
            bytes.len() > 2 && bytes[0] == b'c' && bytes[bytes.len() - 1] == b'r',
            "a composition's name is c, its steps, then r"
        );
        let steps = bytes.len() - 2;
        assert!(
            steps <= u8::BITS as usize,
            "a composition has at most eight steps"
        );
        let mut cars = 0;
        let mut step = 0;
        while step < steps {
            match bytes[bytes.len() - 2 - step] {
                b'a' => cars |= 1 << step,
                b'd' => {}
                _ => panic!("a composition's steps are a and d"),
            }
            step += 1;
        }
        Self {
            steps: steps as u8,
            cars,
        }
    }

    /// The value of the composition called with `value`.
    pub(crate) fn follow(self, heap: &Heap, value: Value) -> Result<Value, Error> {
        (0..self.steps).try_fold(value, |value, step| {
            if self.cars & (1 << step) == 0 {
                cdr(heap, value)
            } else {
                car(heap, value)
            }
        })
    }
}

fn set_car(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    let pair = pair(&a)?;
    written(heap.put_car(pair, b), pair)
}

fn set_cdr(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    let pair = pair(&a)?;
    written(heap.put_cdr(pair, b), pair)
}

/// The value of a procedure that wrote a field of `pair`, or the error of
/// the write the heap refused.
fn written(put: Result<(), Refused>, pair: PairHandle) -> Result<Value, Error> {
    match put {
        Ok(()) => Ok(Value::Unspecified),
        Err(Refused::Immutable) => Err(Error::immutable_object(Value::Pair(pair))),
        Err(Refused::PastEnd) => unreachable!("a pair has its two fields"),
    }
}

fn is_list(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let mut walk = Walk::new(a);
    loop {
        match walk.next(heap) {
            Step::Pair(_) => {}
            Step::End(tail) => return Ok(Value::Bool(matches!(tail, Value::EmptyList))),
            Step::Again(_) => return Ok(Value::Bool(false)),
        }
    }
}

/// The proper list of the items `item` reads at each index of `indices`, in
/// order. Each item is read before the pair that holds it is allocated, so
/// `item` may read the heap.
pub(crate) fn from_fn(
    heap: &mut Heap,
    indices: Range<usize>,
    item: impl Fn(&Heap, usize) -> Value,
) -> Value {
    indices.rev().fold(Value::EmptyList, |tail, k| {
        let item = item(heap, k);
        Value::Pair(heap.cons(item, tail))
    })
}

/// The proper list of `items`, in order.
pub(crate) fn from_slice(heap: &mut Heap, items: &[Value]) -> Value {
    from_fn(heap, 0..items.len(), |_, k| items[k])
}

fn make_list(heap: &mut Heap, count: Value, fill: Option<Value>) -> Result<Value, Error> {
    let k = index(count)?;
    let fill = fill.unwrap_or(Value::Unspecified);
    heap.try_reserve_pairs(k)
        .map_err(|OutOfMemory| Error::out_of_memory(Some(count)))?;
    Ok(from_fn(heap, 0..k, |_, _| fill))
}

fn list(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    Ok(from_slice(heap, arguments))
}

fn length(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let mut pairs = pairs(a);
    let mut count: i64 = 0;
    while let Some(pair) = pairs.next(heap) {
        pair?;
        count += 1;
    }
    Ok(Value::Fixnum(count))
}

/// A new list of the elements of every argument but the last, ended by the
/// last, which is shared; the last argument itself when it is the only one.
fn append(heap: &mut Heap, arguments: &[Value]) -> Result<Value, Error> {
    let Some((&last, lists)) = arguments.split_last() else {
        return Ok(Value::EmptyList);
    };
    let mut copy = Builder::default();
    for &list in lists {
        let mut pairs = pairs(list);
        while let Some(pair) = pairs.next(heap) {
            let item = heap.car(pair?);
            copy.push(heap, item);
        }
    }
    Ok(copy.finish(heap, last))
}

fn reverse(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let mut pairs = pairs(a);
    let mut reversed = Value::EmptyList;
    while let Some(pair) = pairs.next(heap) {
        let item = heap.car(pair?);
        reversed = Value::Pair(heap.cons(item, reversed));
    }
    Ok(reversed)
}

fn list_tail(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    tail(heap, a, b)
}

fn list_ref(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    Ok(heap.car(element(heap, a, b)?))
}

fn list_set(heap: &mut Heap, a: Value, b: Value, c: Value) -> Result<Value, Error> {
    let pair = element(heap, a, b)?;
    written(heap.put_car(pair, c), pair)
}

/// `memq` and `memv`, which are one procedure since `eq?` is `eqv?`.
fn memv(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    member_by_key(heap, EqvKey::of(a), b)
}

/// `assq` and `assv`, which are one procedure since `eq?` is `eqv?`.
fn assv(heap: &mut Heap, a: Value, b: Value) -> Result<Value, Error> {
    assoc_by_key(heap, EqvKey::of(a), b)
}

/// The first sublist of `list` whose car is `eqv?` to the value whose key
/// is `sought`, or `#f`.
fn member_by_key(heap: &Heap, sought: EqvKey, list: Value) -> Result<Value, Error> {
    find_member(heap, list, |item| EqvKey::of(item) == sought)
}

/// The first entry of `alist` whose car is `eqv?` to the value whose key is
/// `sought`, or `#f`.
fn assoc_by_key(heap: &Heap, sought: EqvKey, alist: Value) -> Result<Value, Error> {
    find_assoc(heap, alist, |key| EqvKey::of(key) == sought)
}

/// `member` called without a `compare` argument. `equal?` compares a value
/// that is no container as `eqv?` does, so that search is `memv`'s.
pub(crate) fn member(heap: &mut Heap, obj: Value, list: Value) -> Result<Value, Error> {
    match Prepared::of(heap, obj) {
        Prepared::Key(sought) => member_by_key(heap, sought, list),
        obj => find_member(heap, list, |item| obj.equal(heap, item)),
    }
}

/// `assoc` called without a `compare` argument, which searches as `assv`
/// does for a value that is no container.
pub(crate) fn assoc(heap: &mut Heap, obj: Value, alist: Value) -> Result<Value, Error> {
    match Prepared::of(heap, obj) {
        Prepared::Key(sought) => assoc_by_key(heap, sought, alist),
        obj => find_assoc(heap, alist, |key| obj.equal(heap, key)),
    }
}

/// A new list of the pairs of `obj`, ended by its tail; `obj` itself when it
/// is no pair.
fn list_copy(heap: &mut Heap, list: Value) -> Result<Value, Error> {
    let mut walk = Walk::new(list);
    let mut copy = Builder::default();
    loop {
        match walk.next(heap) {
            Step::Pair(pair) => {
                let item = heap.car(pair);
                copy.push(heap, item);
            }
            Step::End(tail) => return Ok(copy.finish(heap, tail)),
            Step::Again(_) => return Err(Error::circular_list(list)),
        }
    }
}

/// The pair and list procedures, each under its report name.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::op("pair?", InlineOp::Unary(UnaryOp::IsPair)),
    Builtin::op("cons", InlineOp::Binary(BinaryOp::Cons)),
    Builtin::op("car", InlineOp::Unary(UnaryOp::Car)),
    Builtin::op("cdr", InlineOp::Unary(UnaryOp::Cdr)),
    Builtin::binary("set-car!", set_car),
    Builtin::binary("set-cdr!", set_cdr),
    Builtin::composition("caar"),
    Builtin::composition("cadr"),
    Builtin::composition("cdar"),
    Builtin::composition("cddr"),
    Builtin::composition("caaar"),
    Builtin::composition("caadr"),
    Builtin::composition("cadar"),
    Builtin::composition("caddr"),
    Builtin::composition("cdaar"),
    Builtin::composition("cdadr"),
    Builtin::composition("cddar"),
    Builtin::composition("cdddr"),
    Builtin::composition("caaaar"),
    Builtin::composition("caaadr"),
    Builtin::composition("caadar"),
    Builtin::composition("caaddr"),
    Builtin::composition("cadaar"),
    Builtin::composition("cadadr"),
    Builtin::composition("caddar"),
    Builtin::composition("cadddr"),
    Builtin::composition("cdaaar"),
    Builtin::composition("cdaadr"),
    Builtin::composition("cdadar"),
    Builtin::composition("cdaddr"),
    Builtin::composition("cddaar"),
    Builtin::composition("cddadr"),
    Builtin::composition("cdddar"),
    Builtin::composition("cddddr"),
    Builtin::op("null?", InlineOp::Unary(UnaryOp::IsNull)),
    Builtin::unary("list?", is_list),
    Builtin::unary_optional("make-list", make_list),
    Builtin::rest("list", list),
    Builtin::unary("length", length),
    Builtin::rest("append", append),
    Builtin::unary("reverse", reverse),
    Builtin::binary("list-tail", list_tail),
    Builtin::binary("list-ref", list_ref),
    Builtin::ternary("list-set!", list_set),
    Builtin::binary("memq", memv),
    Builtin::binary("memv", memv),
    Builtin::binary("assq", assv),
    Builtin::binary("assv", assv),
    Builtin::unary("list-copy", list_copy),
];

#[cfg(test)]
mod tests;
