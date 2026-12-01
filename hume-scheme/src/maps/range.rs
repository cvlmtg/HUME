//! The reads of a mapping by where a key stands in its order: the keys
//! beside it, and the ranges of the keys below, at and above it.

use std::ops::Range;

use super::tree;
use super::update::Position;
use super::{Twin, header};
use crate::heap::{Heap, MappingHandle, MappingSlot};
use crate::value::Value;

/// Which neighbour of a key `mapping-key-predecessor` or
/// `mapping-key-successor` reads.
#[derive(Clone, Copy)]
pub(crate) enum Side {
    Before,
    After,
}

impl Side {
    /// The rank of the neighbour of the key at `position`: none before rank
    /// 0, and a rank past the last entry when there is none after.
    pub(super) fn rank(self, position: Position) -> Option<usize> {
        match self {
            Self::Before => position.rank.checked_sub(1),
            Self::After => Some(position.rank + usize::from(position.found)),
        }
    }

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Before => "mapping-key-predecessor",
            Self::After => "mapping-key-successor",
        }
    }
}

/// Which keys a `mapping-range` procedure keeps, by how they compare with
/// its object.
#[derive(Clone, Copy)]
pub(crate) enum Cut {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

impl Cut {
    /// The five cuts in the order `mapping-split` returns them.
    pub(super) const ALL: [Self; 5] = [
        Self::Less,
        Self::LessOrEqual,
        Self::Equal,
        Self::GreaterOrEqual,
        Self::Greater,
    ];

    pub(super) const fn name(self, twin: Twin) -> &'static str {
        match (self, twin) {
            (Self::Less, Twin::Pure) => "mapping-range<",
            (Self::Less, Twin::Linear) => "mapping-range<!",
            (Self::LessOrEqual, Twin::Pure) => "mapping-range<=",
            (Self::LessOrEqual, Twin::Linear) => "mapping-range<=!",
            (Self::Equal, Twin::Pure) => "mapping-range=",
            (Self::Equal, Twin::Linear) => "mapping-range=!",
            (Self::GreaterOrEqual, Twin::Pure) => "mapping-range>=",
            (Self::GreaterOrEqual, Twin::Linear) => "mapping-range>=!",
            (Self::Greater, Twin::Pure) => "mapping-range>",
            (Self::Greater, Twin::Linear) => "mapping-range>!",
        }
    }

    /// The ranks of the entries the cut keeps in a mapping of `len` entries,
    /// when the key of the object is at `position`.
    fn ranks(self, position: Position, len: usize) -> Range<usize> {
        let at = position.rank;
        let past = at + usize::from(position.found);
        match self {
            Self::Less => 0..at,
            Self::LessOrEqual => 0..past,
            Self::Equal => at..past,
            Self::GreaterOrEqual => at..len,
            Self::Greater => past..len,
        }
    }
}

/// A new mapping of the entries of `collection` that `cut` keeps, when the
/// key of the object is at `position` in it. It shares the tree it can.
pub(super) fn range(
    heap: &mut Heap,
    collection: MappingHandle,
    cut: Cut,
    position: Position,
) -> Value {
    let MappingSlot {
        comparator, root, ..
    } = *heap.mapping(collection);
    let ranks = cut.ranks(position, tree::len(heap, root));
    let kept = tree::slice(heap, root, ranks);
    header(heap, comparator, kept)
}

#[cfg(test)]
mod tests;
