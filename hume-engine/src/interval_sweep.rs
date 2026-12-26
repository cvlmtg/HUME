//! Event sweep that flattens the overlapping highlight spans of one line; see
//! [`SpanSweep`].

use hume_rope::column::ByteCol;
use hume_rope::offset::ExclusiveRange;

use crate::types::ScopeId;

/// Which of two overlapping spans of equal rank wins.
#[derive(Clone, Copy)]
pub enum TieBreak {
    /// The span pushed first (`hume-editor`'s convention).
    FirstPushed,
    /// The span pushed last (`hume-treesitter`'s convention).
    LastPushed,
}

/// Flattens the overlapping spans of one line into the sorted,
/// non-overlapping sequence a single highlight layer must hand the engine.
///
/// [`Self::push`] the spans in any order, then [`Self::flatten_into`]. At each
/// byte the span of highest rank wins, and a tie goes by the [`TieBreak`].
/// `R` need not be a priority number itself: `hume-editor` passes
/// `std::cmp::Reverse<u8>`, so that its lowest priority number wins.
///
/// Empty again after each flattening, with its buffers kept for the next: the
/// tree-sitter highlighter runs one per visible line, every frame.
#[derive(Default)]
pub struct SpanSweep<R> {
    edges: Vec<Edge<R>>,
    /// The spans open where the sweep stands, the winning one last. Only
    /// filled while flattening.
    open: Vec<Span<R>>,
}

/// Where a span starts or ends.
struct Edge<R> {
    at: ByteCol,
    side: Side,
    span: Span<R>,
}

/// Ordered so that at one byte, a span ending there closes before the next
/// one opens.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    End,
    Start,
}

#[derive(Clone, Copy)]
struct Span<R> {
    rank: R,
    /// Unique to the span, and higher the later it was pushed.
    seq: usize,
    scope: ScopeId,
}

impl<R: Ord> Span<R> {
    fn loses_to(&self, other: &Self, tie_break: TieBreak) -> bool {
        self.rank
            .cmp(&other.rank)
            .then_with(|| match tie_break {
                TieBreak::FirstPushed => other.seq.cmp(&self.seq),
                TieBreak::LastPushed => self.seq.cmp(&other.seq),
            })
            .is_lt()
    }
}

impl<R: Ord + Copy> SpanSweep<R> {
    /// Add a span covering `bytes`, which must not be empty.
    pub fn push(&mut self, bytes: ExclusiveRange<ByteCol>, rank: R, scope: ScopeId) {
        debug_assert!(
            bytes.start < bytes.end,
            "an empty span would close before it opens: {bytes:?}"
        );
        let span = Span {
            rank,
            seq: self.edges.len(),
            scope,
        };
        self.edges.push(Edge {
            at: bytes.start,
            side: Side::Start,
            span,
        });
        self.edges.push(Edge {
            at: bytes.end,
            side: Side::End,
            span,
        });
    }

    /// Append the pushed spans to `out`, flattened. Touching pieces of one
    /// scope are merged: they arise where a span ends while another of its
    /// scope, overlapping it, goes on.
    pub fn flatten_into(
        &mut self,
        tie_break: TieBreak,
        out: &mut Vec<(ExclusiveRange<ByteCol>, ScopeId)>,
    ) {
        self.edges.sort_unstable_by_key(|edge| (edge.at, edge.side));

        let mut pos = ByteCol::default();
        for Edge { at, side, span } in self.edges.drain(..) {
            if let Some(winner) = self.open.last()
                && pos < at
            {
                out.push((ExclusiveRange::new(pos, at), winner.scope));
            }
            pos = at;

            match side {
                Side::Start => {
                    let index = self
                        .open
                        .partition_point(|other| other.loses_to(&span, tie_break));
                    self.open.insert(index, span);
                }
                Side::End => self.open.retain(|other| other.seq != span.seq),
            }
        }

        out.dedup_by(|(next, next_scope), (prev, prev_scope)| {
            let touching = next_scope == prev_scope && prev.end == next.start;
            if touching {
                prev.end = next.end;
            }
            touching
        });
    }
}

#[cfg(test)]
mod tests;
