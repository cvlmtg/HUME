//! A bottom-up merge sort that asks its ordering one question at a time.

use std::ops::Range;

use super::merge::{Merge, Step};

/// The state of a sort of `len` items, which lie in the first half of a
/// slice of `2 * len` items, the second half being scratch. Each pass merges
/// runs of `width` items from one half into runs of twice the width in the
/// other.
pub(crate) struct Sort {
    len: usize,
    width: usize,
    /// Where the runs lie: 0 or `len`.
    from: usize,
    /// Where the next merge of the pass starts, relative to `from`.
    at: usize,
    merge: Option<Merge>,
}

impl Sort {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            len,
            width: 1,
            from: 0,
            at: 0,
            merge: None,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Takes `answer` to the question the last `run` asked, if it asked
    /// one, and goes on to the next question. A sort of `n` items asks at
    /// most `n * ceil(log2 n)`.
    pub(crate) fn run<T: Copy>(&mut self, items: &mut [T], mut answer: Option<bool>) -> Step {
        loop {
            if let Some(merge) = &mut self.merge {
                if let ask @ Step::Ask { .. } = merge.run(items, answer.take()) {
                    return ask;
                }
                self.merge = None;
            }
            if self.at >= self.len {
                self.from = self.len - self.from;
                self.width *= 2;
                self.at = 0;
            }
            if self.width >= self.len {
                return Step::Done;
            }
            let to = self.len - self.from;
            let middle = (self.at + self.width).min(self.len);
            let end = (self.at + 2 * self.width).min(self.len);
            self.merge = Some(Merge::new(
                self.from + self.at..self.from + middle,
                self.from + middle..self.from + end,
                to + self.at,
            ));
            self.at = end;
        }
    }

    /// Where the sorted items lie once a `run` is `Done`.
    pub(crate) fn sorted(&self) -> Range<usize> {
        self.from..self.from + self.len
    }
}
