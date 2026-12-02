//! The hashes of SRFI 128: the standard hash functions, `default-hash`
//! and the identity hash.
//!
//! Every hash lies below 2^32. All but the identity hash of a heap object
//! are functions of content, so the same value hashes alike in every run
//! and interpreter; a heap object's is a function of its slot, which its
//! allocation order fixes.

use crate::builtin::Builtin;
use crate::case::{fold_chars, simple_fold};
use crate::error::Error;
use crate::heap::{Heap, HeapRef, NativeCode};
use crate::maps::{Trie, tree, trie};
use crate::numbers::fixnum_of;
use crate::value::Value;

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

/// The hash of a number of either exactness: `=` numbers hash alike. A NaN
/// hashes by its bits.
fn of_number(value: Value) -> Option<u32> {
    match value {
        Value::Fixnum(n) => Some(of_bits(n as u64)),
        Value::Flonum(x) => Some(match fixnum_of(x) {
            Some(n) => of_bits(n as u64),
            None => of_bits(x.to_bits()),
        }),
        _ => None,
    }
}

fn fixnum(hash: u32) -> Value {
    Value::Fixnum(i64::from(hash))
}

fn boolean(_: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Bool(b) => Ok(fixnum(of_bits(u64::from(b)))),
        _ => Err(Error::not_a_boolean(a)),
    }
}

fn character(_: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Char(c) => Ok(fixnum(of_bits(u64::from(c)))),
        _ => Err(Error::not_a_character(a)),
    }
}

fn character_ci(_: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Char(c) => Ok(fixnum(of_bits(u64::from(simple_fold(c))))),
        _ => Err(Error::not_a_character(a)),
    }
}

fn string(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Implied::String.hash(heap, a).map(fixnum)
}

fn string_ci(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Implied::StringCi.hash(heap, a).map(fixnum)
}

fn symbol(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Symbol(s) => Ok(fixnum(of_chars(heap.symbol_name(s).chars()))),
        _ => Err(Error::not_a_symbol(a)),
    }
}

/// SRFI 128 gives `number-hash` no NaN: "the comparator objects ... are not
/// applicable to NaNs".
fn number(_: &mut Heap, a: Value) -> Result<Value, Error> {
    match a {
        Value::Flonum(x) if x.is_nan() => Err(Error::comparator_given_nan(a)),
        _ => of_number(a)
            .map(fixnum)
            .ok_or_else(|| Error::not_a_number(a)),
    }
}

fn default(heap: &mut Heap, a: Value) -> Result<Value, Error> {
    Ok(fixnum(default_hash(heap, a)))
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
    Builtin::unary("default-hash", default),
];

/// The hash a hashed collection uses for the keys of a comparator its maker
/// gave no hash function, when the equality procedure it gave is a standard
/// one: the hash that equality's equivalence needs.
#[derive(Clone, Copy)]
pub(crate) enum Implied {
    /// For `eq?` and `eqv?`.
    Identity,
    /// For `equal?`.
    Default,
    /// For `string=?`.
    String,
    /// For `string-ci=?`.
    StringCi,
}

impl Implied {
    /// The hash `equality` implies, when it is the native function of one of
    /// the standard equivalences.
    pub(crate) fn of_equality(heap: &Heap, equality: Value) -> Option<Self> {
        let Value::Native(native) = equality else {
            return None;
        };
        let NativeCode::Function { name, .. } = heap.native(native) else {
            return None;
        };
        match heap.symbol_name(*name) {
            "eq?" | "eqv?" => Some(Self::Identity),
            "equal?" => Some(Self::Default),
            "string=?" => Some(Self::String),
            "string-ci=?" => Some(Self::StringCi),
            _ => None,
        }
    }

    /// The hash of `key`. The string hashes raise on a key that is no
    /// string, which the type test of a comparator made for strings keeps
    /// out.
    pub(crate) fn hash(self, heap: &Heap, key: Value) -> Result<u32, Error> {
        match (self, key) {
            (Self::Identity, _) => Ok(identity_hash(heap, key)),
            (Self::Default, _) => Ok(default_hash(heap, key)),
            (Self::String, Value::String(s)) => Ok(of_chars(heap.string(s).chars())),
            (Self::StringCi, Value::String(s)) => Ok(of_chars(fold_chars(heap.string(s).chars()))),
            (Self::String | Self::StringCi, _) => Err(Error::not_a_string(key)),
        }
    }
}

/// The hash of `value` as an object, which `eq?` and `eqv?` tell apart:
/// the same for a value and any `eqv?` one.
pub(crate) fn identity_hash(heap: &Heap, value: Value) -> u32 {
    match value {
        Value::Symbol(name) | Value::Keyword(name) => of_chars(heap.symbol_name(name).chars()),
        Value::Fixnum(n) => of_bits(n as u64),
        Value::Flonum(x) => of_bits(x.to_bits()),
        Value::Char(c) => of_bits(u64::from(c)),
        Value::Bool(b) => of_bits(u64::from(b)),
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
/// their entries were added in; a bag's counts are not mixed in. It raises
/// on nothing: a NaN hashes by its bits.
pub(crate) fn default_hash(heap: &Heap, value: Value) -> u32 {
    if !matches!(
        value,
        Value::Pair(_)
            | Value::Vector(_)
            | Value::Mapping(_)
            | Value::Hashmap(_)
            | Value::Set(_)
            | Value::Bag(_)
    ) {
        return atom_hash(heap, value);
    }
    let mut hash = SEED;
    let mut pending = vec![value];
    let mut examined = 0;
    while let Some(value) = pending.pop() {
        if examined == EXAMINED {
            break;
        }
        examined += 1;
        match value {
            Value::Pair(pair) => {
                hash = combine(hash, PAIR);
                let (car, cdr) = heap.pair(pair);
                pending.push(cdr);
                pending.push(car);
            }
            Value::Vector(vector) => {
                let elements = heap.vector(vector);
                hash = combine(hash, VECTOR ^ elements.len() as u32);
                pending.extend(elements.iter().take(EXAMINED - examined).rev());
            }
            Value::Mapping(mapping) => {
                let root = heap.mapping(mapping).root;
                hash = combine(hash, MAPPING ^ tree::len(heap, root) as u32);
                let held: Vec<Value> = tree::entries(heap, root)
                    .flat_map(|(key, value)| [key, value])
                    .take(EXAMINED - examined)
                    .collect();
                pending.extend(held.into_iter().rev());
            }
            Value::Hashmap(_) | Value::Set(_) | Value::Bag(_) => {
                let trie = Trie::narrowed(value);
                let tag = match trie {
                    Trie::Hashmap(_) => HASHMAP,
                    Trie::Set(_) => SET,
                    Trie::Bag(_) => BAG,
                };
                let root = trie.slot(heap).root;
                hash = combine(hash, tag ^ trie::len(heap, root) as u32);
                for stored in trie::hashes(heap, root).take(EXAMINED - examined) {
                    hash = combine(hash, stored);
                    examined += 1;
                }
            }
            atom => hash = combine(hash, atom_hash(heap, atom)),
        }
    }
    finish(hash)
}

/// The hash of `value`, which is no pair, vector, mapping, hashmap, set or
/// bag, as `default-hash` gives it: the standard hash of its type, and the
/// identity hash of any other kind.
fn atom_hash(heap: &Heap, value: Value) -> u32 {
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
        Value::Fixnum(_) | Value::Flonum(_) => {
            of_number(value).expect("a fixnum or a flonum is a number")
        }
        other => identity_hash(heap, other),
    }
}
