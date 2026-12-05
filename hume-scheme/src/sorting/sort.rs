//! A merge sort that asks its ordering one question at a time, and takes the
//! runs its input already has as they are.

use std::ops::Range;

use super::merge::{Merge, Step};

/// The state of a sort of `len` items, which lie in the first half of a
/// slice of `2 * len` items, the second half being scratch. It first asks
/// about each pair of neighbours, which splits the items into natural runs:
/// a non-decreasing run stays, a strictly decreasing one is reversed, which
/// keeps the sort stable. Each pass then merges the runs two by two from one
/// half into the other.
pub(crate) struct Sort {
    len: usize,
    /// Where the runs lie: 0 or `len`.
    from: usize,
    /// The end of each run, in order.
    ends: Vec<usize>,
    /// Whether the neighbours are still being compared.
    splitting: bool,
    /// The first item of the run being found.
    start: usize,
    /// The item compared with the one before it next.
    next: usize,
    /// Whether the run being found is strictly decreasing.
    descending: bool,
    /// Where the next merge of the pass starts, relative to `from`.
    at: usize,
    /// The run on the left of the next merge of the pass.
    run: usize,
    /// How many runs the pass has made.
    made: usize,
    merge: Option<Merge>,
}

impl Sort {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            len,
            from: 0,
            ends: Vec::new(),
            splitting: true,
            start: 0,
            next: 1,
            descending: false,
            at: 0,
            run: 0,
            made: 0,
            merge: None,
        }
    }

    /// Takes `answer` to the question the last `run` asked, if it asked
    /// one, and goes on to the next question. A sort of `n` items asks
    /// `n - 1` questions if they are in order or in reverse order, and at
    /// most `n * ceil(log2 n)` otherwise.
    pub(crate) fn run<T: Copy>(&mut self, items: &mut [T], mut answer: Option<bool>) -> Step {
        if self.splitting {
            if let ask @ Step::Ask { .. } = self.split(items, answer.take()) {
                return ask;
            }
            self.splitting = false;
        }
        loop {
            if let Some(merge) = &mut self.merge {
                if let ask @ Step::Ask { .. } = merge.run(items, answer.take()) {
                    return ask;
                }
                self.merge = None;
            }
            if self.at >= self.len {
                self.ends.truncate(self.made);
                self.from = self.len - self.from;
                self.at = 0;
                self.run = 0;
                self.made = 0;
            }
            if self.ends.len() <= 1 {
                return Step::Done;
            }
            let to = self.len - self.from;
            let middle = self.ends[self.run];
            let end = self.ends.get(self.run + 1).copied().unwrap_or(middle);
            self.merge = Some(Merge::new(
                self.from + self.at..self.from + middle,
                self.from + middle..self.from + end,
                to + self.at,
            ));
            self.ends[self.made] = end;
            self.made += 1;
            self.run += 2;
            self.at = end;
        }
    }

    /// Takes `answer` to the question about the neighbours `next - 1` and
    /// `next`, and asks about the next pair, or is `Done` once every item
    /// belongs to a run.
    fn split<T: Copy>(&mut self, items: &mut [T], answer: Option<bool>) -> Step {
        if let Some(precedes) = answer {
            if self.next == self.start + 1 {
                self.descending = precedes;
                self.next += 1;
            } else if precedes == self.descending {
                self.next += 1;
            } else {
                self.end_run(items, self.next);
            }
        }
        if self.next >= self.len {
            if self.start < self.len {
                self.end_run(items, self.len);
            }
            return Step::Done;
        }
        Step::Ask {
            subject: self.next,
            object: self.next - 1,
        }
    }

    /// Ends the run that began at `start` before the item `end`, and begins
    /// the next one there.
    fn end_run<T: Copy>(&mut self, items: &mut [T], end: usize) {
        if self.descending {
            items[self.start..end].reverse();
        }
        self.ends.push(end);
        self.start = end;
        self.next = end + 1;
        self.descending = false;
    }

    /// Where the sorted items lie once a `run` is `Done`.
    pub(crate) fn sorted(&self) -> Range<usize> {
        self.from..self.from + self.len
    }
}
