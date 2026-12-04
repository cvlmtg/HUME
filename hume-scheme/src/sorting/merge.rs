//! The merge of two adjacent sorted runs, which asks one question at a time.

use std::ops::Range;

/// What a merge or a sort needs next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Whether the element at `subject` precedes the one at `object`: the
    /// answer goes to the next `run`.
    Ask {
        subject: usize,
        object: usize,
    },
    Done,
}

/// A merge of the runs `left` and `right` of one half of the items into the
/// other half from `out`. The left run wins a tie, so the merge is stable.
pub(crate) struct Merge {
    left: usize,
    left_end: usize,
    right: usize,
    right_end: usize,
    out: usize,
}

impl Merge {
    pub(crate) fn new(left: Range<usize>, right: Range<usize>, out: usize) -> Self {
        Self {
            left: left.start,
            left_end: left.end,
            right: right.start,
            right_end: right.end,
            out,
        }
    }

    /// Takes `answer` to the question the last `run` asked, if it asked
    /// one, and goes on to the next question, or moves what is left of a
    /// run and is done. A merge asks at most one question less than the
    /// elements it merges.
    pub(crate) fn run<T: Copy>(&mut self, items: &mut [T], answer: Option<bool>) -> Step {
        match answer {
            Some(true) => self.take_right(items),
            Some(false) => self.take_left(items),
            None => {}
        }
        if self.left == self.left_end {
            while self.right < self.right_end {
                self.take_right(items);
            }
            Step::Done
        } else if self.right == self.right_end {
            while self.left < self.left_end {
                self.take_left(items);
            }
            Step::Done
        } else {
            Step::Ask {
                subject: self.right,
                object: self.left,
            }
        }
    }

    fn take_left<T: Copy>(&mut self, items: &mut [T]) {
        items[self.out] = items[self.left];
        self.left += 1;
        self.out += 1;
    }

    fn take_right<T: Copy>(&mut self, items: &mut [T]) {
        items[self.out] = items[self.right];
        self.right += 1;
        self.out += 1;
    }
}
