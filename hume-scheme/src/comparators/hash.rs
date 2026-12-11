//! The hashes of SRFI 128: the standard hash functions, `default-hash`
//! and the identity hash.
//!
//! Every hash lies below 2^32. All but the identity hash of a heap object
//! are functions of content, so the same value hashes alike in every run
//! and interpreter; a heap object's is a function of its slot, which its
//! allocation order fixes. A hashed collection whose keys hash by content
//! therefore reads and prints in one order in every run, and one keyed by
//! identity in the order its allocations give it.

use super::default::{Candidates, asks_registered};
use super::{KeyHash, ask_hash, hash_of, holds};
use crate::builtin::Builtin;
use crate::case::{fold_chars, simple_fold};
use crate::equivalence::{EQ, EQUAL, EQV};
use crate::error::Error;
use crate::heap::{Heap, HeapRef, NativeCode};
use crate::maps::{Trie, tree, trie};
use crate::numbers::fixnum_of;
use crate::operation::{Answer, Machine, Next, Operation, Pending};
use crate::strings::{self, STRING_CI_EQUAL, STRING_EQUAL};
use crate::value::Value;
use crate::{booleans, chars, symbols};

/// `(hash-bound)`: every hash is below it.
pub(crate) const BOUND: i64 = 1 << 32;

/// `(hash-salt)`: a fixed salt, so a collection hashes and prints alike in
/// every run.
pub(crate) const SALT: i64 = 0;

/// What a hash starts as: the hash of a sequence with no element.
pub(super) const SEED: u32 = 0x811C_9DC5;

/// How many values `default-hash` examines of its argument.
const EXAMINED: usize = 64;

/// What `default-hash` mixes in at a pair, a vector, a mapping, a hashmap,
/// a set and a bag, so structures of the same elements and other shapes
/// hash apart.
const PAIR: u32 = 0x5041_4952;
const VECTOR: u32 = 0x5645_4354;
const MAPPING: u32 = 0x4D41_5050;
const HASHMAP: u32 = 0x4841_5348;
const SET: u32 = 0x5345_5453;
const BAG: u32 = 0x4241_4753;

/// Combines the hash `seed` with the hash `hash` of what comes next, in an
/// order-sensitive way.
pub(super) fn combine(seed: u32, hash: u32) -> u32 {
    (seed.rotate_left(5) ^ hash).wrapping_mul(0x9E37_79B1)
}

/// Spreads the entropy of `hash` over all its bits, which a hash trie reads
/// a few at a time.
fn finish(mut hash: u32) -> u32 {
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85EB_CA6B);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0xC2B2_AE35);
    hash ^ (hash >> 16)
}

/// The hash of the 64 bits `bits`.
fn of_bits(bits: u64) -> u32 {
    finish(combine(combine(SEED, bits as u32), (bits >> 32) as u32))
}

/// The hash of a sequence of characters.
fn of_chars(chars: impl Iterator<Item = char>) -> u32 {
    finish(chars.fold(SEED, |hash, c| combine(hash, u32::from(c))))
}

/// `hash` as the fixnum a hash procedure returns and a walk keeps above the
/// slots.
pub(crate) fn hash_value(hash: u32) -> Value {
    Value::Fixnum(i64::from(hash))
}

/// The hash [`hash_value`] made `value` of.
pub(crate) fn stored_hash(value: Value) -> u32 {
    let Value::Fixnum(hash) = value else {
        unreachable!("a stored hash is a fixnum");
    };
    u32::try_from(hash).expect("a stored hash is below 2^32")
}

fn boolean(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    booleans::boolean(a)?;
    Ok(hash_value(atom_hash(heap, a)))
}

fn character(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    chars::character(a)?;
    Ok(hash_value(atom_hash(heap, a)))
}

fn character_ci(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    let folded = Value::Char(simple_fold(chars::character(a)?));
    Ok(hash_value(atom_hash(heap, folded)))
}

fn string(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    string_hash(heap, a).map(hash_value)
}

fn string_ci(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    string_ci_hash(heap, a).map(hash_value)
}

fn symbol(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    symbols::symbol(a)?;
    Ok(hash_value(atom_hash(heap, a)))
}

/// SRFI 128 gives `number-hash` no NaN: "the comparator objects ... are not
/// applicable to NaNs".
fn number(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Flonum(x) if x.is_nan() => Err(Error::comparator_given_nan(a)),
        Value::Fixnum(_) | Value::Flonum(_) => Ok(hash_value(atom_hash(heap, a))),
        _ => Err(Error::not_a_number(a)),
    }
}

/// The hash procedures `(srfi 128)` exports.
pub(crate) const PROCEDURES: &[Builtin] = &[
    Builtin::unary("boolean-hash", boolean),
    Builtin::unary("char-hash", character),
    Builtin::unary("char-ci-hash", character_ci),
    Builtin::unary("string-hash", string),
    Builtin::unary("string-ci-hash", string_ci),
    Builtin::unary("symbol-hash", symbol),
    Builtin::unary("number-hash", number),
    Builtin::operation("default-hash", Operation::DefaultHash),
];

/// The hash a hashed collection uses for the keys of a comparator its maker
/// gave no hash function, when `equality`, the equality procedure it gave,
/// is the native function of a standard equivalence, which the native's
/// name says: the name of the builtin it was made of. Only a hashed
/// collection uses it: `comparator-hashable?` stays `#f` for the
/// comparator, and its hash function still raises.
pub(super) fn implied(heap: &Heap, equality: Value) -> Option<KeyHash> {
    let Value::Native(native) = equality else {
        return None;
    };
    let NativeCode::Function { name, .. } = heap.native(native) else {
        return None;
    };
    let name = heap.symbol_name(*name);
    [
        (EQ, KeyHash::Identity),
        (EQV, KeyHash::Identity),
        (EQUAL, KeyHash::Default),
        (STRING_EQUAL, KeyHash::String),
        (STRING_CI_EQUAL, KeyHash::StringCi),
    ]
    .into_iter()
    .find_map(|(builtin, implied)| (builtin.name() == name).then_some(implied))
}

/// `string-hash` of `key`, which raises on a key that is no string.
pub(super) fn string_hash(heap: &Heap, key: Value) -> Result<u32, Error> {
    strings::string(key)?;
    Ok(atom_hash(heap, key))
}

/// `string-ci-hash` of `key`, which raises on a key that is no string.
pub(super) fn string_ci_hash(heap: &Heap, key: Value) -> Result<u32, Error> {
    let text = heap.string(strings::string(key)?);
    Ok(of_chars(fold_chars(text.chars())))
}

/// The hash of `value` as an object, which `eq?` and `eqv?` tell apart:
/// the same for a value and any `eqv?` one. An immediate hashes as
/// `default-hash` hashes it, but a flonum, which hashes by its bits.
pub(crate) fn identity_hash(heap: &Heap, value: Value) -> u32 {
    match value {
        Value::Symbol(_) | Value::Fixnum(_) | Value::Char(_) | Value::Bool(_) => {
            atom_hash(heap, value)
        }
        Value::Keyword(name) => of_chars(heap.symbol_name(name).chars()),
        Value::Flonum(x) => of_bits(x.to_bits()),
        Value::EmptyList => of_bits(u64::MAX),
        Value::Unspecified => of_bits(u64::MAX - 1),
        Value::Eof => of_bits(u64::MAX - 2),
        _ => of_bits(
            HeapRef::of(value)
                .expect("a value that is no immediate names a heap object")
                .identity(),
        ),
    }
}

/// `default-hash`: the hash of `value` by its content, of the first
/// [`EXAMINED`] values of it in print order, so it returns on a circular
/// value and gives `equal?` values one hash. A mapping's content is its
/// size, then its keys and values in key order. A hashmap's, a set's or a
/// bag's is its size, then the hash its comparator gave each key, in hash
/// order, which `equal?` hashmaps, sets or bags share whatever the order
/// their entries were added in; a bag's counts are not mixed in. A value of
/// no named kind, a collection included, hashes by the hash of the first
/// registered comparator whose type test accepts it, as the default
/// comparator compares it, so two values that comparator calls equal are
/// one key of a hashed collection; the walk raises what that type test or
/// hash raises. A registered comparator that keys a hashed collection by
/// this walk itself (a set, bag or hashmap comparator, or a made one whose
/// hash is `default-hash` or whose equality is `equal?` with no hash) is
/// not asked. A collection hashed by no registered comparator hashes by
/// its content, an opaque value by its type's hash, any other value by its
/// identity. A NaN hashes by its bits. The answer is the hash.
///
/// It is the default comparator's hash walk: the values it has yet to
/// examine lie above the slots, the first on top, and its entry carries
/// the running hash and how many values it examined. When it meets no
/// value a registered comparator is asked about, it answers at once.
pub(crate) fn default_hash(machine: &mut Machine<'_>, value: Value) -> Result<Next, Error> {
    if !compound(value) && !asks_registered(machine.heap, value) {
        return Ok(Next::Answer(Answer::Hash(atom_hash(machine.heap, value))));
    }
    let walk = HashWalk::of(machine);
    machine.push(value);
    examine(machine, walk)
}

/// Whether `value` is a pair, a vector, a mapping, a hashmap, a set or a
/// bag, whose content `default-hash` reads.
fn compound(value: Value) -> bool {
    match value {
        Value::Pair(_)
        | Value::Vector(_)
        | Value::Mapping(_)
        | Value::Hashmap(_)
        | Value::Set(_)
        | Value::Bag(_) => true,
        Value::Fixnum(_)
        | Value::Flonum(_)
        | Value::Char(_)
        | Value::Bool(_)
        | Value::EmptyList
        | Value::Unspecified
        | Value::Eof
        | Value::Symbol(_)
        | Value::Keyword(_)
        | Value::String(_)
        | Value::Bytevector(_)
        | Value::Native(_)
        | Value::Closure(_)
        | Value::Record(_)
        | Value::RecordType(_)
        | Value::Opaque(_)
        | Value::ErrorObject(_)
        | Value::Promise(_)
        | Value::Comparator(_)
        | Value::Environment(_)
        | Value::Port(_)
        | Value::Box(_) => false,
    }
}

/// What the walk's hash is: that of the value `default-hash` was given,
/// until the walk enters a value, or the combination of what it examined
/// once it has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Whole {
    Atom,
    Compound,
}

/// The pending entry of a `default-hash` walk.
#[derive(Clone, Copy)]
pub(crate) struct HashWalk {
    /// The index above the slots of the walk's first unexamined value.
    base: usize,
    whole: Whole,
    hash: u32,
    examined: usize,
    stage: Stage,
}

/// What a walk awaits for the value on top of the stack, one of no named
/// kind.
#[derive(Clone, Copy)]
enum Stage {
    /// Whether the first of these registered comparators accepts it.
    Typing(Candidates),
    /// Its hash from the registered comparator that accepted it.
    Hashing,
}

impl HashWalk {
    fn of(machine: &Machine<'_>) -> Self {
        Self {
            base: machine.held().len(),
            whole: Whole::Atom,
            hash: SEED,
            examined: 0,
            stage: Stage::Hashing,
        }
    }

    /// The walk with the hash `hash` of a value it examined.
    fn with(self, hash: u32) -> Self {
        Self {
            hash: combine(self.hash, hash),
            ..self
        }
    }
}

/// Examines the values above the walk's base, the top first, until none is
/// left, the bound is reached, or the registered comparators are asked about
/// one.
fn examine(machine: &mut Machine<'_>, mut walk: HashWalk) -> Result<Next, Error> {
    while machine.held().len() > walk.base && walk.examined < EXAMINED {
        let value = machine.pop();
        walk.examined += 1;
        if asks_registered(machine.heap, value) {
            machine.push(value);
            return type_next(machine, walk, Candidates::ALL);
        }
        walk = enter(machine, walk, value);
    }
    let left = machine.held().len() - walk.base;
    machine.discard(left);
    Ok(Next::Answer(Answer::Hash(finish(walk.hash))))
}

/// The walk with the hash of `value` combined into its own, the parts of a
/// compound pushed for it to examine.
fn enter(machine: &mut Machine<'_>, mut walk: HashWalk, value: Value) -> HashWalk {
    let budget = EXAMINED - walk.examined;
    walk.whole = Whole::Compound;
    match value {
        Value::Pair(pair) => {
            walk = walk.with(PAIR);
            let (car, cdr) = machine.heap.pair(pair);
            machine.push(cdr);
            machine.push(car);
        }
        Value::Vector(vector) => {
            let length = machine.heap.vector(vector).len() as u32;
            walk = walk.with(VECTOR ^ length);
            machine.push_in_order(|heap, values| {
                values.extend(heap.vector(vector).iter().copied().take(budget));
            });
        }
        Value::Mapping(mapping) => {
            let root = machine.heap.mapping(mapping).root;
            walk = walk.with(MAPPING ^ tree::len(machine.heap, root) as u32);
            machine.push_in_order(|heap, values| {
                let entries = tree::entries(heap, root).flat_map(|(key, value)| [key, value]);
                values.extend(entries.take(budget));
            });
        }
        Value::Hashmap(_) | Value::Set(_) | Value::Bag(_) => {
            let trie = Trie::narrowed(value);
            let tag = match trie {
                Trie::Hashmap(_) => HASHMAP,
                Trie::Set(_) => SET,
                Trie::Bag(_) => BAG,
            };
            let root = trie.slot(machine.heap).root;
            walk = walk.with(tag ^ trie::len(machine.heap, root) as u32);
            for stored in trie::hashed_entries(machine.heap, root)
                .map(|(hash, _)| hash)
                .take(budget)
            {
                walk = walk.with(stored);
                walk.examined += 1;
            }
        }
        atom => walk = walk.with(atom_hash(machine.heap, atom)),
    }
    walk
}

/// Asks the next of `candidates` whether it accepts the value on top of
/// the stack. When none is left, the value is hashed as no comparator is
/// registered for it.
fn type_next(
    machine: &mut Machine<'_>,
    walk: HashWalk,
    candidates: Candidates,
) -> Result<Next, Error> {
    let value = machine.peek(0);
    let awaiting = |candidates| {
        Pending::HashWalk(HashWalk {
            stage: Stage::Typing(candidates),
            ..walk
        })
    };
    match candidates.ask(machine, value, awaiting) {
        Some(next) => next,
        None => unregistered(machine, walk),
    }
}

/// Hashes the value on top of the stack as no registered comparator is
/// asked about it: a compound by its content, any other value as
/// [`atom_hash`] does, an opaque value by its type's hash.
fn unregistered(machine: &mut Machine<'_>, walk: HashWalk) -> Result<Next, Error> {
    let value = machine.peek(0);
    if compound(value) {
        machine.pop();
        let walk = enter(machine, walk, value);
        return examine(machine, walk);
    }
    let hash = atom_hash(machine.heap, value);
    examined(machine, walk, hash)
}

/// Goes on with the hash `hash` of the value on top of the stack, which
/// comes off.
fn examined(machine: &mut Machine<'_>, walk: HashWalk, hash: u32) -> Result<Next, Error> {
    machine.pop();
    match walk.whole {
        Whole::Atom => Ok(Next::Answer(Answer::Hash(hash))),
        Whole::Compound => examine(machine, walk.with(hash)),
    }
}

/// Resumes a walk with `answer` to what its entry awaited.
pub(crate) fn hash_walked(
    machine: &mut Machine<'_>,
    walk: HashWalk,
    answer: Answer,
) -> Result<Next, Error> {
    match walk.stage {
        Stage::Typing(candidates) => match candidates.answered(holds(answer)) {
            Ok(found) => {
                let registered = machine
                    .heap
                    .registered(found)
                    .expect("a comparator that accepted a value is registered");
                // Its hash is this walk of the same value.
                if machine.heap.comparator(registered).key_hash == KeyHash::Default {
                    return unregistered(machine, walk);
                }
                machine.push_entry(Pending::HashWalk(HashWalk {
                    stage: Stage::Hashing,
                    ..walk
                }));
                let value = machine.peek(0);
                ask_hash(machine, registered, value)
            }
            Err(candidates) => type_next(machine, walk, candidates),
        },
        Stage::Hashing => examined(machine, walk, hash_of(answer)),
    }
}

/// The hash of `value`, which is no pair, vector, mapping, hashmap, set or
/// bag, as `default-hash` gives it: the standard hash of its type, which
/// the hash procedures of `(srfi 128)` return, an opaque value's type's
/// hash, and the identity hash of any other kind. `=` numbers of either
/// exactness hash alike, and a NaN hashes by its bits.
pub(crate) fn atom_hash(heap: &Heap, value: Value) -> u32 {
    match value {
        Value::Bool(b) => of_bits(u64::from(b)),
        Value::Char(c) => of_bits(u64::from(c)),
        Value::String(s) => of_chars(heap.string(s).chars()),
        Value::Symbol(name) => of_chars(heap.symbol_name(name).chars()),
        Value::Bytevector(b) => finish(
            heap.bytevector(b)
                .iter()
                .fold(SEED, |hash, &byte| combine(hash, u32::from(byte))),
        ),
        Value::Opaque(opaque) => of_bits(heap.opaque_slot(opaque).hash()),
        Value::Fixnum(n) => of_bits(n as u64),
        Value::Flonum(x) => match fixnum_of(x) {
            Some(n) => of_bits(n as u64),
            None => of_bits(x.to_bits()),
        },
        other => identity_hash(heap, other),
    }
}
